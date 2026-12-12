import XCTest

final class DeviceTests: XCTestCase {
    private let device = Device(id: "test-device", name: "Mac", identity: Data(count: 32))

    func testAddressParsing() throws {
        XCTAssertEqual(try Address(" host.local ").label, "host.local:34873")
        XCTAssertEqual(try Address("192.168.0.1:5000").port, 5000)
        XCTAssertEqual(try Address("[::1]:9999").label, "[::1]:9999")
        XCTAssertEqual(try Address("::1").port, 34873)
        for value in ["", "https://example.com", "host:0", "host:65536", "bad:port", "one two", "a@host", "a:"] {
            XCTAssertThrowsError(try Address(value), value)
        }
        XCTAssertEqual("A\n\u{202e}B".displayName, "AB")
    }

    func testDisconnectBlocksDiscoveryAndIncomingUntilExplicitConnection() {
        var policy = ConnectionPolicy()
        XCTAssertTrue(policy.shouldDial(device))
        policy.disconnect(device.id)
        XCTAssertFalse(policy.shouldDial(device))
        XCTAssertFalse(policy.permits(id: device.id, host: "host", trusted: true, manual: false))
        policy.connect(device.id)
        XCTAssertTrue(policy.shouldDial(device))
        policy.reject(host: "host")
        XCTAssertFalse(policy.permits(id: "other", host: "host", trusted: false, manual: false))
        XCTAssertTrue(policy.permits(id: device.id, host: "host", trusted: true, manual: false))
        XCTAssertTrue(policy.permits(id: "other", host: "host", trusted: false, manual: true))
        var other = device
        other.automatic = false
        XCTAssertFalse(policy.shouldDial(other))
    }

    func testDevicePersistenceIsAtomic() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        var store = DeviceStore(url: url)
        try store.update(id: device.id, device: device)
        var loaded = DeviceStore(url: url)
        try loaded.load()
        XCTAssertEqual(loaded.devices, [device])
        var invalid = DeviceStore(url: url.appendingPathComponent("not-a-directory"))
        XCTAssertThrowsError(try invalid.update(id: device.id, device: device))
        XCTAssertTrue(invalid.devices.isEmpty)
        try loaded.update(id: device.id, device: nil)
        try store.load()
        XCTAssertTrue(store.devices.isEmpty)
    }
}

@MainActor
final class TestBoard: ClipboardAccess {
    var revision = 0
    var reads = 0
    var writes = 0
    var value: Data?
    func read() -> (Data, Bool)? {
        reads += 1
        return value.map { ($0, false) }
    }

    func write(_ data: Data, image: Bool) {
        value = data
        revision += 1
        writes += 1
    }
}

final class MonitorTests: XCTestCase {
    @MainActor
    func testConnectionChangesDoNotRereadAndLocalChangesWin() async throws {
        let board = TestBoard()
        let monitor = PasteboardMonitor(board)
        defer { monitor.configure(enabled: false, connected: false) }
        monitor.configure(enabled: true, connected: true)
        await monitor.waitForLocalSnapshot()
        monitor.configure(enabled: true, connected: true)
        await monitor.waitForLocalSnapshot()
        XCTAssertEqual(board.reads, 1)
        let remote = try Clip(Data("remote".utf8)).message(includeData: true)
        XCTAssertTrue(monitor.accepts(remote))
        board.revision += 1
        board.value = Data("local".utf8)
        let applied = try await monitor.apply(remote) { true }
        XCTAssertFalse(applied)
        XCTAssertEqual(board.writes, 0)
        monitor.tick()
        await monitor.waitForLocalSnapshot()
        XCTAssertEqual(monitor.clip?.data, board.value)
        XCTAssertEqual(board.reads, 2)
    }

    @MainActor
    func testIdleTicksPauseAndResume() async throws {
        let board = TestBoard()
        let monitor = PasteboardMonitor(board)
        defer { monitor.configure(enabled: false, connected: false) }
        board.value = Data("first".utf8)
        monitor.configure(enabled: true, connected: false)
        for _ in 0..<50 { monitor.tick() }
        XCTAssertEqual(board.reads, 0)
        let first = expectation(description: "initial clip")
        monitor.publish = { _ in first.fulfill() }
        monitor.configure(enabled: true, connected: true)
        await fulfillment(of: [first], timeout: 2)
        for _ in 0..<1000 { monitor.tick() }
        XCTAssertEqual(board.reads, 1)
        monitor.configure(enabled: false, connected: true)
        board.revision += 1
        board.value = Data("second".utf8)
        monitor.tick()
        XCTAssertEqual(board.reads, 1)
        let second = expectation(description: "resumed clip")
        monitor.publish = { _ in second.fulfill() }
        monitor.configure(enabled: true, connected: true)
        await fulfillment(of: [second], timeout: 2)
        XCTAssertEqual(board.reads, 2)
        XCTAssertEqual(monitor.clip?.data, board.value)
    }

    @MainActor
    func testRemoteWritesAreNotEchoedOrAppliedAfterDisconnect() async throws {
        let board = TestBoard()
        let monitor = PasteboardMonitor(board)
        defer { monitor.configure(enabled: false, connected: false) }
        monitor.publish = { _ in XCTFail("echo") }
        monitor.configure(enabled: true, connected: true)
        await monitor.waitForLocalSnapshot()
        let message = try Clip(Data("text".utf8)).message(includeData: true)
        let cancelled = try await monitor.apply(message) { false }
        XCTAssertFalse(cancelled)
        XCTAssertEqual(board.writes, 0)
        let accepted = try await monitor.apply(message) { true }
        XCTAssertTrue(accepted)
        let repeated = try await monitor.apply(message) { true }
        XCTAssertFalse(repeated)
        monitor.tick()
        XCTAssertEqual(board.writes, 1)
        XCTAssertEqual(board.reads, 1)
        XCTAssertFalse(monitor.accepts(message))
    }
}
