# `pc/` — WoWs Insight 对局 bridge（PC 端）

只读游戏自己写出的 `tempArenaInfo.json` 并**原样转发**给同一局域网的手机端（手机端「对局」页）。
PC 端不解析对局内容、不查战绩；协议与客户端约定见
[`wows-arena-bridge`](../.agents/skills/wows-arena-bridge/SKILL.md)，实现约定见
[`AGENTS.md`](./AGENTS.md)。

形态：Rust 单文件可执行程序 `wows-insight-bridge.exe`（终端程序，不引入 WinUI / WebView / 托盘）。
静态链接 CRT，不需要安装 VC 运行库，不需要管理员权限。

## 目录结构

```txt
pc/
├── Cargo.toml / Cargo.lock     # 独立 Cargo 工程（package: wows-insight-bridge）
├── .cargo/config.toml          # MSVC 目标加 -C target-feature=+crt-static
├── README.md / AGENTS.md
├── fixtures/                   # 对局样本（3 个真实，见 fixtures/README.md）
├── src/
│   ├── main.rs                 # 入口：参数 → 配对密钥 → 监听 → 广播 → 打印配对信息 → 服务
│   ├── lib.rs                  # 模块声明与协议常量
│   ├── cli.rs                  # 命令行解析（纯函数）
│   ├── config.rs               # config.json：配对密钥 / 游戏目录的路径解析与读写
│   ├── token.rs                # 4 位数字配对密钥生成、常量时间比较、Bearer 解析
│   ├── arena.rs                # 读 tempArenaInfo.json：原文 + 修改时间，半截 JSON 判非法
│   ├── snapshot.rs             # 快照与 rev 状态机（纯逻辑）
│   ├── hub.rs                  # 快照状态的发布 / 订阅（长轮询靠它唤醒）
│   ├── watcher.rs              # notify 监听 + 300ms 防抖 + 5s 兜底轮询 + 半截 JSON 重试
│   ├── server.rs               # /v1/hello、/v1/arena 长轮询、失败限速、端口绑定
│   ├── net.rs                  # 私网来源判断（纯函数）
│   ├── hostinfo.rs             # 主机名清洗、本机候选私网地址
│   ├── mdns.rs                 # _wowsinsight._tcp.local. 广播（TXT 不放密钥）
│   ├── ratelimit.rs            # 密钥错误的失败限速（滑动窗口）
│   ├── demo.rs                 # --demo：内嵌样本循环写入 + 模拟 gameRunning
│   ├── gamepath.rs             # 游戏目录发现（纯逻辑 + cfg(windows) 注册表扫描）
│   ├── vdf.rs                  # Steam libraryfolders.vdf 解析（纯函数）
│   ├── realm.rs                # preferences.xml 的 active_server / currentRealm → 区服（认不出 → null）
│   ├── process.rs              # 游戏进程检测（纯函数 + cfg(windows) 枚举）
│   ├── engine_config.rs       # engine_config.xml 录像开关检测 + 备份后改写
│   ├── timefmt.rs              # RFC 3339 UTC 整秒格式化（纯函数）
│   ├── ui.rs                   # 终端输出的颜色（ANSI / Windows VT）与 --debug 日志级别
│   └── testutil.rs             # 单测与集成测试共用的临时目录
└── tests/protocol.rs           # 协议 v1 的 HTTP 级集成测试
```

## 构建与运行

需要 Rust（stable）。macOS / Linux 上可以直接跑（Windows 专属代码在 `cfg(windows)` 后面）：

