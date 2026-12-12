#pragma once
#include "discovery.hpp"

namespace cb {
constexpr UINT_PTR retryTimer = 174;
wstring displayName(string_view text);
struct Bridge {
    HWND owner{};
    Profile profile;
    Policy policy;
    Discovery discovery;
    std::map<string, Nearby> nearby;
    std::map<unsigned, std::unique_ptr<Session>> links;
    std::map<string, ULONGLONG> updates;
    std::map<string, wstring> errors;
    wstring error;
    bool ready = false;

    ~Bridge();
    void start(bool create);
    void scan();
    void dial(string id, bool manual = true, string target = {});
    void disconnect(const string& id);
    void reconnect(const string& id);
    void remove(const string& id);
    void edit(const string& id, bool automatic, bool syncing);
    void pause(bool paused);
    void respond(unsigned ticket, bool approve);
    void handle(UINT event, WPARAM token);
    Session* find(const string& id, unsigned except = 0) const;
    Session* request() const;
    Session* adding() const;
private:
    SOCKET listener = INVALID_SOCKET;
    std::atomic<ULONGLONG> lastCopy{GetTickCount64()};
    unsigned nextTicket = 0;
    std::map<string, ULONGLONG> retries;
    void openListener();
    void acceptOne();
    void spawn(string address, string id, bool manual, SOCKET accepted = INVALID_SOCKET);
    void authorize(Session& link);
    void finish(unsigned ticket);
    void applyPause();
    void retry();
};
}
