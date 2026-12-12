import Foundation
import Network
import Observation

@MainActor @Observable
final class Bridge {
    static let service = "_clipbridge._tcp"
    private let defaults: UserDefaults
    private let monitor: PasteboardMonitor
    private var listener: NWListener?
    private var browser: NWBrowser?
    private var links: [UUID: Link] = [:]
    private var policy = ConnectionPolicy()
    private var local: Identity?
    private var retries: [String: Task<Void, Never>] = [:]
    private(set) var store: DeviceStore
    private(set) var nearby: [Nearby] = []
    private(set) var connected = Set<String>()
    private(set) var busy = Set<String>()
    private(set) var requests: [PairRequest] = []
    private(set) var ready = false
    private(set) var starting = false
    private(set) var name: String
    private(set) var paused: Bool
    private(set) var manualTarget: String?
    private(set) var lastClipboardUpdate = [String: Date]()
    var error: String?
    var showPairing: () -> Void = {}
    var updateIcon: () -> Void = {}

    var registered: Bool { defaults.string(forKey: "nodeID") != nil }
    var localID: String? { local?.id }
    var localPrint: String? { local.map { fingerprint($0.publicValue) } }
    var devices: [Device] { store.devices }
    var syncing: Set<String> {
        guard !paused else { return [] }
        return Set(devices.filter { $0.syncing && connected.contains($0.id) }.map(\.id))
    }
    var status: String {
        if starting { return "正在启动…" }
        if local == nil && !registered { return "尚未设置" }
        if !ready { return "服务未运行" }
        if paused { return "已暂停同步" }
        if connected.isEmpty { return "等待设备连接" }
        return syncing.isEmpty ? "设备同步已关闭" : "正在与 \(syncing.count) 台设备同步"
    }

    init(defaults: UserDefaults, board: ClipboardAccess, url: URL) {
        self.defaults = defaults
        store = DeviceStore(url: url)
        name = defaults.string(forKey: "deviceName") ?? Host.current().localizedName ?? "Mac"
        paused = defaults.bool(forKey: "paused")
        monitor = PasteboardMonitor(board)
        monitor.failed = { [weak self] message in self?.error = message }
        monitor.publish = { [weak self] clip in self?.broadcast(clip) }
    }

#if DEBUG
    // Assemble a live view model for UI tests without starting the listener or opening Keychain.
    convenience init(previewing store: DeviceStore, board: ClipboardAccess, connected: Set<String>) {
        let defaults = UserDefaults(suiteName: UUID().uuidString)!
        defaults.register(defaults: ["nodeID": UUID().uuidString])
        self.init(defaults: defaults, board: board, url: store.url)
        self.store = store
        self.connected = connected
        ready = true
    }
#endif

    func start(create: Bool = false) {
        guard !starting, listener == nil, create || registered else { return }
        starting = true
        error = nil
        Task { [self] in
            do {
                try store.load()
                let id = defaults.string(forKey: "nodeID") ?? UUID().uuidString.lowercased()
                let newIdentity = !registered && create
                local = try await Task.detached { try Identity.open(id: id, create: newIdentity) }.value
                defaults.set(id, forKey: "nodeID")
                let server = try NWListener(using: .tcp, on: .init(rawValue: Address.defaultPort)!)
                listener = server
                server.newConnectionHandler = { [weak self, weak server] connection in
                    Task { @MainActor in
                        guard let self, server != nil, self.listener === server, self.links.count < 32 else {
                            connection.cancel()
                            return
                        }
                        self.attach(Link(connection, outgoing: false))
                    }
                }
                server.stateUpdateHandler = { [weak self, weak server] state in
                    Task { @MainActor in
                        guard let self, server != nil, self.listener === server else { return }
                        switch state {
                        case .ready:
                            self.ready = true
                            self.starting = false
                            self.refreshMonitor()
                            self.scan()
                            self.updateIcon()
                        case .failed(let reason), .waiting(let reason):
                            self.stop()
                            self.error = "无法监听 34873 端口，请检查网络及旧版 ClipBridge 是否正在运行。\(reason.localizedDescription)"
                        default: break
                        }
                    }
                }
                advertise()
                server.start(queue: .main)
            } catch {
                self.starting = false
                self.error = error.localizedDescription
            }
        }
    }

