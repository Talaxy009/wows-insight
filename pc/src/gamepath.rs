//! 游戏目录发现。
//!
//! 顺序：`--game-dir` → 已保存配置 → 注册表卸载项 → Steam 库 → 常见位置；
//! 都找不到时提示用户输入并保存。
//!
//! 跨平台的部分全是纯函数（发行商 / 显示名判断、候选路径拼装、优先级），Windows
//! 专属的注册表枚举在 `cfg(windows)` 后面。所有候选都要通过
//! [`looks_like_game_dir`] 验证，所以猜错路径不会造成误判。

use std::fs;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use crate::vdf;
use crate::watcher::ArenaSource;

/// Steam 里游戏安装目录的名字。
pub const STEAM_APP_DIR: &str = "World of Warships";
/// 卸载项里已确认的发行商前缀（小写比较）。
///
/// 来自 WoWs-RS 的做法（`Wargaming.net` / `Wargaming Group Limited`），另加 Lesta。
/// **国服 360 版的发行商未核实**，所以它靠显示名与常见路径兜底。
pub const PUBLISHER_PREFIXES: [&str; 2] = ["wargaming", "lesta"];
/// 卸载项里游戏显示名里会出现的关键字（小写比较）。
pub const DISPLAY_NAME_NEEDLES: [&str; 3] = ["world of warships", "worldofwarships", "战舰世界"];
/// 扫描的盘符（常见安装位置）。
pub const DRIVES: [&str; 6] = ["C:", "D:", "E:", "F:", "G:", "H:"];

/// 游戏目录的判定结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution {
    /// 命令行指定。
    Cli(PathBuf),
    /// 配置文件里保存的。
    Saved(PathBuf),
    /// 自动扫描到的。
    Discovered(PathBuf),
    /// 都没有：需要用户输入。
    NeedsUserInput,
}

impl Resolution {
    pub fn path(&self) -> Option<&Path> {
        match self {
            Resolution::Cli(path) | Resolution::Saved(path) | Resolution::Discovered(path) => {
                Some(path)
            }
            Resolution::NeedsUserInput => None,
        }
    }
}

/// 按优先级挑游戏目录（纯逻辑，验证交给 [`looks_like_game_dir`]）。
///
/// - `--game-dir` 无条件采用（用户明确指定），只提示它不像游戏目录；
/// - 已保存的目录必须仍然像游戏目录，否则继续往下找；
/// - 扫描到的候选取第一个通过验证的。
pub fn resolve_game_dir(
    cli: Option<&Path>,
    saved: Option<&Path>,
    discovered: &[PathBuf],
) -> Resolution {
    if let Some(path) = cli {
        return Resolution::Cli(path.to_path_buf());
    }
    if let Some(path) = saved.filter(|path| looks_like_game_dir(path)) {
        return Resolution::Saved(path.to_path_buf());
    }
    match discovered.iter().find(|path| looks_like_game_dir(path)) {
        Some(path) => Resolution::Discovered(path.clone()),
        None => Resolution::NeedsUserInput,
    }
}

/// 目录里有没有游戏目录的特征文件。
///
/// `preferences.xml`（WoWs-RS 的判据）、`game_info.xml`（区服探测用）、
/// 或者 `bin/` + `replays/` 同时存在。
pub fn looks_like_game_dir(path: &Path) -> bool {
    path.join("preferences.xml").is_file()
        || path.join("game_info.xml").is_file()
        || (path.join("bin").is_dir() && path.join("replays").is_dir())
}

/// 游戏目录 → 对局文件来源（`replays/` 下递归找最新的）。
pub fn arena_source(game_dir: &Path) -> ArenaSource {
    ArenaSource::Replays(game_dir.join(crate::watcher::REPLAYS_DIR_NAME))
}

/// 卸载项的发行商是不是游戏厂商（纯函数）。
pub fn is_wows_publisher(publisher: &str) -> bool {
    let publisher = publisher.trim().to_ascii_lowercase();
    !publisher.is_empty()
        && PUBLISHER_PREFIXES
            .iter()
            .any(|prefix| publisher.starts_with(prefix))
}

