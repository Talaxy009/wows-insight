//! 命令行解析（纯函数，不读环境）。
//!
//! 终端程序，参数很少；刻意不用 `clap`（体积与依赖都更省）。

use std::path::PathBuf;

use crate::{APP_NAME, PROTOCOL, VERSION};

/// 默认端口（避开 WoWs-RS 的 8605）。
pub const DEFAULT_PORT: u16 = 47605;

/// 解析后的运行参数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// 监听任意路径的对局文件（联调用，不需要 Windows 和游戏）。
    pub arena_file: Option<PathBuf>,
    /// 周期性写入内嵌的对局样本。
    pub demo: bool,
    /// 游戏目录。
    pub game_dir: Option<PathBuf>,
    /// 首选端口；0 表示直接让系统分配。被占用时回退随机端口。
    pub port: u16,
    /// 重新生成 4 位配对密钥并保存（已配对的手机需要重新配对）。
    pub reset_token: bool,
    /// 不广播 mDNS。
    pub no_mdns: bool,
    /// 打印诊断信息（游戏目录、区服原始字段、mDNS、监听目标变化等）。
    pub debug: bool,
    /// 不给终端输出上色。
    pub no_color: bool,
    /// 用户明确同意：游戏未运行时备份 `bin\<版本>\res\engine_config.xml` 并开启录像。
    pub enable_replay: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            arena_file: None,
            demo: false,
            game_dir: None,
            port: DEFAULT_PORT,
            reset_token: false,
            no_mdns: false,
            debug: false,
            no_color: false,
            enable_replay: false,
        }
    }
}

/// 解析结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Parsed {
    Run(Options),
    Help,
    Version,
}

/// 参数错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliError {
    UnknownFlag(String),
    MissingValue(&'static str),
    InvalidValue { flag: &'static str, value: String },
    Conflict(&'static str, &'static str),
    UnexpectedArgument(String),
}

impl std::fmt::Display for CliError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CliError::UnknownFlag(flag) => write!(formatter, "未知参数：{flag}"),
            CliError::MissingValue(flag) => write!(formatter, "参数 {flag} 缺少值"),
            CliError::InvalidValue { flag, value } => {
                write!(formatter, "参数 {flag} 的值不合法：{value}")
            }
            CliError::Conflict(first, second) => {
                write!(formatter, "{first} 与 {second} 不能同时使用")
            }
            CliError::UnexpectedArgument(argument) => {
                write!(formatter, "多余的参数：{argument}")
            }
        }
    }
}

impl std::error::Error for CliError {}

/// 解析命令行参数（不含程序名）。
pub fn parse(args: &[String]) -> Result<Parsed, CliError> {
    let mut options = Options::default();
    let mut index = 0;

    while index < args.len() {
        let argument = args[index].as_str();
        index += 1;

        if argument == "--help" || argument == "-h" {
            return Ok(Parsed::Help);
        }
        if argument == "--version" || argument == "-V" {
            return Ok(Parsed::Version);
        }

        // 支持 `--flag value` 与 `--flag=value` 两种写法。
        let (flag, inline) = match argument.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => (flag, Some(value.to_string())),
            _ => (argument, None),
        };

        match flag {
            "--arena-file" => {
                options.arena_file = Some(PathBuf::from(take_value(
                    "--arena-file",
                    inline,
                    args,
                    &mut index,
                )?));
            }
            "--game-dir" => {
                options.game_dir = Some(PathBuf::from(take_value(
                    "--game-dir",
                    inline,
                    args,
                    &mut index,
                )?));
            }
            "--port" => {
                let value = take_value("--port", inline, args, &mut index)?;
                options.port = value.parse::<u16>().map_err(|_| CliError::InvalidValue {
                    flag: "--port",
                    value,
                })?;
            }
            "--demo" => options.demo = true,
            "--reset-token" => options.reset_token = true,
            "--no-mdns" => options.no_mdns = true,
            "--debug" => options.debug = true,
            "--no-color" => options.no_color = true,
            "--enable-replay" => options.enable_replay = true,
            _ if flag.starts_with('-') => return Err(CliError::UnknownFlag(flag.to_string())),
            _ => return Err(CliError::UnexpectedArgument(argument.to_string())),
        }
    }

    check_conflicts(&options)?;
    Ok(Parsed::Run(options))
}