    func stop() {
        ready = false
        starting = false
        browser?.cancel()
        browser = nil
        listener?.cancel()
        listener = nil
        for retry in retries.values { retry.cancel() }
        retries.removeAll()
        for link in Array(links.values) { finish(link) }
        nearby = []
        refreshMonitor()
        updateIcon()
    }

    func rename(_ value: String) {
        name = value.displayName
        defaults.set(name, forKey: "deviceName")
        updateIcon()
        advertise()
    }

    private func advertise() {
        guard let local else { return }
        var txt = NWTXTRecord()
        txt["node_id"] = local.id
        txt["device_name"] = name
        txt["protocol_version"] = "1"
        txt["capabilities_bits"] = "0"
        listener?.service = .init(name: "clipbridge-" + local.id, type: Self.service, txtRecord: txt)
    }

    func scan() {
        guard ready, let local else { return }
        browser?.cancel()
        let search = NWBrowser(for: .bonjourWithTXTRecord(type: Self.service, domain: nil), using: .tcp)
        browser = search
        search.stateUpdateHandler = { [weak self, weak search] state in
            Task { @MainActor in
                guard let self, search != nil, self.browser === search else { return }
                switch state {
                case .waiting(let reason), .failed(let reason):
                    self.error = "无法发现附近设备，请检查本地网络权限。\(reason.localizedDescription)"
                default: break
                }
            }
        }
        search.browseResultsChangedHandler = { [weak self, weak search] results, _ in
            Task { @MainActor in
                guard let self, search != nil, self.browser === search else { return }
                var seen = Set<String>()
                self.nearby = results.compactMap { Nearby($0, localID: local.id) }
                    .filter { seen.insert($0.id).inserted }.sorted { $0.name < $1.name }
                for device in self.devices where self.policy.shouldDial(device) && seen.contains(device.id) {
                    self.dial(id: device.id, manual: false)
                }
            }
        }
        search.start(queue: .main)
    }

    func pause(_ value: Bool) {
        paused = value
        defaults.set(value, forKey: "paused")
        refreshMonitor()
        updateIcon()
    }

    private func refreshMonitor() {
        for link in links.values where !syncEnabled(link) { link.suspendSync() }
        monitor.configure(enabled: ready && !paused, connected: !syncing.isEmpty)
    }

    func device(_ id: String) -> Device? { devices.first { $0.id == id } }

    func recordClipboardUpdate(for id: String, at date: Date = .now) {
        guard device(id) != nil else { return }
        lastClipboardUpdate[id] = date
    }

    func edit(_ id: String, _ change: (inout Device) -> Void) {
        guard var record = device(id) else { return }
        change(&record)
        do {
            try store.update(id: id, device: record)
            if !record.automatic { retries.removeValue(forKey: id)?.cancel() }
            refreshMonitor()
        } catch { self.error = error.localizedDescription }
    }

    func remove(_ id: String) {
        do {
            try store.update(id: id, device: nil)
            disconnect(id)
            lastClipboardUpdate[id] = nil
        } catch { self.error = error.localizedDescription }
    }

    func disconnect(_ id: String) {
        policy.disconnect(id)
        retries.removeValue(forKey: id)?.cancel()
        for link in links.values.filter({ $0.peerID == id }) { finish(link) }
    }

    func reconnect(_ id: String) {
        disconnect(id)
        connect(id)
    }

    func connect(_ id: String) {
        policy.connect(id)
        dial(id: id, manual: true)
    }

    func connect(address: String) {
        guard ready, manualTarget == nil else { return }
        do {
            let target = try Address(address)
            manualTarget = target.label
            attach(Link(NWConnection(to: target.endpoint, using: .tcp), outgoing: true, manual: true, target: target))
        } catch { self.error = error.localizedDescription }
    }

    func cancelManual() {
        for link in links.values.filter({ $0.isAddressEntry && $0.channel == nil }) { finish(link) }
    }