/// 卸载项的显示名像不像游戏（纯函数）。
pub fn is_wows_display_name(display_name: &str) -> bool {
    let display_name = display_name.trim().to_ascii_lowercase();
    !display_name.is_empty()
        && DISPLAY_NAME_NEEDLES
            .iter()
            .any(|needle| display_name.contains(needle))
}

/// 从一个卸载项里取出候选目录（纯函数）。
///
/// 发行商或显示名命中其一即可；`InstallLocation` 为空则没有候选。
pub fn uninstall_candidate(
    publisher: Option<&str>,
    display_name: Option<&str>,
    install_location: Option<&str>,
) -> Option<PathBuf> {
    let location = install_location
        .map(str::trim)
        .filter(|value| !value.is_empty())?;
    let publisher_ok = publisher.is_some_and(is_wows_publisher);
    let name_ok = display_name.is_some_and(is_wows_display_name);
    if publisher_ok || name_ok {
        Some(PathBuf::from(location))
    } else {
        None
    }
}

/// Steam 库目录 → 游戏安装目录候选（纯函数）。
pub fn steam_game_dirs(libraries: &[String]) -> Vec<PathBuf> {
    libraries
        .iter()
        .map(|library| {
            Path::new(library)
                .join("steamapps")
                .join("common")
                .join(STEAM_APP_DIR)
        })
        .collect()
}

/// 常见安装位置（纯函数，环境变量通过闭包注入）。
///
/// 国服 360 / Lesta / Wargaming 启动器的默认目录都覆盖到；**这些路径都未经真机核实**，
/// 所以每个候选都要过 [`looks_like_game_dir`]。
pub fn common_game_dirs(env: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    let mut push = |path: PathBuf| {
        if !candidates.contains(&path) {
            candidates.push(path);
        }
    };

    for variable in ["ProgramFiles(x86)", "ProgramFiles"] {
        let Some(base) = env(variable).filter(|value| !value.is_empty()) else {
            continue;
        };
        let base = PathBuf::from(base);
        push(base.join(STEAM_APP_DIR));
        push(
            base.join("Steam")
                .join("steamapps")
                .join("common")
                .join(STEAM_APP_DIR),
        );
    }

    for drive in DRIVES {
        let root = PathBuf::from(drive);
        push(root.join("Games").join(STEAM_APP_DIR));
        push(root.join("Games").join("World_of_Warships"));
        push(root.join("Program Files (x86)").join(STEAM_APP_DIR));
        push(root.join("Program Files").join(STEAM_APP_DIR));
    }

    if let Some(system_drive) = env("SystemDrive").filter(|value| !value.is_empty()) {
        let root = PathBuf::from(system_drive);
        push(
            root.join("Program Files (x86)")
                .join("Steam")
                .join("steamapps")
                .join("common")
                .join(STEAM_APP_DIR),
        );
        push(
            root.join("Program Files")
                .join("Steam")
                .join("steamapps")
                .join("common")
                .join(STEAM_APP_DIR),
        );
    }

    candidates
}

/// Steam 的 `libraryfolders.vdf` 可能在哪（纯函数，环境变量通过闭包注入）。
pub fn steam_library_files(env: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for variable in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(base) = env(variable).filter(|value| !value.is_empty()) {
            for tail in [
                ["Steam", "steamapps", "libraryfolders.vdf"],
                ["Steam", "config", "libraryfolders.vdf"],
            ] {
                let mut path = PathBuf::from(&base);
                for part in tail {
                    path.push(part);
                }
                files.push(path);
            }
        }
    }
    // macOS / Linux 上的 Steam（开发时能在本机试解析）。
    if let Some(home) = env("HOME").filter(|value| !value.is_empty()) {
        files.push(
            Path::new(&home)
                .join("Library")
                .join("Application Support")
                .join("Steam")
                .join("steamapps")
                .join("libraryfolders.vdf"),
        );
        files.push(
            Path::new(&home)
                .join(".steam")
                .join("steam")
                .join("steamapps")
                .join("libraryfolders.vdf"),
        );
    }
    files
}

/// 读所有能找到的 `libraryfolders.vdf`，返回库目录。
pub fn steam_libraries(env: &dyn Fn(&str) -> Option<String>) -> Vec<String> {
    let mut libraries = Vec::new();
    for file in steam_library_files(env) {
        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };
        for library in vdf::library_paths(&text) {
            if !libraries.contains(&library) {
                libraries.push(library);
            }
        }
    }
    libraries
}

