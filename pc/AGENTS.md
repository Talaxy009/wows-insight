# `pc/AGENTS.md` — PC 对局 bridge 的实现约定

PC 端（Rust 单文件 exe）的实现约定与调试方法。用户视角的说明（运行、构建、命令行参数、
联调）见 [`README.md`](./README.md)；协议与客户端约定以
[`wows-arena-bridge`](../.agents/skills/wows-arena-bridge/SKILL.md) 为唯一契约。
仓库级共享约定见根 [AGENTS.md](../AGENTS.md)。

## 模块划分

| 文件 | 职责 | 跨平台 |
| --- | --- | --- |
| `src/main.rs` | 入口：解析参数 → 配对密钥 → 决定模式 → 起监听 → 广播 → 打印配对信息 → 服务 → 收尾 | ✅ |
| `src/lib.rs` | 模块声明；`APP_NAME` / `PROTOCOL` / `VERSION` | ✅ |
| `src/cli.rs` | 命令行解析、互斥检查、帮助文本（纯函数） | ✅ |
| `src/config.rs` | `config.json` 路径解析（纯函数 `resolve_config_path`）与读写；Unix 上 `0600` | ✅ |
| `src/token.rs` | 4 位数字配对密钥生成（`getrandom` + 拒绝采样）、常量时间比较、`Bearer` 解析 | ✅ |
| `src/arena.rs` | 读 `tempArenaInfo.json`：原文（`RawValue`）+ mtime；半截 JSON / 非对象 / 非 UTF-8 / 过大 → `Invalid` | ✅ |
| `src/snapshot.rs` | 快照与 `rev` 状态机（纯逻辑，不碰 IO） | ✅ |
| `src/hub.rs` | `tokio::sync::watch` 发布 / 订阅，长轮询靠它唤醒 | ✅ |
| `src/watcher.rs` | `notify` 事件 + 300ms 防抖 + 5s 兜底轮询 + 半截 JSON 重试；对局来源 `File` / `Replays` | ✅ |
| `src/server.rs` | axum 路由、`/v1/arena` 长轮询、参数解析与决策（纯函数）、失败限速、端口绑定 | ✅ |
| `src/net.rs` | 私网来源判断（纯函数） | ✅ |
| `src/hostinfo.rs` | 主机名清洗（纯函数）、本机候选私网地址（`if-addrs`） | ✅ |
| `src/mdns.rs` | `_wowsinsight._tcp.local.` 广播；TXT 只有 `proto` / `name` | ✅ |
| `src/ratelimit.rs` | 密钥错误的失败限速（滑动窗口；纯逻辑 + `Instant`） | ✅ |
| `src/demo.rs` | `--demo`：内嵌样本（真实随机战 / 排位 / 联合作战，`include_str!`）循环写入 + 模拟 `gameRunning` | ✅ |
| `src/gamepath.rs` | 游戏目录发现的纯逻辑（优先级、发行商 / 显示名、常见路径）+ `cfg(windows)` 注册表扫描 + 交互式输入 | 纯逻辑 ✅ / 注册表 ❌ |
| `src/vdf.rs` | Steam `libraryfolders.vdf` 解析（纯函数，新旧两种格式） | ✅ |
| `src/realm.rs` | `preferences.xml` 的 `active_server` / `currentRealm` → 区服（只认协议代码；亚服已核实） | ✅ |
| `src/process.rs` | 进程名匹配、UTF-16 解码（纯函数）+ `cfg(windows)` ToolHelp 枚举 | 纯逻辑 ✅ / 枚举 ❌ |
| `src/engine_config.rs` | `bin\<版本>\res\engine_config.xml` 定位与编解码、录像开关检测、备份后改写（保留编码与换行） | ✅ |
| `src/timefmt.rs` | RFC 3339 UTC 整秒格式化（纯函数，不引 `chrono`） | ✅ |
| `src/ui.rs` | 终端输出的颜色（ANSI；Windows 上先开 VT）与 `--debug` 级别（纯逻辑 + 一次 `SetConsoleMode`） | ✅ |
| `src/testutil.rs` | 单测与集成测试共用的自清理临时目录 | ✅ |
| `tests/protocol.rs` | 协议 v1 的 HTTP 级集成测试（真实起服务 + 最小 HTTP 客户端） | ✅ |

