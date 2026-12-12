import Network
import XCTest

final class LinkTests: XCTestCase {
    @MainActor
    func testFragmentedLoopbackFrames() async throws {
        // No Bonjour announcement or real identity. Exercise the same TCP
        // receive code with an artificial v1 hello split across TCP writes.
        let parameters = NWParameters.tcp
        parameters.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: .any)
        let listener = try NWListener(using: parameters)
        let ready = expectation(description: "loopback listener")
        let received = expectation(description: "frames decoded")
        listener.stateUpdateHandler = { state in
            if case .ready = state { ready.fulfill() }
        }
        listener.newConnectionHandler = { connection in
            Task { @MainActor in
                connection.start(queue: .main)
                let link = Link(connection, outgoing: false)
                defer { link.close(); received.fulfill() }
                do {
                    let (type, body) = try await link.receive(expecting: .hello)
                    XCTAssertEqual(type, .hello)
                    XCTAssertEqual(try Message(body)[3], 1)
                    let (beat, payload) = try await link.receive()
                    XCTAssertEqual(beat, .heartbeat)
                    XCTAssertEqual(payload.count, 16)
                } catch {
                    XCTFail(error.localizedDescription)
                }
            }
        }
        listener.start(queue: .main)
        defer { listener.cancel() }
        await fulfillment(of: [ready], timeout: 3)
        let port = try XCTUnwrap(listener.port)
        let client = Link(NWConnection(host: "127.0.0.1", port: port, using: .tcp), outgoing: true)
        client.connection.start(queue: .main)
        defer { client.close() }
        let first = Frame.hello.packet(Data([24, 1]))
        try await client.write(first.prefix(3))
        try await client.write(first.dropFirst(3) + Frame.heartbeat.packet(Data(count: 16)))
        await fulfillment(of: [received], timeout: 3)
    }
}
