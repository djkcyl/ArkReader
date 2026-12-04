# ArkReader

《明日方舟》剧情播放器，支持 Windows、macOS、Linux、Android 和 Web，无需安装游戏或登录账号。

[在线阅读](https://ar.aunly.cn/) · [下载客户端](https://ar.aunly.cn/?page=downloads) · [更新记录](https://github.com/djkcyl/ArkReader/releases) · [问题反馈](https://github.com/djkcyl/ArkReader/issues)

## 功能

- 按章节浏览剧情，或切换到原版模式，查看故事线、章节详情和本章回想。
- 播放剧情画面、音乐、语音、影片与分支，支持自动播放、快进、全屏和连续阅读。
- 搜索剧情标题、正文和发言人，按分类、章节筛选，点击台词直接跳转。
- 保存收藏和阅读进度，下载剧情后离线阅读。
- 跟随章节播放背景音乐，支持自动切换与手动选曲。

## 下载

| 平台                | 版本                   |
| ------------------- | ---------------------- |
| Windows x64         | 安装版、便携版         |
| macOS Apple Silicon | DMG、应用 ZIP          |
| Linux x64           | DEB、AppImage          |
| Android             | ARM64 APK、通用 APK    |
| Web                 | 在线阅读、静态站点 ZIP |

所有发行文件均可在[下载页](https://ar.aunly.cn/?page=downloads)或 [GitHub Release](https://github.com/djkcyl/ArkReader/releases/latest)获取。

## 使用

首次打开时选择资源来源和阅读偏好，点击「开始准备」，完成后即可进入剧情库。Windows 便携版解压后运行 `ArkReader.exe`，请保留同目录文件。

桌面和 Android 支持官方源、PRTS 源，网页版使用 PRTS。可开启历史归档补齐缺失剧情及资源，来源版本可在「资源」页查看。

点击画面或按空格推进，长按画面快进；回顾中可点击台词跳转。需要离线阅读时，提前在「下载」页准备对应剧情，已下载内容也在这里管理。

程序更新会保留设置、收藏和阅读记录。网页版数据保存在当前浏览器中，清除网站数据会一并删除。

## 构建与部署

使用 Node.js 24、Rust 及 Tauri 2 对应的平台开发环境：

```bash
npm ci
npm start              # 开发模式
npm run desktop:build # 桌面构建
```

各平台配置见[桌面](.github/workflows/desktop.yml)、[Android](.github/workflows/mobile.yml)和 [Web](.github/workflows/web.yml)工作流。

自行部署网页版可将发行页的 Web ZIP 解压上传至 HTTPS 静态托管服务，或使用仓库的 `web` 分支，构建命令为 `npm run build`，输出目录为 `dist`。

## 反馈与许可

遇到问题请提交 [Issue](https://github.com/djkcyl/ArkReader/issues)，附上程序版本、使用环境、剧情名称和复现步骤。

本项目与《明日方舟》官方无隶属关系，游戏内容归原权利人所有。项目原始代码尚未指定开源许可证，[第三方代码](licenses/README.md)遵循各自许可证。
