# ClipBridge

ClipBridge 是一个面向局域网的跨平台剪贴板同步工具。它通过 mDNS 自动发现同一局域网内的设备，使用 TCP 传输剪贴板内容，并提供 CLI、后台 daemon、peer 管理、加密连接和设备信任确认。

当前项目处于早期开发阶段，主要面向本地网络内的个人设备同步。

## macOS 原生版

[macOS/ClipBridge.xcodeproj](macOS/ClipBridge.xcodeproj) 是独立的 SwiftUI 和 AppKit 菜单栏客户端，要求 macOS 14 或更高版本。使用 Xcode 打开工程，选择 ClipBridge 运行，或在仓库根目录执行以下命令。原生版构建无需安装 Rust。

```sh
make mac-native          # 生成 target/native/ClipBridge.app
make mac-native-test     # 运行独立测试
./script/build_and_run.sh   # 构建并启动调试版
```

1. 先退出同一台 Mac 上使用 TCP 34873 的旧托盘或 daemon，避免端口冲突。两个版本保留各自的应用包和数据。
2. 启动原生版，点击菜单栏的剪贴板图标，选择「创建本机身份并开始」。应用在本机生成新的身份密钥对，将签名材料保存在 macOS 钥匙串。原生版不会读取旧版身份或导入已配对设备。设备信任记录位于 `~/Library/Application Support/ClipBridge Native/devices.json`。
3. 允许本地网络访问。打开「添加设备」，在 Bonjour 列表中选择设备，或输入主机名、IP、`host:port`、`[IPv6]:port`。旧版对端需运行带托盘的客户端才能确认首次配对。
4. 在双方核对设备 ID 和公钥指纹，确认后开始双向同步。macOS 如询问是否允许读取剪贴板，请按需要选择。文本及 PNG、TIFF 图片使用 ClipBridge v1 传输，图片展开为 RGBA 后上限为 128 MiB。跳过标记为隐藏、临时或文件 URL 的内容。

在设备详情里可控制自动连接、单设备同步、断开、重连及移除信任。关闭自动连接只停止本机主动拨号。手动断开会阻止双方自动连回，直到手动连接或重启应用。暂停会停止读取及应用远端内容，已经发往网络的数据可能仍在传输。恢复后重新读取当前内容。

有同步设备时每 500 ms 检查一次变化计数，离线时每 5 秒仅检查计数，暂停时停止计时。应用只驻留菜单栏，关闭设置不退出。