fn take_value(
    flag: &'static str,
    inline: Option<String>,
    args: &[String],
    index: &mut usize,
) -> Result<String, CliError> {
    let value = match inline {
        Some(value) => value,
        None => {
            let value = args
                .get(*index)
                .cloned()
                .ok_or(CliError::MissingValue(flag))?;
            *index += 1;
            value
        }
    };
    if value.is_empty() {
        return Err(CliError::InvalidValue { flag, value });
    }
    Ok(value)
}

fn check_conflicts(options: &Options) -> Result<(), CliError> {
    let pairs = [
        (
            options.demo,
            "--demo",
            options.arena_file.is_some(),
            "--arena-file",
        ),
        (
            options.demo,
            "--demo",
            options.game_dir.is_some(),
            "--game-dir",
        ),
        (
            options.arena_file.is_some(),
            "--arena-file",
            options.game_dir.is_some(),
            "--game-dir",
        ),
        (
            options.demo,
            "--demo",
            options.enable_replay,
            "--enable-replay",
        ),
        (
            options.arena_file.is_some(),
            "--arena-file",
            options.enable_replay,
            "--enable-replay",
        ),
    ];
    for (left_set, left, right_set, right) in pairs {
        if left_set && right_set {
            return Err(CliError::Conflict(left, right));
        }
    }
    Ok(())
}

/// `--help` 的输出。
pub fn help_text() -> String {
    format!(
        "\
{APP_NAME} {VERSION}（协议 v{PROTOCOL}）

只读游戏写出的 tempArenaInfo.json 并原样转发给同一局域网的手机端。

用法：
  {APP_NAME} [选项]

选项：
  --game-dir <path>     指定游戏目录（否则用已保存配置 / 自动扫描）
  --arena-file <path>   监听任意路径的对局文件（联调用，不需要 Windows 和游戏）
  --demo                循环把内嵌的对局样本写进临时目录并监听，同时模拟 gameRunning
  --port <port>         首选端口，默认 {DEFAULT_PORT}；被占用时回退随机端口（0 = 直接随机）
  --reset-token         重新生成 4 位配对密钥并保存，然后照常启动（已配对的手机需要重新配对）
  --no-mdns             不广播 _wowsinsight._tcp.local.
  --debug               额外打印诊断信息（游戏目录、区服原始字段、mDNS、监听目标变化等）
  --no-color            不给终端输出上色（默认只在终端里上色，设 NO_COLOR 效果相同）
  --enable-replay       游戏未运行时，备份 engine_config.xml 并开启录像（必须显式同意）
  -h, --help            显示本帮助
  -V, --version         显示版本

退出：Ctrl+C。
"
    )
}

