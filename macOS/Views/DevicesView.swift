import SwiftUI

struct AddDeviceView: View {
    let bridge: Bridge
    let close: () -> Void
    @State private var address = ""
    @State private var waitingFor: String?
    @State private var refreshing = false

    var body: some View {
        let available = bridge.nearby.filter { bridge.device($0.id) == nil }
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("附近的设备").font(.headline)
                Spacer()
                if refreshing { ProgressView().controlSize(.small) }
                Button {
                    bridge.scan()
                    refreshing = true
                    Task {
                        try? await Task.sleep(for: .seconds(2))
                        refreshing = false
                    }
                } label: { Image(systemName: "arrow.clockwise") }
                    .help("重新扫描").accessibilityLabel("重新扫描").disabled(refreshing)
            }
            List(available) { peer in
                HStack {
                    Label(peer.name, systemImage: "desktopcomputer").lineLimit(1)
                    Spacer()
                    if bridge.busy.contains(peer.id) { ProgressView().controlSize(.small) }
                    else {
                        Button("配对") { waitingFor = peer.id; bridge.connect(peer.id) }
                    }
                }.padding(.vertical, 4)
            }
            .overlay {
                if available.isEmpty {
                    ContentUnavailableView("未发现新设备", systemImage: "antenna.radiowaves.left.and.right",
                        description: Text("确认另一台设备已打开 ClipBridge，并连接同一局域网。"))
                }
            }.frame(height: 180).clipShape(RoundedRectangle(cornerRadius: 10))
            Text("手动连接").font(.headline)
            HStack {
                TextField("IP 地址或主机名，可选端口", text: $address).textFieldStyle(.roundedBorder)
                    .disabled(bridge.manualTarget != nil)
                if bridge.manualTarget == nil {
                    Button("连接") { waitingFor = nil; bridge.connect(address: address) }
                        .keyboardShortcut(.defaultAction).disabled(address.isEmpty || !bridge.ready)
                } else {
                    ProgressView().controlSize(.small)
                    Button("取消") { bridge.cancelManual() }
                }
            }
            Text(bridge.manualTarget == nil ? "默认端口为 34873。首次连接需要双方确认。" : "正在连接，请留意两台设备的配对提示。")
                .foregroundStyle(.secondary).font(.callout)
        }.padding(20)
        .onChange(of: bridge.connected) { previous, current in
            let added = current.subtracting(previous)
            if let waitingFor, added.contains(waitingFor) { close() }
            else if !address.isEmpty, let target = try? Address(address),
                    added.contains(where: { bridge.device($0)?.address == target }) { close() }
        }
    }
}

struct DeviceDetail: View {
    let device: Device
    let bridge: Bridge
    let close: () -> Void
    @State private var confirm = false

    var body: some View {
        let id = device.id
        let online = bridge.connected.contains(id)
        let busy = bridge.busy.contains(id)
        Form {
            Section {
                HStack {
                    Image(systemName: "desktopcomputer").font(.largeTitle).foregroundStyle(.tint)
                    VStack(alignment: .leading) {
                        Text(device.name).font(.headline).lineLimit(1)
                        Text(busy ? "正在连接…" : (online ? "已连接" : "未连接")).foregroundStyle(.secondary)
                    }
                    Spacer()
                    if online || busy {
                        Button(busy ? "取消" : "断开") { bridge.disconnect(id) }
                    }
                    if !busy {
                        Button(online ? "重新连接" : "连接") { bridge.reconnect(id) }.disabled(!bridge.ready)
                    }
                }
                if let target = device.address { LabeledContent("上次连接地址", value: target.label) }
            }
            Section {
                Toggle("自动连接", isOn: Binding(get: { device.automatic },
                    set: { value in bridge.edit(id) { $0.automatic = value } }))
                Toggle("与此设备同步剪贴板", isOn: Binding(get: { device.syncing },
                    set: { value in bridge.edit(id) { $0.syncing = value } }))
            } footer: { Text("断开后，直到你手动连接或重启应用，此设备都不会重新连接。") }
            Section("设备身份") {
                Text(id).font(.system(.callout, design: .monospaced)).textSelection(.enabled)
                FingerprintView(title: "公钥指纹 · SHA-256", value: fingerprint(device.identity))
            }
            Button("移除设备…", role: .destructive) { confirm = true }
        }.formStyle(.grouped).frame(height: 460)
        .alert("移除「\(device.name)」？", isPresented: $confirm) {
            Button("取消", role: .cancel) {}
            Button("移除", role: .destructive) {
                bridge.remove(id)
                if bridge.device(id) == nil { close() }
            }
        } message: { Text("连接将断开。下次连接时需要重新确认此设备的身份。") }
    }
}

struct PairingView: View {
    let request: PairRequest
    let bridge: Bridge
    @State private var details = false

    var body: some View {
        let device = request.device
        let changed = request.previous != nil
        VStack(alignment: .leading, spacing: 16) {
            HStack(spacing: 14) {
                Image(systemName: changed ? "exclamationmark.triangle.fill" : "desktopcomputer")
                    .font(.system(size: 34)).foregroundStyle(changed ? Color.orange : Color.accentColor)
                VStack(alignment: .leading, spacing: 4) {
                    Text(changed ? "设备身份已变更" : "允许「\(device.name)」连接？").font(.title3.bold())
                    Text(changed ? "\(device.name) · \(request.host)" : request.host).foregroundStyle(.secondary)
                }
            }
            Text(changed ? "此设备的公钥与上次不同。请先在对方设备上核对新指纹，确认后才会替换原有信任。"
                         : "信任后，此设备可以与这台 Mac 双向同步剪贴板中的文本和图片。请核对对方的设备身份。")
                .fixedSize(horizontal: false, vertical: true)
            if let previous = request.previous {
                FingerprintView(title: "原公钥指纹", value: fingerprint(previous))
            }
            FingerprintView(title: "公钥指纹 · SHA-256", value: fingerprint(device.identity))
            DisclosureGroup("设备 ID", isExpanded: $details) {
                Text(device.id).font(.system(.callout, design: .monospaced)).textSelection(.enabled)
            }
            Text("拒绝后，本次运行期间不再提示来自此地址的陌生设备。").font(.callout).foregroundStyle(.secondary)
            HStack {
                Spacer()
                Button("拒绝") { bridge.answer(request.id, allow: false) }.keyboardShortcut(.cancelAction)
                Button(changed ? "替换并信任" : "允许并信任") { bridge.answer(request.id, allow: true) }
                    .buttonStyle(.borderedProminent)
            }
        }.padding(24).fixedSize(horizontal: false, vertical: true)
    }
}