```sh
export PATH="$HOME/.cargo/bin:$PATH"     # Rust 不在 PATH 时
cd pc

cargo build --release                     # 产物：target/release/wows-insight-bridge(.exe)
cargo test                                # 单元测试 + 协议集成测试
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

在 Windows 上（PowerShell）：

```powershell
cd pc
cargo build --release --locked            # 产物：pc\target\release\wows-insight-bridge.exe
.\target\release\wows-insight-bridge.exe
```

### 交叉编译与 CI

- macOS 上交叉编译 Windows 产物用 [`cargo-xwin`](https://github.com/Jake-Shadle/xwin)：

  ```sh
  cargo install cargo-xwin
  cargo xwin build --release --target x86_64-pc-windows-msvc
  # 产物：target/x86_64-pc-windows-msvc/release/wows-insight-bridge.exe
  ```

- 发布走 GitHub Actions：`.github/workflows/release.yml` 在 `windows-latest` 上、于 `pc/` 目录执行
  `cargo build --release --locked`，产物是 `pc/target/release/wows-insight-bridge.exe`。
  **不需要额外步骤**：MSVC 工具链、`crt-static`（`pc/.cargo/config.toml`）与 `Cargo.lock`
  都已经就位；`--locked` 要求 `Cargo.lock` 与 `Cargo.toml` 一致，改依赖后记得重新生成并提交它。

## 命令行参数

| 参数                  | 作用                                                                                     |
| --------------------- | ---------------------------------------------------------------------------------------- |
| `--game-dir <path>`   | 指定游戏目录（否则用已保存配置 / 自动扫描）                                              |
| `--arena-file <path>` | 监听任意路径的对局文件（联调用，不需要 Windows 和游戏）                                  |
| `--demo`              | 循环把内嵌样本（真实随机战 / 排位 / 联合作战）写进临时目录并监听，同时模拟 `gameRunning` |
| `--port <port>`       | 首选端口，默认 `47605`（避开 WoWs-RS 的 8605）；被占用时回退随机端口；`0` = 直接随机     |
| `--reset-token`       | 重新生成 4 位配对密钥并保存，然后照常启动（已配对的手机需要重新配对）                    |
| `--no-mdns`           | 不广播 `_wowsinsight._tcp.local.`                                                        |
| `--debug`             | 额外打印诊断信息（游戏目录、区服原始字段、mDNS、监听目标变化等）                         |
| `--no-color`          | 不给终端输出上色（默认只在终端里上色；设置 `NO_COLOR` 效果相同）                         |
| `--enable-replay`     | 游戏未运行时备份 `engine_config.xml` 并开启录像（必须显式同意）                          |
| `-h`, `--help`        | 帮助                                                                                     |
| `-V`, `--version`     | 版本与协议号                                                                             |

`--demo` / `--arena-file` / `--game-dir` 三者互斥；`--enable-replay` 只在游戏目录模式下可用。
值也可以写成 `--port=47605`。

启动后终端只打印配对要用的东西：**4 位配对密钥**、主机名、手机端可尝试的地址（多网卡全部列出）。
密钥与地址带颜色，方便一眼找到；输出被重定向（例如写进文件）时自动变成纯文本，也可以用
`--no-color` 或环境变量 `NO_COLOR` 关掉颜色。游戏目录、区服原始字段、mDNS 广播、监听目标切换
这类诊断信息平时不打印，加 `--debug` 才输出（灰显，前缀 `[debug]`）。`Ctrl+C` 退出
（会注销 mDNS、清理 `--demo` 的临时目录）。

### 配置文件

`config.json`（Windows：`%APPDATA%\wows-insight-bridge\config.json`；macOS / Linux 开发时：
`$XDG_CONFIG_HOME/wows-insight-bridge/config.json`，否则 `~/.config/wows-insight-bridge/config.json`）：

```json
{
  "token": "<4 位数字配对密钥>",
  "gameDir": "C:\\Games\\World of Warships"
}
```

两个字段都可缺省；Unix 上文件权限是 `0600`（里面有配对密钥）。密钥用 `--reset-token` 重置，已配对的
手机需要重新配对；配置里的密钥不是 4 位数字时，下次启动会重新生成。

## 配对与安全

完整契约（路由、状态码、快照字段、客户端规则）以
[`wows-arena-bridge`](../.agents/skills/wows-arena-bridge/SKILL.md) 为准，这里只说用户会碰到的部分：

- 配对密钥是 4 位数字（`0000`–`9999`，只有 10000 种），就是 `Authorization: Bearer` 的值；没有单独的
  换取接口，手机端直接保存它。密钥错误会**限速**：每个来源 60 秒内最多 5 次、所有来源合计 60 秒内最多
  20 次，超限返回 429 与 `Retry-After`；被拒绝的请求不计入失败次数。终端会打印每一次密钥错误。
- 快照里的 `arena` 是 `tempArenaInfo.json` 的**原文**（不重新序列化，缩进 / 键顺序 / 未知字段 /
  超过 u64 的整数都逐字保留），没有对局时为 `null`。`rev` 从 1 开始单调递增，同一个 `rev` 永远对应
  同一份快照。
- 服务只绑定 `0.0.0.0`（IPv4），只接受私网来源：RFC 1918、链路本地 `169.254/16`、IPv6 ULA
  `fc00::/7`、IPv6 链路本地 `fe80::/10`，以及**回环**（`127/8`、`::1`）。回环放行是为了本机 `curl`
  冒烟与手机端走 USB 调试（`adb reverse` / `iproxy`）——回环地址只有本机进程能连上。`/v1/hello`
  同样做来源检查（非私网 403）。
- 不开 CORS；只暴露 `/v1/hello` 与 `/v1/arena` 两个路由（其余 404，非 GET 405）；除 204 外响应都是 JSON。

## 联调方法

### 不需要 Windows 和游戏

```sh
# 方式一：样本循环（每 20 秒换一个：真实随机战 → 真实排位 → 真实联合作战 → 没有对局）
cargo run -- --demo --no-mdns --port 47699

