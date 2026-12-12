#pragma once
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <objbase.h>
#include <shellapi.h>
#include <wincrypt.h>
#include <atomic>
#include <memory>
#include "clip.hpp"

namespace cb {
using std::wstring;
inline wstring wide(string_view s) {
    if (s.empty()) return {};
    int n = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, s.data(), int(s.size()), nullptr, 0);
    check(n > 0, "无效 UTF-8 文本");
    wstring out(n, 0);
    check(MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, s.data(), int(s.size()), out.data(), n) == n);
    return out;
}
inline string utf8(std::wstring_view s) {
    if (s.empty()) return {};
    int n = WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, s.data(), int(s.size()), nullptr, 0, nullptr, nullptr);
    check(n > 0, "无效 Unicode 文本");
    string out(n, 0);
    check(WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, s.data(), int(s.size()), out.data(), n, nullptr, nullptr) == n);
    return out;
}

struct Event {
    HANDLE handle = CreateEventW(nullptr, FALSE, FALSE, nullptr);
    Event() { check(handle, "无法创建 Windows 事件"); }
    Event(const Event&) = delete;
    ~Event() { CloseHandle(handle); }
    void signal() { SetEvent(handle); }
};

struct Profile {
    Identity self;
    string name;
    std::optional<Peer> trusted;
    string address;
    void load(HWND owner);
    void remember(const Peer& peer, const string& target);
    void forget();
};

constexpr UINT refresh = WM_APP + 2, authenticate = WM_APP + 3, finished = WM_APP + 4;
struct Session {
    HWND owner;
    Profile& profile;
    string target;
    Event changed, answered;
    std::atomic<bool> cancelled{false}, paused{false}, approved{false};
    std::atomic<bool> online{false}, candidateReady{false}, clipboardError{false};
    std::atomic<ULONGLONG>& lastCopy;
    std::atomic<unsigned> generation{0};
    Peer candidate;
    wstring failure;
    Session(HWND window, Profile& saved, string address, std::atomic<ULONGLONG>& when)
        : owner(window), profile(saved), target(std::move(address)), lastCopy(when) {}
    void run();
    void warn(bool failed) {
        if (clipboardError.exchange(failed) != failed) PostMessageW(owner, refresh, 0, 0);
    }
    void stop() { cancelled = true; changed.signal(); answered.signal(); }
};
std::optional<Clip> snapshot(HWND owner, DWORD& revision, ULONGLONG lastCopy);
bool paste(Session& session, unsigned generation, DWORD& revision, const Clip& clip);
}
