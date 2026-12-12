#pragma once

#include <sodium.h>
#include <array>
#include <cstdint>
#include <optional>
#include <stdexcept>
#include <string>
#include <string_view>
#include <utility>

namespace cb {
using std::string;
using std::string_view;
using Byte = unsigned char;
using Public = std::array<Byte, 32>;
constexpr size_t limit = 128 * 1024 * 1024;
enum Type : Byte { hello = 1, reply, offer, fetch, content, heartbeat = 10 };
inline void check(bool ok, const char* reason = "无效的 ClipBridge 数据") {
    if (!ok) throw std::runtime_error(reason);
}
inline const Byte* bytes(string_view s) { return reinterpret_cast<const Byte*>(s.data()); }
inline Byte* writable(string& s) { return reinterpret_cast<Byte*>(s.data()); }

template<size_t N> string hex(const std::array<Byte, N>& input) {
    std::array<char, 2 * N + 1> out{};
    sodium_bin2hex(out.data(), out.size(), input.data(), N);
    return out.data();
}
template<size_t N> std::array<Byte, N> unhex(string_view s) {
    std::array<Byte, N> out{};
    check(s.size() == 2 * N && sodium_hex2bin(out.data(), N, s.data(), s.size(), nullptr, nullptr, nullptr) == 0);
    return out;
}
inline string fingerprint(const Public& key) {
    Public digest;
    crypto_hash_sha256(digest.data(), key.data(), key.size());
    return hex(digest);
}
inline bool validId(string_view s) {
    if (s.size() != 36) return false;
    for (size_t i = 0; i < s.size(); ++i) {
        if (i == 8 || i == 13 || i == 18 || i == 23) {
            if (s[i] != '-') return false;
        } else if (string_view("0123456789abcdef").find(s[i]) == string_view::npos) return false;
    }
    return true;
}

struct Header {
    Type type;
    size_t size;

    static Header parse(string_view data, bool pairing, bool incoming = false) {
        check(data.size() == 6 && data[0] == 1);
        auto type = Type(Byte(data[1]));
        check(pairing ? type == (incoming ? hello : reply) : (type == offer || type == fetch || type == content || type == heartbeat));
        size_t size = 0;
        for (char c : data.substr(2)) size = (size << 8) | Byte(c);
        check(size >= (pairing ? 1u : 16u) && size <= (type == content ? limit + 1024 : 16384));
        return {type, size};
    }
    static string encode(Type type, size_t size) {
        string s{1, char(type)};
        for (int i = 24; i >= 0; i -= 8) s.push_back(char(size >> i));
        return s;
    }
};

// v1 uses singular protobuf integers and length-delimited fields. Views are
// borrowed from the decrypted packet and must not escape message processing.
struct Fields {
    std::array<uint64_t, 11> number{};
    std::array<string_view, 11> value{};

    explicit Fields(string_view input) {
        auto varint = [&]() -> uint64_t {
            uint64_t v = 0;
            for (int shift = 0; shift <= 63; shift += 7) {
                check(!input.empty());
                Byte b = input.front();
                input.remove_prefix(1);
                check(shift < 63 || b <= 1);
                v |= uint64_t(b & 127) << shift;
                if (b < 128) return v;
            }
            throw std::runtime_error("整数溢出");
        };
        unsigned seen = 0;
        while (!input.empty()) {
            auto tag = varint();
            auto key = tag >> 3;
            check(key && key < number.size() && !(seen & (1u << key)));
            seen |= 1u << key;
            if ((tag & 7) == 0) number[key] = varint();
            else {
                check((tag & 7) == 2);
                auto n = varint();
                check(n <= input.size() && n <= (key == 7 ? limit : 16384));
                value[key] = input.substr(0, n);
                input.remove_prefix(n);
            }
        }
    }
};
struct Message {
    string data;
    void varint(uint64_t n) {
        while (n > 127) {
            data.push_back(char((n & 127) | 128));
            n >>= 7;
        }
        data.push_back(char(n));
    }
    void add(unsigned key, uint64_t n) {
        if (n) { varint(key << 3); varint(n); }
    }
    void add(unsigned key, string_view s) {
        if (!s.empty()) { varint((key << 3) | 2); varint(s.size()); data.append(s); }
    }
};

template<size_t N> struct Secret {
    std::array<Byte, N> data{};
    Secret() = default;
    Secret(const Secret&) = delete;
    ~Secret() { sodium_memzero(data.data(), N); }
};
struct Identity {
    string id;
    Public key;
    Secret<crypto_sign_SECRETKEYBYTES> signing;

