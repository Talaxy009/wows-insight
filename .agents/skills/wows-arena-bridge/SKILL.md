---
name: wows-arena-bridge
description: Integrate or debug the WoWs Insight arena bridge — the Rust PC program that forwards tempArenaInfo.json to the phone over LAN long polling — and the arena page of the iOS / Android clients. Use when editing pc/, the arena page, protocol v1, pairing, mDNS discovery or tempArenaInfo.json decoding.
---

# WoWs Arena Bridge（对局水表）

在手机上实时查看 PC 上正在进行的对局双方名单与战绩。PC 端只读游戏自己写出的
`tempArenaInfo.json` 并原样转发，战绩仍由手机端调用 Yuyuko 公共接口（口径见
[`wows-yuyuko-api`](../wows-yuyuko-api/SKILL.md)）。

```txt
World of Warships ──写──▶ <游戏目录>/replays/tempArenaInfo.json
                                   │ 文件监听
                          ┌────────▼─────────┐      mDNS / 4 位密钥
                          │ PC bridge (Rust) │◀──────────────────────────┐
                          │  HTTP 长轮询服务  │                           │
                          └────────┬─────────┘                           │
                                   │ GET /v1/arena（原文 + 元数据）         │
                          ┌────────▼─────────┐  Yuyuko 公共接口  ┌────────┴────┐
                          │ iOS / Android 对局页 ├────────────────▶│ 玩家 / 单舰战绩 │
                          └──────────────────┘                  └──────────────┘
```

PC 端**不解析对局内容、不查战绩**：字段随游戏版本变化时只需改手机端，评分 / 舰名 / 多语言口径
也只在手机端维护一份。范围外：读进程 / 内存、注入、覆盖层、云中转、HTTPS。

## 协议 v1（PC ⇄ 手机，三端共同契约）

协议变更必须三端同步并提升 `protocol`。只暴露下面两个路由（其余 404，非 GET 405），不开 CORS；
除 204 外所有响应都是 JSON 且带 `Cache-Control: no-store`，错误响应体是
`{ "error": "<code>", "message": "<人话>" }`。

```txt
GET /v1/hello                                  （无需密钥）
→ 200 { "app": "wows-insight-bridge", "protocol": 1, "version": "0.1.0", "name": "<主机名>" }
→ 403  来源不是私网地址（hello 也做来源检查）

GET /v1/arena?rev=<已知版本，可省略>&wait=<秒，默认 25，上限 30>   （必须带 Authorization: Bearer <4 位数字>）
→ 200  快照（rev 与请求不同，或请求不带 rev，立即返回）
→ 204  等待超时，没有变化（无响应体），客户端立刻重发
→ 400  参数非法（非数字 / 负数 / 溢出 / 同一参数出现两次）
→ 401  密钥缺失或错误
→ 403  来源不是私网地址
→ 429  失败次数过多（带 Retry-After 秒数）
```

快照：

```json
{
  "protocol": 1,
  "rev": 12,
  "gameRunning": true,
  "realm": "asia",
  "arenaModifiedAt": "2026-12-07T00:00:00Z",
  "arena": { "…tempArenaInfo.json 原文，无对局时为 null…" }
}
```

- `rev`：单调递增整数（从 1 开始）；文件内容、`gameRunning`、`realm` 任一变化 +1。
  **不变量：同一个 `rev` 永远对应同一份快照字节**——文件被原样重写（内容相同）不算变化，
  `arenaModifiedAt` 也保持上一次的值。
- `realm`：`ru` / `eu` / `na` / `asia` / `cn`，探测不到时为 `null`；来自游戏目录 `preferences.xml` 的 `active_server` / `currentRealm`。
- `arenaModifiedAt`：文件的最后修改时间，RFC 3339 UTC、整秒；`arena` 为 `null` 时也是 `null`。
- 不返回游戏目录等本机路径。
- 参数细节：`rev=` / `wait=` 的空值按「没带」处理；未知参数忽略；`wait` 超过 30 时 clamp；
  `wait=0` 且 `rev` 已是当前版本时立刻 204。校验顺序是来源 → 限速 → 密钥 → 参数。

