<p align="center">
  <img src="macOS/Artwork/ClipBridge.svg" width="112" alt="">
</p>

<h1 align="center">ClipBridge</h1>

<p align="center">在 Mac 上复制，在 Windows 上粘贴。反过来也一样。</p>

ClipBridge 让同一局域网里的多台电脑共享剪贴板。比如，在 Mac 上按 ⌃⇧⌘4 选取屏幕区域，再到 Windows 的聊天窗口按 Ctrl+V，就能粘贴刚才的截图。

- **双向同步文本和图片**，包括代码、链接和截图。暂不支持文件和富文本格式。
- **局域网直连**，两端确认配对后加密传输，无需账号或云端中转。
- **按设备控制同步**，在 macOS 菜单栏或 Windows 系统托盘查看连接状态和上次同步时间，单独断开、重连或暂停某台设备。

## 下载

以下是 [最新预发布版](https://github.com/kookxiang/ClipBridge/releases/tag/ci)，随主分支构建更新。

| 系统 | 下载 | 安装 |
| --- | --- | --- |
| macOS 14 及以上 | [通用版 ZIP](https://github.com/kookxiang/ClipBridge/releases/download/ci/ClipBridge-macOS-universal.zip) | 支持 Apple 芯片和 Intel。解压后将 ClipBridge 拖入「应用程序」。 |
| Windows 11 x64 | [ClipBridge.exe](https://github.com/kookxiang/ClipBridge/releases/download/ci/ClipBridge.exe) | 直接运行。 |
| Windows 10 x64 | [兼容版 ZIP](https://github.com/kookxiang/ClipBridge/releases/download/ci/ClipBridge-Windows10-x64.zip) | 完整解压，保留同目录的 DLL，再运行 ClipBridge.exe。 |

两个 Windows 版本都需要 Windows App Runtime 1.8。在[微软下载页](https://learn.microsoft.com/windows/apps/windows-app-sdk/downloads-archive#windows-app-sdk-18)的 1.8 系列中选择 **Installer (x64)**。

## 第一次配对

1. 将两台电脑接入同一局域网，分别打开 ClipBridge，选择「创建本机身份并开始」。若系统询问，请允许访问本地网络。
2. 在任意一台电脑上选择「添加设备」，从附近的设备中选择另一台。找不到时，可以输入对方的 IP 地址或主机名手动连接，默认端口为 TCP 34873。
3. 将配对提示中的设备 ID 和公钥指纹与对方「设置」中的本机身份核对，确认无误后，在两端选择「允许并信任」。

**首次连接时可能会同步剪贴板里已有的内容。** 如果刚复制过密码等敏感信息，建议先在两台电脑上各复制一段普通文本，再确认配对。

配对后，关闭面板即可在后台同步。首页开关可暂停所有设备的同步。只想暂停其中一台时，点击设备名称，关闭「与此设备同步剪贴板」。

---

[macOS · SwiftUI / AppKit](macOS/) · [Windows · C++ / WinUI 3](Windows/) · [GPL-3.0](LICENSE)
