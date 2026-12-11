//! 终端输出：颜色与日志级别。
//!
//! 默认只打印用户此刻要用的东西（配对密钥、地址、怎么连）；游戏目录、区服原始字段、
//! mDNS、监听目标切换这类诊断信息只在 `--debug` 时输出。
//!
//! 颜色只在终端里生效：`--no-color` 或环境变量 `NO_COLOR` 关闭，输出被重定向时自动关闭。
//! Windows 的控制台默认不解析 ANSI 序列，所以开颜色前先打开 VT 处理；打不开（很旧的
//! 系统）就退回纯文本，不会把 `←[1;93m` 这样的转义序列打到屏幕上。

use std::io::IsTerminal;
use std::sync::atomic::{AtomicBool, Ordering};

static COLOR_OUT: AtomicBool = AtomicBool::new(false);
static COLOR_ERR: AtomicBool = AtomicBool::new(false);
static DEBUG: AtomicBool = AtomicBool::new(false);

/// 标准输出 / 标准错误：两者可能是不同的目标（一个终端、一个重定向到文件）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stream {
    Out,
    Err,
}

/// 文本样式（只用到 ANSI 的几种基本颜色，具体色调由终端主题决定）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// 标题。
    Bold,
    /// 配对密钥：用户要照着抄到手机上的 4 位数字。
    Key,
    /// 手机端要访问的地址。
    Url,
    /// 提示：不影响启动，但用户可能需要处理。
    Hint,
    /// 完成的动作。
    Ok,
    /// 错误。
    Error,
    /// `--debug` 的诊断输出。
    Debug,
}

impl Style {
    fn code(self) -> &'static str {
        match self {
            Style::Bold => "1",
            Style::Key => "1;93",
            Style::Url => "96",
            Style::Hint => "33",
            Style::Ok => "32",
            Style::Error => "31",
            Style::Debug => "90",
        }
    }
}

/// 初始化输出。`no_color` 来自 `--no-color`，`debug` 来自 `--debug`。
pub fn init(no_color: bool, debug: bool) {
    DEBUG.store(debug, Ordering::Relaxed);
    let no_color_env = std::env::var_os("NO_COLOR").is_some();
    let out = color_enabled(std::io::stdout().is_terminal(), no_color, no_color_env)
        && enable_ansi(Stream::Out);
    let err = color_enabled(std::io::stderr().is_terminal(), no_color, no_color_env)
        && enable_ansi(Stream::Err);
    COLOR_OUT.store(out, Ordering::Relaxed);
    COLOR_ERR.store(err, Ordering::Relaxed);
}

fn color_enabled(is_terminal: bool, no_color_flag: bool, no_color_env: bool) -> bool {
    is_terminal && !no_color_flag && !no_color_env
}

/// `--debug` 是否打开。
pub fn debug_enabled() -> bool {
    DEBUG.load(Ordering::Relaxed)
}

/// 给标准输出上的文本套样式；没开颜色时原样返回。
pub fn paint(text: &str, style: Style) -> String {
    wrap(text, style, COLOR_OUT.load(Ordering::Relaxed))
}

fn paint_err(text: &str, style: Style) -> String {
    wrap(text, style, COLOR_ERR.load(Ordering::Relaxed))
}

fn wrap(text: &str, style: Style, color: bool) -> String {
    if color {
        format!("\x1b[{}m{text}\x1b[0m", style.code())
    } else {
        text.to_string()
    }
}

/// 诊断输出：只在 `--debug` 时打印（灰显，带 `[debug]` 前缀）。
pub fn debug_line(message: impl AsRef<str>) {
    if debug_enabled() {
        println!(
            "{}",
            paint(&format!("[debug] {}", message.as_ref()), Style::Debug)
        );
    }
}

/// 提示（用户可能需要处理，但不算失败），走 stderr。
pub fn warn(message: impl AsRef<str>) {
    eprintln!("{}", paint_err(message.as_ref(), Style::Hint));
}

/// 错误，走 stderr。
pub fn error(message: impl AsRef<str>) {
    eprintln!("{}", paint_err(message.as_ref(), Style::Error));
}

/// 打开句柄的 ANSI 序列处理（Windows 10 1511+ 支持）；返回是否成功。
#[cfg(windows)]
fn enable_ansi(stream: Stream) -> bool {
    use windows_sys::Win32::System::Console::{
        GetConsoleMode, GetStdHandle, SetConsoleMode, ENABLE_VIRTUAL_TERMINAL_PROCESSING,
        STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
    };

    let std_handle = match stream {
        Stream::Out => STD_OUTPUT_HANDLE,
        Stream::Err => STD_ERROR_HANDLE,
    };
    // SAFETY: 只读当前进程标准句柄的控制台模式，读到后把 VT 位打开；句柄不是控制台
    // （被重定向）时 GetConsoleMode 直接失败，什么都不做。
    unsafe {
        let handle = GetStdHandle(std_handle);
        let mut mode = 0u32;
        GetConsoleMode(handle, &mut mode) != 0
            && SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0
    }
}

#[cfg(not(windows))]
fn enable_ansi(_stream: Stream) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_needs_terminal_and_no_opt_out() {
        assert!(color_enabled(true, false, false));
        assert!(!color_enabled(false, false, false));
        assert!(!color_enabled(true, true, false));
        assert!(!color_enabled(true, false, true));
    }

    #[test]
    fn wrap_only_adds_escapes_when_enabled() {
        assert_eq!(wrap("1234", Style::Key, false), "1234");
        assert_eq!(wrap("1234", Style::Key, true), "\x1b[1;93m1234\x1b[0m");
        // 每个样式都以 reset 收尾，避免把颜色漏到后面的行。
        for style in [
            Style::Bold,
            Style::Key,
            Style::Url,
            Style::Hint,
            Style::Ok,
            Style::Error,
            Style::Debug,
        ] {
            assert!(wrap("x", style, true).ends_with("\x1b[0m"));
        }
    }
}
