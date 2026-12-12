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
    check(status == ERROR_SUCCESS && size && size < 16384, "无法读取本机配置");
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

void Profile::load(HWND owner) {
    wchar_t host[MAX_COMPUTERNAME_LENGTH + 1];
    DWORD size = MAX_COMPUTERNAME_LENGTH + 1;
    name = GetComputerNameW(host, &size) ? utf8(host) : "Windows";
    auto saved = read(L"Identity");
    auto known = read(L"Peer");
    if (!known.empty()) {
        Fields fields(known);
        check(validId(fields.value[1]) && !fields.value[4].empty() && fields.value[4].size() <= 1024,
              "配对记录已损坏");
        trusted = Peer{string(fields.value[1]), string(fields.value[2]), unhex<32>(fields.value[3])};
        address = fields.value[4];
    }
    if (saved.empty()) {
        check(!trusted, "本机身份丢失，已停止连接");
        if (MessageBoxW(owner, L"创建此电脑的 ClipBridge 身份？\n\n身份由当前 Windows 用户保管。"
                              L"首次连接需要在两台设备上分别确认，确认前不会读取剪贴板。",
                        L"ClipBridge", MB_OKCANCEL | MB_ICONINFORMATION) != IDOK) return;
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
}

void Profile::remember(const Peer& peer, const string& target) {
    check(!trusted || trusted->matches(peer), "设备身份发生变化，已拒绝连接。请先核对指纹并移除旧配对");
    Message m;
    m.add(1, peer.id); m.add(2, peer.name); m.add(3, hex(peer.key)); m.add(4, target);
    write(L"Peer", m.data);
    trusted = peer;
    address = target;
}
void Profile::forget() {
    check(RegDeleteKeyValueW(HKEY_CURRENT_USER, path, L"Peer") == ERROR_SUCCESS, "无法删除配对记录");
    trusted.reset();
    address.clear();
}
}
