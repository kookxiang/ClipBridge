#include "windows.hpp"
#include <algorithm>
#include <deque>
#include <charconv>

namespace cb {
namespace {
struct Socket {
    SOCKET fd = INVALID_SOCKET;
    Event event;
    ~Socket() { if (fd != INVALID_SOCKET) closesocket(fd); }

    void connectTo(Session& s) {
        if (s.incoming) {
            fd = std::exchange(s.accepted, INVALID_SOCKET);
            check(WSAEventSelect(fd, event.handle, FD_CLOSE | FD_READ | FD_WRITE) == 0);
            return;
        }
        string host = s.target, port = "34873";
        auto sep = host.rfind(':');
        if (host.starts_with("[")) {
            auto end = host.find(']');
            check(end != string::npos && (end + 1 == host.size() || sep == end + 1), "无效 IPv6 地址");
            if (end + 1 != host.size()) port = host.substr(sep + 1);
            host = host.substr(1, end - 1);
        } else if (sep != string::npos && host.find(':') == sep) {
            port = host.substr(sep + 1);
            host.resize(sep);
        }
        unsigned p = 0;
        auto result = std::from_chars(port.data(), port.data() + port.size(), p);
        check(result.ec == std::errc() && result.ptr == port.data() + port.size() && p && p <= 65535 &&
              !host.empty() && host.find_first_of(" /\\@\t?#") == string::npos, "请输入主机名或 IP 地址，端口范围为 1–65535");
        ADDRINFOW hints{}, *list = nullptr;
        hints.ai_socktype = SOCK_STREAM;
        hints.ai_protocol = IPPROTO_TCP;
        check(GetAddrInfoW(wide(host).c_str(), wide(port).c_str(), &hints, &list) == 0, "找不到设备地址");
        std::unique_ptr<ADDRINFOW, decltype(&FreeAddrInfoW)> addresses(list, FreeAddrInfoW);
        for (auto addr = list; addr && !s.cancelled; addr = addr->ai_next) {
            fd = socket(addr->ai_family, SOCK_STREAM, IPPROTO_TCP);
            if (fd == INVALID_SOCKET) continue;
            ResetEvent(event.handle);
            check(WSAEventSelect(fd, event.handle, FD_CONNECT | FD_CLOSE | FD_READ | FD_WRITE) == 0);
            if (connect(fd, addr->ai_addr, int(addr->ai_addrlen)) == 0) return;
            if (WSAGetLastError() == WSAEWOULDBLOCK) {
                auto end = Clock::now() + 5s;
                HANDLE events[]{s.changed.handle, event.handle};
                while (!s.cancelled && Clock::now() < end) {
                    DWORD wait = WaitForMultipleObjects(2, events, FALSE, 5000);
                    if (wait == WAIT_OBJECT_0) continue;
                    if (wait != WAIT_OBJECT_0 + 1) break;
                    WSANETWORKEVENTS net{};
                    check(WSAEnumNetworkEvents(fd, event.handle, &net) == 0);
                    if ((net.lNetworkEvents & FD_CONNECT) && !net.iErrorCode[FD_CONNECT_BIT]) return;
                    if (net.lNetworkEvents & (FD_CLOSE | FD_CONNECT)) break;
                }
            }
            closesocket(fd);
            fd = INVALID_SOCKET;
        }
        throw std::runtime_error("无法连接设备，请检查地址和 Mac 上的 ClipBridge");
    }
};

// Keep receiving while sending a large image. Only seal a message once it
// reaches the front, since dropping sealed data would desynchronize nonces.
class Connection {
    Session& s;
    Socket socket;
    Channel channel;
    Sync sync;
    DWORD revision = 0;
    bool boardReady = false;
    unsigned generation = 0;
    std::deque<std::pair<Type, Message>> pending;
    string output, input = string(6, 0);
    bool sendingContent = false;
    size_t sent = 0, received = 0;
    std::optional<Header> header;
    Clock::time_point sendUntil, receiveUntil, nextBeat, idleUntil;

