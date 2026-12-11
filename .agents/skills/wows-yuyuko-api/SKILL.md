---
name: wows-yuyuko-api
description: Integrate or debug the Yuyuko public API used by both WoWs Insight clients. Use when adding endpoints or fields, editing Yuyuko DTOs and mappers, handling nullable payloads, error envelopes, battle type codes, player/ship ratings, 64-bit IDs, or daily recent records.
---

# Yuyuko 公共接口口径

两个客户端都不直接调用 Wargaming API，只使用社区 Yuyuko 的 `/public/*` 接口。口径细节见根
[AGENTS.md](../../../AGENTS.md#数据来源)。

## 请求约定

- Base URL：`https://v3-api.wows.shinoaki.com`，文档
  `https://v3-api.wows.shinoaki.com/v3/index.html`。
- 只使用 `/public/*`，无需 Authorization；所有请求带
  `Yuyuko-Client-Type: APP;WoWsInsight;1.0`（文档标注为必填）。
- 响应信封 `{ code, message, data }`，只有 `code == 200` 算成功。
- HTTP 404 / 405 与信封里的 404 / 405 统一映射为「找不到」；取消请求不能显示成错误。
- 精确搜索（`one: true`）收到信封 `code 540`（上游 HTTP 400）时当作空结果；国服的搜索只有精确模式，
  对局页则在所有区服都用精确模式。
- 首次查询玩家要回源 Wargaming，约 6–8 秒；超时设为 30 秒，命中缓存后 0.3–0.6 秒。

## 接口

| 数据 | 接口 |
| --- | --- |
| 玩家搜索 | `POST public/wows/account/search/{server}/user` |
| 玩家总览 + 分类型战绩 | `GET public/wows/account/user/info2` |
| 每舰战绩 + 舰船信息 + 评分 | `GET public/wows/account/ship/info/list` |
| 每日近期记录 | `GET public/wows/account/day/list/info` |
| 对局页：这条船的战绩（轻） | `GET public/wows/account/ship/info?server&accountId&shipId` |
| 对局页：舰名回退 | `GET public/wows/encyclopedia/ship/info?shipId` |
| 对局页：昵称 → 账号 ID | `POST public/wows/account/search/{server}/user`（`one: true`） |

`{server}` 为 `ru` / `eu` / `na` / `asia` / `cn`。国服只支持精确昵称（`one: true`），其他
服务器是 3 字符起的模糊搜索。

## 对局页的两层请求

对局页每名玩家分两层请求，完整数据流见
[`wows-arena-bridge`](../wows-arena-bridge/SKILL.md)：

| 层 | 接口 | 用途 | 并发上限 |
| --- | --- | --- | --- |
| 1（轻） | `account/ship/info` | 这条船的评分 / 胜率 / 场次 + 昵称 + 公会 + 舰名 / 等级 / 舰种；一次返回 `userInfo`（含 `clanInfo`）、单个 `shipInfo`、`typeInfo[code].prInfo` 与 `typeInfo[code].battleInfo`，**不需要再查百科** | 10 |
| 2（重） | `account/user/info2` | 玩家整体评分 / 胜率 / 场次（`ship/info` 里没有玩家整体数据）；**每行自己的第一层返回后立刻发**，不再等整个名单 | 8 |

两层按行流水线：同一行内 ship 先于 player（让服务端先缓存住这个账号），行与行之间并行，所以两层会同时
运行在不同行上，峰值请求数最多约 18。实测 12 个 `info2` 并发全部 200、约 0.7 s，服务端没有对并发报错。

- `ship/info`（约 13 KB / gzip 2.7 KB）比 `info2`（约 197 KB / gzip 20 KB）小一个数量级，
  `ship/info/list`（约 907 KB）太重，对局页都不用。
- 玩家没打过这条船时 `ship/info` 返回 **HTTP 200 + 信封 `code 404`**（「该战舰数据不存在」），
  按「这条船没有战绩」显示 `—`，不是错误；此时响应里没有 `shipInfo` / `userInfo`，舰名回退到
  `encyclopedia/ship/info`（按 `shipId` 内存去重），昵称用 `tempArenaInfo.json` 里的 `name`。
- `typeInfo` 只包含该玩家这条船打过的类型；当前类型缺失，或该类型 `battle == false`
  （字段可选，缺失按未知处理）同样显示 `—`。
- `tempArenaInfo.json` 的 `matchGroup` 只给模式族：真实排位文件是 `ranked`，接口没有 `ALL` /
  「综合」口径（平台前端的「综合」只是前端标签），排位数字在 `RANK_SOLO` 下。对局页：排位查
  `RANK_SOLO`，其余模式查 `PVP`（随机战）。`PVP_SOLO` / 双排 / 三排虽然存在，对局页不用。
- `shipId` 小于 1000 会得到信封 `code 400`，人机 / 异常数据在发请求前就过滤掉。
- **`tempArenaInfo.json` 的 `vehicles[].id` 不是账号 ID**（已用真实文件核实：在五个区服的
  `info2` / `search/db` 都回「用户 aid 不存在」），所以要先按昵称搜索（`one: true`，精确匹配，
  `userName` 长度 2–50）。对局页对所有区服都用精确搜索；查无此人 = 空列表、404 / 405 或 `code 540`。
  **不能再用 `search/db/{accountId}` 反查区服**，区服只来自桥的 `realm` 或用户手选。
- **隐藏战绩 = 信封 `code 541`**（已核实，HTTP 200、`data` 为 null、message 形如「账号…隐藏了战绩!」），
  `ship/info` 与 `info2` 都是。对局页把它显示为「隐藏战绩」，不是失败。
- `encyclopedia/ship/info` 的 `data` 就是这艘船的对象（已核实：`shipId` / `nameCn` / `nameCn360` /
  `nameEnglish` / `level` / `shipType` / `country` / `imgSmall`），按这个形状解码；`account/ship/info`
  的 `shipInfo` 同样是单个对象。解析失败、或对象里没有任何舰名时退回「未知战舰 #id」/ `null`，不猜其他形状。

## 结构要点

- 战斗类型是 `battleTypeInfo` 字典，key 为 `PVP` / `PVP_SOLO` / `PVP_DIV2` / `PVP_DIV3` /
  `RANK(_SOLO/_DIV2/_DIV3)` / `RANK_OLD*` / `CLAN` / `BRAWL` / `OPER_MM` /
  `PVE(_SOLO/_DIV2/_DIV3)` / `RATING(_SOLO/_DIV)`。两端 `BattleMode` 使用同一套 raw value，
  声明顺序即选择器顺序，未知代码忽略，默认 `PVP`。只有 `battleCount > 0` 的类型才显示。
- `account/user/info2` 的 `battleTypeInfo[code].shipInfo` 与 `ship/info/list` 的
  `typeInfo[code].battleInfo` 是同一套 `BattleInfoData`，只是字段名不同。
- `account/user/info2` 的 `userInfo.clanInfo` 是账号当前公会（`tag` / `name`）。无公会时
  `clanId == 0`、两个字符串为空，按「没有公会」处理，不要显示空标签；玩家页两端统一显示为
  `[TAG] Name`，缺一项时只显示存在的那一项。对局页行内只显示缩写 `[TAG]`，没有缩写就不显示。
- 评分按当前类型取 `prInfo.value`（玩家取 `battleTypeInfo[code]`，战舰取 `typeInfo[code]`）；
  顶层 `prInfo` 是全部模式口径，不使用。`prInfo.code == 0` 表示暂无数据，显示 `—`。
- 每日记录在 `recentInfo`，按天给出当天战绩；服务端只为观察过的账号保留，少于两天不画趋势图。

## 类型与容错

- 账号 ID、战舰 ID 是 64 位：Android `Long`、iOS `Int64`（亚服账号 ID 已超过 `Int.MAX_VALUE`）。
- 生涯总计（潜在伤害最常见）可能超过 `Int.MAX_VALUE`：伤害 / 经验 / 潜在伤害 / 侦查伤害 /
  记录值用 64 位，单场次数用 32 位。
- 每个 DTO 字段都可空；缺字段归一化成 0 / `unknown`，任何缺失都不能让页面崩溃。
- 接口没有平局数：`draws = battles - wins - losses`；没有主炮射击数：命中率用
  `hitRatioInfo.ratioMain`。
- 每日记录是尽力而为：失败只表示没有趋势图，不能影响玩家页。
- 不做离线缓存；本机持久化的用户数据只有收藏和对局页的配对信息。

## 代码位置

- Android：`data/remote/YuyukoApi.kt`、`YuyukoDto.kt`、`YuyukoMappers.kt`；
  `YuyukoApi` 是 interface，测试用 fake 实现。
- iOS：`Networking/YuyukoClient.swift`、`Networking/YuyukoModels.swift`。
- 改动字段时两端映射和测试一起更新，并检查根 `AGENTS.md` 的接口表是否仍然准确。
