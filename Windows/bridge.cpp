#include "bridge.hpp"
#include <algorithm>

namespace cb {
wstring displayName(string_view text) {
    auto value = wide(text);
    std::erase_if(value, [](wchar_t c) {
        return c < 32 || (c >= 127 && c <= 159) || (c >= 0x200b && c <= 0x200f) ||
               (c >= 0x2028 && c <= 0x202e) || (c >= 0x2060 && c <= 0x206f);
    });
    if (value.size() > 60) {
        value.resize(60);
        if (IS_HIGH_SURROGATE(value.back())) value.pop_back();
    }
    return value.empty() ? L"未知设备" : value;
}
Bridge::~Bridge() {
    if (owner) {
        KillTimer(owner, retryTimer);
        RemoveClipboardFormatListener(owner);
    }
    if (listener != INVALID_SOCKET) closesocket(listener);
    for (auto& [_, s] : links) s->stop();
    links.clear();
}
void Bridge::openListener() {
    listener = socket(AF_INET6, SOCK_STREAM, IPPROTO_TCP);
    check(listener != INVALID_SOCKET, "无法创建网络监听器");
    DWORD dual = 0;
    BOOL exclusive = TRUE;
    sockaddr_in6 local{};
    local.sin6_family = AF_INET6;
    local.sin6_port = htons(34873);
    if (setsockopt(listener, IPPROTO_IPV6, IPV6_V6ONLY, reinterpret_cast<char*>(&dual), sizeof(dual)) ||
        setsockopt(listener, SOL_SOCKET, SO_EXCLUSIVEADDRUSE, reinterpret_cast<char*>(&exclusive), sizeof(exclusive)) ||
        bind(listener, reinterpret_cast<sockaddr*>(&local), sizeof(local)) ||
        listen(listener, SOMAXCONN) || WSAAsyncSelect(listener, owner, acceptPeer, FD_ACCEPT)) {
        closesocket(std::exchange(listener, INVALID_SOCKET));
        throw std::runtime_error("无法监听 TCP 34873，请先退出旧版 ClipBridge");
    }
}
void Bridge::start(bool create) {
    if (ready || !profile.load(create)) return;
    openListener();
    if (!AddClipboardFormatListener(owner)) {
        closesocket(std::exchange(listener, INVALID_SOCKET));
        throw std::runtime_error("无法监听剪贴板");
    }
    ready = true;
    error.clear();
    try { scan(); } catch (const std::exception& e) { error = wide(e.what()); }
    try { discovery.advertise(profile); } catch (const std::exception& e) { error = wide(e.what()); }
    for (auto& [id, d] : profile.devices)
        if (policy.shouldDial(d) && !d.address.empty()) dial(id, false);
}
void Bridge::scan() {
    nearby.clear();
    discovery.browse(owner);
}
void Bridge::acceptOne() {
    sockaddr_in6 remote{};
    int size = sizeof(remote);
    SOCKET fd = accept(listener, reinterpret_cast<sockaddr*>(&remote), &size);
    if (fd == INVALID_SOCKET) return;
    // Accepted sockets inherit WSAAsyncSelect. The worker uses an event instead.
    WSAAsyncSelect(fd, owner, 0, 0);
    wchar_t host[NI_MAXHOST];
    if (links.size() >= 32 || GetNameInfoW(reinterpret_cast<sockaddr*>(&remote), size,
        host, NI_MAXHOST, nullptr, 0, NI_NUMERICHOST)) {
        closesocket(fd);
        return;
    }
    string address = utf8(host);
    if (address.starts_with("::ffff:")) address.erase(0, 7);
    spawn(address, {}, false, fd);
}
Session* Bridge::find(const string& id, unsigned except) const {
    for (auto& [token, link] : links)
        if (token != except && !link->cancelled && link->peerID == id) return link.get();
    return nullptr;
}
Session* Bridge::request() const {
    for (auto& [_, link] : links) if (link->pending && !link->cancelled) return link.get();
    return nullptr;
}
Session* Bridge::adding() const {
    for (auto& [_, link] : links)
        if (link->manual && !link->cancelled && !link->online &&
            !profile.devices.contains(link->peerID)) return link.get();
    return nullptr;
}
void Bridge::spawn(string address, string id, bool manual, SOCKET accepted) {
    auto token = ++nextTicket;
    auto link = std::make_unique<Session>(owner, profile, address, lastCopy, token, manual, accepted, id);
    link->paused = true;
    link->worker = std::thread(&Session::run, link.get());
    links.emplace(token, std::move(link));
}
void Bridge::dial(string id, bool manual, string target) {
    check(ready && links.size() < 32, "服务未启动或连接数已满");
    if (!id.empty()) {
        if (find(id)) return;
        if (nearby.contains(id)) target = nearby.at(id).address;
        else if (profile.devices.contains(id)) target = profile.devices.at(id).address;
    }
    if (target.empty() && !manual) return;
    check(!target.empty(), "未发现此设备，请输入地址");
    if (manual) policy.disconnected.erase(id);
    retries.erase(id);
    errors.erase(id);
    spawn(target, id, manual);
}
void Bridge::authorize(Session& link) {
    if (!link.candidateReady.exchange(false) || link.cancelled) return;
    try {
        auto& peer = link.candidate;
        check(link.peerID.empty() || link.peerID == peer.id, "连接返回的设备 ID 不匹配");
        peer.name = utf8(displayName(peer.name));
        auto known = profile.devices.find(peer.id);
        bool trusted = known != profile.devices.end() && known->second.peer.matches(peer);
        auto& id = peer.id;
        check(policy.permits(id, link.target, trusted, link.manual), "已断开，请手动连接");
        if (auto other = find(id, link.ticket)) {
            check(Policy::replaceDial(profile.self.id, id, link.incoming, other->incoming,
                                      other->online || other->approved), "设备已经连接或正在连接");
            other->stop();
        }
        link.peerID = id;
        if (link.manual) policy.disconnected.erase(id);
        link.pending = true;
        if (trusted) respond(link.ticket, true);
        else for (auto& [token, other] : links) {
            if (token != link.ticket && other->pending && other->target == link.target && !other->cancelled)
                throw std::runtime_error("此地址已有配对请求");
        }
    } catch (...) {
        link.stop();
        if (link.manual || link.pending) throw;
    }
}
void Bridge::respond(unsigned token, bool approve) {
    if (!links.contains(token)) return;
    auto& link = *links.at(token);
    if (!link.pending || link.cancelled || link.done) return;
    auto& id = link.peerID;
    if (approve) {
        auto next = profile.devices;
        auto& d = next[id];
        auto address = link.incoming && !d.address.empty() ? d.address : link.target;
        bool changed = !d.peer.matches(link.candidate) || d.peer.name != link.candidate.name || d.address != address;
        d.peer = link.candidate;
        d.address = address;
        bool paused = profile.paused || !d.syncing;
        if (changed) profile.save(std::move(next));
        retries.erase(id);
        errors.erase(id);
        link.pause(paused);
        link.approved = true;
    } else {
        policy.rejectedHosts.insert(link.target);
    }
    link.pending = false;
    link.answered.signal();
}
void Bridge::disconnect(const string& id) {
    policy.disconnected.insert(id);
    retries.erase(id);
    errors.erase(id);
    for (auto& [_, link] : links) if (link->peerID == id) link->stop();
}
void Bridge::reconnect(const string& id) {
    if (auto link = find(id)) {
        link->stop();
        retries[id] = GetTickCount64() + 400;
        SetTimer(owner, retryTimer, 500, nullptr);
    } else dial(id);
}
void Bridge::remove(const string& id) {
    auto next = profile.devices;
    next.erase(id);
    profile.save(std::move(next));
    disconnect(id);
    updates.erase(id);
}
void Bridge::applyPause() {
    for (auto& [_, link] : links) {
        auto record = profile.devices.find(link->peerID);
        link->pause(profile.paused || record == profile.devices.end() || !record->second.syncing);
    }
}
void Bridge::pause(bool value) {
    profile.pause(value);
    applyPause();
}
void Bridge::edit(const string& id, bool automatic, bool syncing) {
    auto next = profile.devices;
    bool enable = automatic && !next.at(id).automatic;
    next.at(id).automatic = automatic;
    next.at(id).syncing = syncing;
    profile.save(std::move(next));
    applyPause();
    if (!automatic) retries.erase(id);
    else if (enable && policy.shouldDial(profile.devices.at(id))) dial(id, false);
}
void Bridge::finish(unsigned token) {
    auto link = std::move(links.at(token));
    links.erase(token);
    link->worker.join();
    auto& id = link->peerID;
    if (link->cancelled || (!id.empty() && find(id))) return;
    if (link->manual || link->online) {
        if (!profile.devices.contains(id)) error = link->failure;
        else errors[id] = link->failure;
    }
    if (link->online && profile.devices.contains(id) && policy.shouldDial(profile.devices.at(id))) {
        retries[id] = GetTickCount64() + 3000;
        SetTimer(owner, retryTimer, 500, nullptr);
    }
}
void Bridge::retry() {
    auto now = GetTickCount64();
    for (auto i = retries.begin(); i != retries.end();) {
        if (i->second > now) { ++i; continue; }
        auto id = i->first;
        i = retries.erase(i);
        if (profile.devices.contains(id) && !policy.disconnected.contains(id)) dial(id, false);
    }
    if (retries.empty()) KillTimer(owner, retryTimer);
}
void Bridge::handle(UINT event, WPARAM token) {
    if (event == WM_CLIPBOARDUPDATE) {
        lastCopy = GetTickCount64();
        for (auto& [_, link] : links)
            if (link->online && !link->paused) link->changed.signal();
    } else if (event == acceptPeer && token == listener) acceptOne();
    else if (event == WM_TIMER && token == retryTimer) retry();
    else if (event == discoveryChanged) {
        auto previous = std::move(nearby);
        nearby = discovery.results();
        nearby.erase(profile.self.id);
        for (auto& [id, n] : nearby)
            if (profile.devices.contains(id) && policy.shouldDial(profile.devices.at(id)) &&
                (!previous.contains(id) || previous.at(id).address != n.address)) dial(id, false);
    } else if (links.contains(unsigned(token))) {
        auto& link = *links.at(unsigned(token));
        if (event == authenticate) authorize(link);
        else if (event == finished && link.done) finish(unsigned(token));
        else if (event == activity && !link.cancelled && profile.devices.contains(link.peerID))
            updates[link.peerID] = GetTickCount64();
    }
}
}