### 配对与发现

- 配对密钥是 **4 位数字**（`0000`–`9999`，等概率），首次运行生成并保存（Windows 在 `%APPDATA%`），
  `--reset-token` 重置；终端每次启动都会打印它。配置里的密钥不是 4 位数字时启动会重新生成。
- 密钥就是 `Authorization: Bearer <4 位数字>` 的值，没有单独的换取接口；手机端把它和主机名 /
  地址列表 / 端口 / 手动区服一起保存，下次进入对局页自动重连。
- mDNS：服务类型 `_wowsinsight._tcp.local.`，实例名 = 主机名，TXT 只放 `proto` 与 `name`，
  **不放密钥**。
- 手机端入口：mDNS 发现后点选电脑、输入 4 位数字 / 手动输入地址 + 端口 + 4 位数字。
  配对时先 `GET /v1/hello` 校验 `app` 与 `protocol == 1`，再不带 `rev` 拉一次 `/v1/arena`
  （`wait=1`）验证密钥，通过才保存。输入不足 4 位时补前导零（`482` → `0482`），超过 4 位或
  含非数字直接判错，不发请求。
- 密钥错误（401）：配对面板显示「密钥不正确」，**不**换地址重试（每次错误都消耗限速额度）；
  轮询中收到 401 说明电脑端换过密钥，手机端删除配对并回到未配对状态，不再重试。
- 失败限速（429）：每个来源 60 秒内最多 5 次失败、所有来源合计 60 秒内最多 20 次（缺
  `Authorization` 头也算一次）；超限返回 429 与 `Retry-After`，被拒绝的请求不计入失败次数。
  配对面板显示「尝试次数过多」，轮询按普通失败退避。

### 安全边界

局域网明文 HTTP + 4 位数字密钥。密钥只有一万种，靠上面的失败限速把穷举压得很慢（每个来源每分钟
5 次），但长期挂在同一网段的人理论上仍能试出来，能看到电脑屏幕的人可以直接配对；**不防抓包**；
对局名单本身是游戏内公开信息。怀疑密钥泄露时用 `--reset-token` 换掉。
PC 端绑定 IPv4 `0.0.0.0`（终端里因此只列 IPv4 候选地址），只接受私网来源：RFC 1918、链路本地
`169.254/16`、IPv6 ULA `fc00::/7`、IPv6 链路本地 `fe80::/10`，以及**回环** `127/8` / `::1`
（本机 `curl` 冒烟与 CI 用；回环只有本机进程能连，不扩大攻击面）。CGNAT `100.64/10` 不放行。
mDNS 可能广播非私网地址，连上来会 403。

手机端**只对私网 IP 或 `.local` 主机名构造 `http://` 请求**，其余一律 HTTPS；回环地址**不**放行
（bridge 在电脑上，不在手机本机，所以同一台机器上联调要用电脑的局域网 IP）。

## `tempArenaInfo.json`

一份真实的亚服随机战文件（`pc/fixtures/real-asia-random.json`）已核对过下面带「已核实」的条目；联合作战
（`pc/fixtures/real-asia-coop.json`）和排位（`pc/fixtures/real-asia-ranked.json`）也各有一份真实文件，
其他模式（Operations 等）仍没有真实样本，见
[`pc/fixtures/README.md`](../../../pc/fixtures/README.md)。

客户端解码约定（两端必须一致）：

- 任何字段都可能缺失或为 `null`，缺字段不能丢掉整份名单；账号 / 战舰 ID 是 64 位。
- `vehicles[]`：`id`、`name`、`shipId`、`relation`。**`id` 不是账号 ID（已核实）**：它是对局内的
  实体 ID（真实文件里是 9 位的 `537…` / `671…`，在五个区服都查不到），只能用来区分行和算对局标识；
  真实账号必须按 `name` 搜索得到。`shipId` 会超过 `Int32`（如 3550394352），必须 64 位。
