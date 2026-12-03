<div align="center">

<img src="docs/images/hero.png" width="640" alt="ArkReader" />

<p><strong>明日方舟剧情播放器</strong></p>
<p>Windows · macOS · Linux · Android · Web<br />无需安装游戏或登录账号。</p>

[![Release](https://img.shields.io/github/v/release/djkcyl/ArkReader?style=flat-square&color=008caf)](https://github.com/djkcyl/ArkReader/releases/latest)

[在线阅读](https://ar.aunly.cn/) · [下载客户端](https://ar.aunly.cn/?page=downloads) · [功能](#功能) · [资源与数据](#资源与数据) · [网页部署](#网页部署) · [源码构建](#源码构建) · [反馈与贡献](#反馈与贡献)

</div>

## 下载

在[客户端下载页](https://ar.aunly.cn/?page=downloads)选择平台和安装方式，或前往 [GitHub 最新发行](https://github.com/djkcyl/ArkReader/releases/latest)下载。两个入口随正式发行更新。

| 平台            | 架构               | 安装版              | 免安装版 |
| --------------- | ------------------ | ------------------- | -------- |
| Windows 10 / 11 | x64                | EXE 安装器          | 便携 ZIP |
| macOS 12+       | Apple Silicon      | DMG                 | 应用 ZIP |
| Linux           | x64                | DEB                 | AppImage |
| Android 7+      | ARM64 / 通用多架构 | ARM64 APK、通用 APK | —        |

[最新发行](https://github.com/djkcyl/ArkReader/releases/latest)同时提供 Web 静态 ZIP、`SHA256SUMS.txt` 校验清单和更新说明。[历史版本](https://github.com/djkcyl/ArkReader/releases)也可单独下载。

Windows 使用系统 WebView2；macOS 应用尚未公证，首次打开可能需要在系统设置中允许运行。Linux DEB 使用 WebKitGTK 4.1。暂不提供 Intel Mac 和 iOS 版本。

## 使用

1. 安装对应平台的程序。Windows 便携版解压后运行 `ArkReader.exe`，请保留 `native` 目录。
2. 首次打开先完成配置引导：查看资源来源及版本，设置博士称呼、主页音乐和历史资源补齐选项。
3. 点击「开始准备」后下载索引、界面、字体和封面等公共资源，完成后进入剧情库。取消准备后会保持暂停，已校验的原始包可继续复用。
4. 选择章节和剧情开始播放。剧情图片、声音与影片按需加载；离线使用前，在「下载」页准备好所需剧情。

程序启动后会在后台检查更新，也可在“应用”页手动检查并前往下载新版。更新程序会保留资料库、设置和阅读记录。Android 请覆盖安装，卸载或清除应用数据会删除本地数据。

## 功能

### 剧情库

包含主题曲、活动故事、故事集、干员密录、集成战略、生息演算和其他剧情。支持搜索干员、章节与剧情；干员密录可按星级、职业和阵营筛选。

可切换到「原版模式」，按游戏内的故事线、章节关联或活动开启时间浏览，查看章节详情、原版剧情列表与本章回想，并从 CG 直接播放对应剧情。两种目录共用剧情条目与排列，包含可取得的活动片头、序曲和隐藏剧情；程序会记住上次选择的模式。

![剧情库](docs/images/library.jpg)

### 剧情播放

支持背景、立绘、CG、动画、特效、字幕、音乐、语音、音效、影片和分支选择。播放界面沿用原版布局，可切换阅读模式，支持暂停、自动播放、快进和全屏。LOG 中的对白可以点击跳转。

播放当前剧情时会提前准备下一段，结束后可点击「播放下一段」续播；预载完成时直接复用已准备资源。同一段剧情内拖动进度条、点击 LOG 或脚本行跳转，也会复用当前资源。

在播放器左上角的设置中选择「播放控制 → 复制剧情链接」，即可分享当前剧情。对方打开链接后会直接准备网页版播放。

![剧情播放](docs/images/player.jpg)

### 脚本查看

点击「剧情脚本」按钮或按 F9 打开面板，可切换原文和可读解析。当前行随播放高亮，也可以点击脚本行跳转。

![脚本查看](docs/images/script.jpg)

### 阅读记录与下载

- 分别记录单段剧情和章节进度，支持续播和从头播放。回看不会覆盖最高进度，跳过未读内容不计为完整看完。
- 剧情可以收藏；历史记录可以逐条删除，同时清除对应进度。
- 下载管理统一显示播放准备完成和手动下载的剧情，支持单段或批量删除、检查和补齐，显示速度、资源明细与总进度。取消后保留已下载的文件。
- 已完整下载的剧情可离线播放。启动时检查所选来源的资源更新，复用已校验的原始包。
- 播放前检查脚本支持情况及资源准备结果；发现缺失或不支持的内容时显示提示与详情。

### Android

提供 ARM64 专用 APK 和通用 APK，通用版包含 ARM64、ARMv7、x86、x86_64。支持触屏长按快进与系统返回，原版模式横向铺满屏幕，播放器按整屏居中适配；普通目录保留手机导航。

<p align="center">
  <img src="docs/images/android.png" width="360" alt="Android 剧情库" />
</p>

### 网页版

直接在浏览器中下载、解析和播放剧情，也支持手机触屏及横屏阅读。收藏、阅读进度和下载资源保存在当前站点的浏览器存储中；已完整下载的剧情可离线阅读。首次播放声音需要点击页面。

请通过 HTTPS 网站打开，本机部署可使用 localhost。浏览器环境不支持时会显示原因与打开建议，客户端下载页可独立使用。切换浏览器或清除网站数据后，需要重新建立对应的阅读记录和下载资源。

### 音乐与音量

主页音乐可选择游戏内的主界面曲目，也可开启「跟随章节目录」，进入章节时播放对应背景音乐。多曲章节支持以下选择：

- 自动选曲：支持的章节按原版时间或进度规则切换，通关条件对应到相关剧情的完整观看记录；无法对应的活动状态使用默认曲目。
- 手动选曲：为本章固定一首曲目并记住选择，随时可以恢复自动。

新曲在后台准备，完成后与旧曲淡入淡出。界面音效、目录音乐和剧情播放器分别调节音量；进入剧情时，目录音乐暂停。

![声音设置](docs/images/audio.jpg)

### 操作

| 操作               | 方式                               |
| ------------------ | ---------------------------------- |
| 推进对白、补全文字 | 点击画面或空格                     |
| 快进               | 长按画面；桌面按住 Ctrl 为 32 倍速 |
| 打开、关闭脚本面板 | 「剧情脚本」按钮或 F9              |
| 回到已播放的对白   | 打开 LOG，点击对应对白             |
| 播放设置           | 画面左上角的设置按钮               |

## 资源与数据

### 资源来源

桌面和 Android 可在首次配置或「资源」页选择官方、PRTS 来源；网页版使用 PRTS。来源面板分别展示可查询到的客户端版本、资源版本及当前使用版本，方便切换前比较。PRTS 使用已完成归档的版本，更新时间可能晚于官方。

可选开启「使用 PRTS 历史归档补齐缺失剧情和资源」。程序优先使用当前资源，对缺失内容自动查找最新可用归档，原始包按需下载。补齐范围包括剧情文本、图片、音乐及影片；历史归档中仍未找到的内容会在准备时提示。

原版模式优先使用游戏提供的章节配置；缺少详情配置且有可用素材时，可以补建章节详情入口。

### 保存与清理

资料库长期保存原始资源包、必要索引和剧情文本。图片按需在内存中解码，长音频和影片流式读取；切换或退出时释放不再使用的播放资源。运行临时数据包括准备清单、历史索引扫描文件等，退出应用后清理。

在「资源」页管理本地内容：

| 入口                 | 用途                                           |
| -------------------- | ---------------------------------------------- |
| 管理已下载剧情       | 按单段、整章或批量删除下载，也可检查并补齐资源 |
| 删除不再需要的原始包 | 删除未被已下载剧情或基础界面引用的包及校验文件 |
| 清理旧版数据         | 经确认后删除旧版本生成的解包和转换缓存         |

这些资源清理操作保留设置、收藏和阅读记录；「清理旧版数据」还会保留原始资源包、下载记录和资料库索引。

### 资料库位置

游戏资源从所选在线来源获取，运行时无需本地游戏安装目录。资料库保存在系统用户目录，桌面安装版与便携版共用数据。

| 平台    | 资料库位置                                                      |
| ------- | --------------------------------------------------------------- |
| Windows | `%APPDATA%\io.arkreader.desktop\library`                        |
| macOS   | `~/Library/Application Support/io.arkreader.desktop/library`    |
| Linux   | `${XDG_DATA_HOME:-~/.local/share}/io.arkreader.desktop/library` |
| Android | 应用专属数据目录                                                |
| Web     | 当前站点的浏览器存储                                            |

## 已知问题

- 官方新增的剧情指令、参数或演出可能尚未适配。
- 历史补齐的覆盖范围取决于归档内容，缺失资源或配置可能影响部分章节的显示与播放。
- 本项目只提供剧情回放，不包含战斗、基建等游戏玩法。

## 网页部署

Release 中的 **Web ZIP** 是完整静态站点。解压后将文件原样上传到支持 HTTPS 的静态托管服务即可，不需要后端或转发服务器。也可以部署到网站子目录。

腾讯云 Makers（原 EdgeOne Pages）连接本仓库后，选择 `web` 分支，并手动填写以下构建参数：

| 项目     | 值              |
| -------- | --------------- |
| 框架     | Other           |
| 根目录   | `./`            |
| 安装命令 | `npm ci`        |
| 构建命令 | `npm run build` |
| 输出目录 | `dist`          |

`web` 分支由 Actions 在发行验证通过后更新，只保留一个提交。分支内已包含完整静态站点，构建命令只用 Node.js 将文件复制到 `dist`。开启该分支的自动部署后，新版本发布即可自动更新网站。

如需从源码编译 Web，使用 `main` 分支和 `npm run web:build:hosted`。这需要完整 Linux 构建环境，包括 Git、Python 3、C 编译器和 GNU Make；脚本会准备 Rust 与 Emscripten。Makers 的受限构建环境请使用上面的 `web` 分支方案。

## 源码构建

使用 Tauri 2、Rust、TypeScript 和 Vite，桌面、Android 与 Web 共用剧情播放器和资源引擎。

需要 Node.js 24、Rust stable 和 [Tauri 的平台依赖](https://v2.tauri.app/start/prerequisites/)。Windows 需要 C++ 构建工具和 WebView2，macOS 需要 Xcode Command Line Tools。

Linux 需要 WebKitGTK 4.1 及相应 GStreamer 播放插件，依赖安装项见[桌面工作流](.github/workflows/desktop.yml)。

媒体组件从源码按需编译。Windows 另需 MSYS2 的 `make`、`diffutils` 和 `mingw-w64-ucrt-x86_64-gcc`；非默认安装位置通过 `MSYS2_ROOT` 指定。macOS 和 Linux 需要 C 编译器与 GNU Make。已编译的组件会复用。

```bash
git clone https://github.com/djkcyl/ArkReader.git
cd ArkReader
npm ci
npm start
```

| 命令                       | 用途                                      |
| -------------------------- | ----------------------------------------- |
| `npm start`                | 启动桌面开发模式                          |
| `npm run desktop:build`    | 构建当前桌面平台的安装包与免安装包        |
| `npm run desktop:portable` | 仅构建 Windows 便携版                     |
| `npm run android:dev`      | 使用已配置的 Android 开发环境启动应用     |
| `npm run android:build`    | 构建 Android ARM64 APK                    |
| `npm run web:build`        | 使用已配置的 Emscripten 构建静态站点      |
| `npm run web:build:hosted` | 在 Linux 构建平台准备工具链并构建静态站点 |
| `npm run build`            | TypeScript 检查与前端构建                 |
| `npm run format:check`     | 格式检查                                  |

Android 构建还需配置 Java、SDK、NDK、对应 Rust 目标和原生媒体组件。四架构通用 APK、ARM64 APK 的完整构建及签名步骤见[移动端工作流](.github/workflows/mobile.yml)。

[发行工作流](.github/workflows/release.yml)按 Desktop、Mobile、Web 分组构建和验证。全部通过后，在同一个 Release 发布安装包、免安装包、两种 APK、静态 Web ZIP 和校验清单，并同步网页部署与客户端下载文件。验收使用独立构建，正式发行包不包含验收入口。

## 反馈与贡献

问题和建议请提交到 [Issues](https://github.com/djkcyl/ArkReader/issues)。播放问题请附上系统、程序版本、剧情名称、出错位置和复现步骤，有截图或错误详情更好。

欢迎提交 PR。请说明改动和验证结果，并运行格式检查、前端构建及相关测试。

## 许可

本项目与《明日方舟》官方无隶属关系。游戏剧情、美术和音频归原权利人所有，发行包不附带游戏资源。

项目原始代码尚未指定开源许可证。第三方代码保留各自许可证，见 [第三方许可声明](licenses/README.md)。
