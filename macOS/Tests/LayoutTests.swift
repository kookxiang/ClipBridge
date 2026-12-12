import XCTest
import SwiftUI

final class LayoutTests: XCTestCase {
    @MainActor
    func testPopoverTracksStatusItemAcrossResizingAndReopening() async throws {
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
        let defaults = try XCTUnwrap(UserDefaults(suiteName: UUID().uuidString))
        let bridge = Bridge(defaults: defaults, board: SystemBoard(),
                            url: FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString))
        let panel = QuickPanel(bridge: bridge, open: { _ in })
        try await Task.sleep(for: .milliseconds(250))
        guard let anchor = button.window, anchor.screen != nil, anchor.isVisible else {
            throw XCTSkip("Requires a visible menu bar")
        }
        func checkPosition(_ phase: String) async throws -> CGFloat {
            try await Task.sleep(for: .milliseconds(500))
            let window = try XCTUnwrap(popover.contentViewController?.view.window)
            let rect = anchor.convertToScreen(button.convert(button.bounds, to: nil))
            let gap = rect.minY - window.frame.maxY
            print("\(phase) anchor \(rect), popover \(window.frame), gap \(gap)")
            XCTAssertLessThan(abs(gap), 20, phase)
            return window.frame.height
        }

        panel.present(in: popover, from: button)
        let initial = try await checkPosition("first")
        bridge.error = String(repeating: "设备无法连接，请检查网络。", count: 6)
        let expanded = try await checkPosition("expanded")
        XCTAssertGreaterThan(expanded, initial)
        bridge.error = nil
        let collapsed = try await checkPosition("collapsed")
        XCTAssertEqual(collapsed, initial, accuracy: 2)
        popover.close()
        try await Task.sleep(for: .milliseconds(300))
        popover.contentViewController = nil
        panel.present(in: popover, from: button)
        _ = try await checkPosition("reopened")
    }

    @MainActor
    func testFirstRunAndPairingFitCompactDesktop() throws {
        _ = NSApplication.shared
        let defaults = try XCTUnwrap(UserDefaults(suiteName: UUID().uuidString))
        let bridge = Bridge(defaults: defaults, board: SystemBoard(),
                            url: FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString))
        let panel = NSHostingView(rootView: QuickPanel(bridge: bridge, open: { _ in }))
        let size = panel.fittingSize
        XCTAssertEqual(size.width, 304, accuracy: 1)
        XCTAssertGreaterThan(size.height, 120)
        XCTAssertLessThan(size.height, 500)
        let peer = Device(id: UUID().uuidString, name: String(repeating: "远端电脑", count: 15),
                          identity: Data(count: 32))
        let request = PairRequest(id: UUID(), device: peer, host: "192.0.2.1", previous: Data(count: 32))
        let pairing = NSHostingView(rootView: PairingView(request: request, bridge: bridge).frame(width: 460))
        XCTAssertEqual(pairing.fittingSize.width, 460, accuracy: 1)
        XCTAssertGreaterThan(pairing.fittingSize.height, 200)
        XCTAssertLessThan(pairing.fittingSize.height, 650)
    }
}
