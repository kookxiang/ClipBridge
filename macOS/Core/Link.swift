import Foundation
import Network

@MainActor
final class Link: Identifiable {
    let id = UUID()
    let connection: NWConnection
    let outgoing: Bool
    let manual: Bool
    let target: Address?
    let isAddressEntry: Bool
    var peerID: String?
    var initialSummary: Message?
    var approved: ((Bool) -> Void)?
    var onFailure: (Error) -> Void = { _ in }
    var onContentSent: () -> Void = {}
    private(set) var channel: Channel?
    private(set) var closed = false
    private var deadline: Task<Void, Never>?
    private var heartbeat: Task<Void, Never>?
    private var lastBeat = ContinuousClock.now
    private var sending = false
    private var queue: [(Frame, Message)] = []

    var host: String {
        if case .hostPort(let host, _) = connection.currentPath?.remoteEndpoint ?? connection.endpoint {
            return String(describing: host)
        }
        return String(describing: connection.endpoint)
    }

    var address: Address? {
        if let target { return target }
        guard outgoing, case .hostPort(_, let port) = connection.currentPath?.remoteEndpoint else { return nil }
        return Address(host: host, port: port.rawValue)
    }

    init(_ connection: NWConnection, outgoing: Bool, manual: Bool = false,
         peerID: String? = nil, target: Address? = nil) {
        self.connection = connection
        self.outgoing = outgoing
        self.manual = manual
        self.peerID = peerID
        self.target = target
        self.isAddressEntry = target != nil && peerID == nil
    }

    func timeout(_ seconds: Int, _ reason: String) {
        deadline?.cancel()
        deadline = Task { [weak self] in
            try? await Task.sleep(for: .seconds(seconds))
            if !Task.isCancelled { self?.onFailure(BridgeError(reason)) }
        }
    }

    func close() {
        closed = true
        queue.removeAll()
        deadline?.cancel()
        heartbeat?.cancel()
        connection.stateUpdateHandler = nil
        connection.cancel()
        approved?(false)
        approved = nil
    }

    func write(_ packet: Data) async throws {
        guard !closed else { throw CancellationError() }
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
            connection.send(content: packet, completion: .contentProcessed { error in
                if let error { continuation.resume(throwing: error) }
                else { continuation.resume() }
            })
        }
    }

    private func read(_ length: Int) async throws -> Data {
        guard !closed else { throw CancellationError() }
        return try await withCheckedThrowingContinuation { continuation in
            connection.receive(minimumIncompleteLength: length, maximumLength: length) { data, _, _, error in
                if let data, data.count == length { continuation.resume(returning: data) }
                else { continuation.resume(throwing: error ?? BridgeError("对方已断开连接。")) }
            }
        }
    }

    func receive(expecting: Frame? = nil) async throws -> (Frame, Data) {
        let (type, size) = try await Frame.parse(read(Frame.headerSize), expecting: expecting)
        return (type, try await read(size))
    }

    func activate(_ cipher: Channel) {
        channel = cipher
        deadline?.cancel()
        heartbeat = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(300))
                guard !Task.isCancelled, let self else { return }
                if lastBeat.duration(to: .now) >= .seconds(900) {
                    onFailure(BridgeError("设备响应超时。"))
                    return
                }
                enqueue(.heartbeat, Message())
            }
        }
    }

    func receivedHeartbeat() { lastBeat = .now }

    func suspendSync() { queue.removeAll { $0.0 != .heartbeat } }

    // Serialize encryption and sends. Never discard an already sealed packet:
    // both ends advance their implicit nonce once per frame.
    func enqueue(_ type: Frame, _ message: Message) {
        guard let channel, !closed else { return }
        if type == .content || type == .offer {
            queue.removeAll { $0.0 == .content || $0.0 == .offer }
        }
        guard queue.count < 8 else { onFailure(BridgeError("发送队列已满。")); return }
        queue.append((type, message))
        guard !sending else { return }
        sending = true
        Task {
            defer { sending = false }
            do {
                while !closed && !queue.isEmpty {
                    let (type, next) = queue.removeFirst()
                    timeout(30, "发送超时。")
                    try await write(channel.seal(type, next))
                    deadline?.cancel()
                    if type == .content && !closed { onContentSent() }
                }
            } catch { onFailure(error) }
        }
    }
}
