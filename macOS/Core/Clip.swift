import CryptoKit
import Foundation
import ImageIO
import UniformTypeIdentifiers
import Accelerate

struct Clip: Sendable {
    static let text = "text/plain"
    static let rgba = "image/raw-rgba"

    let data: Data
    let width: Int
    let height: Int
    let hash: String
    let timestamp: TimeInterval
    var isImage: Bool { width > 0 }
    var age: UInt64 { UInt64(max(0, ProcessInfo.processInfo.systemUptime - timestamp) * 1000) }

    init(_ data: Data, width: Int = 0, height: Int = 0,
         timestamp: TimeInterval = ProcessInfo.processInfo.systemUptime) throws {
        guard !data.isEmpty, data.count <= Frame.maxContent else { throw BridgeError("剪贴板内容为空或超过 128 MiB。") }
        var digest = SHA256()
        if width == 0 && height == 0 {
            guard String(data: data, encoding: .utf8) != nil else { throw BridgeError.malformed }
            digest.update(data: Data(Self.text.utf8))
        } else {
            guard Self.validImage(width, height), data.count == width * height * 4 else { throw BridgeError.malformed }
            digest.update(data: Data(Self.rgba.utf8))
            for dimension in [width, height] {
                withUnsafeBytes(of: UInt64(dimension).littleEndian) { digest.update(bufferPointer: $0) }
            }
        }
        digest.update(data: data)
        self.hash = Data(digest.finalize()).hex
        self.data = data
        self.width = width
        self.height = height
        self.timestamp = timestamp
    }

    static func validImage(_ width: Int, _ height: Int) -> Bool {
        width > 0 && height > 0 && width <= Frame.maxContent / 4 / height
    }

    static func validate(_ message: Message) throws -> (Int, Int) {
        guard message[2] > 0, message[2] <= Frame.maxContent,
              let w = Int(exactly: message[5]), let h = Int(exactly: message[6]) else { throw BridgeError.malformed }
        switch message[text: 3] {
        case text where w == 0 && h == 0: return (0, 0)
        case rgba where validImage(w, h) && message[2] == w * h * 4: return (w, h)
        default: throw BridgeError.malformed
        }
    }

    static func decode(_ message: Message) async throws -> Clip {
        let (w, h) = try validate(message)
        guard message[bytes: 7].count == message[2] else { throw BridgeError.malformed }
        let clip = try Clip(message[bytes: 7], width: w, height: h)
        guard clip.hash == message[text: 1] else { throw BridgeError.malformed }
        return clip
    }

    func message(includeData: Bool) -> Message {
        var m = Message()
        m[text: 1] = hash
        m[2] = UInt64(data.count)
        m[text: 3] = isImage ? Self.rgba : Self.text
        m[4] = age
        m[5] = UInt64(width)
        m[6] = UInt64(height)
        if includeData { m[bytes: 7] = data }
        return m
    }

    // Preserve the 3-second conflict window without relying on synchronized wall clocks.
    static func shouldReceive(_ remote: Message, local: Clip?) -> Bool {
        guard let local else { return remote[2] > 0 }
        return remote[text: 1] != local.hash && newer(age: remote[4], than: local.age)
    }

    static func newer(age: UInt64, than other: UInt64) -> Bool {
        other > age && other - age > 3000
    }

    static func read(_ bytes: Data, image: Bool, at time: TimeInterval) async throws -> Clip {
        if !image { return try Clip(bytes, timestamp: time) }
        guard let source = CGImageSourceCreateWithData(bytes as CFData, nil),
              let props = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let w = props[kCGImagePropertyPixelWidth] as? Int, let h = props[kCGImagePropertyPixelHeight] as? Int,
              validImage(w, h), let cg = CGImageSourceCreateImageAtIndex(source, 0, nil) else {
            throw BridgeError("无法读取图片或展开后超过 128 MiB。")
        }
        var pixels = Data(count: w * h * 4)
        try pixels.withUnsafeMutableBytes { buffer in
            guard let context = CGContext(data: buffer.baseAddress, width: w, height: h, bitsPerComponent: 8,
                                          bytesPerRow: w * 4, space: CGColorSpaceCreateDeviceRGB(),
                                          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else {
                throw BridgeError("无法转换图片颜色。")
            }
            context.draw(cg, in: CGRect(x: 0, y: 0, width: w, height: h))
            var src = vImage_Buffer(data: buffer.baseAddress, height: UInt(h), width: UInt(w), rowBytes: w * 4)
            var dest = src
            guard vImageUnpremultiplyData_RGBA8888(&src, &dest, 0) == kvImageNoError else { throw BridgeError.malformed }
        }
        return try Clip(pixels, width: w, height: h, timestamp: time)
    }

    func png() async throws -> Data {
        let buffer = NSMutableData()
        guard isImage, let provider = CGDataProvider(data: data as CFData),
              let cg = CGImage(width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32,
                               bytesPerRow: width * 4, space: CGColorSpaceCreateDeviceRGB(),
                               bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.last.rawValue),
                               provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent),
              let output = CGImageDestinationCreateWithData(buffer, UTType.png.identifier as CFString, 1, nil)
        else { throw BridgeError("无法写入图片。") }
        CGImageDestinationAddImage(output, cg, nil)
        guard CGImageDestinationFinalize(output) else { throw BridgeError("无法写入图片。") }
        return buffer as Data
    }
}
