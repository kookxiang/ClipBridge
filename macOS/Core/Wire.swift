import Foundation

struct BridgeError: LocalizedError {
    let errorDescription: String?
    init(_ message: String) { errorDescription = message }
    static let malformed = BridgeError("对方发送了无效的 ClipBridge 数据。")
}

enum Frame: UInt8 {
    case hello = 1, reply, offer, fetch, content, heartbeat = 10

    static let maxContent = 128 * 1024 * 1024
    static let headerSize = 6

    func packet(_ payload: Data) -> Data {
        var bytes = Data([1, rawValue])
        withUnsafeBytes(of: UInt32(payload.count).bigEndian) { bytes.append(contentsOf: $0) }
        bytes.append(payload)
        return bytes
    }

    static func parse(_ bytes: Data, expecting: Frame?) throws -> (Frame, Int) {
        guard bytes.count == headerSize, bytes.first == 1,
              let type = Frame(rawValue: bytes[bytes.startIndex + 1]) else { throw BridgeError.malformed }
        if let expecting {
            guard type == expecting else { throw BridgeError.malformed }
        } else if type == .hello || type == .reply {
            throw BridgeError.malformed
        }
        let size = bytes.suffix(4).reduce(0) { ($0 << 8) | Int($1) }
        let limit = type == .content ? maxContent + 1024 : 16 * 1024
        guard size <= limit, size >= (expecting == nil ? 16 : 1) else { throw BridgeError.malformed }
        return (type, size)
    }
}

// ClipBridge v1 (src/protocol.rs) has only singular varint and length-delimited
// fields. Keep byte fields as slices so a large RGBA payload isn't copied here.
struct Message {
    private var integers = [Int: UInt64]()
    private var fields = [Int: Data]()

    init() {}

    init(_ data: Data) throws {
        var index = data.startIndex
        func varint() throws -> UInt64 {
            var number: UInt64 = 0
            for shift in stride(from: 0, through: 63, by: 7) {
                guard index < data.endIndex else { throw BridgeError.malformed }
                let byte = data[index]
                index += 1
                if shift == 63 && byte > 1 { throw BridgeError.malformed }
                number |= UInt64(byte & 127) << shift
                if byte < 128 { return number }
            }
            throw BridgeError.malformed
        }
        var count = 0
        while index < data.endIndex {
            count += 1
            let tag = try varint()
            guard count <= 64, tag >= 8, tag <= UInt32.max else { throw BridgeError.malformed }
            let key = Int(tag >> 3)
            guard integers[key] == nil, fields[key] == nil else { throw BridgeError.malformed }
            switch tag & 7 {
            case 0: integers[key] = try varint()
            case 2:
                guard let size = try Int(exactly: varint()), size <= data.endIndex - index,
                      size <= (key == 7 ? Frame.maxContent : 16384) else { throw BridgeError.malformed }
                fields[key] = data[index..<(index + size)]
                index += size
            default: throw BridgeError.malformed
            }
        }
    }

    subscript(_ key: Int) -> UInt64 {
        get { integers[key] ?? 0 }
        set { integers[key] = newValue }
    }

    subscript(bytes key: Int) -> Data {
        get { fields[key] ?? Data() }
        set { fields[key] = newValue }
    }

    subscript(text key: Int) -> String {
        get { String(data: self[bytes: key], encoding: .utf8) ?? "" }
        set { self[bytes: key] = Data(newValue.utf8) }
    }

    var encoded: Data {
        var result = Data()
        func append(_ value: UInt64) {
            var v = value
            while v >= 128 {
                result.append(UInt8(v & 127) | 128)
                v >>= 7
            }
            result.append(UInt8(v))
        }
        for key in integers.keys.sorted() where self[key] != 0 {
            append(UInt64(key << 3))
            append(self[key])
        }
        for (key, value) in fields.sorted(by: { $0.key < $1.key }) where !value.isEmpty {
            append(UInt64(key << 3 | 2))
            append(UInt64(value.count))
            result.append(value)
        }
        return result
    }
}

extension Data {
    var hex: String { map { String(format: "%02x", $0) }.joined() }

    init(hex: String, count: Int) throws {
        let digits = Array(hex.utf8)
        guard digits.count == count * 2 else { throw BridgeError.malformed }
        self.init(capacity: count)
        for i in stride(from: 0, to: digits.count, by: 2) {
            guard let byte = UInt8(String(decoding: digits[i...i+1], as: UTF8.self), radix: 16)
            else { throw BridgeError.malformed }
            append(byte)
        }
    }
}

extension String {
    var displayName: String {
        let safe = unicodeScalars.filter { !CharacterSet.controlCharacters.union(.newlines).contains($0) }
        let clean = String(safe.prefix(60)).trimmingCharacters(in: .whitespaces)
        return clean.isEmpty ? "未知设备" : clean
    }
}