    private func dial(id: String, manual: Bool) {
        guard ready, !busy.contains(id), !connected.contains(id) else { return }
        let service = nearby.first { $0.id == id }
        let address = service == nil ? device(id)?.address : nil
        guard let endpoint = service?.endpoint ?? address?.endpoint else {
            if manual { error = "未发现该设备，请在「添加设备」中输入地址。" }
            return
        }
        retries.removeValue(forKey: id)?.cancel()
        attach(Link(NWConnection(to: endpoint, using: .tcp), outgoing: true,
                    manual: manual, peerID: id, target: address))
    }

    private func attach(_ link: Link) {
        error = nil
        links[link.id] = link
        if let id = link.peerID { busy.insert(id) }
        link.onFailure = { [weak self, weak link] reason in
            if let link { self?.finish(link, reason) }
        }
        link.timeout(10, "连接超时。")
        link.connection.stateUpdateHandler = { [weak self, weak link] state in
            Task { @MainActor in
                guard let self, let link, !link.closed else { return }
                switch state {
                case .ready:
                    link.connection.stateUpdateHandler = nil
                    do { try await self.run(link) }
                    catch { self.finish(link, error) }
                case .failed(let error): self.finish(link, error)
                default: break
                }
            }
        }
        link.connection.start(queue: .main)
    }

    private func finish(_ link: Link, _ failure: Error? = nil) {
        guard links.removeValue(forKey: link.id) != nil else { return }
        let established = link.channel != nil
        if link.isAddressEntry && !established { manualTarget = nil }
        requests.removeAll { $0.id == link.id }
        link.close()
        if let id = link.peerID {
            if !links.values.contains(where: { $0.peerID == id }) { busy.remove(id) }
            if established {
                connected.remove(id)
                refreshMonitor()
                if failure != nil, ready, let record = device(id), policy.shouldDial(record) {
                    retries[id] = Task { [weak self] in
                        try? await Task.sleep(for: .seconds(3))
                        guard !Task.isCancelled else { return }
                        self?.dial(id: id, manual: false)
                    }
                }
            }
        }
        if let failure, link.manual || established { error = failure.localizedDescription }
    }
}

extension Bridge {
    func answer(_ id: UUID, allow: Bool) {
        guard let link = links[id], let response = link.approved else { return }
        if !allow { policy.reject(host: link.host) }
        requests.removeAll { $0.id == id }
        link.approved = nil
        response(allow)
    }

    private func authorize(_ peer: PeerIdentity, on link: Link) async throws -> Device {
        let known = device(peer.id)
        let trusted = known?.identity == peer.identity
        if link.isAddressEntry { policy.connect(peer.id) }
        guard policy.permits(id: peer.id, host: link.host, trusted: trusted, manual: link.manual) else {
            throw BridgeError("此设备已断开，请手动连接。")
        }
        let proposed = Device(id: peer.id, name: peer.name, identity: peer.identity,
                              address: link.address ?? known?.address,
                              automatic: known?.automatic ?? true, syncing: known?.syncing ?? true)
        if !trusted {
            guard !requests.contains(where: { $0.device.id == peer.id || $0.host == link.host }) else {
                throw BridgeError("正在等待配对确认。")
            }
            let allowed = await withCheckedContinuation { continuation in
                link.approved = { continuation.resume(returning: $0) }
                requests.append(.init(id: link.id, device: proposed, host: link.host, previous: known?.identity))
                showPairing()
            }
            guard allowed, !link.closed else {
                if !link.outgoing && !link.closed {
                    var reply = Message()
                    reply[text: 2] = "Pairing declined"
                    try? await link.write(Frame.reply.packet(reply.encoded))
                }
                throw BridgeError("配对已取消。")
            }
        }
        guard !link.closed, device(peer.id) == known else { throw BridgeError("设备状态已更改，请重新连接。") }
        if known != proposed {
            do { try store.update(id: peer.id, device: proposed) }
            catch {
                self.error = "无法保存设备信任。\(error.localizedDescription)"
                throw error
            }
        }
        return proposed
    }

