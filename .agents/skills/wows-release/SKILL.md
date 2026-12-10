---
name: wows-release
description: Trigger or modify the WoWs Insight release that publishes a signed Android APK, an unsigned iOS IPA and the Windows arena bridge exe. Use when publishing a version, bumping versionName/versionCode/MARKETING_VERSION, editing release.yml, configuring signing secrets or keystores, or verifying release artifacts.
---

# WoWs Insight 发布

[`release.yml`](../../../.github/workflows/release.yml) 手动触发（Actions → Release → Run
workflow），一次构建 iOS、Android 和 Windows 端的对局 bridge，发到同一个 GitHub Release。

## 版本规则

- 两个平台共用一份版本号，唯一来源是仓库根目录的 `version.xcconfig`：`VERSION_NAME` 是市场
  版本号，`VERSION_CODE` 是本地构建号；iOS target 把它们映射成 `MARKETING_VERSION` /
  `CURRENT_PROJECT_VERSION`，Android 的 Gradle 直接读取同一文件。**发版只改这个文件**，
  不要再往 `project.pbxproj` 或 `app/build.gradle.kts` 里写版本号。
- 输入 `version` 可带 `v` 前缀：`1.0.1` → 标签 `v1.0.1`；格式必须是 `1.2` 或 `1.2.3`。
- `version` 留空时取 `version.xcconfig` 的 `VERSION_NAME`；输入了则以输入为准。
- 两个平台共用同一个 `versionName`；`versionCode` / `CURRENT_PROJECT_VERSION` 都用
  workflow run number（覆盖文件里的 `VERSION_CODE`）。
- 标签已存在时 workflow 直接失败，需要换一个版本号。
- 产物：`WoWsInsight-<version>.ipa`（未签名）、`WoWsInsight-<version>.apk`（已签名）和
  `WoWsInsight-Bridge-<version>.exe`（对局 bridge，单文件、不签名），同时作为 Actions artifact
  （`ios-ipa` / `android-apk` / `windows-bridge`）保留 14 天。
- Release 说明 = [`.github/release-notes.md`](../../../.github/release-notes.md) 的「安装」段 + `--generate-notes` 的变更日志；改安装文案只改这个文件。

## Android 签名

- 需要四个 repository secrets：`ANDROID_KEYSTORE_BASE64`、`ANDROID_KEYSTORE_PASSWORD`、
  `ANDROID_KEY_ALIAS`、`ANDROID_KEY_PASSWORD`。缺任意一个，Android job 直接失败，
  不会产出未签名包。
- CI 把 keystore 解码到 `$RUNNER_TEMP/release.keystore`，通过 `ANDROID_KEYSTORE_PATH` 等
  环境变量注入；`app/build.gradle.kts` 的读取顺序是环境变量 > `android/keystore.properties`
  > 无签名（未签名包）。
- APK 文件名由 `app/build.gradle.kts` 的 `base.archivesName` 固定为 `WoWsInsight-<version>-release.apk`；
  CI 直接按这个名字取包，未签名时产物名是 `*-release-unsigned.apk`，取包失败，所以不会发布未签名 APK。
- 本地签名：`cp android/keystore.properties.example android/keystore.properties`，填
  `storeFile` / `storePassword` / `keyAlias` / `keyPassword`，再
  `cd android && ./gradlew :app:assembleRelease`。`storeFile` 相对 `android/` 解析。
- 同一包名的后续更新必须使用同一份 keystore，丢失后无法覆盖安装；keystore 和密码不能提交
  仓库（`.gitignore` 已忽略 `*.jks` / `*.keystore` / `keystore.properties`）。

## iOS

- 必须跑在 `xcode-27` 镜像（iOS 27 SDK）。不要退回旧镜像：旧 SDK 构建的包在 iOS 26+ 会走
  兼容外观。
- IPA 不签名（`CODE_SIGNING_ALLOWED=NO`）；使用者自行用 AltStore / Sideloadly / Xcode 重签。
  重签时描述文件的 App ID 必须等于 `PRODUCT_BUNDLE_IDENTIFIER`，否则 `.fileImporter` 拿不到
  可读 URL。

## Windows bridge

- `windows` job 跑在 `windows-latest`，在 `pc/` 目录执行 `cargo build --release --locked`，
  产物是 `pc/target/release/wows-insight-bridge.exe`，CI 复制成
  `WoWsInsight-Bridge-<version>.exe`。`pc/.cargo/config.toml` 给 MSVC 目标加了
  `-C target-feature=+crt-static`，所以 exe 不依赖 VC 运行库。
- bridge 不需要签名、不需要 secrets；`--locked` 意味着 `pc/Cargo.lock` 必须提交，否则 job 直接失败。
- 改动 `pc/` 的依赖后必须重新生成并提交 `pc/Cargo.lock`。

## 前置条件与发布前检查

- 仓库 Settings → Actions → General → Workflow permissions 需要 **Read and write
  permissions**，否则 `gh release create` 会因 `GITHUB_TOKEN` 无写权限失败。
- 发布前在 `android/` 跑 `./gradlew :app:testDebugUnitTest :app:lintDebug`，在 `pc/` 跑
  `cargo test`。
- 确认 `version.xcconfig` 的 `VERSION_NAME` 是目标版本（或用发布输入覆盖），目标版本号没有
  被已有标签占用，四个 Android secrets 已配置。
- `.github/dependabot.yml` 每周检查 workflow 里 actions 的版本更新。
- 发布后核对 Release 里三个附件都存在、APK 已签名、bridge exe 能在 Windows 上直接启动。
