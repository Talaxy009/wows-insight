# WoWs Insight for iOS

原生 SwiftUI 客户端，功能、接口与统计口径和 [Android 版本](../android/README.md) 一致，功能列表、评分说明和共同限制见[根目录 README](../README.md)。

- 系统要求：iOS 18.0+
- 开发环境：Xcode 16 或更新版本、Swift 6（严格并发）
- 无第三方依赖：只使用 Foundation + SwiftUI + Observation

## 交互

- 底部标签栏：「查询」（搜索 / 收藏首页）与「对局」两个页面，各自有独立的返回栈；进入玩家、单舰或关于页时底部标签栏隐藏，返回后恢复。
- 玩家页右上角星标收藏 / 取消收藏，搜索结果左滑也能直接收藏。
- 首页左滑取消收藏，长按行拖动调整顺序。
- 首页右上角「⋯」菜单：导出 / 导入收藏 JSON、关于页。
- 界面语言跟随系统，App 内没有切换开关。

## 对局页

在手机上实时查看电脑上正在进行的对局名单与战绩，不用来回切显示器。

- 需要在电脑上运行配套的 bridge 程序（[Releases](https://github.com/Talaxy009/wows-insight/releases)
  里的 `WoWsInsight-Bridge-<版本>.exe`），手机与电脑在同一个局域网。
- 首次使用点「连接电脑」：可以直接点列表里发现的电脑（只需再填电脑上显示的 4 位配对密钥），也可以手动
  输入地址、端口与密钥。配对信息只存在本机，「忘记这台电脑」会连密钥一起清除；电脑端换过密钥后，
  对局页会自动回到未配对状态。
- 进入对局后顶部显示地图 / 模式 / 开始时间，下面是「我方」「敌方」两个分区（每区最多 12 行；
  联合作战不显示敌方分区，只显示我方）。
  每行显示舰种 + 国籍 + 等级 + 舰名、昵称、`[公会]`、本舰评分、胜率与场次，随后补上玩家整体评分。
  名单先出来，战绩逐行补齐。
- 行内状态：加载中 / 无战绩（没打过这条船）/ 战绩未公开 / 查询失败 / 人机（不查询），互不影响。
- 点任意玩家行进入现有玩家页。区服优先取电脑端报告的区服，取不到时可以在右上角菜单里手动选择。
- 右上角菜单：连接状态、重新连接、忘记这台电脑、切换服务器。
- 对局页在前台时保持屏幕常亮，离开页面或退到后台即还原；轮询只在应用在前台时进行。
- 数据仅供参考，请不要仅凭数据评判他人。

## 运行

1. 用 Xcode 打开 [`WoWsInsight.xcodeproj`](./WoWsInsight.xcodeproj)。
2. 在 Target → Signing & Capabilities 里选择自己的 Team，按需修改 Bundle Identifier。
3. 选择模拟器或真机运行。

命令行构建：

```sh
cd ios

# 类型检查
SDK=$(xcrun --sdk iphonesimulator --show-sdk-path)
swiftc -typecheck -swift-version 6 -sdk "$SDK" -target arm64-apple-ios18.0-simulator \
  $(find WoWsInsight -name '*.swift')

# 构建
xcodebuild -project WoWsInsight.xcodeproj -scheme WoWsInsight \
  -destination 'generic/platform=iOS Simulator' build
```

工程使用 Xcode 16 的文件夹同步分组，新增 Swift 文件不需要手改 `project.pbxproj`。

## 安装发布包

[Releases](https://github.com/Talaxy009/wows-insight/releases) 里的 `WoWsInsight-<版本>.ipa` **未签名**，需要自己用 AltStore / Sideloadly / Xcode 重签。重签名时描述文件的 App ID 必须等于 `PRODUCT_BUNDLE_IDENTIFIER`，否则 App 能启动，但导入收藏时「选了文件没反应」。

## 平台限制

- 收藏不支持 iCloud 同步：免费的个人 Team 无法签名 iCloud 能力，跨设备迁移只能靠导出 / 导入 JSON。
- 对局页需要电脑端 bridge，且手机与电脑必须在同一局域网：校园网 / 酒店 Wi-Fi 等开启 AP 隔离的
  网络下互相访问不了，用手机热点可以绕过。
- 对局名单本身来自电脑端，战绩来自第三方接口：接口失败时该行显示「查询失败」，名单照常显示；
  整个接口不可用时仍然能看到名单。
- `tempArenaInfo.json` 的解码全部按可空处理：随机战、排位、联合作战已用真实样本核实，Operations
  等其他模式还没有样本（见 [pc/fixtures](../pc/fixtures/README.md)）。
