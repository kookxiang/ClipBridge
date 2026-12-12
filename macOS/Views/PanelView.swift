import SwiftUI
import ServiceManagement

enum Panel: Hashable {
    case add, detail(String), pair, settings
    var title: String {
        switch self {
        case .add: "添加设备"
        case .detail: "设备详情"
        case .pair: "配对确认"
        case .settings: "ClipBridge 设置"
        }
    }
}

struct PanelView: View {
    let panel: Panel
    let bridge: Bridge
    let close: () -> Void

    var body: some View {
        VStack(spacing: 0) {
            switch panel {
            case .add: AddDeviceView(bridge: bridge, close: close)
            case .settings: Preferences(bridge: bridge)
            case .detail(let id):
                if let device = bridge.device(id) {
                    DeviceDetail(device: device, bridge: bridge, close: close)
                }
            case .pair:
                if let request = bridge.requests.first {
                    PairingView(request: request, bridge: bridge).id(request.id)
                }
            }
            if panel != .pair && bridge.error != nil {
                ErrorNotice(bridge: bridge).padding()
            }
        }
        .frame(width: 460)
        .onChange(of: bridge.requests.isEmpty) { _, empty in
            if panel == .pair && empty { close() }
        }
    }
}

private struct Preferences: View {
    let bridge: Bridge
    @State private var name = ""
    @State private var launch = SMAppService.mainApp.status
    @State private var updating = false

    var body: some View {
        Form {
            Section("通用") {
                HStack {
                    TextField("设备名称", text: $name)
                    Button("保存") { bridge.rename(name); name = bridge.name }
                        .disabled(name == bridge.name || name.trimmingCharacters(in: .whitespaces).isEmpty)
                }
                Toggle("登录时启动", isOn: Binding(get: { launch == .enabled || launch == .requiresApproval },
                                               set: setLogin)).disabled(updating)
                if launch == .requiresApproval {
                    Button("在系统设置中允许登录时启动…") { SMAppService.openSystemSettingsLoginItems() }
                }
            }
            if let id = bridge.localID, let print = bridge.localPrint {
                Section("本机身份") {
                    Text(id).font(.system(.callout, design: .monospaced)).textSelection(.enabled)
                    FingerprintView(title: "公钥指纹 · SHA-256", value: print)
                }
            }
        }.formStyle(.grouped).frame(height: 334)
        .onAppear { name = bridge.name }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            launch = SMAppService.mainApp.status
        }
    }

    private func setLogin(_ enabled: Bool) {
        updating = true
        Task { @MainActor in
            defer { launch = SMAppService.mainApp.status; updating = false }
            do {
                if enabled { try SMAppService.mainApp.register() }
                else { try await SMAppService.mainApp.unregister() }
            } catch { bridge.error = error.localizedDescription }
        }
    }
}

struct FingerprintView: View {
    let title: String
    let value: String

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(title).font(.callout).foregroundStyle(.secondary)
            Text(value.prefix(32) + "\n" + value.suffix(32))
                .font(.system(.body, design: .monospaced))
                .textSelection(.enabled)
        }
    }
}
