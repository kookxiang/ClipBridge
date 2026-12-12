import AppKit
import SwiftUI

@main
@MainActor
enum ClipBridgeApp {
    static func main() {
        let app = NSApplication.shared
        let delegate = AppDelegate()
        app.delegate = delegate
        app.setActivationPolicy(.accessory)
        withExtendedLifetime(delegate) { app.run() }
    }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate, NSPopoverDelegate, NSWindowDelegate {
    // Local builds use a separate login item, but keep the node ID and preferences
    // that go with the existing device store.
    private static var bridgeDefaults: UserDefaults {
        let identifier = "dev.kookxiang.clipbridge.native"
        guard Bundle.main.bundleIdentifier == identifier + ".local" else { return .standard }
        return UserDefaults(suiteName: identifier) ?? .standard
    }

    private let bridge = Bridge(defaults: AppDelegate.bridgeDefaults, board: SystemBoard(),
        url: URL.applicationSupportDirectory.appending(path: "ClipBridge Native/devices.json"))
    private var item: NSStatusItem!
    private let popover = NSPopover()
    private var windows = [Panel: NSWindow]()
    private var verifying: Bool { CommandLine.arguments.contains("--verify-ui") }

    func applicationDidFinishLaunching(_ notification: Notification) {
        installShortcuts()
        item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        item.button?.target = self
        item.button?.action = #selector(toggle)
        item.button?.setAccessibilityLabel("ClipBridge")
        popover.behavior = .transient
        popover.delegate = self
        bridge.updateIcon = { [weak self] in self?.updateIcon() }
        bridge.showPairing = { [weak self] in self?.show(.pair) }
        updateIcon()
        if verifying || !bridge.registered {
            toggle()
        } else {
            bridge.start()
        }
    }

    // An accessory app has no storyboard to install the standard text field
    // shortcuts. Route them through the responder chain in every window.
    private func installShortcuts() {
        let main = NSMenu()
        let app = NSMenu()
        main.addItem(withTitle: "ClipBridge", action: nil, keyEquivalent: "").submenu = app
        app.addItem(withTitle: "退出 ClipBridge", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        let edit = NSMenu(title: "编辑")
        main.addItem(withTitle: "编辑", action: nil, keyEquivalent: "").submenu = edit
        edit.addItem(withTitle: "剪切", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        edit.addItem(withTitle: "复制", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        edit.addItem(withTitle: "粘贴", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        edit.addItem(withTitle: "全选", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        NSApp.mainMenu = main
    }

    private func updateIcon() {
        let symbol = bridge.paused ? "pause.circle" : "clipboard"
        item.button?.image = NSImage(systemSymbolName: symbol, accessibilityDescription: "ClipBridge")
        item.button?.toolTip = "ClipBridge · \(bridge.paused ? "已暂停" : bridge.name)"
    }

    @objc private func toggle() {
        guard let button = item.button else { return }
        if popover.isShown {
            popover.performClose(nil)
            return
        }
        let view = QuickPanel(bridge: bridge, open: { [weak self] in self?.show($0) })
        view.present(in: popover, from: button)
    }

    func popoverDidClose(_ notification: Notification) {
        popover.contentViewController = nil
    }

    private func show(_ panel: Panel) {
        popover.performClose(nil)
        NSApp.activate(ignoringOtherApps: true)
        if let existing = windows[panel] {
            existing.makeKeyAndOrderFront(nil)
            return
        }
        let content = PanelView(panel: panel, bridge: bridge) { [weak self] in
            self?.windows[panel]?.close()
        }
        let window = NSWindow(contentViewController: NSHostingController(rootView: content))
        window.title = panel.title
        window.styleMask = [.titled, .closable, .miniaturizable]
        window.isReleasedWhenClosed = false
        window.isRestorable = false
        window.delegate = self
        window.center()
        windows[panel] = window
        window.makeKeyAndOrderFront(nil)
    }

    func windowWillClose(_ notification: Notification) {
        guard let window = notification.object as? NSWindow,
              let panel = windows.first(where: { $0.value === window })?.key else { return }
        windows[panel] = nil
        if panel == .pair {
            for request in bridge.requests { bridge.answer(request.id, allow: false) }
        }
    }

    func applicationWillTerminate(_ notification: Notification) { bridge.stop() }
}
