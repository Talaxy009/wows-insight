//! `config.json`：配对密钥与游戏目录的持久化。
//!
//! - Windows：`%APPDATA%\wows-insight-bridge\config.json`
//! - macOS / Linux（开发用）：`$XDG_CONFIG_HOME/wows-insight-bridge/config.json`，
//!   没有 `XDG_CONFIG_HOME` 时是 `~/.config/wows-insight-bridge/config.json`
//!
//! 两个字段都可缺省，没有格式版本号：读不懂就按空配置继续（调用方重新生成密钥）。
//! 路径解析是纯函数（[`resolve_config_path`]），单测直接注入环境变量。

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

/// 配置目录名。
pub const CONFIG_DIR_NAME: &str = "wows-insight-bridge";
/// 配置文件名。
pub const CONFIG_FILE_NAME: &str = "config.json";

/// 配置文件内容。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    /// 4 位数字配对密钥（`0000`–`9999`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    /// 游戏目录（找不到时由用户输入后保存）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_dir: Option<PathBuf>,
}

impl Config {
    /// 从 JSON 文本解析。
    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }

    /// 序列化成带缩进的 JSON（结尾带换行）。
    pub fn to_json(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).expect("配置序列化不会失败");
        text.push('\n');
        text
    }
}

/// POSIX 意义上的绝对路径（以 `/` 开头）。
///
/// 不能用 `Path::is_absolute`：它跟随宿主平台，在 Windows 上会把 `/custom/config`
/// 判成相对路径，而这里的分支只在 `is_windows == false` 时走到。
fn is_absolute_posix(value: &OsStr) -> bool {
    matches!(
        Path::new(value).components().next(),
        Some(Component::RootDir)
    )
}

/// 解析配置文件路径（纯函数）。
///
/// - Windows：优先 `%APPDATA%`，否则 `%USERPROFILE%\AppData\Roaming`；
/// - 其他：`$XDG_CONFIG_HOME`（必须是绝对路径）否则 `$HOME/.config`。
///
/// 三者都拿不到时返回 `None`。
pub fn resolve_config_path(
    appdata: Option<&OsStr>,
    xdg_config_home: Option<&OsStr>,
    home: Option<&OsStr>,
    user_profile: Option<&OsStr>,
    is_windows: bool,
) -> Option<PathBuf> {
    let base = if is_windows {
        match appdata.filter(|value| !value.is_empty()) {
            Some(appdata) => PathBuf::from(appdata),
            None => PathBuf::from(user_profile.filter(|value| !value.is_empty())?)
                .join("AppData")
                .join("Roaming"),
        }
    } else {
        match xdg_config_home.filter(|value| !value.is_empty()) {
            Some(xdg) if is_absolute_posix(xdg) => PathBuf::from(xdg),
            _ => PathBuf::from(home.filter(|value| !value.is_empty())?).join(".config"),
        }
    };
    Some(base.join(CONFIG_DIR_NAME).join(CONFIG_FILE_NAME))
}

/// 读当前进程的环境变量，解析配置文件路径。
pub fn config_path_from_env() -> Option<PathBuf> {
    let get = |key: &str| std::env::var_os(key);
    resolve_config_path(
        get("APPDATA").as_deref(),
        get("XDG_CONFIG_HOME").as_deref(),
        get("HOME").as_deref(),
        get("USERPROFILE").as_deref(),
        cfg!(windows),
    )
}

/// 读配置文件；文件不存在或内容损坏时返回默认配置（调用方负责打印提示）。
pub fn load(path: &Path) -> Result<Config, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(err) => return Err(format!("读取 {} 失败：{err}", path.display())),
    };
    Config::from_json(&text).map_err(|err| format!("{} 内容无法解析：{err}", path.display()))
}