- `relation`：`0` 自己 / `1` 友方 / `2` 敌方；缺失或出现未知取值时，昵称等于顶层 `playerName`
  视为自己，否则归入我方。
- 分区：我方 = `relation` 0 或 1，敌方 = `relation` 2；每区最多 12 行（按文件顺序取前 12 行）。
- **联合作战不显示敌方**：`matchGroup` 映射到 `coop` / `coopSolo` / `coopDiv2` / `coopDiv3`（真实取值
  `cooperative`）时敌方全是机器人，页面只渲染「我方」分区、不显示「敌方」分区，也不为敌方行发任何
  请求（第一层、百科回退、第二层都跳过）。映射不到的模式（`mode == nil`）不隐藏，照旧显示双方。
- `id <= 0`、`shipId < 1000` 或没有昵称的行按「人机 / 不可查询」显示，**不发任何请求**。联合作战的机器人
  还有一个特征（已核实）：`name` 是被冒号包起来的 `:Knight:`，同时 `shipId` 是真实战舰 ID，所以也要按
  「`name` 以 `:` 开头并以 `:` 结尾」判为机器人（接口对这种昵称回「用户名不符合规范」）。
- 顶层：`matchGroup`、`mapDisplayName` / `mapName`、`dateTime`、`playerName`、`clientVersionFromExe`
  全部可选。`dateTime` 是不透明字符串，界面原样显示；解析不了不算错误。
- `vehicles` 缺失 / 不是数组 / 一行都没有 → 按「没有对局」处理（显示等待对局）。
- 对局标识 = `dateTime` + `matchGroup` + 有序的 `(id, shipId, relation)` 列表（用**全部**行，不只是
  显示出来的 12 行）。标识变化 = 新对局：取消未完成请求、清空内存去重表、重新开始。
- 「上一局」：`arena != null` 且（`gameRunning == false` 或 `arenaModifiedAt` 早于 15 分钟）；
  `gameRunning` 缺失按 `false` 处理。
- 开始时间：优先显示 `arena.dateTime` 原文，缺失时显示 `arenaModifiedAt` 的本地时间。
- 模式：`matchGroup` 归一化（只留字母数字、忽略大小写）后映射到现有 `BattleMode`：先查 API 代码
  本身，再查游戏端别名（`random` / `randombattle` → `PVP`，`ranked*` → 对应排位，
  `clanbattles` → `CLAN`，`operations` / `operation` → `OPER_MM`，`coop*` / `cooperative`（联合作战的真实取值，已核实）→ 对应人机，
  `ratingsolo` / `ratingdiv` → 对应评级）。映射不到时按 `PVP` 取数，但界面**不声称类型**
  （不显示模式行）。
- **取数口径**：Yuyuko 的 `battleTypeInfo` / `typeInfo` 只有 `PVP`（随机战）/ `PVP_SOLO` /
  `PVP_DIV2` / `PVP_DIV3` / `RANK_SOLO` 等，没有 `ALL` / 综合口径（平台前端的「综合」只是前端标签，
  接口不返回）。对局页：排位 → `RANK_SOLO`，其余（随机、联合作战、行动、公会战、映射不到的模式）
  → `PVP`。随机与排位之外的模式在摘要卡显示 `arena.summary.statsNote`（「该模式没有单独的战绩，
  下面的战绩来自随机战。」）；随机和排位不显示。

## 对局数据流（手机端）

