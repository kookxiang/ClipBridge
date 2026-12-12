import ServiceManagement
import SwiftUI

struct Preferences: View {
    let bridge: Bridge
    let back: () -> Void
    @State private var name = ""
    @State private var launch = SMAppService.mainApp.status
    @State private var updating = false

    var body: some View {
        PopoverPage(back: back) {
            Text("设置").font(.headline)
            Spacer()
            Image(systemName: "gearshape").font(.title2)
                .foregroundStyle(.secondary).accessibilityHidden(true)
        } controls: {
            VStack(alignment: .leading, spacing: 12) {
                HStack {
                    Text("设备名称").fixedSize().accessibilityHidden(true)
                    TextField("设备名称", text: $name)
                        .labelsHidden().textFieldStyle(.roundedBorder)
                        .onSubmit(save)
                    Button("保存", action: save).disabled(!canSave)
                }
                HStack {
                    Text("登录时启动").accessibilityHidden(true)
                    Spacer()
                    Toggle("登录时启动", isOn: Binding(
                        get: { launch == .enabled || launch == .requiresApproval }, set: setLogin))
                        .labelsHidden().toggleStyle(.switch).controlSize(.small).disabled(updating)
                }
                if launch == .requiresApproval {
                    Button("在系统设置中允许登录时启动…") { SMAppService.openSystemSettingsLoginItems() }
                }
                ErrorNotice(bridge: bridge)
                if let id = bridge.localID, let fingerprint = bridge.localPrint {
                    Divider()
                    VStack(alignment: .leading, spacing: 4) {
                        Text("本机身份").font(.callout).foregroundStyle(.secondary)
                        Text(id).font(.system(.callout, design: .monospaced)).textSelection(.enabled)
                    }
                    FingerprintView(title: "公钥指纹 · SHA-256", value: fingerprint)
                }
            }
        }
        .onAppear { name = bridge.name }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            launch = SMAppService.mainApp.status
        }
    }

    private var canSave: Bool {
        name != bridge.name && !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private func save() {
        guard canSave else { return }
        bridge.rename(name)
        name = bridge.name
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
