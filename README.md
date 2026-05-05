# ClipBridge

ClipBridge 是一个面向局域网的跨平台剪贴板同步工具。它通过 mDNS 自动发现同一局域网内的设备，使用 TCP 传输剪贴板内容，并提供 CLI、后台 daemon、peer 管理和可选的加密信任模式。

当前项目处于早期开发阶段，主要面向本地网络内的个人设备同步。

## 功能

- 局域网设备自动发现
- 文本剪贴板同步
- 图片剪贴板同步
- daemon 常驻运行
- 手动查看、发现和连接 peer
- macOS LaunchAgent 后台启动
- Windows 当前用户启动项
- 可选的加密模式和可信设备登记

当前不支持：

- 跨互联网同步
- 云中继
- GUI 或托盘菜单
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

## 加密模式

ClipBridge 支持两种持久化加密状态：

- `off`：不启用传输加密
- `enforce`：只允许已登记的可信设备建立加密连接

另有一个一次性的 setup 流程，用来登记可信设备。

关闭加密：

```bash
clipbridge encrypt off
```

进入 setup 流程并登记局域网内设备：

```bash
clipbridge encrypt setup
```

setup 会启动临时 daemon，发现 peer，并尝试交换长期身份公钥。完成后按 `Ctrl+C` 退出，配置会保持在 `enforce` 模式。

强制启用加密和可信设备校验：

```bash
clipbridge encrypt enforce
```

注意：加密模式不会在握手失败时自动降级到明文。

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
- `encryption`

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
clipbridge daemon run
clipbridge daemon install
clipbridge daemon uninstall
clipbridge daemon status
clipbridge discover
clipbridge peer list
clipbridge peer connect <target>
clipbridge status
clipbridge config show
clipbridge encrypt off
clipbridge encrypt setup
clipbridge encrypt enforce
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