## 协议不变量（改代码前先读）

协议定义在 SKILL.md，这里只记「服务端不能破坏」的部分：

- `protocol` 固定为 `1`；任何破坏性改动必须三端同步并提升它（`src/lib.rs::PROTOCOL`）。
- `/v1/hello` 的响应体字段与顺序：`app`、`protocol`、`version`、`name`；`app` 固定
  `wows-insight-bridge`，`version` 取 `CARGO_PKG_VERSION`。
- 快照字段与顺序：`protocol`、`rev`、`gameRunning`、`realm`、`arenaModifiedAt`、`arena`。
  - `arena` **必须是原文**（`serde_json::value::RawValue`，开 `raw_value` feature），
    **不要**反序列化成结构体再序列化——那样会丢未知字段、改变格式，还可能把超过 u64 的整数
    变成浮点数。PC 端不解析对局内容。
  - `arenaModifiedAt` 是文件 mtime，RFC 3339 UTC 整秒；`arena` 为 `null` 时它也是 `null`。
- `rev`：从 1 开始单调递增；文件内容、`gameRunning`、`realm` 任一变化 +1。
  **不变量：同一个 `rev` 永远对应同一份快照字节。** 因此内容没变时即使 mtime 变了也不 +1，
  `arenaModifiedAt` 保持上一次的值（见 `src/snapshot.rs`）。
- 状态码：200 快照 / 204 等待超时（无响应体、不带 `Content-Type`）/ 400 参数非法 /
  401 密钥缺失或错误 / 403 非私网来源 / 429 失败次数过多（带 `Retry-After`）。
  校验顺序：来源 → 限速 → 密钥 → 参数。
- 配对密钥是 4 位数字（`0000`–`9999`），就是 `Authorization: Bearer` 的值；只走这个头
  （常量时间比较），**不要**放进查询参数、mDNS TXT 或日志（`ServerConfig` 的 `Debug` 已经打码）。
  终端里打印它是给用户看的，不要打印到别处。
- 密钥只有一万种，所以**必须**限速（`src/ratelimit.rs`）：每个来源 60 秒内最多 5 次失败、
  所有来源合计 60 秒内最多 20 次；超限 429，且被拒绝的请求**不**计入失败次数（否则客户端
  会把自己一直锁着）。缺失 `Authorization` 头也算一次失败。改阈值只改 `ratelimit.rs` 的常量。
- mDNS：服务类型 `_wowsinsight._tcp.local.`，实例名 = 主机名，TXT 只放 `proto` 与 `name`。
- 私网来源（`src/net.rs::is_private_source`，纯函数）：RFC 1918、`169.254/16`、
  IPv6 ULA `fc00::/7`、IPv6 链路本地 `fe80::/10`，**以及回环 `127/8`、`::1`**；
  IPv4 映射 / 兼容形式的 IPv6 按其 IPv4 部分判断；CGNAT `100.64/10` **不**放行。
  回环放行的理由：本机 `curl` 冒烟、集成测试、手机端 USB 调试的端口转发都走回环，
  而回环只有本机进程能连上，不扩大攻击面。要收紧只改这一个函数。
- 不开 CORS；只暴露两个路由（其余 404，非 GET 405）；错误响应也是 JSON。

与 SKILL.md 相比，服务端**多做**的两件事（对客户端兼容，不需要客户端配合）：

1. `/v1/hello` 也做私网来源检查（非私网 403）；
2. 所有响应带 `Cache-Control: no-store`，错误响应体是 `{ "error", "message" }` JSON。

