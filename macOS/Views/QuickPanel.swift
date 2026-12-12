import SwiftUI

struct QuickPanel: View {
    let bridge: Bridge
    let open: (Panel) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 10) {
                Image(systemName: bridge.paused ? "pause.circle.fill" : "arrow.triangle.2.circlepath.circle.fill")
                    .font(.system(size: 32))
                    .foregroundStyle(bridge.paused ? Color.secondary : Color.accentColor)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text("ClipBridge").font(.headline)
                    Text(bridge.status).foregroundStyle(.secondary).font(.callout)
                }
                Spacer()
                if bridge.ready {
                    Toggle("剪贴板同步", isOn: Binding(get: { !bridge.paused }, set: { bridge.pause(!$0) }))
                        .labelsHidden().toggleStyle(.switch)
                } else if bridge.starting {
                    ProgressView().controlSize(.small)
                }
            }
            Divider()
            if bridge.ready {
                if bridge.devices.isEmpty {
                    Text("在另一台设备上打开 ClipBridge，然后在这里添加设备。")
                        .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                } else {
                    DeviceList(bridge: bridge, open: open)
                    Divider()
                }
                Button { open(.add) } label: {
                    Label("添加设备…", systemImage: "plus.circle").frame(maxWidth: .infinity, alignment: .leading)
                        .contentShape(Rectangle())
                }.buttonStyle(.plain).keyboardShortcut("n")
            } else if !bridge.starting {
                if !bridge.registered {
                    Text("在局域网内同步文本和图片。创建本机身份后，只有你确认配对的设备才能同步。")
                        .fixedSize(horizontal: false, vertical: true)
                    Text("身份保存在这台 Mac 的钥匙串中。").font(.callout).foregroundStyle(.secondary)
                }
                Button(bridge.registered ? "重新启动服务" : "创建本机身份并开始") {
                    bridge.start(create: !bridge.registered)
                }.buttonStyle(.borderedProminent)
            }
            if let request = bridge.requests.first {
                Button("查看来自 \(request.device.name) 的配对请求…") { open(.pair) }.lineLimit(1)
            }
            ErrorNotice(bridge: bridge)
            Divider()
            HStack {
                Button { open(.settings) } label: { Label("设置…", systemImage: "gearshape") }
                    .keyboardShortcut(",")
                Spacer()
                Button("退出 ClipBridge") { NSApp.terminate(nil) }.keyboardShortcut("q")
            }.buttonStyle(.plain).foregroundStyle(.secondary)
        }
        .padding(16).frame(width: 322).fixedSize(horizontal: false, vertical: true)
    }
}

private struct DeviceList: View {
    let bridge: Bridge
    let open: (Panel) -> Void

    var body: some View {
        ViewThatFits(in: .vertical) {
            rows
            ScrollView { rows }
        }.frame(maxHeight: 260)
    }

    private var rows: some View {
        VStack(spacing: 10) {
            ForEach(bridge.devices) { device in
                let online = bridge.connected.contains(device.id)
                HStack(spacing: 10) {
                    Button { open(.detail(device.id)) } label: {
                        HStack(spacing: 10) {
                            Image(systemName: "desktopcomputer").font(.title2)
                                .foregroundStyle(online ? Color.accentColor : Color.secondary)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(device.name).fontWeight(.medium).lineLimit(1).truncationMode(.middle)
                                Text(subtitle(device)).font(.callout).foregroundStyle(.secondary)
                            }
                            Spacer(minLength: 0)
                        }.contentShape(Rectangle())
                    }.buttonStyle(.plain).help("查看设备详情")
                    if bridge.busy.contains(device.id) {
                        ProgressView().controlSize(.small)
                    } else if !online {
                        Button("连接") { bridge.connect(device.id) }.controlSize(.small)
                    }
                    Button { open(.detail(device.id)) } label: {
                        Image(systemName: "info.circle")
                    }.buttonStyle(.plain).accessibilityLabel("\(device.name) 详情")
                }
            }
        }
    }

    private func subtitle(_ device: Device) -> String {
        if bridge.busy.contains(device.id) { return "正在连接…" }
        guard bridge.connected.contains(device.id) else { return "未连接" }
        if !device.syncing || bridge.paused { return "已连接 · 同步已暂停" }
        return bridge.activity[device.id].map { "已连接 · " + $0 } ?? "已连接"
    }
}

struct ErrorNotice: View {
    let bridge: Bridge
    var body: some View {
        if let message = bridge.error {
            HStack(alignment: .top) {
                Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
                Text(message).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 0)
                Button { bridge.error = nil } label: { Image(systemName: "xmark.circle.fill") }
                    .accessibilityLabel("关闭提示").buttonStyle(.plain)
            }.font(.callout)
        }
    }
}
