import ServiceManagement
import SwiftUI

struct Preferences: View {
    let bridge: Bridge
    let back: () -> Void
    @State private var name = ""
    @State private var launch: SMAppService.Status = .notRegistered
    @State private var loginError: String?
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
                if let loginError {
                    Label(loginError, systemImage: "exclamationmark.triangle.fill")
                        .font(.callout).foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if launch == .requiresApproval || loginError != nil {
                    Button(launch == .requiresApproval ? "在系统设置中允许登录时启动…" : "打开系统登录项…") {
                        SMAppService.openSystemSettingsLoginItems()
                    }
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
        .onAppear {
            name = bridge.name
            launch = SMAppService.mainApp.status
        }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            let status = SMAppService.mainApp.status
            if launch != status { loginError = nil }
            launch = status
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
        guard !updating else { return }
        loginError = nil
        updating = true
        Task { @MainActor in
            defer { launch = SMAppService.mainApp.status; updating = false }
            do {
                if enabled { try SMAppService.mainApp.register() }
                else { try await SMAppService.mainApp.unregister() }
            } catch {
                loginError = Self.loginErrorMessage(error, enabling: enabled)
            }
        }
    }

    static func loginErrorMessage(_ error: Error, enabling: Bool) -> String {
        let failure = error as NSError
        let action = enabling ? "启用" : "关闭"
        if failure.domain == NSPOSIXErrorDomain && failure.code == Int(EPERM) {
            return "系统拒绝\(action)登录时启动。若「登录时打开」中有旧版 ClipBridge，请先移除旧项，再从「应用程序」打开当前版本重试。"
        }
        return "无法\(action)登录时启动。\(failure.localizedDescription)"
    }
}
