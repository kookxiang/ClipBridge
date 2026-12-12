import Foundation
import Network

struct Address: Codable, Equatable {
    static let defaultPort: UInt16 = 34873
    let host: String
    let port: UInt16

    init(host: String, port: UInt16) {
        self.host = host
        self.port = port
    }

    init(_ text: String) throws {
        let value = text.trimmingCharacters(in: .whitespacesAndNewlines)
        let invalid = BridgeError("请输入主机名或 IP 地址，端口范围为 1–65535。")
        guard !value.isEmpty, value.utf8.count <= 260,
              !value.contains(where: { $0.isWhitespace || "/@?#".contains($0) }) else { throw invalid }
        if IPv6Address(value) != nil {
            self.init(host: value, port: Self.defaultPort)
            return
        }
        guard let parts = URLComponents(string: "tcp://" + value), let host = parts.host,
              !host.isEmpty, !value.hasSuffix(":"), let port = UInt16(exactly: parts.port ?? Int(Self.defaultPort)),
              port > 0 else { throw invalid }
        let name = host.trimmingCharacters(in: CharacterSet(charactersIn: "[]"))
        guard IPv6Address(name) != nil || name.unicodeScalars.allSatisfy({
            CharacterSet.alphanumerics.union(CharacterSet(charactersIn: ".-_")).contains($0)
        }) else { throw invalid }
        self.init(host: name, port: port)
    }

    var label: String { host.contains(":") ? "[\(host)]:\(port)" : "\(host):\(port)" }
    var endpoint: NWEndpoint { .hostPort(host: .init(host), port: .init(rawValue: port)!) }
}

struct Device: Codable, Identifiable, Equatable {
    let id: String
    var name: String
    let identity: Data
    var address: Address?
    var automatic = true
    var syncing = true
}

struct DeviceStore {
    let url: URL
    private(set) var devices: [Device] = []

    mutating func load() throws {
        guard FileManager.default.fileExists(atPath: url.path) else { return }
        let records = try JSONDecoder().decode([Device].self, from: Data(contentsOf: url))
        guard records.allSatisfy({ $0.identity.count == 32 && $0.address?.port != 0 }),
              Set(records.map(\.id)).count == records.count else {
            throw BridgeError("设备列表损坏，已停止同步。")
        }
        devices = records
    }

    mutating func update(id: String, device: Device?) throws {
        var next = devices.filter { $0.id != id }
        if let device { next.append(device) }
        next.sort { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
        try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try JSONEncoder().encode(next).write(to: url, options: .atomic)
        devices = next
    }
}

struct Nearby: Identifiable {
    let id: String
    let name: String
    let endpoint: NWEndpoint

    init?(_ result: NWBrowser.Result, localID: String) {
        guard case .bonjour(let txt) = result.metadata,
              let id = txt.dictionary["node_id"], UUID(uuidString: id) != nil, id != localID else { return nil }
        self.id = id
        self.name = (txt.dictionary["device_name"] ?? "").displayName
        self.endpoint = result.endpoint
    }
}

struct PairRequest: Identifiable {
    let id: UUID
    let device: Device
    let host: String
    let previous: Data?
}

struct ConnectionPolicy {
    private(set) var disconnected = Set<String>()
    private var rejectedHosts = Set<String>()

    mutating func disconnect(_ id: String) { disconnected.insert(id) }
    mutating func connect(_ id: String) { disconnected.remove(id) }
    mutating func reject(host: String) { rejectedHosts.insert(host) }

    func permits(id: String, host: String, trusted: Bool, manual: Bool) -> Bool {
        !disconnected.contains(id) && (trusted || manual || !rejectedHosts.contains(host))
    }

    func shouldDial(_ device: Device) -> Bool {
        device.automatic && !disconnected.contains(device.id)
    }
}
