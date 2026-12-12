#include "windows.hpp"
#include <dpapi.h>
#include <algorithm>

namespace cb {
namespace {
constexpr auto path = L"Software\\ClipBridge Native";

string read(const wchar_t* name) {
    DWORD size = 0;
    auto status = RegGetValueW(HKEY_CURRENT_USER, path, name, RRF_RT_REG_BINARY, nullptr, nullptr, &size);
    if (status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND) return {};
    check(status == ERROR_SUCCESS && size && size <= 1024 * 1024, "无法读取本机配置");
    string data(size, 0);
    check(RegGetValueW(HKEY_CURRENT_USER, path, name, RRF_RT_REG_BINARY, nullptr, data.data(), &size) == ERROR_SUCCESS
          && size == data.size(), "读取配置失败");
    return data;
}
void write(const wchar_t* name, const string& data) {
    check(RegSetKeyValueW(HKEY_CURRENT_USER, path, name, REG_BINARY, data.data(), DWORD(data.size())) == ERROR_SUCCESS,
          "无法保存本机配置");
}

struct Protected {
    DATA_BLOB blob{};
    ~Protected() {
        if (blob.pbData) {
            SecureZeroMemory(blob.pbData, blob.cbData);
            LocalFree(blob.pbData);
        }
    }
};
}

bool Profile::load(bool create) {
    wchar_t host[MAX_COMPUTERNAME_LENGTH + 1];
    DWORD size = MAX_COMPUTERNAME_LENGTH + 1;
    name = GetComputerNameW(host, &size) ? utf8(host) : "Windows";
    auto saved = read(L"Identity");
    auto label = read(L"Name");
    if (!label.empty()) name = label;
    paused = read(L"Paused") == "1";
    auto records = read(L"Peers");
    devices = decodeDevices(records, records.empty() ? read(L"Peer") : string{});
    if (saved.empty()) {
        check(devices.empty(), "本机身份丢失，已停止连接");
        if (!create) return false;
        GUID guid;
        wchar_t id[40];
        check(SUCCEEDED(CoCreateGuid(&guid)) && StringFromGUID2(guid, id, 40) == 39);
        self.id = utf8(std::wstring_view(id + 1, 36));
        std::transform(self.id.begin(), self.id.end(), self.id.begin(), [](char c) { return char(tolower(c)); });
        Secret<32> seed;
        randombytes_buf(seed.data.data(), 32);
        self.load(seed.data.data());
        DATA_BLOB input{32, seed.data.data()};
        Protected sealed;
        check(CryptProtectData(&input, L"ClipBridge", nullptr, nullptr, nullptr, CRYPTPROTECT_UI_FORBIDDEN, &sealed.blob),
              "无法保护本机身份");
        write(L"Identity", self.id + string(reinterpret_cast<char*>(sealed.blob.pbData), sealed.blob.cbData));
    } else {
        self.id = saved.substr(0, 36);
        check(saved.size() > 36 && validId(self.id), "本机身份记录已损坏");
        DATA_BLOB input{DWORD(saved.size() - 36), writable(saved) + 36};
        Protected decoded;
        check(CryptUnprotectData(&input, nullptr, nullptr, nullptr, nullptr, CRYPTPROTECT_UI_FORBIDDEN, &decoded.blob)
              && decoded.blob.cbData == 32, "无法加载本机身份，已停止连接");
        self.load(decoded.blob.pbData);
    }
    return true;
}

void Profile::save(Devices next) {
    write(L"Peers", encodeDevices(next));
    devices = std::move(next);
    RegDeleteKeyValueW(HKEY_CURRENT_USER, path, L"Peer");
}
void Profile::rename(const string& next) {
    check(!next.empty() && next.size() <= 240, "请输入设备名称");
    write(L"Name", next);
    name = next;
}
void Profile::pause(bool next) {
    write(L"Paused", next ? "1" : "0");
    paused = next;
}

constexpr auto startup = L"Software\\Microsoft\\Windows\\CurrentVersion\\Run";
constexpr auto entry = L"ClipBridge Native";
bool Profile::atLogin() {
    DWORD size = 0;
    return RegGetValueW(HKEY_CURRENT_USER, startup, entry, RRF_RT_REG_SZ, nullptr, nullptr, &size) == ERROR_SUCCESS;
}
void Profile::atLogin(bool enabled) {
    if (!enabled) {
        auto result = RegDeleteKeyValueW(HKEY_CURRENT_USER, startup, entry);
        check(result == ERROR_SUCCESS || result == ERROR_FILE_NOT_FOUND, "无法移除登录项");
        return;
    }
    wchar_t exe[32768];
    auto n = GetModuleFileNameW(nullptr, exe, 32768);
    check(n && n < 32768);
    auto command = L'"' + wstring(exe) + L'"';
    check(RegSetKeyValueW(HKEY_CURRENT_USER, startup, entry, REG_SZ, command.c_str(),
                           DWORD((command.size() + 1) * sizeof(wchar_t))) == ERROR_SUCCESS, "无法保存登录项");
}
}
