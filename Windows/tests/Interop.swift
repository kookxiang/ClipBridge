import CryptoKit
import Foundation
import Network

// Run the real macOS handshake, codec and session against the C++ peer.
// Only loopback and disposable in-memory identities are used.
@main struct Interop {
    @MainActor static func main() async throws {
        alarm(30)
        let params = NWParameters.tcp
        params.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: .any)
        let listener = try NWListener(using: params)
        let client = Process()
        client.executableURL = URL(fileURLWithPath: CommandLine.arguments[1])
        defer {
            listener.cancel()
            if client.isRunning { client.terminate() }
        }
        let connections = AsyncThrowingStream<NWConnection, Error> { events in
            listener.newConnectionHandler = { connection in
                events.yield(connection)
                events.finish()
            }
            listener.stateUpdateHandler = { state in
                switch state {
                case .ready:
                    do {
                        client.arguments = [String(listener.port!.rawValue)]
                        try client.run()
                    } catch { events.finish(throwing: error) }
                case .failed(let error): events.finish(throwing: error)
                default: break
                }
            }
        }
        listener.start(queue: .main)
        var iterator = connections.makeAsyncIterator()
        guard let connection = try await iterator.next() else { throw BridgeError.malformed }
        listener.cancel()
        connection.start(queue: .main)
        let link = Link(connection, outgoing: false)
        defer { link.close() }
        let me = Identity(id: UUID().uuidString.lowercased(), signer: .init())
        let hs = Handshake()
        let (_, hello) = try await link.receive(expecting: .hello)
        let peer = try PeerIdentity(Message(hello), reply: false, localID: me.id, expected: nil)
        precondition(peer.name == "Windows 测试")
        let channel = try hs.channel(peer: peer, initiated: false)
        try await link.write(Frame.reply.packet(hs.message(local: me, name: "Mac", reply: true, summary: nil)))
        func receive(_ expected: Frame) async throws -> Message {
            let (type, body) = try await link.receive()
            precondition(type == expected)
            return try await channel.open(type, body)
        }
        let text = try await Clip.decode(receive(.content))
        precondition(text.data == Data("Windows 你好 🌍".utf8))
        try await link.write(channel.seal(.content, Clip(Data("Mac 你好 🌏".utf8)).message(includeData: true)))
        let offer = try await receive(.offer)
        precondition(offer[bytes: 7].isEmpty)
        var fetch = Message()
        fetch[text: 1] = offer[text: 1]
        try await link.write(channel.seal(.fetch, fetch))
        let image = try await Clip.decode(receive(.content))
        precondition(image.width == 2 && image.height == 1 && image.data == Data([255,0,0,255,0,255,0,255]))
        let next = try Clip(Data([1,2,3,64,7,8,9,255]), width: 1, height: 2)
        try await link.write(channel.seal(.offer, next.message(includeData: false)))
        let request = try await receive(.fetch)
        precondition(request[text: 1] == next.hash)
        try await link.write(channel.seal(.content, next.message(includeData: true)))
        let large = try await Clip.decode(receive(.content))
        precondition(large.data == Data(repeating: 65, count: 1 << 20))
        try await link.write(channel.seal(.content, large.message(includeData: true)))
        try await link.write(channel.seal(.heartbeat, Message()))
        _ = try await receive(.heartbeat)
        let second = Identity(id: UUID().uuidString.lowercased(), signer: .init())
        let outgoing = Handshake()
        try await link.write(Frame.hello.packet(outgoing.message(local: second, name: "Mac 2", reply: false, summary: nil)))
        let (_, reply) = try await link.receive(expecting: .reply)
        let remote = try PeerIdentity(Message(reply), reply: true, localID: second.id, expected: peer.id)
        precondition(remote.identity == peer.identity)
        let independent = try outgoing.channel(peer: remote, initiated: true)
        try await link.write(independent.seal(.content, Clip(Data("第二台 Mac".utf8)).message(includeData: true)))
        _ = try await receive(.heartbeat)
        let (kind, encrypted) = try await link.receive()
        let response = try await Clip.decode(independent.open(kind, encrypted))
        precondition(response.data == Data("入站双向同步".utf8))
        client.waitUntilExit()
        precondition(client.terminationStatus == 0)
        print("Swift ↔ C++ peer storage, policy, loopback TCP v1 handshakes in both directions, Unicode text, RGBA offer/fetch/content and heartbeat passed")
    }
}
