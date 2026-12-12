import CryptoKit
import Foundation
import Security

struct Identity {
    let id: String
    let signer: Curve25519.Signing.PrivateKey
    var publicValue: Data { signer.publicKey.rawRepresentation }

    // Only the explicit first-run action may create an identity. Never replace a
    // missing or inaccessible credential on startup.
    static func open(id: String, create: Bool) throws -> Identity {
        var query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: "dev.kookxiang.clipbridge.native.identity",
            kSecAttrAccount as String: id
        ]
        func check(_ status: OSStatus) throws {
            if status != errSecSuccess {
                let reason = SecCopyErrorMessageString(status, nil) as String? ?? "\(status)"
                throw BridgeError("无法访问本机身份。\(reason)")
            }
        }
        if create {
            let signer = Curve25519.Signing.PrivateKey()
            query[kSecValueData as String] = signer.rawRepresentation
            query[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
            try check(SecItemAdd(query as CFDictionary, nil))
            return Identity(id: id, signer: signer)
        }
        query[kSecReturnData as String] = true
        var value: CFTypeRef?
        try check(SecItemCopyMatching(query as CFDictionary, &value))
        guard let data = value as? Data else { throw BridgeError("无法载入本机身份。") }
        return try Identity(id: id, signer: .init(rawRepresentation: data))
    }
}

struct PeerIdentity {
    let id: String
    let name: String
    let identity: Data
    let exchange: Curve25519.KeyAgreement.PublicKey
    let summary: Message?

    static func signedBytes(id: String, identity: String, exchange: String) -> Data {
        Data("clipbridge-handshake-v1\(id)\0\(identity)\0\(exchange)".utf8)
    }

    init(_ message: Message, reply: Bool, localID: String, expected: String?) throws {
        if reply && message[1] != 1 { throw BridgeError("对方拒绝了连接。") }
        let id = message[text: reply ? 6 : 1]
        let index = reply ? 8 : 6
        let key = message[text: index]
        let ephemeral = message[text: index + 1]
        let signature = try Data(hex: message[text: index + 2], count: 64)
        guard message[3] == 1, let uuid = UUID(uuidString: id), uuid.uuidString.lowercased() == id,
              id != localID, expected == nil || id == expected else {
            throw BridgeError("设备 ID 不匹配或不支持此协议版本。")
        }
        identity = try Data(hex: key, count: 32)
        let publicKey = try Curve25519.Signing.PublicKey(rawRepresentation: identity)
        let bytes = Self.signedBytes(id: id, identity: key, exchange: ephemeral)
        guard publicKey.isValidSignature(signature, for: bytes) else { throw BridgeError("设备签名验证失败。") }
        exchange = try .init(rawRepresentation: Data(hex: ephemeral, count: 32))
        self.id = id
        name = message[text: reply ? 7 : 2].displayName
        summary = message[bytes: 5].isEmpty ? nil : try Message(message[bytes: 5])
    }
}

struct Handshake {
    let ephemeral = Curve25519.KeyAgreement.PrivateKey()

    func message(local: Identity, name: String, reply: Bool, summary: Message?) throws -> Data {
        var m = Message()
        if reply { m[1] = 1 }
        m[text: reply ? 6 : 1] = local.id
        m[text: reply ? 7 : 2] = name
        m[3] = 1
        if let summary { m[bytes: 5] = summary.encoded }
        let index = reply ? 8 : 6
        let key = local.publicValue.hex
        let exchange = ephemeral.publicKey.rawRepresentation.hex
        m[text: index] = key
        m[text: index + 1] = exchange
        let payload = PeerIdentity.signedBytes(id: local.id, identity: key, exchange: exchange)
        m[text: index + 2] = try local.signer.signature(for: payload).hex
        return m.encoded
    }

    func channel(peer: PeerIdentity, initiated: Bool) throws -> Channel {
        let secret = try ephemeral.sharedSecretFromKeyAgreement(with: peer.exchange)
        func derive(_ direction: String) -> SymmetricKey {
            secret.hkdfDerivedSymmetricKey(using: SHA256.self, salt: Data(),
                sharedInfo: Data("clipbridge-session-\(direction)".utf8), outputByteCount: 32)
        }
        return Channel(outgoing: derive(initiated ? "initiator" : "responder"),
                       incoming: derive(initiated ? "responder" : "initiator"))
    }
}

// One actor per connection keeps the two nonce sequences independent and
// moves authenticated encryption of large images off the main actor.
actor Channel {
    private let outgoing: SymmetricKey
    private let incoming: SymmetricKey
    private var sent: UInt64 = 0
    private var received: UInt64 = 0

    init(outgoing: SymmetricKey, incoming: SymmetricKey) {
        self.outgoing = outgoing
        self.incoming = incoming
    }

    static func nonce(_ counter: UInt64) throws -> ChaChaPoly.Nonce {
        var bytes = Data(count: 4)
        withUnsafeBytes(of: counter.bigEndian) { bytes.append(contentsOf: $0) }
        return try ChaChaPoly.Nonce(data: bytes)
    }

    func seal(_ type: Frame, _ message: Message) throws -> Data {
        let box = try ChaChaPoly.seal(message.encoded, using: outgoing, nonce: Self.nonce(sent),
                                      authenticating: [type.rawValue])
        sent += 1
        return type.packet(box.ciphertext + box.tag)
    }

    func open(_ type: Frame, _ payload: Data) throws -> Message {
        guard payload.count >= 16 else { throw BridgeError.malformed }
        let box = try ChaChaPoly.SealedBox(nonce: Self.nonce(received), ciphertext: payload.dropLast(16),
                                          tag: payload.suffix(16))
        let bytes = try ChaChaPoly.open(box, using: incoming, authenticating: [type.rawValue])
        received += 1
        return try Message(bytes)
    }
}

func fingerprint(_ bytes: Data) -> String { Data(SHA256.hash(data: bytes)).hex }
