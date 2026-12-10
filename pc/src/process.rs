//! 游戏进程检测（`gameRunning`）。
//!
//! 跨平台的部分是纯函数（进程名匹配、UTF-16 解码），Windows 专属的枚举放在
//! `cfg(windows)` 后面；非 Windows 一律返回 `false`（`--demo` 时由 demo 模拟）。

/// 游戏可执行文件名的前缀（小写比较）。
///
/// 进程名本身**未用真实机器核实**：已知的是
/// `WorldOfWarships64.exe` 这一类，所以按「`worldofwarships` 开头 + `.exe` 结尾」
/// 匹配，32 / 64 位、国服 360 与 Lesta 版都能覆盖到。
const GAME_EXE_PREFIX: &str = "worldofwarships";

/// 判断一个进程名是不是游戏本体。
pub fn is_game_exe_name(name: &str) -> bool {
    let name = name.trim().to_ascii_lowercase();
    match name.strip_suffix(".exe") {
        Some(stem) => stem.starts_with(GAME_EXE_PREFIX),
        None => false,
    }
}

/// 把 Windows 的 UTF-16（以 NUL 结尾）缓冲区转成 `String`（纯函数）。
pub fn wide_to_string(buffer: &[u16]) -> String {
    let end = buffer
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

/// 游戏是否正在运行；进程列表读不出来时返回 `None`（不能当成「没在运行」）。
#[cfg(windows)]
pub fn try_game_running() -> Option<bool> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    // SAFETY: 只用 ToolHelp 快照读进程名；句柄在函数结束前关闭。
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = false;
        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                if is_game_exe_name(&wide_to_string(&entry.szExeFile)) {
                    found = true;
                    break;
                }
                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
        Some(found)
    }
}

/// 非 Windows 没有可枚举的游戏进程：恒为 `Some(false)`。
#[cfg(not(windows))]
pub fn try_game_running() -> Option<bool> {
    Some(false)
}

/// 用于展示的 `gameRunning`：读不出来按「没在运行」处理。
///
/// 会据此改文件的地方（`--enable-replay`）要用 [`try_game_running`]，不能用这个。
pub fn game_running() -> bool {
    try_game_running().unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_known_game_executables() {
        for name in [
            "WorldOfWarships64.exe",
            "worldofwarships64.exe",
            "WorldOfWarships.exe",
            "WORLDOFWARSHIPS64.EXE",
            " WorldOfWarships64.exe ",
        ] {
            assert!(is_game_exe_name(name), "{name} 应匹配");
        }
    }

    #[test]
    fn rejects_other_processes() {
        for name in [
            "notepad.exe",
            "WorldOfWarships.exe.bak",
            "WorldOfWarships",
            "WorldOfTanks.exe",
            "",
            "steam.exe",
        ] {
            assert!(!is_game_exe_name(name), "{name} 不应匹配");
        }
    }

    #[test]
    fn wide_to_string_stops_at_nul() {
        let buffer = [b'W' as u16, b'o' as u16, 0, b'x' as u16];
        assert_eq!(wide_to_string(&buffer), "Wo");
        assert_eq!(wide_to_string(&[0x6C34, 0x8868, 0]), "水表");
        assert_eq!(wide_to_string(&[]), "");
        // 没有 NUL 结尾：取整个缓冲区。
        assert_eq!(wide_to_string(&[b'a' as u16, b'b' as u16]), "ab");
    }

    #[cfg(not(windows))]
    #[test]
    fn non_windows_never_reports_running() {
        assert!(!game_running());
    }
}
