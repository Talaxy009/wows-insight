//! WoWs Insight 对局 bridge（PC 端）。
//!
//! 只读游戏自己写出的 `tempArenaInfo.json` 并**原样转发**给手机端，不解析对局内容、
//! 不查战绩。协议见 `.agents/skills/wows-arena-bridge/SKILL.md` 的「协议 v1」。
//!
//! 模块划分：
//!
//! | 模块 | 职责 |
//! | --- | --- |
//! | [`arena`] | 读 `tempArenaInfo.json`：原文 + 修改时间，非法内容按「保留上一份」处理 |
//! | [`cli`] | 命令行参数解析（纯函数） |
//! | [`config`] | `config.json`（配对密钥 / 游戏目录）的路径解析与读写 |
//! | [`demo`] | `--demo`：把内嵌的对局样本循环写进临时目录 |
//! | [`engine_config`] | `engine_config.xml` 录像开关检测与「备份后改写」 |
//! | [`gamepath`] | 游戏目录发现（纯逻辑 + `cfg(windows)` 的注册表扫描） |
//! | [`hostinfo`] | 主机名与本机候选私网地址 |
//! | [`hub`] | 快照状态的发布 / 订阅（长轮询靠它唤醒） |
//! | [`mdns`] | `_wowsinsight._tcp.local.` 广播 |
//! | [`net`] | 私网来源判断（纯函数） |
//! | [`process`] | 游戏进程检测（纯函数 + `cfg(windows)` 枚举） |
//! | [`ratelimit`] | 密钥错误的失败限速（滑动窗口） |
//! | [`realm`] | `preferences.xml` 的 `active_server` / `currentRealm` → 区服（只认协议代码，认不出是 `None`） |
//! | [`server`] | HTTP 路由：`/v1/hello`、`/v1/arena` 长轮询 |
//! | [`snapshot`] | 快照与 `rev` 状态机（纯逻辑） |
//! | [`timefmt`] | RFC 3339 UTC 整秒格式化（纯函数） |
//! | [`token`] | 4 位数字配对密钥的生成与常量时间比较 |
//! | [`ui`] | 终端输出的颜色与日志级别（`--debug` / `--no-color`） |
//! | [`vdf`] | Steam `libraryfolders.vdf` 解析（纯函数） |
//! | [`watcher`] | `notify` 文件监听 + 防抖 + 兜底轮询 |

pub mod arena;
pub mod cli;
pub mod config;
pub mod demo;
pub mod engine_config;
pub mod gamepath;
pub mod hostinfo;
pub mod hub;
pub mod mdns;
pub mod net;
pub mod process;
pub mod ratelimit;
pub mod realm;
pub mod server;
pub mod snapshot;
pub mod timefmt;
pub mod token;
pub mod ui;
pub mod vdf;
pub mod watcher;

/// 单测与集成测试共用的临时目录；不属于程序的功能。
#[doc(hidden)]
pub mod testutil;

/// 协议里 `app` 字段的固定值。
pub const APP_NAME: &str = "wows-insight-bridge";

/// 协议版本；任何破坏性改动都要三端同步并 +1。
pub const PROTOCOL: u32 = 1;

/// 本程序版本（`Cargo.toml` 的 `version`）。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
