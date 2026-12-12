#include "discovery.hpp"
#include <mutex>

namespace cb {
namespace {
constexpr auto service = L"_clipbridge._tcp.local";
constexpr auto prefix = L"clipbridge-";
struct BrowseState {
    std::mutex lock;
    uintptr_t generation = 0;
    HWND owner{};
    std::map<string, Nearby> found;
    std::set<string> resolving;
    bool failed = false;
};
// DNS callbacks can outlive cancellation. They never dereference the window's
// C++ object and a new scan invalidates all previous callback generations.
BrowseState& state() {
    static auto shared = new BrowseState;
    return *shared;
}
struct Query {
    uintptr_t generation;
    string id;
    wstring instance;
    DNS_SERVICE_RESOLVE_REQUEST request{};
};

void WINAPI resolved(DWORD status, PVOID context, PDNS_SERVICE_INSTANCE data) {
    std::unique_ptr<Query> query(static_cast<Query*>(context));
    std::unique_ptr<DNS_SERVICE_INSTANCE, decltype(&DnsServiceFreeInstance)> result(data, DnsServiceFreeInstance);
    auto& s = state();
    std::lock_guard guard(s.lock);
    if (query->generation != s.generation || !s.resolving.erase(query->id) || status || !data) return;
    try {
        Nearby peer{query->id, "未知设备", {}};
        for (DWORD i = 0; i < data->dwPropertyCount; ++i) {
            if (!data->keys[i] || !data->values[i]) continue;
            if (!_wcsicmp(data->keys[i], L"node_id") && utf8(data->values[i]) != peer.id) return;
            if (!_wcsicmp(data->keys[i], L"device_name")) peer.name = utf8(data->values[i]);
        }
        wchar_t address[INET_ADDRSTRLEN];
        if (data->ip4Address && InetNtopW(AF_INET, data->ip4Address, address, INET_ADDRSTRLEN))
            peer.address = utf8(address);
        else if (data->pszHostName) peer.address = utf8(data->pszHostName);
        if (peer.address.empty() || !data->wPort) return;
        if (data->wPort != 34873) peer.address += ":" + std::to_string(data->wPort);
        s.found[peer.id] = peer;
        PostMessageW(s.owner, discoveryChanged, 0, 0);
    } catch (...) { /* Ignore malformed network advertisements. */ }
}

void WINAPI browsed(DWORD status, PVOID context, PDNS_RECORD records) {
    auto& s = state();
    auto generation = reinterpret_cast<uintptr_t>(context);
    try {
        if (!status) for (auto r = records; r; r = r->pNext) {
            if (r->wType != DNS_TYPE_PTR || !r->Data.PTR.pNameHost) continue;
            wstring name(r->Data.PTR.pNameHost);
            if (!name.starts_with(prefix) || name.size() < 48 || name[47] != L'.') continue;
            auto id = utf8(name.substr(11, 36));
            if (!validId(id)) continue;
            {
                std::lock_guard guard(s.lock);
                if (generation != s.generation) break;
                if (!r->dwTtl) {
                    s.resolving.erase(id);
                    if (s.found.erase(id)) PostMessageW(s.owner, discoveryChanged, 0, 0);
                    continue;
                }
                if (s.found.size() + s.resolving.size() >= 256 || !s.resolving.insert(id).second) continue;
            }
            auto q = new Query{generation, id, name};
            q->request.Version = DNS_QUERY_REQUEST_VERSION1;
            q->request.InterfaceIndex = 0;
            q->request.QueryName = q->instance.data();
            q->request.pResolveCompletionCallback = resolved;
            q->request.pQueryContext = q;
            auto result = DnsServiceResolve(&q->request, nullptr);
            if (result != DNS_REQUEST_PENDING) resolved(result, q, nullptr);
        }
    } catch (...) {}
    if (records) DnsRecordListFree(records, DnsFreeRecordList);
}

void WINAPI registered(DWORD status, PVOID context, PDNS_SERVICE_INSTANCE instance) {
    if (instance) DnsServiceFreeInstance(instance);
    if (!status || !context) return;
    auto& s = state();
    std::lock_guard guard(s.lock);
    if (s.owner && s.owner == context) {
        s.failed = true;
        PostMessageW(s.owner, discoveryChanged, 0, 0);
    }
}
}

void Discovery::withdraw() {
    if (!registration.pServiceInstance) return;
    registration.pQueryContext = nullptr;
    DnsServiceDeRegister(&registration, nullptr);
    DnsServiceFreeInstance(registration.pServiceInstance);
    registration = {};
}
void Discovery::advertise(const Profile& profile) {
    withdraw();
    wchar_t hostname[256];
    DWORD length = 256;
    check(GetComputerNameExW(ComputerNameDnsHostname, hostname, &length), "无法读取本机网络名称");
    auto host = wstring(hostname) + L".local";
    auto id = wide(profile.self.id), name = wide(profile.name);
    auto label = prefix + id + L"." + service;
    PCWSTR keys[]{L"node_id", L"device_name", L"protocol_version", L"capabilities_bits"};
    PCWSTR values[]{id.c_str(), name.c_str(), L"1", L"0"};
    registration.Version = DNS_QUERY_REQUEST_VERSION1;
    registration.pServiceInstance = DnsServiceConstructInstance(label.c_str(), host.c_str(), nullptr,
                                                               nullptr, 34873, 0, 0, 4, keys, values);
    registration.pRegisterCompletionCallback = registered;
    registration.pQueryContext = state().owner;
    check(registration.pServiceInstance, "无法创建本机广播");
    if (DnsServiceRegister(&registration, nullptr) != DNS_REQUEST_PENDING) {
        DnsServiceFreeInstance(registration.pServiceInstance);
        registration = {};
        throw std::runtime_error("无法广播本机，请使用手动连接");
    }
}
void Discovery::browse(HWND owner) {
    auto& s = state();
    {
        std::lock_guard guard(s.lock);
        ++s.generation;
        s.owner = owner;
        s.found.clear();
        s.resolving.clear();
    }
    if (scanning) DnsServiceBrowseCancel(&browseHandle);
    browseHandle = {};
    browseRequest.Version = DNS_QUERY_REQUEST_VERSION1;
    browseRequest.QueryName = service;
    browseRequest.pBrowseCallback = browsed;
    browseRequest.pQueryContext = reinterpret_cast<void*>(s.generation);
    scanning = DnsServiceBrowse(&browseRequest, &browseHandle) == DNS_REQUEST_PENDING;
    check(scanning, "无法扫描附近设备，请使用手动连接");
}
std::map<string, Nearby> Discovery::results() {
    auto& s = state();
    std::lock_guard guard(s.lock);
    check(!std::exchange(s.failed, false), "本机广播失败，请使用手动连接");
    return s.found;
}
Discovery::~Discovery() {
    auto& s = state();
    {
        std::lock_guard guard(s.lock);
        ++s.generation;
        s.owner = nullptr;
    }
    if (scanning) DnsServiceBrowseCancel(&browseHandle);
    withdraw();
}
}
