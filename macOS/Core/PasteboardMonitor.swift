import AppKit

@MainActor
protocol ClipboardAccess {
    var revision: Int { get }
    func read() throws -> (Data, Bool)?
    func write(_ data: Data, image: Bool) throws
}

@MainActor
struct SystemBoard: ClipboardAccess {
    var revision: Int { NSPasteboard.general.changeCount }

    func read() throws -> (Data, Bool)? {
        let board = NSPasteboard.general
        let types = board.types ?? []
        // Don't materialize password manager, transient, or Finder file entries.
        guard !types.contains(where: {
            ["org.nspasteboard.ConcealedType", "org.nspasteboard.TransientType",
             NSPasteboard.PasteboardType.fileURL.rawValue].contains($0.rawValue)
        }) else { return nil }
        if types.contains(.string) {
            guard let text = board.string(forType: .string) else { throw BridgeError("无法读取剪贴板文本，请检查粘贴权限。") }
            return text.isEmpty ? nil : (Data(text.utf8), false)
        }
        if let type = board.availableType(from: [.png, .tiff]) {
            guard let bytes = board.data(forType: type) else { throw BridgeError("无法读取剪贴板图片，请检查粘贴权限。") }
            return (bytes, true)
        }
        return nil
    }

    func write(_ data: Data, image: Bool) throws {
        let board = NSPasteboard.general
        let item = NSPasteboardItem()
        let prepared = image ? item.setData(data, forType: .png)
            : item.setString(String(decoding: data, as: UTF8.self), forType: .string)
        guard prepared else { throw BridgeError("无法准备剪贴板内容。") }
        board.clearContents()
        guard board.writeObjects([item]) else { throw BridgeError("无法写入剪贴板。") }
    }
}

@MainActor
final class PasteboardMonitor {
    private let board: ClipboardAccess
    private var timer: Timer?
    private var revision: Int?
    private var changedAt: TimeInterval = 0
    private var generation = 0
    private var readTask: Task<Void, Never>?
    private var attempts = 0
    private(set) var active = false
    private(set) var clip: Clip?
    var publish: (Clip) -> Void = { _ in }
    var failed: (String) -> Void = { _ in }

    init(_ board: ClipboardAccess) { self.board = board }

    func configure(enabled: Bool, connected: Bool) {
        guard enabled != (timer != nil) || (enabled && connected) != active else { return }
        timer?.invalidate()
        timer = nil
        generation += 1
        attempts = 0
        readTask?.cancel()
        readTask = nil
        active = enabled && connected
        if !active { clip = nil }
        guard enabled else {
            revision = nil
            return
        }
        // Without a peer only track ownership changes for the first-sync conflict rule.
        tick()
        let timer = Timer(timeInterval: active ? 0.5 : 5, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.tick() }
        }
        timer.tolerance = active ? 0.05 : 1
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
    }

    func tick() {
        let current = board.revision
        if current != revision {
            changedAt = ProcessInfo.processInfo.systemUptime
            revision = current
            generation += 1
            attempts = 0
            clip = nil
            readTask?.cancel()
            readTask = nil
        }
        guard active, readTask == nil, attempts < 3 else { return }
        attempts += 1
        let version = generation
        readTask = Task {
            guard generation == version else { return }
            defer { if generation == version { readTask = nil } }
            do {
                guard let (bytes, image) = try board.read() else {
                    attempts = 3
                    return
                }
                let value = try await Clip.read(bytes, image: image, at: changedAt)
                guard version == generation, board.revision == current else { return }
                clip = value
                attempts = 3
                publish(value)
            } catch {
                if version == generation, attempts == 3 { failed(error.localizedDescription) }
            }
        }
    }

    func waitForLocalSnapshot() async {
        await readTask?.value
    }

    func accepts(_ message: Message) -> Bool {
        active && readTask == nil && board.revision == revision && Clip.shouldReceive(message, local: clip)
    }

    @discardableResult
    func apply(_ message: Message, allowed: () -> Bool) async throws -> Bool {
        guard accepts(message) else { return false }
        let version = generation
        let value = try await Clip.decode(message)
        let bytes = value.isImage ? try await value.png() : value.data
        // A local copy, pause or disconnect during image conversion always wins.
        guard version == generation, allowed(), accepts(message) else { return false }
        try board.write(bytes, image: value.isImage)
        revision = board.revision
        changedAt = value.timestamp
        generation += 1
        attempts = 3
        clip = value
        return true
    }
}