/// 写配置文件（必要时创建目录；Unix 上把权限收成 0600，因为里面有配对密钥）。
pub fn save(path: &Path, config: &Config) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, config.to_json())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    fn os(value: &str) -> Option<OsString> {
        Some(OsString::from(value))
    }

    #[test]
    fn windows_prefers_appdata() {
        let path = resolve_config_path(
            os(r"C:\Users\tao\AppData\Roaming").as_deref(),
            None,
            None,
            os(r"C:\Users\tao").as_deref(),
            true,
        )
        .expect("有 APPDATA");
        assert_eq!(
            path,
            PathBuf::from(r"C:\Users\tao\AppData\Roaming")
                .join(CONFIG_DIR_NAME)
                .join(CONFIG_FILE_NAME)
        );
    }

    #[test]
    fn windows_falls_back_to_user_profile() {
        let path = resolve_config_path(None, None, None, os(r"C:\Users\tao").as_deref(), true)
            .expect("有 USERPROFILE");
        assert_eq!(
            path,
            PathBuf::from(r"C:\Users\tao")
                .join("AppData")
                .join("Roaming")
                .join(CONFIG_DIR_NAME)
                .join(CONFIG_FILE_NAME)
        );
        assert!(resolve_config_path(None, None, None, None, true).is_none());
    }

    #[test]
    fn unix_uses_xdg_config_home_when_absolute() {
        let path = resolve_config_path(
            None,
            os("/custom/config").as_deref(),
            os("/home/tao").as_deref(),
            None,
            false,
        )
        .expect("有 XDG_CONFIG_HOME");
        assert_eq!(
            path,
            PathBuf::from("/custom/config/wows-insight-bridge/config.json")
        );
    }

    #[test]
    fn unix_ignores_relative_xdg_and_falls_back_to_home() {
        let path = resolve_config_path(
            None,
            os("relative/dir").as_deref(),
            os("/home/tao").as_deref(),
            None,
            false,
        )
        .expect("有 HOME");
        assert_eq!(
            path,
            PathBuf::from("/home/tao/.config/wows-insight-bridge/config.json")
        );
        assert!(resolve_config_path(None, None, None, None, false).is_none());
    }

    #[test]
    fn empty_env_values_are_ignored() {
        let path = resolve_config_path(
            os("").as_deref(),
            os("").as_deref(),
            os("/home/tao").as_deref(),
            os("").as_deref(),
            false,
        )
        .expect("有 HOME");
        assert_eq!(
            path,
            PathBuf::from("/home/tao/.config/wows-insight-bridge/config.json")
        );
    }

    #[test]
    fn json_round_trip_uses_camel_case() {
        let config = Config {
            token: Some("0482".to_string()),
            game_dir: Some(PathBuf::from(r"C:\Games\World of Warships")),
        };
        let json = config.to_json();
        assert!(json.contains("\"gameDir\""));
        assert!(json.contains("\"token\""));
        assert!(json.ends_with("}\n"));
        assert_eq!(Config::from_json(&json).expect("可解析"), config);
    }

    #[test]
    fn missing_fields_parse_as_empty() {
        let config = Config::from_json("{}").expect("空对象可解析");
        assert_eq!(config, Config::default());
    }

    #[test]
    fn broken_json_is_rejected() {
        assert!(Config::from_json("{").is_err());
        assert!(Config::from_json("not json").is_err());
        assert!(Config::from_json(r#"{"token": 123}"#).is_err(), "类型不对");
    }

    #[test]
    fn save_then_load_round_trip() {
        let dir = crate::testutil::tempdir("config");
        let path = dir.join("nested").join(CONFIG_FILE_NAME);
        let config = Config {
            token: Some("abc".to_string()),
            game_dir: None,
        };
        save(&path, &config).expect("写入");
        assert_eq!(load(&path).expect("读取"), config);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).expect("元数据").permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "密钥文件应只有属主可读写");
        }
    }

    #[test]
    fn load_missing_file_returns_default() {
        let dir = crate::testutil::tempdir("config");
        let config = load(&dir.join("nope.json")).expect("缺文件不是错误");
        assert_eq!(config, Config::default());
    }

    #[test]
    fn load_broken_file_reports_error() {
        let dir = crate::testutil::tempdir("config");
        let path = dir.join(CONFIG_FILE_NAME);
        fs::write(&path, "{ not json").expect("写入");
        assert!(load(&path).is_err());
    }
}