    private func run(_ link: Link) async throws {
        guard let local else { throw CancellationError() }
        let handshake = Handshake()
        link.timeout(link.outgoing ? 120 : 10, "等待对方响应超时。")
        if link.outgoing {
            // Do not send a clipboard hash to an unidentified peer.
            let bytes = try handshake.message(local: local, name: name, reply: false, summary: nil)
            try await link.write(Frame.hello.packet(bytes))
        }
        let (_, bytes) = try await link.receive(expecting: link.outgoing ? .reply : .hello)
        guard !link.closed else { return }
        let peer = try PeerIdentity(Message(bytes), reply: link.outgoing, localID: local.id, expected: link.peerID)
        let channel = try handshake.channel(peer: peer, initiated: link.outgoing)
        link.timeout(120, "配对确认超时。")
        // On simultaneous dials both machines keep the stream initiated by the smaller ID.
        for other in links.values.filter({ $0 !== link && $0.peerID == peer.id }) {
            if other.channel != nil || other.outgoing == link.outgoing || link.outgoing != (local.id < peer.id) {
                throw BridgeError("该设备已经连接或正在连接。")
            }
            finish(other)
        }
        link.peerID = peer.id
        busy.insert(peer.id)
        let record = try await authorize(peer, on: link)
        if !link.outgoing {
            let summary = !paused && record.syncing ? monitor.clip?.message(includeData: false) : nil
            let ack = try handshake.message(local: local, name: name, reply: true, summary: summary)
            try await link.write(Frame.reply.packet(ack))
        }
        guard !link.closed else { return }
        let peerID = peer.id
        link.onContentSent = { [weak self] in self?.recordClipboardUpdate(for: peerID) }
        link.activate(channel)
        if link.isAddressEntry { manualTarget = nil }
        busy.remove(peer.id)
        let wasActive = monitor.active
        connected.insert(peer.id)
        refreshMonitor()
        if wasActive, syncEnabled(link), let clip = monitor.clip {
            sendInitial(clip, to: link, remote: peer.summary)
        } else if syncEnabled(link) {
            link.initialSummary = peer.summary
            await monitor.waitForLocalSnapshot()
            link.initialSummary = nil
        }
        while !link.closed {
            let (type, packet) = try await link.receive()
            let message = try await channel.open(type, packet)
            guard !link.closed else { return }
            if type == .heartbeat {
                link.receivedHeartbeat()
                continue
            }
            guard syncEnabled(link) else { continue }
            try await handle(type, message, on: link, id: peer.id)
        }
    }

    private func syncEnabled(_ link: Link) -> Bool {
        guard let id = link.peerID, !link.closed, link.channel != nil else { return false }
        return !paused && device(id)?.syncing == true
    }

    private func sendInitial(_ clip: Clip, to link: Link, remote: Message?) {
        if let remote, remote[text: 1] == clip.hash || !Clip.newer(age: clip.age, than: remote[4]) { return }
        link.enqueue(clip.isImage ? .offer : .content, clip.message(includeData: !clip.isImage))
    }

    private func broadcast(_ clip: Clip) {
        for link in links.values where syncEnabled(link) {
            sendInitial(clip, to: link, remote: link.initialSummary)
            link.initialSummary = nil
        }
    }

    private func handle(_ type: Frame, _ message: Message, on link: Link, id: String) async throws {
        await monitor.waitForLocalSnapshot()
        guard syncEnabled(link) else { return }
        switch type {
        case .offer:
            _ = try Clip.validate(message)
            if message[text: 3] == Clip.rgba && monitor.accepts(message) {
                var fetch = Message()
                fetch[text: 1] = message[text: 1]
                link.enqueue(.fetch, fetch)
            }
        case .fetch:
            if let clip = monitor.clip, clip.isImage, clip.hash == message[text: 1] {
                link.enqueue(.content, clip.message(includeData: true))
            }
        case .content:
            if try await monitor.apply(message, allowed: { self.syncEnabled(link) }) {
                recordClipboardUpdate(for: id)
            }
        default: throw BridgeError.malformed
        }
    }
}