/// 所有自动扫描到的候选（未验证），顺序：注册表 → Steam → 常见位置。
pub fn discover_candidates() -> Vec<PathBuf> {
    let env = |key: &str| std::env::var(key).ok();
    let mut candidates: Vec<PathBuf> = Vec::new();

    #[cfg(windows)]
    candidates.extend(registry_candidates());

    candidates.extend(steam_game_dirs(&steam_libraries(&env)));
    candidates.extend(common_game_dirs(&env));

    let mut unique: Vec<PathBuf> = Vec::new();
    for candidate in candidates {
        if !unique.contains(&candidate) {
            unique.push(candidate);
        }
    }
    unique
}

/// 扫描注册表卸载项（HKCU + HKLM，64 位与 32 位视图）。
///
/// 只读，不写；返回的目录未验证，由 [`looks_like_game_dir`] 过滤。
#[cfg(windows)]
pub fn registry_candidates() -> Vec<PathBuf> {
    use winreg::enums::{
        HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY,
    };
    use winreg::RegKey;

    const UNINSTALL_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    let mut candidates = Vec::new();

    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        for view in [KEY_WOW64_64KEY, KEY_WOW64_32KEY] {
            let Ok(uninstall) =
                RegKey::predef(root).open_subkey_with_flags(UNINSTALL_KEY, KEY_READ | view)
            else {
                continue;
            };
            for name in uninstall.enum_keys().flatten() {
                let Ok(entry) = uninstall.open_subkey_with_flags(&name, KEY_READ | view) else {
                    continue;
                };
                let publisher = entry.get_value::<String, _>("Publisher").ok();
                let display_name = entry.get_value::<String, _>("DisplayName").ok();
                let install_location = entry.get_value::<String, _>("InstallLocation").ok();
                if let Some(path) = uninstall_candidate(
                    publisher.as_deref(),
                    display_name.as_deref(),
                    install_location.as_deref(),
                ) {
                    candidates.push(path);
                }
            }
        }
    }
    candidates
}

/// 把用户输入整理成路径（纯函数）：去掉首尾空白与成对引号。
pub fn normalize_user_path(input: &str) -> Option<PathBuf> {
    let trimmed = input.trim();
    let unquoted = trimmed
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .or_else(|| {
            trimmed
                .strip_prefix('\'')
                .and_then(|rest| rest.strip_suffix('\''))
        })
        .unwrap_or(trimmed)
        .trim();
    if unquoted.is_empty() {
        None
    } else {
        Some(PathBuf::from(unquoted))
    }
}