## `cfg(windows)` 边界

- **纯函数（macOS / Linux 上有单测）**：进程名匹配 `is_game_exe_name`、UTF-16 解码
  `wide_to_string`、卸载项候选 `uninstall_candidate` / `is_wows_publisher` /
  `is_wows_display_name`、Steam vdf 解析、常见路径拼装、目录优先级 `resolve_game_dir`、
  `looks_like_game_dir`、录像开关检测与改写、区服字段解析。
- **必须在真机验证**（`cargo check --target x86_64-pc-windows-msvc` 只能保证能编译）：
  - `gamepath::registry_candidates`（`winreg` 枚举 HKCU / HKLM 卸载项，64 / 32 位视图）；
  - `process::game_running`（`windows-sys` 的 ToolHelp 快照）；
  - 注册表里的发行商 / 显示名取值、360 与 Lesta 版的实际安装目录。
- 录像开关（`src/engine_config.rs`）已在 Steam 版上只读核对过（2026-12-10）：`bin` 下是数字
  版本目录（当前版本的版本号最大，旧版本目录会留着），`preferences.xml` 里已没有
  `isReplayEnabled`，`engine_config.xml` 的 `<replays>` 区块默认没有 `<isEnabled>`（默认开启）。
  仍未核实：360 / Lesta 版的目录布局、游戏退出时会不会重写 `engine_config.xml`、`<replays>`
  里有多个 `<isEnabled>` 时哪个生效（现在按「取值不一致就读不懂」处理）。
- 非 Windows 上 `process::game_running()` 恒为 `false`，`--demo` 用自己的时间线模拟。
- `game_running()` 只用于展示（读不出来按 `false`）；`--enable-replay` 改文件前必须用
  `process::try_game_running()`，读不出进程列表（`None`）时拒绝改写，不能当成「没在运行」。
- 监听器里所有阻塞调用（目录遍历、读文件、进程枚举 / 区服探测回调）都放在
  `spawn_blocking` 里：运行时是单线程的，阻塞会卡住手机的长轮询。

## 依赖策略

选这些 crate 的理由，以及**不要**引入什么：

- HTTP：`axum`（`default-features = false`，只开 `http1` + `tokio`）+ 精简 feature 的 `tokio`
  （`rt` / `net` / `time` / `sync` / `signal`）。**不要用 `tiny_http`**（2022 年后无更新），
  不要引入 TLS / HTTPS、数据库、ORM、GUI / WebView / 托盘。
- 序列化：`serde`（`derive`）+ `serde_json`（**必须开 `raw_value`**）。
- 文件监听：`notify`。mDNS：`mdns-sd`（关掉默认的 `async` / `logging` feature）。
  网卡地址：`if-addrs`。主机名：`gethostname`。随机数：`getrandom`。
  **不要**再引入 `qrcode`：二维码与配对串已随 4 位密钥配对一起去掉。
- Windows：`windows-sys`（进程枚举）+ `winreg`（注册表）。注意 `winreg 0.56` 依赖
  `windows-sys 0.61`，与直接依赖的 `0.101` 会各编一份（只有 extern 声明，体积影响可忽略）；
  真要抠体积就把注册表也改成 `windows-sys` 直接读。
- 时间格式化、常量时间比较、命令行解析都自己写（几行到几十行，不值得加依赖）。
- **升级依赖后必须重新生成并提交 `Cargo.lock`**：CI 用 `cargo build --release --locked`。
- 版本以 crates.io 当前稳定版为准（用 `cargo add` / `cargo search` 确认）。
- `Cargo.toml` 的 release profile 是体积优先：`opt-level = "z"`、`lto = true`、
  `codegen-units = 1`、`panic = "abort"`、`strip = true`；MSVC 的 `crt-static` 写在
  `.cargo/config.toml`。**不要**把代理 / 镜像 / 令牌 / 绝对路径写进仓库文件
  （需要代理时用 `HTTPS_PROXY` 环境变量）。