1. 长轮询拿到快照；`arena == null` 或没有行显示「等待对局」。
2. 解码 `vehicles[]`，立刻渲染文件里已有的昵称，舰船与战绩占位。
3. 区服：快照 `realm` → 用户手选（随配对信息保存）。没有别的兜底：文件里没有账号 ID，无法反查区服。
   桥后来报告了 `realm` 就以桥为准并重新取数；用户手选立即生效。没有区服时名单照常显示、不发
   请求，并提示选择服务器。工具栏的「切换服务器」在桥没有报告 `realm` 时一直可见。
4. 每行一条流水线（第一层并发上限 10），每个 `(昵称, shipId)` 一个任务：
   a. 按昵称找账号：`POST public/wows/account/search/{server}/user`，body `{ userName, one: true, limit: 5 }`
      （所有区服都用精确匹配）；取 `userName` 与昵称忽略大小写相等的一条，否则取第一条。空结果、
      HTTP / 信封 404 / 405、精确搜索的 `code 540`（上游 HTTP 400）= 查无此人：该行两个格子都显示
      「无战绩」，不再发战绩请求（舰名仍可由百科回退补上）。
      昵称长度必须在 2–50 之间，否则不查。每个昵称在一局内只搜一次（内存去重），查到后行才可点击。
   b. `GET public/wows/account/ship/info?server&accountId&shipId`，逐行补
   昵称、公会、舰名 / 等级 / 舰种、本舰评分 / 胜率 / 场次。
   - **信封 `code 541`（「账号…隐藏了战绩!」，已核实）= 账号隐藏战绩**：两个格子都显示「隐藏战绩」，
     第二层跳过该账号（`info2` 同样回 541）。
   - 信封 `code 404`（或 HTTP 404）= 玩家没打过这条船：按「无战绩」显示，舰名回退到
     `GET public/wows/encyclopedia/ship/info?shipId=`（按 `shipId` 内存去重；等这个 `shipId` 的所有
     行都出了结果、且没有一行给出舰名时才发。它只排在**本行**的第二层之前，不挡其他行），
     昵称用文件里的 `name`。
   - `typeInfo` 缺当前类型，或该类型 `battle == false`（字段可选，缺失按未知处理）：同样「无战绩」。
5. 第二层（并发上限 8，只针对第一层找到的账号）：**这一行自己的第一层返回后立刻发**，不等整个名单：
   `GET public/wows/account/user/info2?server&accountId`，
   补玩家整体评分（`battleTypeInfo[mode].prInfo.value`）与整体胜率 / 场次；行内至少显示整体评分徽章。
