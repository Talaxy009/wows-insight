# `pc/fixtures/` — 对局样本

> `real-asia-*.json` 是游戏写出的**真实文件**（亚服随机战 12 v 12、排位 7 v 7、联合作战 9 v 9，
> 客户端 15.11）。真实文件里有真实玩家昵称，只用来做解码与联调，不要当成战绩数据。

| 文件 | 用途 |
| --- | --- |
| `real-asia-random.json` | **真实**亚服随机战（`matchGroup: pvp`、`gameType: RandomBattle`）：24 行，`relation` 为 0 × 1 / 1 × 11 / 2 × 12 |
| `preferences.xml` | **真实**亚服客户端的 `preferences.xml`（15.11）：区服字段 `active_server` = `WOWS ASIA`、`currentRealm` = `asia`；注意它**没有** `isReplayEnabled`，但同一客户端照样写出了 `tempArenaInfo.json` |
| `real-asia-ranked.json` | **真实**亚服排位战（`matchGroup: ranked`、`gameType: RankedBattle`）：7 v 7；`matchGroup` 只给模式族，排位数字在 `RANK_SOLO` 下，没有 `ALL` / 综合口径 |
| `real-asia-coop.json` | **真实**亚服联合作战（`matchGroup: cooperative`、`gameType: CooperativeBattle`）：9 v 9，我方 8 个真人 + 自己，敌方 9 个机器人（`relation` 为 0 × 1 / 1 × 8 / 2 × 9） |

## 字段

- `vehicles[]`：`id`、`name`、`shipId`（会超过 `Int32`，64 位）、`relation`（`0` 自己 / `1` 友方 /
  `2` 敌方，**已用真实文件核实**）。
- **`vehicles[].id` 不是账号 ID（已核实）**：它是对局内实体 ID（9 位，在任何区服都查不到），
  真实账号必须按 `name` 搜索。`--demo` 用的是这三份真实文件（第一步是 `real-asia-random.json`）。
- 顶层（真实文件里都有）：`matchGroup`（随机战 `pvp` / 联合作战 `cooperative` / 排位 `ranked`）、
  `gameType`（`RandomBattle` / `CooperativeBattle` / `RankedBattle`）、`gameMode`、
  `mapDisplayName`、`mapName`、`dateTime`（`10.12.2026 00:07:16`，日.月.年）、`playerName`、
  `clientVersionFromExe`，另有 `playersPerTeam` / `duration` / `scenario` 等，目前不用。
- 文件里没有区服，区服由 PC 端探测或用户在手机端手选（没有按账号反查的办法）。
- **联合作战（已核实）**：`matchGroup` 是 `cooperative`（不是 `coop`）；机器人的 `name` 是被冒号包起来的
  `:Knight:`，`id` 是 `2688254xx` 一类实体 ID，`shipId` 是**真实战舰 ID**（和真人的船重复），所以光靠
  `id` / `shipId` 认不出机器人，要看 `name` 是否形如 `:…:`。接口对这种昵称回「用户名不符合规范」。另外 Yuyuko 没有联合作战的战绩，手机端按随机战（`PVP`）口径取数。
- **排位（已核实）**：`matchGroup` 是 `ranked`，只给模式族；排位数字在 `RANK_SOLO` 下，没有 `ALL` /
  综合口径，手机端排位查 `RANK_SOLO`、其余模式查 `PVP`。
- 仍未核实：Operations 等其他模式的 `matchGroup`。

## 客户端约定

PC 端**原样转发**这些文件（不解析、不改写），解码器仍要按「字段都可能缺失」处理：

- 任何字段都可能缺失或为 `null`，解码器不能因为缺字段丢掉整份名单。
- `id <= 0`、`shipId < 1000`、没有 `name`，或 `name` 形如 `:Name:`（联合作战机器人）的行按「人机 / 不可查询」显示，**不发请求**。
- `relation` 缺失时：昵称等于顶层 `playerName` 视为自己，否则归入我方。
- `dateTime` 是不透明字符串，界面原样显示；解析不了不算错误。
- 真实文件里的昵称 / 战舰 ID 都是真实数据，只用于解码与联调。`--demo` 用的是真实随机战 / 排位 /
  联合作战文件，在手机端选亚服就能看到真实战绩；也可以用 `--arena-file pc/fixtures/real-asia-random.json`
  单独监听其中一个。
