#pragma once
#include "protocol.hpp"
#include <map>
#include <set>

namespace cb {
struct Device {
    Peer peer;
    string address;
    bool automatic = true, syncing = true;
};
using Devices = std::map<string, Device>;

inline Device decodeDevice(string_view data) {
    Fields f(data);
    check(validId(f.value[1]) && f.value[2].size() <= 512 && f.value[4].size() <= 1024 &&
          f.number[5] <= 1 && f.number[6] <= 1, "配对记录已损坏");
    return {{string(f.value[1]), string(f.value[2]), unhex<32>(f.value[3])},
            string(f.value[4]), !f.number[5], !f.number[6]};
}

// Commit the whole bounded list in one registry value. Keep an explicit
// empty list after removing the last device so legacy trust cannot reappear.
inline string encodeDevices(const Devices& devices) {
    check(devices.size() <= 256, "已达到设备数量上限");
    string out = "CBP1";
    for (auto& [id, device] : devices) {
        Message m;
        m.add(1, id); m.add(2, device.peer.name); m.add(3, hex(device.peer.key));
        m.add(4, device.address); m.add(5, !device.automatic); m.add(6, !device.syncing);
        check(m.data.size() <= 2048);
        out += char(m.data.size() >> 8);
        out += char(m.data.size());
        out += m.data;
    }
    return out;
}
inline Devices decodeDevices(string_view data, string_view legacy = {}) {
    Devices devices;
    if (data.empty()) {
        if (!legacy.empty()) {
            auto d = decodeDevice(legacy);
            devices.emplace(d.peer.id, d);
        }
        return devices;
    }
    check(data.starts_with("CBP1"), "无法识别设备列表版本");
    data.remove_prefix(4);
    while (!data.empty()) {
        check(data.size() >= 2 && devices.size() < 256);
        size_t n = size_t(Byte(data[0])) * 256 + Byte(data[1]);
        data.remove_prefix(2);
        check(n <= 2048 && n <= data.size());
        auto d = decodeDevice(data.substr(0, n));
        check(devices.emplace(d.peer.id, d).second, "设备记录重复");
        data.remove_prefix(n);
    }
    return devices;
}

struct Policy {
    std::set<string> disconnected, rejectedHosts;
    bool shouldDial(const Device& d) const {
        return d.automatic && !disconnected.contains(d.peer.id);
    }
    bool permits(const string& id, const string& host, bool trusted, bool manual) const {
        return manual || (!disconnected.contains(id) && (trusted || !rejectedHosts.contains(host)));
    }
    // Both endpoints keep the stream opened by the lexically smaller UUID.
    static bool replaceDial(const string& local, const string& peer, bool incoming,
                            bool otherIncoming, bool established) {
        return !established && incoming != otherIncoming && incoming == (local > peer);
    }
};
}