    void load(const Byte* seed) {
        check(crypto_sign_seed_keypair(key.data(), signing.data.data(), seed) == 0);
    }
};
struct Peer {
    string id, name;
    Public key;
    bool matches(const Peer& other) const { return id == other.id && key == other.key; }
};
inline string signedData(const string& id, string_view key, string_view exchange) {
    string s = "clipbridge-handshake-v1" + id;
    s.push_back(0);
    s.append(key);
    s.push_back(0);
    s.append(exchange);
    return s;
}

// CryptoKit uses four zero
// bytes followed by a big-endian, per-direction frame number.
class Channel {
    struct Cipher {
        Secret<32> key;
        uint64_t counter = 0;
        auto nonce() const {
            check(counter != UINT64_MAX);
            std::array<Byte, 12> n{};
            for (int i = 0; i < 8; ++i) n[11 - i] = Byte(counter >> (8 * i));
            return n;
        }
    } tx, rx;
    Secret<32> ephemeral;
    Public exchange;
    bool ready = false;
    bool incoming;
public:
    explicit Channel(bool responder = false) : incoming(responder) {
        randombytes_buf(ephemeral.data.data(), 32);
        check(crypto_scalarmult_base(exchange.data(), ephemeral.data.data()) == 0);
    }
    string start(const Identity& self, string_view name) const {
        auto key = hex(self.key), pub = hex(exchange);
        auto body = signedData(self.id, key, pub);
        std::array<Byte, 64> sig;
        check(crypto_sign_detached(sig.data(), nullptr, bytes(body), body.size(), self.signing.data.data()) == 0);
        Message m;
        if (incoming) m.add(1, 1);
        m.add(incoming ? 6 : 1, self.id); m.add(incoming ? 7 : 2, name); m.add(3, 1);
        int index = incoming ? 8 : 6;
        m.add(index, key); m.add(index + 1, pub); m.add(index + 2, hex(sig));
        return Header::encode(incoming ? reply : hello, m.data.size()) + m.data;
    }
    Peer accept(const Fields& m, const string& localId) {
        check(!ready && (incoming || m.number[1] == 1), "对方拒绝了配对");
        auto id = m.value[incoming ? 1 : 6];
        int index = incoming ? 6 : 8;
        check(m.number[3] == 1 && validId(id) && id != localId, "设备 ID 或协议版本不正确");
        Peer peer{string(id), string(m.value[incoming ? 2 : 7]), unhex<32>(m.value[index])};
        auto body = signedData(peer.id, m.value[index], m.value[index + 1]);
        auto sig = unhex<64>(m.value[index + 2]);
        check(crypto_sign_verify_detached(sig.data(), bytes(body), body.size(), peer.key.data()) == 0,
              "对方设备签名验证失败");
        Secret<32> shared, prk;
        check(crypto_scalarmult(shared.data.data(), ephemeral.data.data(), unhex<32>(m.value[index + 1]).data()) == 0);
        sodium_memzero(ephemeral.data.data(), 32);
        check(crypto_kdf_hkdf_sha256_extract(prk.data.data(), nullptr, 0, shared.data.data(), 32) == 0);
        auto derive = [&](Cipher& cipher, string_view info) {
            check(crypto_kdf_hkdf_sha256_expand(cipher.key.data.data(), 32, info.data(), info.size(), prk.data.data()) == 0);
        };
        derive(incoming ? rx : tx, "clipbridge-session-initiator");
        derive(incoming ? tx : rx, "clipbridge-session-responder");
        ready = true;
        return peer;
    }
    string seal(Type type, Message m) {
        check(ready);
        Byte aad = type;
        auto n = tx.nonce();
        size_t count = m.data.size();
        m.data.resize(count + 16);
        check(crypto_aead_chacha20poly1305_ietf_encrypt(writable(m.data), nullptr, bytes(m.data), count,
              &aad, 1, nullptr, n.data(), tx.key.data.data()) == 0);
        ++tx.counter;
        return std::move(m.data);
    }
    void open(Type type, string& data) {
        check(ready && data.size() >= 16);
        Byte aad = type;
        auto n = rx.nonce();
        check(crypto_aead_chacha20poly1305_ietf_decrypt(writable(data), nullptr, nullptr, bytes(data), data.size(),
              &aad, 1, n.data(), rx.key.data.data()) == 0, "消息认证失败");
        data.resize(data.size() - 16);
        ++rx.counter;
    }
};
}