## `pc/fixtures/` 政策

- `real-asia-random.json` / `real-asia-ranked.json` / `real-asia-coop.json` 是**真实**亚服文件。
  不要随手改它们；要加新样本先读 `fixtures/README.md`。`vehicles[].id` 不是账号 ID，别在 PC 端
  做任何假设。
- `--demo` 用 `include_str!` 内嵌这 3 个样本（单文件 exe 自带），改样本内容会改变 demo 行为。
- 还缺 Operations 等其他模式的真实样本：拿到后放进 `fixtures/`、逐条核对字段；PC 端不需要改
  （它不解析内容）。

## 构建 / 测试 / 检查

```sh
export PATH="$HOME/.cargo/bin:$PATH"
cd pc

cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test                                          # 单测 + 协议集成测试，必须全绿
rustup target add x86_64-pc-windows-msvc
cargo check --target x86_64-pc-windows-msvc         # 只能保证 cfg(windows) 代码能编译
cargo clippy --target x86_64-pc-windows-msvc --all-targets -- -D warnings
cargo build --release --locked                      # 与 CI 一致
```

调试：

- `--arena-file <path>` + `--no-mdns` 可以在 macOS 上验证整条链路（文件 → 监听 → rev → 长轮询）。
- `--debug` 打开诊断输出：配置路径、游戏目录与来源、区服原始字段、mDNS、监听目标切换、
  半截 JSON、端口回退。平时这些都不打印，用户只看到配对信息。
- `--demo` 会打印每一步（写入哪个样本 / 模拟对局结束 / 删除文件），完整周期 80 秒。
- 半截 JSON 只在 `--debug` 时打印 `[debug] 对局文件暂时不可用（…），保留上一份快照`，然后重试三次。
- 改协议之前先跑 `cargo test --test protocol`，它逐条覆盖了状态码与快照形状。

## 终端输出

用户默认只看到一张配对卡片：4 位配对密钥（亮黄加粗）、主机名、手机端可尝试的 IPv4 地址（青色）、
一行「怎么连」、Windows 的防火墙提示，以及录像开关 / 区服认不出这类需要用户处理的提示（黄色）。
其他一律走 `ui::debug_line`，只有 `--debug` 时才输出（灰显，前缀 `[debug]`）。

- 颜色只走 `ui::paint`（stdout）/ `ui::warn`（stderr，黄）/ `ui::error`（stderr，红），不要手写
  转义序列。是否上色由 `ui::init` 决定：目标是终端 + 没有 `--no-color` + 没有 `NO_COLOR`；
  Windows 上还要 `SetConsoleMode` 成功打开 `ENABLE_VIRTUAL_TERMINAL_PROCESSING`，打不开就退回纯文本。
- 加新的 `println!` 前先想清楚用户此刻要不要它：需要用户动手的才留，其余进 `--debug`。
- 配对密钥只在配对卡片里打印一次；`ServerConfig` 的 `Debug` 打码，日志 / mDNS TXT 里不出现。
- `--demo` 的 `[demo]` 步骤信息保持常显（它是联调工具，不是用户模式）。

## 明确不做

- **不解析对局内容**、不查战绩、不调用 Wargaming / Yuyuko 接口（全部由手机端负责）。
- **不读游戏进程内存、不注入、不做覆盖层**；只读游戏自己写出的 `tempArenaInfo.json`。
- **不改游戏文件**，唯一的例外是录像开关：游戏未运行 + 用户显式 `--enable-replay` +
  先备份 `engine_config.xml`，三个条件缺一不可；平时只提示。
- **不开 CORS、不做云中转、不做 HTTPS / 证书固定**。
- 不把本机路径（游戏目录等）放进协议响应；mDNS TXT 里不放配对密钥。
- 不在仓库里提交配对密钥、代理配置或本机绝对路径。
