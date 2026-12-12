#if DEBUG
import SwiftUI
import XCTest

final class DevicePopoverTests: XCTestCase {
    @MainActor
    func testLoginItemErrorGuidesRecoveryOnlyForPermissionFailures() {
        let denied = NSError(domain: NSPOSIXErrorDomain, code: Int(EPERM))
        let message = Preferences.loginErrorMessage(denied, enabling: true)
        XCTAssertTrue(message.contains("移除旧项"))
        XCTAssertTrue(message.contains("应用程序"))
        let unrelated = NSError(domain: "Test", code: Int(EPERM),
                                userInfo: [NSLocalizedDescriptionKey: "测试错误"])
        let details = Preferences.loginErrorMessage(unrelated, enabling: false)
        XCTAssertTrue(details.contains("关闭"))
        XCTAssertTrue(details.contains("测试错误"))
        XCTAssertFalse(details.contains("移除旧项"))
    }

    @MainActor
    func testRelativeClipboardTimeUsesOneWholeUnit() {
        for (age, label) in [(-1, "刚刚"), (0, "刚刚"), (59, "刚刚"), (60, "1 分钟前"),
                             (3599, "59 分钟前"), (3600, "1 小时前"), (9234, "2 小时前"),
                             (86399, "23 小时前"), (86400, "1 天前"), (190000, "2 天前")] {
            XCTAssertEqual(ClipboardUpdateTime.label(elapsed: TimeInterval(age)), label)
        }
    }

    @MainActor
    func testDeviceDetailsAndSettingsReturnInSamePopover() async throws {
        _ = NSApplication.shared
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        let popover = NSPopover()
        popover.behavior = .transient
        defer {
            popover.close()
            NSStatusBar.system.removeStatusItem(item)
        }
        let button = try XCTUnwrap(item.button)
        button.image = NSImage(systemSymbolName: "clipboard", accessibilityDescription: "ClipBridge Test")
        let device = Device(id: UUID().uuidString, name: "Study PC", identity: Data(count: 32),
                            address: try Address("192.0.2.5"))
        var store = DeviceStore(url: FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString))
        try store.update(id: device.id, device: device)
        let bridge = Bridge(previewing: store, board: TestBoard(), connected: [device.id])
        defer { bridge.stop() }
        XCTAssertNil(bridge.lastClipboardUpdate[device.id])
        let timestamp = Date.now
        bridge.recordClipboardUpdate(for: device.id, at: timestamp)
        let panel = QuickPanel(bridge: bridge) { _ in XCTFail("Unexpected external window") }
        try await Task.sleep(for: .milliseconds(250))
        guard let anchor = button.window, anchor.screen != nil, anchor.isVisible else {
            throw XCTSkip("Requires a visible menu bar")
        }
        panel.present(in: popover, from: button)
        try await Task.sleep(for: .milliseconds(500))
        let content = try XCTUnwrap(popover.contentViewController?.view)
        let window = try XCTUnwrap(content.window)
        let compact = window.frame

        func shortcut(_ key: String, code: UInt16) throws {
            let event = try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: .command,
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
                characters: key, charactersIgnoringModifiers: key, isARepeat: false, keyCode: code))
            XCTAssertTrue(window.performKeyEquivalent(with: event))
        }

        func navigate(_ action: () throws -> Void) async throws -> CGRect {
            let start = window.frame
            try action()
            var widths = Set<CGFloat>()
            for _ in 0..<20 {
                try await Task.sleep(for: .milliseconds(16))
                widths.insert(window.frame.width)
                let viewport = try XCTUnwrap(panel.navigation.viewport)
                XCTAssertEqual(viewport.width, popover.contentSize.width, accuracy: 1)
                XCTAssertEqual(viewport.height, popover.contentSize.height, accuracy: 1)
                XCTAssertEqual(window.frame.maxY, compact.maxY, accuracy: 2)
            }
            if !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
                // Both endpoints alone would also pass when AppKit snaps without animating.
                widths.remove(start.width)
                widths.remove(window.frame.width)
                XCTAssertFalse(widths.isEmpty, "Expected intermediate popover widths")
            }
            XCTAssertTrue(popover.isShown && content.window === window)
            XCTAssertEqual(popover.animates, !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion)
            return window.frame
        }

        let expanded = try await navigate { panel.navigation.page = .device(device) }
        XCTAssertGreaterThan(expanded.width, compact.width)
        XCTAssertGreaterThan(expanded.height, compact.height)
        let returned = try await navigate { panel.navigation.page = nil }
        XCTAssertEqual(returned.width, compact.width, accuracy: 2)
        XCTAssertEqual(returned.height, compact.height, accuracy: 2)

        let settings = try await navigate { try shortcut(",", code: 43) }
        XCTAssertEqual(panel.navigation.page, .settings)
        XCTAssertEqual(settings.width, expanded.width, accuracy: 2)

        func textField(in view: NSView) -> NSTextField? {
            if let field = view as? NSTextField, field.isEditable { return field }
            for child in view.subviews {
                if let field = textField(in: child) { return field }
            }
            return nil
        }
        let field = try XCTUnwrap(textField(in: content))
        field.selectText(nil)
        let editor = try XCTUnwrap(field.currentEditor() as? NSTextView)
        editor.insertText("Office Mac", replacementRange: NSRange(location: 0, length: editor.string.utf16.count))
        try await Task.sleep(for: .milliseconds(80))
        editor.insertNewline(nil)
        try await Task.sleep(for: .milliseconds(100))
        XCTAssertEqual(bridge.name, "Office Mac")
        XCTAssertEqual(panel.navigation.page, .settings)

        let home = try await navigate { try shortcut("[", code: 33) }
        XCTAssertNil(panel.navigation.page)
        XCTAssertEqual(home.width, compact.width, accuracy: 2)
        XCTAssertEqual(home.height, compact.height, accuracy: 2)

        panel.navigation.page = .device(device)
        try await Task.sleep(for: .milliseconds(70))
        panel.navigation.page = nil
        try await Task.sleep(for: .milliseconds(400))
        XCTAssertEqual(window.frame.width, compact.width, accuracy: 2)
        XCTAssertEqual(window.frame.height, compact.height, accuracy: 2)

        bridge.disconnect(device.id)
        XCTAssertEqual(bridge.lastClipboardUpdate[device.id], timestamp)
        bridge.remove(device.id)
        XCTAssertNil(bridge.lastClipboardUpdate[device.id])
    }
}
#endif
