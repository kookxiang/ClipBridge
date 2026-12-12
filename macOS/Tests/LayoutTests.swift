import XCTest
import SwiftUI

final class LayoutTests: XCTestCase {
    @MainActor
    func testFirstRunAndPairingFitCompactDesktop() throws {
        _ = NSApplication.shared
        let defaults = try XCTUnwrap(UserDefaults(suiteName: UUID().uuidString))
        let bridge = Bridge(defaults: defaults, board: SystemBoard(),
                            url: FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString))
        let panel = NSHostingView(rootView: QuickPanel(bridge: bridge, open: { _ in }))
        let size = panel.fittingSize
        XCTAssertEqual(size.width, 322, accuracy: 1)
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