/// 找不到游戏目录时提示用户输入（最多 3 次）。空行表示放弃。
pub fn prompt_for_game_dir() -> Option<PathBuf> {
    use std::io::Write;

    if !std::io::stdin().is_terminal() {
        return None;
    }
    println!("没有找到游戏目录。请输入 WoWs 的安装目录（包含 preferences.xml 的那一层），");
    println!("直接回车放弃；也可以之后用 --game-dir 指定。");
    for attempt in 1..=3 {
        print!("游戏目录 > ");
        let _ = std::io::stdout().flush();
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line).ok()? == 0 {
            return None;
        }
        let path = normalize_user_path(&line)?;
        if looks_like_game_dir(&path) {
            return Some(path);
        }
        let remaining = 3 - attempt;
        if remaining > 0 {
            println!(
                "{} 里没有 preferences.xml / game_info.xml / bin+replays，请确认（还剩 {remaining} 次）。",
                path.display()
            );
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_map(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let owned: Vec<(String, String)> = pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        move |key: &str| {
            owned
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.clone())
        }
    }

    #[test]
    fn publisher_matching() {
        for publisher in [
            "Wargaming.net",
            "Wargaming Group Limited",
            "  wargaming public co., ltd.  ",
            "Lesta Games",
            "Lesta",
        ] {
            assert!(is_wows_publisher(publisher), "{publisher} 应命中");
        }
        for publisher in ["Valve", "Electronic Arts", "", "   "] {
            assert!(!is_wows_publisher(publisher), "{publisher} 不应命中");
        }
    }

    #[test]
    fn display_name_matching() {
        for name in [
            "World of Warships",
            "world of warships",
            "WorldOfWarships",
            "战舰世界",
            "World of Warships PT",
        ] {
            assert!(is_wows_display_name(name), "{name} 应命中");
        }
        for name in ["World of Tanks", "Steam", "", "  "] {
            assert!(!is_wows_display_name(name), "{name} 不应命中");
        }
    }

    #[test]
    fn uninstall_candidate_needs_publisher_or_name_and_location() {
        assert_eq!(
            uninstall_candidate(
                Some("Wargaming.net"),
                None,
                Some(r"C:\Games\World of Warships")
            ),
            Some(PathBuf::from(r"C:\Games\World of Warships"))
        );
        assert_eq!(
            uninstall_candidate(None, Some("World of Warships"), Some("D:\\WoWs")),
            Some(PathBuf::from("D:\\WoWs"))
        );
        assert_eq!(
            uninstall_candidate(Some("Valve"), Some("Steam"), Some("C:\\Steam")),
            None
        );
        assert_eq!(uninstall_candidate(Some("Wargaming.net"), None, None), None);
        assert_eq!(
            uninstall_candidate(Some("Wargaming.net"), None, Some("   ")),
            None
        );
        assert_eq!(uninstall_candidate(None, None, Some("C:\\x")), None);
    }

    #[test]
    fn steam_game_dirs_join_steamapps_common() {
        let libraries = vec![
            "C:\\Program Files (x86)\\Steam".to_string(),
            "D:\\SteamLibrary".to_string(),
        ];
        assert_eq!(
            steam_game_dirs(&libraries),
            vec![
                PathBuf::from("C:\\Program Files (x86)\\Steam")
                    .join("steamapps")
                    .join("common")
                    .join(STEAM_APP_DIR),
                PathBuf::from("D:\\SteamLibrary")
                    .join("steamapps")
                    .join("common")
                    .join(STEAM_APP_DIR),
            ]
        );
    }

    #[test]
    fn common_dirs_cover_program_files_and_drives() {
        let env = env_map(&[
            ("ProgramFiles(x86)", "C:\\Program Files (x86)"),
            ("SystemDrive", "C:"),
        ]);
        let candidates = common_game_dirs(&env);
        assert!(candidates.contains(&PathBuf::from("C:\\Program Files (x86)").join(STEAM_APP_DIR)));
        assert!(candidates.contains(
            &PathBuf::from("C:\\Program Files (x86)")
                .join("Steam")
                .join("steamapps")
                .join("common")
                .join(STEAM_APP_DIR)
        ));
        assert!(candidates.contains(&PathBuf::from("D:").join("Games").join(STEAM_APP_DIR)));
        assert!(candidates.contains(&PathBuf::from("H:").join("Games").join("World_of_Warships")));
        // 不重复。
        let mut unique = candidates.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), candidates.len());
    }

    #[test]
    fn common_dirs_without_env_only_have_drives() {
        let candidates = common_game_dirs(&env_map(&[]));
        assert!(candidates.contains(&PathBuf::from("C:").join("Games").join(STEAM_APP_DIR)));
        assert!(!candidates.iter().any(|path| path
            .to_string_lossy()
            .contains("Program Files (x86)\\Steam")));
    }

    #[test]
    fn steam_library_files_include_windows_and_unix_locations() {
        let env = env_map(&[("ProgramFiles(x86)", "C:\\PF86"), ("HOME", "/home/tao")]);
        let files = steam_library_files(&env);
        assert!(files.contains(
            &PathBuf::from("C:\\PF86")
                .join("Steam")
                .join("steamapps")
                .join("libraryfolders.vdf")
        ));
        assert!(files.contains(
            &PathBuf::from("C:\\PF86")
                .join("Steam")
                .join("config")
                .join("libraryfolders.vdf")
        ));
        assert!(files
            .iter()
            .any(|file| file.to_string_lossy().contains("Application Support")));
        assert!(files
            .iter()
            .any(|file| file.to_string_lossy().contains(".steam")));
    }

    #[test]
    fn looks_like_game_dir_accepts_any_marker() {
        let dir = crate::testutil::tempdir("gamepath");
        assert!(!looks_like_game_dir(&dir));

        fs::write(dir.join("preferences.xml"), "<x/>").expect("写入");
        assert!(looks_like_game_dir(&dir));

        let other = crate::testutil::tempdir("gamepath");
        fs::write(other.join("game_info.xml"), "<x/>").expect("写入");
        assert!(looks_like_game_dir(&other));

        let third = crate::testutil::tempdir("gamepath");
        fs::create_dir_all(third.join("bin")).expect("建目录");
        fs::create_dir_all(third.join("replays")).expect("建目录");
        assert!(looks_like_game_dir(&third));

        let fourth = crate::testutil::tempdir("gamepath");
        fs::create_dir_all(fourth.join("bin")).expect("建目录");
        assert!(!looks_like_game_dir(&fourth), "只有 bin 不算");
    }

    #[test]
    fn resolve_prefers_cli_then_saved_then_discovered() {
        let cli = crate::testutil::tempdir("gamepath-cli");
        let saved = crate::testutil::tempdir("gamepath-saved");
        fs::write(saved.join("preferences.xml"), "<x/>").expect("写入");
        let discovered = crate::testutil::tempdir("gamepath-found");
        fs::write(discovered.join("game_info.xml"), "<x/>").expect("写入");
        let bogus = crate::testutil::tempdir("gamepath-bogus");

        let discovered_path = discovered.to_path_buf();
        let bogus_path = bogus.to_path_buf();
        assert_eq!(
            resolve_game_dir(
                Some(&cli),
                Some(&saved),
                std::slice::from_ref(&discovered_path)
            ),
            Resolution::Cli(cli.to_path_buf())
        );
        assert_eq!(
            resolve_game_dir(None, Some(&saved), std::slice::from_ref(&discovered_path)),
            Resolution::Saved(saved.to_path_buf())
        );
        assert_eq!(
            resolve_game_dir(None, None, &[bogus_path.clone(), discovered_path.clone()]),
            Resolution::Discovered(discovered_path.clone())
        );
        assert_eq!(
            resolve_game_dir(None, None, &[bogus_path]),
            Resolution::NeedsUserInput
        );
    }

    #[test]
    fn resolve_skips_saved_dir_that_no_longer_looks_like_a_game() {
        let stale = crate::testutil::tempdir("gamepath-stale");
        let discovered = crate::testutil::tempdir("gamepath-found");
        fs::write(discovered.join("preferences.xml"), "<x/>").expect("写入");
        let discovered_path = discovered.to_path_buf();
        assert_eq!(
            resolve_game_dir(None, Some(&stale), std::slice::from_ref(&discovered_path)),
            Resolution::Discovered(discovered_path)
        );
    }

    #[test]
    fn arena_source_points_at_replays_dir() {
        let source = arena_source(Path::new("/games/wows"));
        assert_eq!(
            source,
            ArenaSource::Replays(PathBuf::from("/games/wows").join("replays"))
        );
    }

    #[test]
    fn normalize_user_path_strips_quotes_and_space() {
        assert_eq!(
            normalize_user_path("  C:\\Games\\WoWs  "),
            Some(PathBuf::from("C:\\Games\\WoWs"))
        );
        assert_eq!(
            normalize_user_path("\"C:\\Games\\WoWs\""),
            Some(PathBuf::from("C:\\Games\\WoWs"))
        );
        assert_eq!(
            normalize_user_path("'/games/wows'"),
            Some(PathBuf::from("/games/wows"))
        );
        assert_eq!(normalize_user_path("   "), None);
        assert_eq!(normalize_user_path("\"\""), None);
        // 只有一边引号：原样保留（可能是合法路径的一部分）。
        assert_eq!(
            normalize_user_path("\"C:\\x"),
            Some(PathBuf::from("\"C:\\x"))
        );
    }

    #[test]
    fn resolution_path_accessor() {
        assert_eq!(
            Resolution::Cli(PathBuf::from("/a")).path(),
            Some(Path::new("/a"))
        );
        assert_eq!(Resolution::NeedsUserInput.path(), None);
    }
}
