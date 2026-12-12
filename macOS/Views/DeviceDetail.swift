import SwiftUI

struct DeviceDetail: View {
    let device: Device
    let bridge: Bridge
    let back: () -> Void
    @State private var confirmRemoval = false
    @State private var showIdentity = false

    private var online: Bool { bridge.connected.contains(device.id) }
    private var busy: Bool { bridge.busy.contains(device.id) }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 10) {
                Button(action: back) {
                    Image(systemName: "chevron.backward").fontWeight(.semibold)
                        .frame(width: 18, height: 22)
                }
                .buttonStyle(.bordered)
                .buttonBorderShape(.circle)
                .keyboardShortcut("[", modifiers: .command)
                .accessibilityLabel("返回设备列表")
                .help("返回设备列表")
                VStack(alignment: .leading, spacing: 2) {
                    Text(device.name).font(.headline).lineLimit(1).truncationMode(.middle).help(device.name)
                    Text(busy ? "正在连接…" : (online ? "已连接" : "未连接"))
                        .font(.callout).foregroundStyle(.secondary)
                }
                Spacer(minLength: 4)
                if busy { ProgressView().controlSize(.small) }
                Image(systemName: "desktopcomputer").font(.title2)
                    .foregroundStyle(online ? Color.accentColor : Color.secondary)
                    .accessibilityHidden(true)
            }

            Divider()
            ViewThatFits(in: .vertical) {
                controls.fixedSize(horizontal: false, vertical: true)
                ScrollView { controls }
            }.frame(maxHeight: 420)
        }
        .padding(16)
    }

    private var controls: some View {
        VStack(alignment: .leading, spacing: 12) {
            if let address = device.address {
                HStack {
                    Text("上次连接地址").foregroundStyle(.secondary).fixedSize()
                    Spacer(minLength: 4)
                    Text(address.label).lineLimit(2).truncationMode(.middle)
                        .textSelection(.enabled).help(address.label)
                }.font(.callout)
            }
            HStack {
                if online || busy {
                    Button { bridge.disconnect(device.id) } label: {
                        Text(busy ? "取消连接" : "断开连接").frame(maxWidth: .infinity, minHeight: 20)
                    }
                    .help("断开后，直到手动连接或重启应用，此设备都不会自动连回。")
                }
                if !busy {
                    Button { bridge.reconnect(device.id) } label: {
                        Text(online ? "重新连接" : "连接").frame(maxWidth: .infinity, minHeight: 20)
                    }.disabled(!bridge.ready)
                }
            }
            ErrorNotice(bridge: bridge)
            Divider()
            setting("自动连接", key: \.automatic)
            setting("与此设备同步剪贴板", key: \.syncing)
            Divider()
            DisclosureGroup("设备身份", isExpanded: $showIdentity) {
                VStack(alignment: .leading, spacing: 8) {
                    Text(device.id).font(.system(.callout, design: .monospaced)).textSelection(.enabled)
                    FingerprintView(title: "公钥指纹 · SHA-256", value: fingerprint(device.identity))
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.top, 6)
            }
            removal
        }
        .toggleStyle(.switch)
        .controlSize(.small)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func setting(_ title: LocalizedStringKey, key: WritableKeyPath<Device, Bool>) -> some View {
        HStack {
            Text(title).accessibilityHidden(true)
            Spacer()
            Toggle(title, isOn: Binding(get: { device[keyPath: key] },
                set: { value in bridge.edit(device.id) { $0[keyPath: key] = value } }))
                .labelsHidden()
        }
    }

    @ViewBuilder private var removal: some View {
        if confirmRemoval {
            Text("移除后会断开连接，下次连接时需要重新确认此设备的身份。")
                .font(.callout).foregroundStyle(.secondary)
            HStack {
                Spacer()
                Button("取消") { confirmRemoval = false }
                Button("确认移除", role: .destructive) {
                    bridge.remove(device.id)
                    if bridge.device(device.id) == nil { back() }
                }
            }
        } else {
            Button("移除设备…", role: .destructive) { confirmRemoval = true }
                .buttonStyle(.borderless).foregroundStyle(.red)
        }
    }
}
