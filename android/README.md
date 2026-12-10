# WoWs Insight for Android

原生 Android 客户端（Kotlin + Jetpack Compose + Material 3），功能、接口与统计口径和 [iOS 版本](../ios/README.md) 一致，功能列表、评分说明和共同限制见[根目录 README](../README.md)。界面遵循 Material 3 与 Android 的交互习惯，不照搬 iOS 布局。

- 系统要求：Android 8.0（API 26）及以上
- 开发环境：Android Studio 2025.2 或更新版本、JDK 21、Android SDK 35

## 平台特性

- 防抖昵称搜索（350 ms、至少 3 个字符）。
- 收藏用拖动手柄排序，并提供 TalkBack 上移 / 下移操作。
- 浅色 / 深色主题、Android 12+ 的 Material You 动态取色、edge-to-edge、下拉刷新。
- 支持 Android 13+ 的按应用设置语言。
- 刷新已加载的页面失败时保留旧数据；没有数据的图表卡片整张隐藏。
- 底部导航栏在「查询」和「对局」之间切换；两个标签各自保留自己的页面栈和滚动位置。

## 对局页（实时水表）

底部的「对局」标签实时显示电脑上正在进行的对局名单与战绩。

- **需要电脑端 bridge**：在电脑上运行 [WoWs Insight Bridge](../pc/README.md)（Windows 单文件
  exe），它只读游戏自己写出的 `tempArenaInfo.json` 并原样转发，战绩仍由手机直接查 Yuyuko 接口。
  首次使用在「对局」页点「连接电脑」，可以选 mDNS 发现的电脑（仍需输入电脑上显示的 4 位配对密钥）或
  手动填地址 / 端口 / 密钥；配对信息保存在本机，忘记这台电脑时可在菜单里清除。
- **同一局域网**：手机和电脑必须在同一个局域网且能互相访问。校园网 / 访客 Wi-Fi / AP 隔离的
  网络下局域网不通，这是方案固有限制——用手机热点或同一路由器可以绕过。
- **每行内容**：等级、舰名、昵称、`[公会]`，右侧是本舰评分和玩家评分，状态行显示「舰种 · 国籍 ·
  场次 · 胜率」。
- **联合作战只显示我方**：`matchGroup` 为 `cooperative` 等联合作战时敌方全是机器人，页面只显示
  「我方」分区，不显示敌方名单，也不会为敌方行查询战绩。
- **名单先到、战绩后到**：昵称和舰船先按游戏文件渲染，战绩逐行补齐（先补这条船的评分 / 胜率 /
  场次，再补玩家整体评分），不需要等全部返回。Yuyuko 是第三方服务、没有 SLA：**接口失败时名单
  仍然显示**，只是对应行标注「查询失败」/「无战绩」/「隐藏战绩」；人机行不查询。
- **区服**：`tempArenaInfo.json` 里没有区服。优先用桥探测到的区服，没有时在工具栏菜单里手选。
- **账号**：文件里的 `id` 只是局内实体 ID，不是账号 ID；手机按昵称精确搜索得到账号后再查战绩，
  查不到的昵称显示「无战绩」。账号解析出来之前点击某一行不会进入详情页。
- **其他**：对局页保持屏幕常亮（离开页面即还原）；只在前台轮询，切到后台就停、回前台立即重连；
  连接中断时自动指数退避重连，不弹错误对话框。点击某一行可进入该玩家的详情页。
- **限制**：配对密钥只有 4 位数字（10000 种），电脑端对输错的请求限速（每分钟 5 次），但不防抓包，
  能看到电脑屏幕的人可以直接配对。

## 运行与构建

用 Android Studio 打开 `android/` 目录，等待 Gradle 同步完成后直接运行 `app`。如果 IDE 没有生成 `local.properties`，在其中写入 `sdk.dir=<Android SDK 路径>`。

```sh
./gradlew :app:assembleDebug        # → app/build/outputs/apk/debug/app-debug.apk
./gradlew :app:testDebugUnitTest    # 单元测试
./gradlew :app:lintDebug            # lint（有 error 会失败）
./gradlew :app:assembleRelease      # 配置签名后是已签名包，否则是未签名包
adb install -r app/build/outputs/apk/debug/app-debug.apk
```

Windows 使用 `gradlew.bat`。Gradle 8.13 需要 JDK 21，不要用 Android Studio 2026.2 自带的 JBR 25；签名配置和 Debug 图表预览见 [AGENTS.md](./AGENTS.md)。

## 安装发布包

[Releases](https://github.com/Talaxy009/wows-insight/releases) 里的 `WoWsInsight-<版本>.apk` 已签名，可以直接安装。