6. 评分取 `prInfo.value`，`prInfo.code == 0` 显示 `—`；分档与配色用本地 `RatingTier`。
   舰名遵守根 [AGENTS.md](../../../AGENTS.md#多语言) 的舰名规则（服务器取解析出的区服）。
7. 长轮询失败：指数退避（1 / 2 / 4 / 8 / 16 秒，上限 30 秒）自动重连，界面显示「连接中断」，
   **不弹错误对话框**；取消请求不算错误。成功一次即重置退避。HTTP 超时必须大于 `wait`
   （`wait + 10` 秒）。每次启动轮询都先不带 `rev` 拉一次，回前台时不用挂满 25 秒。
8. 仅前台工作：进入后台停止轮询，回前台立即重连；离开对局页还原屏幕常亮。

请求口径沿用现有约定：`Yuyuko-Client-Type: APP;WoWsInsight;1.0`、信封 `code == 200`、字段全可空、
账号 / 战舰 ID 64 位。不做磁盘缓存；对局内的内存去重是允许的（昵称 → 账号按忽略大小写的昵称、第一层按
`(昵称, shipId)`、第二层按 `accountId`、百科按 `shipId`）。

**每行串行、行间并行**：一行的顺序固定为「搜昵称 → 本船 → 玩家整体」，两层因此会同时跑在不同行上，
峰值请求数约为两层并发上限之和。同一账号内**不要**把 player 提到 ship 前面：冷账号的第一次请求会让
服务端回源 Wargaming（实测约 6 秒），串行顺序能让第二次请求命中缓存；对同一个冷账号瞬时打十几个并发
曾观察到信封里透出上游的 `407 REQUEST_LIMIT_EXCEEDED`，所以同一账号的请求保持串行、总并发也别再往上加。

### 行内状态与无障碍

- 每行两个互相独立的单元格：本舰（第一层）与玩家整体（第二层）。状态：加载中 / 有数据 / 无战绩 /
  隐藏战绩 / 查询失败 / 人机。第一层失败只把该行标成「查询失败」，名单和文件里的昵称照常显示。
- 隐藏战绩已核实的只有信封 `code 541`。两端另外把下面三种**未实测**的形状也算作「隐藏」：第一层
  返回了 `userInfo` 但没有 `userName`、第二层 `info2` 找不到账号（`notFound`）、401 / 403；第二层
  判定隐藏时把本行的舰船格也标成隐藏。
- 整行作为**一个**无障碍元素朗读，用 `arena.row.a11y` 的五个槽位：舰名、昵称、本舰评分
  （或该单元格的状态文案）、胜率、场次；没回来的值用占位符 `—`。

## PC 端

目录、命令行参数与联调方法见 [`pc/README.md`](../../../pc/README.md)，实现约定见
[`pc/AGENTS.md`](../../../pc/AGENTS.md)。Windows 专属代码（注册表、进程枚举）放在 `cfg(windows)`
后面，其余部分在 macOS 上可直接 `cargo run` / `cargo test`。

联调（不需要 Windows 和游戏）：

```sh
cd pc && cargo run -- --demo --no-mdns        # 终端会打印地址与 4 位配对密钥
```

手机与电脑在同一局域网，用「对局」页的配对面板选电脑的**局域网 IP**（不是 `127.0.0.1`）+ 端口 +
4 位配对密钥；`--demo` 每 20 秒切换一份内嵌样本（三份都是真实亚服随机战 / 排位 / 联合作战，手机端选亚服能查到战绩），并模拟 `gameRunning` 变化与一次删除。

## 验证状态

代码只做过编译、单元测试与 lint，**没有在真机、模拟器或真实 Windows 上运行过**：

- PC 端：`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test`（单测 + 协议集成测试）全绿；
  `cargo check --target x86_64-pc-windows-msvc` 只能证明 `cfg(windows)` 代码能编译。
- iOS：`swiftc -typecheck` 与 `xcodebuild`（generic iOS Simulator）通过。
- Android：`:app:testDebugUnitTest`、`:app:lintDebug`、`:app:assembleDebug` 通过。
- 手机端对局页的界面、mDNS 发现与长轮询联调都没有实测（联调步骤见上面「PC 端」）。

## 待核实

拿到新信息后直接改这份清单，不要在别处另记一份：

- Operations 等其他模式的 `matchGroup`（随机战 `pvp` / 排位 `ranked` / 联合作战 `cooperative` 已核实）。
- 排位分组是否会在文件里有独立取值（真实样本只有 `ranked`，无法区分单排 / 分组）。
- 对局结束后文件是否保留 / 被删除（现在用 `gameRunning` + `arenaModifiedAt` 15 分钟阈值判断「上一局」）。
- 其他区服 `preferences.xml` 里 `active_server` / `currentRealm` 的取值（亚服已核实：`WOWS ASIA` / `asia`；
  桥只认等于协议代码的值，认不出报 `realm: null`，启动时会打印原始值）。
- 游戏进程名（现在按 `WorldOfWarships*.exe` 匹配）、国服 360 与 Lesta 版的目录特征。
- 录像开关：360 / Lesta 版的目录布局、游戏退出时会不会重写 `engine_config.xml`、
  `<replays>` 里有多个 `<isEnabled>` 时哪个生效。
- 两个接口对「没见过的账号」的耗时。
- 升级 `targetSdk` 时新版 Android 是否对局域网访问要求新的运行时权限（当前 `targetSdk = 35`）。