# 方式二：监听任意文件（自己往里写 JSON 就能改快照）
cargo run -- --arena-file /tmp/tempArenaInfo.json --no-mdns --port 47699
```

联调时加 `--debug` 能看到监听目标、对局文件暂时不可用（半截 JSON）、区服原始字段等诊断输出；
不加就只打印配对信息。

`--demo` 的时间线：每个样本写进去后 `gameRunning = true`，10 秒后变 `false`（模拟「上一局」），
20 秒后换下一个；每 3 个样本之后有一轮「删除文件」（`arena: null`），所以完整周期是 80 秒。

从启动输出里拿到配对密钥（`配对密钥：` 那一行），然后：

```sh
TOKEN=<4 位数字>

# 不需要密钥
curl -i http://127.0.0.1:47699/v1/hello

# 快照（不带 rev：立即返回当前快照）
curl -i -H "Authorization: Bearer $TOKEN" "http://127.0.0.1:47699/v1/arena?wait=5"

# 长轮询：带上已知的 rev，没变化就挂起，变化立刻返回 200，超时返回 204
REV=$(curl -s -H "Authorization: Bearer $TOKEN" http://127.0.0.1:47699/v1/arena | python3 -c 'import json,sys;print(json.load(sys.stdin)["rev"])')
curl -i -H "Authorization: Bearer $TOKEN" "http://127.0.0.1:47699/v1/arena?rev=$REV&wait=25"

# 不带密钥 → 401；参数非法 → 400；非私网来源 → 403
curl -i "http://127.0.0.1:47699/v1/arena?wait=5"
curl -i -H "Authorization: Bearer $TOKEN" "http://127.0.0.1:47699/v1/arena?rev=abc"

# 密钥错误 5 次之后 → 429（带 Retry-After），等一分钟再试
```

客户端循环就是：拿到 200 记下 `rev` → 用它发下一个请求；拿到 204 立刻重发。

### 手机端怎么连

手机和电脑在同一个局域网。两种入口：

1. **mDNS 发现**：手机端浏览 `_wowsinsight._tcp.local.`（iOS `NWBrowser` / Android `NsdManager`），
   点选找到的电脑（实例名 = 主机名），输入终端里显示的 4 位配对密钥。TXT 里只有 `proto` 与
   `name`，**没有密钥**。
2. **手动输入**：把启动输出里的 `http://<私网 IP>:<端口>` 和 4 位配对密钥填进「对局」页的配对表单；
   多网卡时逐个试。

手机端只对私网 IP 或 `.local` 主机构造 `http://` 请求；其余一律 HTTPS。

### 校园网 / AP 隔离

路由器开启了「AP 隔离 / 客户端隔离」时局域网互相不可达，这是方案固有限制；
手机开热点让电脑连上去可以绕过。

## Windows 注意事项

- **防火墙**：首次监听时 Windows 会弹出「Windows 安全中心警报」，勾选**专用网络**并点
  「允许访问」。不要用 `netsh`，不需要管理员权限。只需要勾一次（之后按可执行文件路径放行）。
- **游戏目录**：优先 `--game-dir` → 已保存配置 → 注册表卸载项（HKCU + HKLM，64 / 32 位视图，
  按发行商 `Wargaming*` / `Lesta*` 或显示名 `World of Warships` / `战舰世界` 判断）→
  Steam `libraryfolders.vdf`（所有库）→ 常见位置（`%ProgramFiles(x86)%`、各盘符 `Games\`）。
  每个候选都要通过「有 `preferences.xml` / `game_info.xml` / `bin` + `replays`」验证；
  都找不到时会在终端提示输入路径并保存到 `config.json`。
- **录像开关**：`tempArenaInfo.json` 依赖游戏开启录像。按[官方文档](https://wargaming.net/support/zh_sg/products/wows/article/15038/)，
  开关在 `bin\<版本>\res\engine_config.xml` 的 `<replays>` 区块里：`<isEnabled>false</isEnabled>`
  是关闭，不写或写 `true` 是开启。启动时检测它，未开启**只提示**；只有「游戏未运行 +
  `--enable-replay` 显式同意 + 先备份 `engine_config.xml`」三个条件都满足才改写（只把值换成
  `true`，保留原文件编码）。`bin` 下有多个版本目录时取版本号最大的那个（360 / Lesta 版未核实）。
- **区服**（`realm`）：读 `preferences.xml` 里游戏自己记下的 `<net_credentials><active_server>`
  （亚服是 `WOWS ASIA`）和 `<customization><currentRealm>`（亚服是 `asia`），样本见
  `fixtures/preferences.xml`。**只有亚服核对过**；其余区服不查表也不猜：去掉 `WOWS ` 前缀、转小写后恰好等于
  `ru` / `eu` / `na` / `asia` / `cn` 才算，认不出来就是 `null`，此时手机端没有别的兜底（文件里没有
  账号 ID，无法反查区服），需要用户在手机上手选一次。加 `--debug` 启动时会打印两处的原始值，
  方便收集其他区服的取值。
  真实安装里没有 `game_info.xml`，不再读它。
- **游戏进程**（`gameRunning`）：用 `windows-sys` 枚举进程，按 `WorldOfWarships*.exe`
  （大小写不敏感）匹配；进程名本身未用真机核实。非 Windows 恒为 `false`。
- 上述 Windows 专属逻辑（注册表、进程枚举）都在 `cfg(windows)` 后面，
  `cargo check --target x86_64-pc-windows-msvc` 可以编译检查，但**真机行为需要在 Windows 上实测**。

## 已知限制

- 完整的待核实清单（Operations 等其他模式的 `matchGroup`、其他区服的 `realm` 取值、游戏进程名、
  360 / Lesta 版目录特征等）与验证状态见
  [`wows-arena-bridge`](../.agents/skills/wows-arena-bridge/SKILL.md#待核实)。
- 不监听 IPv6；mDNS 用 `enable_addr_auto` 跟踪网卡，广播里可能带非私网地址，
  真连上来会被 403 挡住。
- 安全边界：局域网明文 HTTP + 4 位数字密钥（只有 10000 种）。限速把穷举压得很慢（每个来源每分钟
  5 次），但长期挂在同一网段的人理论上仍能试出来；能看到电脑屏幕的人可以直接配对。**不防抓包**。
  怀疑密钥泄露时用 `--reset-token` 换掉。