建议将 [Release](https://github.com/kookxiang/ClipBridge/releases) 中已签名和公证的 ClipBridge 放入「应用程序」，打开后在「设置」中启用「登录时启动」。如果曾用旧测试版开启登录项，切换到正式版时遇到「Operation not permitted」，请在「系统设置 → 通用 → 登录项与扩展 → 登录时打开」移除旧版 ClipBridge，再回到正式版启用。

Xcode 和 `make mac-native` 生成的本地试用版使用独立的 `.local` 应用标识，仍与正式版共用设备身份和配对记录。请只为其中一个版本启用登录项，避免争用监听端口。

## Windows 原生版

[Windows/ClipBridge.vcxproj](Windows/ClipBridge.vcxproj) 使用 C++20、C++/WinRT 和 WinUI 3。托盘、剪贴板通知、Windows Imaging Component、Winsock 和 DNS-SD 使用系统 API。界面资源在打开托盘面板时载入，收起后释放页面，连接和剪贴板监听继续运行。

### 构建与运行

在 Windows x64 的 Visual Studio Developer PowerShell 中运行以下命令。需要 Visual Studio 2022 或更高版本的默认 C++ 桌面工具集、Windows 11 SDK、NuGet CLI 和 MSBuild。脚本还原 Windows App SDK 1.8 相关包，校验 libsodium MSVC 压缩包后静态链接。两种构建都需要目标电脑安装或更新 [Windows App Runtime 1.8 x64](https://learn.microsoft.com/windows/apps/windows-app-sdk/downloads)。

```powershell
.\script\build-windows.ps1
.\target\native\winui\single\ClipBridge.exe
```

默认生成 Windows 11 x64 单文件版，发布包 `target/native/winui/ClipBridge-winui-x64.zip` 仅含 `ClipBridge.exe`。程序通过系统包依赖 API 加载已安装的运行时。项目和 libsodium 的许可证已嵌入 EXE 资源。

如需兼容 Windows 10，运行 `.\script\build-windows.ps1 -Windows10`。解压 `target/native/winui/ClipBridge-winui-win10-x64.zip` 时，请将 `Microsoft.WindowsAppRuntime.Bootstrap.dll` 与 EXE 放在同一目录。

原先通过 MinGW 生成的 `target/native/windows/ClipBridge.exe` 和 `target/native/ClipBridge-windows-x64.zip` 是旧的单设备 Win32 版本。

### 配对和设备管理

1. 退出旧版客户端。首次启动时，在托盘面板选择「创建本机身份并开始」。在受信任的局域网内允许应用发现设备并接收入站连接，默认 TCP 端口为 34873。
2. 在任意一端打开「添加设备」，选择附近的设备，或输入主机名、IP、`host:port`、`[IPv6]:port`。设备发现使用 `_clipbridge._tcp.local`。发现失败时仍可手动连接。
3. 分别核对两端设置中的设备 ID 和 SHA-256 指纹，再确认信任。公钥改变时会显示新旧指纹，只有显式确认才会替换。拒绝后本次运行期间忽略来自该地址的陌生设备。首次同步可能发送当前剪贴板。
4. 托盘首页可全局暂停同步，逐台查看连接状态和最后一次收发剪贴板的相对时间。点击设备查看地址和身份、断开、重新连接、独立控制自动连接与剪贴板同步，或确认移除。手动断开会阻止自动连接及被动接入，直到手动连接或应用重启。只关闭自动连接仍允许已配对设备主动连入。
5. 「设置」中可修改本机名称、查看本机身份和设置当前用户登录启动。启用登录启动前请把应用目录移至长期保留的位置。关闭面板保留进程，退出使用托盘菜单。

Windows 通过剪贴板变更通知监听复制。支持 Unicode 文本、PNG 和系统位图，收到图片时写入 PNG 和 DIBV5。PNG 保留透明度，普通位图按不透明处理。跳过文件和标记为禁止监控、历史记录或云剪贴板的内容。图片按需请求，展开后的 RGBA 上限为 128 MiB。沿用 macOS 的 3 秒冲突窗口。多个连接共享同一版剪贴板的图像缓存，收到远端内容后不立即转发给其他设备。

身份由 Windows 当前用户的 DPAPI 保护。配置位于 `HKEY_CURRENT_USER\Software\ClipBridge Native`，与 Rust 版独立。兼容旧原生版的单条配对记录，保存多设备列表后旧版客户端无法读取新列表。

### 在 Mac 上验证

```sh
make win-native-test   # 使用临时身份测试配对记录、策略、双向握手、文本和图片
make win-native-check  # MinGW-w64 交叉链接 Windows 后端和 XAML 资源
```

测试使用本机回环 TCP 和合成数据，不读写系统剪贴板。交叉链接检查不编译 `Windows/app.cpp`，产生的 DLL 仅用于验证链接。完整构建和托盘、局域网自动发现、多机同步、登录启动验证需要 Windows。

## 原生客户端 CI 与发布

[Native CI](.github/workflows/native.yml) 在面向 `master` 的 PR、推送到 `master`、手动触发和推送 `vX.Y.Z` 版本标签时运行。Windows 11 单文件版和 Windows 10 兼容版各自使用干净的 Windows 构建机。macOS 构建机会运行原生测试和 Swift/C++ 互通测试，检查通用包同时包含 arm64 和 x86_64。普通 CI 产物保留 7 天，`macos-adhoc` 仅供测试。

在仓库的 **Settings → Secrets and variables → Actions** 添加以下四个 Repository secrets。签名身份和 Team ID 已写在工作流中，更换团队或证书名称时需要同步更新。私密材料只交给 GitHub，切勿提交到仓库。

| Secret | 内容 |
| --- | --- |
| `APPLE_DEVELOPER_CERTIFICATE_P12_BASE64` | 从钥匙串「我的证书」导出的 Developer ID Application 签名身份的加密 .p12 文件，使用 Base64 编码 |
| `APPLE_DEVELOPER_CERTIFICATE_PASSWORD` | 导出该 .p12 时设置的密码 |
| `APPLE_DEVELOPER_APP_USERNAME` | 拥有该团队公证权限的 Apple 账户登录邮箱 |
| `APPLE_DEVELOPER_APP_PASSWORD` | 在 [Apple 账户](https://account.apple.com/) 的「登录与安全性」中为 ClipBridge 生成的 App 专用密码 |

可以复用已有的 [Developer ID Application 证书](https://developer.apple.com/help/account/certificates/create-developer-id-certificates/)。为避免签名材料进入同步剪贴板，在证书所在的 Mac 上用 [GitHub CLI](https://cli.github.com/manual/gh_secret_set) 直接写入仓库。以下命令从文件读取证书，另外三个值通过交互提示输入。

```sh
base64 -i "/path/to/DeveloperID.p12" | gh secret set APPLE_DEVELOPER_CERTIFICATE_P12_BASE64 --repo kookxiang/ClipBridge
gh secret set APPLE_DEVELOPER_CERTIFICATE_PASSWORD --repo kookxiang/ClipBridge
gh secret set APPLE_DEVELOPER_APP_USERNAME --repo kookxiang/ClipBridge
gh secret set APPLE_DEVELOPER_APP_PASSWORD --repo kookxiang/ClipBridge
```

首次配置后，在 **Actions → Native CI → Run workflow** 选择 `master`，勾选 `notarize`。两端构建和测试通过后，独立的 macOS 任务会使用 Developer ID 签名、向 Apple 提交公证、装订票据并验证最终 ZIP。下载 `release-macos` 可验证分发包。手动运行不会发布 Release。

发布任务使用 GitHub 自动提供的 `GITHUB_TOKEN`。两端构建、测试和公证都通过后，附加 `ClipBridge.exe`、`ClipBridge-Windows10-x64.zip`、`ClipBridge-macOS-universal.zip` 和 `SHA256SUMS.txt`。

- 推送到 `master` 时，只有仍处于分支顶端的提交会移动 `ci` 标签并更新 [ci 预发布版](https://github.com/kookxiang/ClipBridge/releases/tag/ci)。同名附件会被替换。此标签和预发布版需要允许更新。
- 推送新的 `vX.Y.Z` 标签（例如 `v0.1.0`）时，数字部分会写入 macOS 应用版本号。工作流创建 Release 草稿，审核后再手动发布。重跑时可以更新草稿附件，已公开的版本不会被覆盖。
- PR 只构建和测试，不访问 Apple 凭据。签名、公证或装订失败时，不发布任何平台的新包。

## Rust 版功能

以下命令和数据目录适用于原有 Rust 客户端。原生版未提供 Rust CLI 的本地管理接口。

- 局域网设备自动发现
- 文本剪贴板同步
- 图片剪贴板同步
- daemon 常驻运行
- 手动查看、发现和连接 peer
- macOS LaunchAgent 后台启动
- Windows 当前用户启动项
- 始终加密的连接和原生设备信任确认对话框
- 系统托盘 / macOS 菜单栏图标和原生菜单
- 托盘中重新扫描并连接设备、暂停 / 恢复双向同步、查看已连接设备、打开日志目录
- macOS / Windows 托盘登录时启动

当前不支持：

- 跨互联网同步
- 云中继
- 完整设置窗口和可信设备管理界面
- 文件、富文本、键鼠同步

## 安装

需要先安装 Rust 工具链。

```bash
cargo build --release
```

生成的可执行文件位于：

```bash
target/release/clipbridge
```

也可以在开发阶段直接运行：

```bash
cargo run -- <command>
```

## 快速开始

启动托盘界面（默认启用 `tray` 构建特性）：

```bash
clipbridge
# 或显式指定
clipbridge tray
```

托盘进程同时运行同步服务。macOS 显示菜单栏图标，Windows / Linux 显示系统托盘图标。菜单显示实际启动状态、加密状态和已连接设备；启动失败或菜单操作失败时，可展开「错误详情」查看原因。

「暂停同步」会暂停发送和接收剪贴板内容，保留设备连接；后台确认暂停后才会勾选。托盘模式下已有发送若遇到阻塞，最多等待 30 秒超时。恢复后会重新读取并发送当前剪贴板。「退出 ClipBridge」会同时停止此进程的同步服务。

「重新扫描并连接」会重新进行一次约 2 秒的 mDNS 扫描，并尝试连接发现的设备；跳过本机、重复发现和已有连接。扫描期间菜单显示「正在扫描并连接…」，完成后显示未发现设备、无需重连、已发起连接或连接失败的结果。各设备的 TCP 连接并行尝试，单次最多等待 5 秒，失败原因可在「错误详情」查看。连接发起后仍需完成握手和现有可信设备校验，实际连接状态以「已连接设备」为准；握手失败可查看日志。暂停同步时也可以扫描，连接后仍保持暂停。关闭 `mdns_enabled` 时此菜单不可用。

托盘和 `daemon run` 使用相同的监听端口，请选择其中一种运行方式。若已有 daemon 或另一个托盘运行，先停止它；托盘会报告端口占用，不会启动第二个同步服务。已安装 CLI 后台启动项的用户，可先执行 `clipbridge daemon uninstall`（Windows 还需手动退出已有 daemon），再使用托盘菜单的「登录时启动」。

托盘的「登录时启动」仅影响下次登录，使用独立的 LaunchAgent / 注册表项；退出后本次会话不会自动重启。开启前请把可执行文件放到长期保留的位置；它记录当前可执行文件的路径，不会复制程序。Linux 暂不提供此菜单操作。

使用 Makefile 构建带托盘 GUI 的 Release：

```bash
make mac
make win
```

- `make mac`：在 macOS 上构建当前机器架构的 Release，生成 `target/release/ClipBridge.app`。打包脚本将可执行文件放入 `Contents/MacOS`，生成 `Info.plist`，并设置为菜单栏应用。
- `make win`：默认构建 Windows x64 GNU 目标，生成 `target/x86_64-pc-windows-gnu/release/clipbridge.exe`。在 macOS 上交叉编译需要已安装 `x86_64-pc-windows-gnu` Rust target 和 MinGW-w64 链接器。

Windows 本机使用 MSVC 工具链时，可以运行 `make win WIN_TARGET=x86_64-pc-windows-msvc`，输出对应 target 目录下的 `.exe`。两个目标都显式启用 `tray` 特性，并使用 `Cargo.lock` 锁定依赖。

macOS 构建后可以双击应用包，或运行：

```bash
open target/release/ClipBridge.app
```

生成的应用包尚未签名或公证，适合本地使用。

如果只需要 CLI 和后台服务，可以不编译托盘依赖：

```bash
cargo build --release --no-default-features
```

Linux 的默认托盘后端需要 GTK 3 和 AppIndicator 开发库，例如 Debian / Ubuntu：

```bash
sudo apt install libgtk-3-dev libayatana-appindicator3-dev
```

在需要同步剪贴板的每台设备上启动 daemon：

```bash
clipbridge daemon run
```

查看当前配置和本机身份：

```bash
clipbridge status
```

扫描局域网内的其他设备：

```bash
clipbridge discover
```

查看 daemon 已知的 peer：

```bash
clipbridge peer list
```

手动连接某台设备：

```bash
clipbridge peer connect <ip-or-ip:port>
```

默认监听地址是：

```text
0.0.0.0:34873
```

如果两台设备在同一局域网内运行 daemon，通常会通过 mDNS 自动发现并建立连接。

## 后台运行

安装当前可执行文件为登录后自动启动：

```bash
clipbridge daemon install
```

查看后台启动状态：

```bash
clipbridge daemon status
```

卸载后台启动项：

```bash
clipbridge daemon uninstall
```

平台行为：

- macOS 使用当前用户的 LaunchAgent
- Windows 使用当前用户的 `Run` 注册表启动项
- Linux 的后台安装命令暂未实现

## 加密与设备信任

连接始终使用会话加密，并校验设备身份的握手签名。首次连接未知设备时，托盘会弹出原生确认对话框，显示设备名、IP、设备 ID 和公钥的 SHA-256 指纹：

- **允许并信任**：保存设备 ID 和公钥到可信设备列表，然后继续握手和剪贴板同步。已信任且公钥未变化的设备以后自动连接。
- **拒绝**（或取消对话框）：拒绝此次连接，并在内存中记录该 IP。本次进程运行期间，来自同一 IP 的未知设备不会再次弹窗，即使端口或设备 ID 改变；退出并重新启动后可以再次确认。

主动连接和被动接入使用相同的信任规则。首次配对时，两端都需要在各自的托盘界面确认对方；并发连接同一设备不会重复请求确认。设备名称仅供识别，信任绑定到设备 ID 和公钥，设备换 IP 不会丢失信任。已信任设备的公钥变化时，会显示身份变更警告，确认前保留原有信任。

在用户确认且信任成功保存前，不会启动该连接的剪贴板同步。保存信任失败会拒绝连接，并在「错误详情」显示原因。已信任设备不受其他未知设备的确认对话框影响，也不受同一 IP 的未知设备拒绝记录影响。

无界面的 `daemon run` 仅接受已信任设备。新设备需要先在托盘模式下完成确认；CLI 的 `peer connect` 如果连接的是托盘内的同步服务，也会触发同样的确认对话框。

原有的 `encrypt off / setup / enforce` 命令已移除。旧配置中的 `encryption` 字段会被忽略，再次保存配置时不再写入；现有可信设备列表继续使用。握手失败不会自动降低加密或绕过信任确认。

## 配置

查看配置：

```bash
clipbridge config show
```

默认配置项包括：

- `device_name`
- `listen_addr`
- `mdns_enabled`
- `clipboard_poll_interval_ms`
- `conflict_window_ms`
- `suppress_window_ms`

数据目录：

- macOS: `~/Library/Application Support/ClipBridge`
- Windows: `%LOCALAPPDATA%\ClipBridge`
- 其他平台: 当前目录下的 `.clipbridge`

可以通过环境变量覆盖数据目录：

```bash
CLIPBRIDGE_DATA_DIR=/path/to/data clipbridge daemon run
```

日志目录：

- macOS: `~/Library/Logs/ClipBridge`
- Windows: `%LOCALAPPDATA%\ClipBridge\Logs`
- 其他平台: 数据目录下的 `logs`

## 命令列表

```text
clipbridge
clipbridge tray
clipbridge daemon run
clipbridge daemon install
clipbridge daemon uninstall
clipbridge daemon status
clipbridge discover
clipbridge peer list
clipbridge peer connect <target>
clipbridge status
clipbridge config show
```

## 开发

运行测试：

```bash
cargo test
```

格式化代码：

```bash
cargo fmt
```

检查构建：

```bash
cargo build
```

## License

本项目使用 GNU General Public License v3.0。详见 [License](License)。
