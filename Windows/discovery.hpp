#pragma once
#include "windows.hpp"
#include <windns.h>

namespace cb {
struct Nearby {
    string id, name, address;
};
class Discovery {
    DNS_SERVICE_CANCEL browseHandle{};
    DNS_SERVICE_BROWSE_REQUEST browseRequest{};
    DNS_SERVICE_REGISTER_REQUEST registration{};
    bool scanning = false;
    void withdraw();
public:
    void advertise(const Profile& profile);
    void browse(HWND owner);
    std::map<string, Nearby> results();
    ~Discovery();
};
}
