import XCTest

final class ProtocolTests: XCTestCase {
    func testRustFrameAndProtobufFields() throws {
        // Prost ClipboardFetch { content_hash: "abc" }, before session encryption.
        let bytes = Data([10, 3, 97, 98, 99])
        let original = try Message(bytes)
        XCTAssertEqual(original[text: 1], "abc")
        XCTAssertEqual(original.encoded, bytes)
        XCTAssertEqual(Frame.fetch.packet(bytes), Data([1, 4, 0, 0, 0, 5]) + bytes)
        let ack = try Message(Data([8, 1, 24, 1, 50, 1, 120, 58, 1, 121]))
        XCTAssertEqual(ack[1], 1)
        XCTAssertEqual(ack[3], 1)
        XCTAssertEqual(ack[text: 6], "x")
        XCTAssertEqual(ack[text: 7], "y")
        var m = Message()
        m[4] = UInt64.max
        XCTAssertEqual(try Message(m.encoded)[4], UInt64.max)
    }

    func testRejectsInvalidAndOversizedFramesBeforeBodyRead() throws {
        for header: [UInt8] in [[2, 1, 0, 0, 0, 1], [1, 2, 0, 0, 0, 10], [1, 1, 0, 1, 0, 0], []] {
            XCTAssertThrowsError(try Frame.parse(Data(header), expecting: .hello))
        }
        XCTAssertThrowsError(try Frame.parse(Data([1, 5, 255, 255, 255, 255]), expecting: nil))
        XCTAssertThrowsError(try Frame.parse(Data([1, 3, 0, 0, 0, 15]), expecting: nil))
        XCTAssertEqual(try Frame.parse(Data([1, 10, 0, 0, 0, 16]), expecting: nil).0, .heartbeat)
        for invalid: [UInt8] in [[8, 128], [10, 4, 65], [0], [10, 0, 10, 1, 65], Array(repeating: 255, count: 11)] {
            XCTAssertThrowsError(try Message(Data(invalid)))
        }
    }

    func testHandshakeLayoutAndNonce() throws {
        let payload = PeerIdentity.signedBytes(id: "a", identity: "b", exchange: "c")
        XCTAssertEqual(payload, Data("clipbridge-handshake-v1a\0b\0c".utf8))
        XCTAssertEqual(Data(try Channel.nonce(0x0102)), Data(repeating: 0, count: 10) + Data([1, 2]))
        XCTAssertThrowsError(try PeerIdentity(Message(), reply: true, localID: "a", expected: nil))
        XCTAssertThrowsError(try Data(hex: "gg", count: 1))
    }

    func testTextAndImageWireHashes() async throws {
        let text = try Clip(Data("hello".utf8))
        XCTAssertEqual(text.hash, "5ff052f19da6d1a80e95d3f3269cc442aaa1600570fca8c60a8421be4e1b727b")
        let pixels = Data([255, 0, 0, 255, 0, 255, 0, 255])
        let image = try Clip(pixels, width: 2, height: 1)
        XCTAssertEqual(image.hash, "c30a940b79d822dea1901cc020265a65ca08f977bc7fddbbcde060ba7084119a")
        XCTAssertEqual(image.message(includeData: false)[bytes: 7], Data())
        let message = try Message(image.message(includeData: true).encoded)
        let decoded = try await Clip.decode(message)
        XCTAssertEqual(decoded.data, pixels)
        let roundTrip = try await Clip.read(decoded.png(), image: true, at: 0)
        XCTAssertEqual(roundTrip.data, pixels)
        XCTAssertEqual(roundTrip.width, 2)
        XCTAssertEqual(roundTrip.height, 1)
    }

    func testRejectsCorruptContentAndDimensionOverflow() async throws {
        let clip = try Clip(Data("text".utf8))
        var message = clip.message(includeData: true)
        message[bytes: 7] = Data("fake".utf8)
        do {
            _ = try await Clip.decode(message)
            XCTFail("Digest mismatch was accepted")
        } catch {}
        message[text: 3] = Clip.rgba
        message[5] = UInt64.max
        message[6] = UInt64.max
        XCTAssertThrowsError(try Clip.validate(message))
        XCTAssertFalse(Clip.validImage(Int.max, Int.max))
        XCTAssertThrowsError(try Clip(Data([1]), width: 1, height: 1))
    }

    func testConflictWindowAndDuplicateSuppression() throws {
        let old = try Clip(Data("old".utf8), timestamp: ProcessInfo.processInfo.systemUptime - 10)
        XCTAssertFalse(Clip.shouldReceive(old.message(includeData: true), local: old))
        let recent = try Clip(Data("new".utf8))
        XCTAssertTrue(Clip.shouldReceive(recent.message(includeData: true), local: old))
        XCTAssertFalse(Clip.newer(age: 0, than: 3000))
        XCTAssertFalse(Clip.newer(age: UInt64.max, than: 3))
    }
}