    void enqueue(Type type, Message message) {
        std::erase_if(pending, [=](const auto& entry) { return entry.first == type; });
        pending.emplace_back(type, std::move(message));
    }
    void readBoard(string_view summary = {}) {
        std::erase_if(pending, [](const auto& entry) { return entry.first != heartbeat; });
        sync.changed({});
        boardReady = false;
        if (s.paused || s.cancelled) return;
        try {
            sync.local = s.snapshots.read(GetClipboardSequenceNumber(), revision, [&] {
                return snapshot(s.owner, revision, s.lastCopy.load());
            });
            boardReady = true;
            s.warn(false);
        } catch (const std::runtime_error&) {
            // A locked clipboard or unsupported local conversion must not
            // tear down the authenticated link or leave stale data eligible.
            s.warn(true);
            return;
        }
        if (s.paused || s.cancelled || generation != s.generation || !sync.publish(Fields(summary)) || revision != GetClipboardSequenceNumber()) return;
        auto& clip = *sync.local;
        enqueue(clip.width ? offer : content, clip.message(!clip.width));
    }
    void authorize(const Fields& replyFields) {
        s.candidate = channel.accept(replyFields, s.self.id);
        s.candidateReady = true;
        check(PostMessageW(s.owner, authenticate, s.ticket, 0));
        check(WaitForSingleObject(s.answered.handle, 115000) == WAIT_OBJECT_0, "配对确认超时");
        check(s.approved && !s.cancelled, "配对已取消");
        if (s.incoming) {
            output = channel.start(s.self, s.name);
            sendUntil = Clock::now() + 10s;
        }
        s.online = true;
        s.notify(refresh);
        nextBeat = Clock::now() + 300s;
        idleUntil = Clock::now() + 900s;
        generation = s.generation;
        readBoard(replyFields.value[5]);
    }
    void process() {
        if (!s.online) {
            authorize(Fields(input));
            return;
        }
        auto type = header->type;
        channel.open(type, input);
        if (type == heartbeat) {
            idleUntil = Clock::now() + 900s;
            return;
        }
        if (s.paused || s.cancelled || s.generation != generation || !boardReady || revision != GetClipboardSequenceNumber()) return;
        sync.receive(type, Fields(input),
                     [this](Type t, Message m) { enqueue(t, std::move(m)); },
                     [this](const Clip& clip) {
                         try {
                             bool applied = paste(s, generation, revision, clip);
                             if (applied) { s.warn(false); s.notify(activity); }
                             return applied;
                         } catch (const std::runtime_error&) {
                             sync.requested.clear();
                             s.warn(true);
                             return false;
                         }
                     });
    }
    bool readSome() {
        int n = recv(socket.fd, input.data() + received, int(input.size() - received), 0);
        if (n < 0 && WSAGetLastError() == WSAEWOULDBLOCK) return false;
        check(n > 0, "设备已断开连接");
        if (received == 0 && !header && s.online) receiveUntil = Clock::now() + 30s;
        received += n;
        if (received == input.size()) {
            if (!header) {
                header = Header::parse(input, !s.online, s.incoming);
                input.resize(header->size);
            } else {
                process();
                header.reset();
                input = string(6, 0);
                receiveUntil = Clock::time_point::max();
            }
            received = 0;
        }
        return true;
    }
    bool writeSome() {
        if (output.empty()) {
            if (pending.empty()) return false;
            auto& [type, message] = pending.front();
            sendingContent = type == content;
            auto data = channel.seal(type, std::move(message));
            data.insert(0, Header::encode(type, data.size()));
            output = std::move(data);
            pending.pop_front();
            sendUntil = Clock::now() + 30s;
        }
        int n = send(socket.fd, output.data() + sent, int(output.size() - sent), 0);
        if (n < 0 && WSAGetLastError() == WSAEWOULDBLOCK) return false;
        check(n > 0, "发送失败，设备已断开");
        sent += n;
        if (sent == output.size()) {
            if (sendingContent) s.notify(activity);
            sendingContent = false;
            output = string{};
            sent = 0;
            sendUntil = Clock::time_point::max();
        }
        return true;
    }
public:
    explicit Connection(Session& session) : s(session), channel(session.incoming) {}
    void run() {
        socket.connectTo(s);
        if (!s.incoming) output = channel.start(s.self, s.name);
        sendUntil = s.incoming ? Clock::time_point::max() : Clock::now() + 10s;
        receiveUntil = Clock::now() + (s.incoming ? 10s : 120s);
        nextBeat = idleUntil = Clock::time_point::max();
        bool boardChanged = false;
        while (!s.cancelled) {
            auto now = Clock::now();
            check(now < sendUntil && now < receiveUntil && now < idleUntil, "等待设备响应超时");
            if (now >= nextBeat) {
                enqueue(heartbeat, {});
                nextBeat = now + 300s;
            }
            if (s.online && (boardChanged || generation != s.generation)) {
                boardChanged = false;
                auto version = s.generation.load();
                auto current = GetClipboardSequenceNumber();
                if (version == generation && boardReady && GetClipboardOwner() == s.owner) {
                    // Some formats are synthesized on CloseClipboard, after
                    // paste() recorded the original revision.
                    if (revision != current) {
                        // Another session may own this write. Invalidate any stale
                        // fetch without relaying a remote clipboard to other peers.
                        sync.changed({});
                        std::erase_if(pending, [](const auto& m) { return m.first != heartbeat; });
                        revision = current;
                    }
                } else if (version != generation || !boardReady || revision != current) {
                    generation = version;
                    readBoard();
                }
            }
            bool progress = writeSome();
            progress = readSome() || progress;
            auto deadline = std::min({nextBeat, sendUntil, receiveUntil, idleUntil});
            auto ms = std::chrono::duration_cast<std::chrono::milliseconds>(deadline - Clock::now()).count();
            HANDLE events[]{s.changed.handle, socket.event.handle};
            auto event = WaitForMultipleObjects(2, events, FALSE, progress || ms < 0 ? 0 : DWORD(ms));
            if (event == WAIT_OBJECT_0) boardChanged = true;
            else if (event == WAIT_OBJECT_0 + 1) {
                WSANETWORKEVENTS net{};
                check(WSAEnumNetworkEvents(socket.fd, socket.event.handle, &net) == 0);
            } else check(event == WAIT_TIMEOUT, "等待网络事件失败");
        }
    }
};
}

void Session::run() {
    auto hr = CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    try {
        check(SUCCEEDED(hr), "无法初始化 Windows 图像组件");
        Connection(*this).run();
    } catch (const std::exception& error) {
        failure = wide(error.what());
    }
    if (SUCCEEDED(hr)) CoUninitialize();
    done = true;
    notify(finished);
}
}