/// `--version` 的输出。
pub fn version_text() -> String {
    format!("{APP_NAME} {VERSION} (protocol {PROTOCOL})")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|item| item.to_string()).collect()
    }

    fn run(list: &[&str]) -> Options {
        match parse(&args(list)).expect("应当解析成功") {
            Parsed::Run(options) => options,
            other => panic!("应当是 Run：{other:?}"),
        }
    }

    #[test]
    fn defaults() {
        let options = run(&[]);
        assert_eq!(options, Options::default());
        assert_eq!(options.port, DEFAULT_PORT);
        assert!(!options.demo);
        assert!(!options.no_mdns);
        assert!(!options.debug);
        assert!(!options.no_color);
    }

    #[test]
    fn help_and_version() {
        assert_eq!(parse(&args(&["--help"])).expect("ok"), Parsed::Help);
        assert_eq!(parse(&args(&["-h"])).expect("ok"), Parsed::Help);
        assert_eq!(parse(&args(&["--version"])).expect("ok"), Parsed::Version);
        assert_eq!(parse(&args(&["-V"])).expect("ok"), Parsed::Version);
        // 出现在其他参数之后也生效。
        assert_eq!(
            parse(&args(&["--demo", "--help"])).expect("ok"),
            Parsed::Help
        );
    }

    #[test]
    fn all_flags_with_space_separated_values() {
        let options = run(&[
            "--game-dir",
            "/games/wows",
            "--port",
            "1234",
            "--reset-token",
            "--no-mdns",
            "--debug",
            "--no-color",
            "--enable-replay",
        ]);
        assert_eq!(options.game_dir, Some(PathBuf::from("/games/wows")));
        assert_eq!(options.port, 1234);
        assert!(options.reset_token);
        assert!(options.no_mdns);
        assert!(options.debug);
        assert!(options.no_color);
        assert!(options.enable_replay);
    }

    #[test]
    fn inline_values() {
        let options = run(&["--arena-file=/tmp/a.json", "--port=8080"]);
        assert_eq!(options.arena_file, Some(PathBuf::from("/tmp/a.json")));
        assert_eq!(options.port, 8080);
    }

    #[test]
    fn port_zero_means_random() {
        assert_eq!(run(&["--port", "0"]).port, 0);
    }

    #[test]
    fn rejects_bad_values() {
        assert_eq!(
            parse(&args(&["--port", "abc"])),
            Err(CliError::InvalidValue {
                flag: "--port",
                value: "abc".to_string()
            })
        );
        assert!(matches!(
            parse(&args(&["--port", "70000"])),
            Err(CliError::InvalidValue { .. })
        ));
        assert!(matches!(
            parse(&args(&["--port", "-1"])),
            Err(CliError::InvalidValue { .. })
        ));
        assert_eq!(
            parse(&args(&["--game-dir"])),
            Err(CliError::MissingValue("--game-dir"))
        );
        assert_eq!(
            parse(&args(&["--arena-file"])),
            Err(CliError::MissingValue("--arena-file"))
        );
    }

    #[test]
    fn rejects_unknown_flags_and_stray_arguments() {
        assert_eq!(
            parse(&args(&["--nope"])),
            Err(CliError::UnknownFlag("--nope".to_string()))
        );
        assert_eq!(
            parse(&args(&["-x"])),
            Err(CliError::UnknownFlag("-x".to_string()))
        );
        assert_eq!(
            parse(&args(&["stray"])),
            Err(CliError::UnexpectedArgument("stray".to_string()))
        );
    }

    #[test]
    fn rejects_conflicting_modes() {
        assert_eq!(
            parse(&args(&["--demo", "--arena-file", "/tmp/a.json"])),
            Err(CliError::Conflict("--demo", "--arena-file"))
        );
        assert_eq!(
            parse(&args(&["--demo", "--game-dir", "/games"])),
            Err(CliError::Conflict("--demo", "--game-dir"))
        );
        assert_eq!(
            parse(&args(&[
                "--arena-file",
                "/tmp/a.json",
                "--game-dir",
                "/games"
            ])),
            Err(CliError::Conflict("--arena-file", "--game-dir"))
        );
        assert_eq!(
            parse(&args(&["--demo", "--enable-replay"])),
            Err(CliError::Conflict("--demo", "--enable-replay"))
        );
        assert_eq!(
            parse(&args(&["--arena-file", "/tmp/a.json", "--enable-replay"])),
            Err(CliError::Conflict("--arena-file", "--enable-replay"))
        );
    }

    #[test]
    fn help_and_version_texts_mention_every_flag() {
        let help = help_text();
        for flag in [
            "--game-dir",
            "--arena-file",
            "--demo",
            "--port",
            "--reset-token",
            "--no-mdns",
            "--debug",
            "--no-color",
            "--enable-replay",
            "--help",
            "--version",
        ] {
            assert!(help.contains(flag), "帮助里缺少 {flag}");
        }
        assert!(version_text().contains(VERSION));
        assert!(version_text().contains("protocol 1"));
    }

    #[test]
    fn error_messages_are_readable() {
        assert_eq!(
            CliError::UnknownFlag("--x".into()).to_string(),
            "未知参数：--x"
        );
        assert_eq!(
            CliError::Conflict("--demo", "--arena-file").to_string(),
            "--demo 与 --arena-file 不能同时使用"
        );
    }
}
