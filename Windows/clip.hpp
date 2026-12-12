#pragma once
#include "protocol.hpp"
#include <chrono>
#include <memory>
#include <mutex>

namespace cb {
using Clock = std::chrono::steady_clock;
using namespace std::chrono_literals;

inline bool validImage(uint64_t w, uint64_t h) {
    return w && h && w <= limit / 4 / h;
}
struct Clip {
    string data, hash;
    unsigned width, height;
    Clock::time_point time;
    static constexpr string_view text = "text/plain", rgba = "image/raw-rgba";

    Clip(string payload, unsigned w = 0, unsigned h = 0, Clock::time_point at = Clock::now())
        : data(std::move(payload)), width(w), height(h), time(at) {
        check(!data.empty() && data.size() <= limit, "剪贴板为空或超过 128 MiB");
        if (w || h) check(validImage(w, h) && data.size() == w * h * 4);
        else check(data.find('\0') == string::npos, "不支持内嵌空字符的文本");
        crypto_hash_sha256_state state;
        crypto_hash_sha256_init(&state);
        auto mime = w ? rgba : text;
        crypto_hash_sha256_update(&state, bytes(mime), mime.size());
        if (w) {
            for (uint64_t dim : {w, h}) {
                Byte le[8];
                for (int i = 0; i < 8; ++i) le[i] = Byte(dim >> (i * 8));
                crypto_hash_sha256_update(&state, le, 8);
            }
        }
        crypto_hash_sha256_update(&state, bytes(data), data.size());
        Public digest;
        crypto_hash_sha256_final(&state, digest.data());
        hash = hex(digest);
    }
    uint64_t age() const {
        return std::chrono::duration_cast<std::chrono::milliseconds>(Clock::now() - time).count();
    }
    Message message(bool include) const {
        Message m;
        if (include) m.data.reserve(data.size() + 256);
        m.add(1, hash); m.add(2, data.size()); m.add(3, width ? rgba : text);
        m.add(4, age()); m.add(5, width); m.add(6, height);
        if (include) m.add(7, data);
        return m;
    }
    static void validate(const Fields& m) {
        auto w = m.number[5], h = m.number[6], n = m.number[2];
        check(n && n <= limit && m.value[1].size() == 64);
        if (m.value[3] == rgba) check(validImage(w, h) && n == w * h * 4);
        else check(!w && !h && m.value[3] == text);
    }
    static Clip decode(const Fields& m) {
        validate(m);
        check(m.value[7].size() == m.number[2]);
        Clip clip(string(m.value[7]), unsigned(m.number[5]), unsigned(m.number[6]));
        check(clip.hash == m.value[1], "剪贴板摘要不匹配");
        return clip;
    }
    static bool newer(uint64_t age, uint64_t other) { return other > age && other - age > 3000; }
};

// All connected peers can hold the same immutable RGBA buffer. A weak
// reference lets the last pause/disconnect release it immediately.
class SnapshotCache {
    std::mutex lock;
    std::weak_ptr<const Clip> saved;
    uint32_t revision = 0;
public:
    std::shared_ptr<const Clip> read(uint32_t current, auto& version, auto snapshot) {
        std::lock_guard guard(lock);
        if (current == revision) {
            if (auto shared = saved.lock()) {
                version = revision;
                return shared;
            }
        }
        auto data = snapshot();
        if (!data) return {};
        auto clip = std::make_shared<const Clip>(std::move(*data));
        revision = version;
        saved = clip;
        return clip;
    }
};

// Only one outstanding image request. A subsequent copy invalidates both
// the request and any stale fetch for the previous clipboard.
struct Sync {
    std::shared_ptr<const Clip> local;
    string requested;

    void changed(std::optional<Clip> next) {
        requested.clear();
        local = next ? std::make_shared<const Clip>(std::move(*next)) : nullptr;
    }
    bool publish(const Fields& summary) const {
        return local && (summary.value[1].empty() ||
            (summary.value[1] != local->hash && Clip::newer(local->age(), summary.number[4])));
    }
    template<class Send, class Apply>
    void receive(Type type, const Fields& m, Send send, Apply apply) {
        if (type == heartbeat) return;
        if (type == fetch) {
            if (local && local->width && local->hash == m.value[1]) send(content, local->message(true));
            return;
        }
        Clip::validate(m);
        if (local && (m.value[1] == local->hash || !Clip::newer(m.number[4], local->age()))) return;
        if (type == offer) {
            if (m.value[3] == Clip::rgba && requested != m.value[1]) {
                requested = m.value[1];
                Message request;
                request.add(1, requested);
                send(fetch, std::move(request));
            }
            return;
        }
        if (m.value[3] == Clip::rgba && requested != m.value[1]) return;
        auto next = Clip::decode(m);
        if (apply(next)) changed(std::move(next));
    }
};
}
