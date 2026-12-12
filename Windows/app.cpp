#include "windows.hpp"
#include "resource.h"
#include <commctrl.h>
#include <thread>

namespace cb {
namespace {
constexpr UINT trayEvent = WM_APP + 1;
const UINT taskbarCreated = RegisterWindowMessageW(L"TaskbarCreated");

wstring displayName(const Peer& peer) {
    auto value = wide(peer.name);
    std::erase_if(value, [](wchar_t c) {
        return c < 32 || (c >= 127 && c <= 159) || (c >= 0x200b && c <= 0x200f) ||
               (c >= 0x2028 && c <= 0x202e) || (c >= 0x2060 && c <= 0x206f);
    });
    return value.empty() ? L"Mac" : value.substr(0, 48);
}
wstring details(const string& id, const Public& key) {
    auto fp = wide(fingerprint(key));
    return wide(id) + L"\n" + fp.substr(0, 32) + L"\n" + fp.substr(32);
}

class App {
    HWND window{};
    Profile profile;
    std::unique_ptr<Session> session;
    std::thread worker;
    NOTIFYICONDATAW tray{};
    std::atomic<ULONGLONG> lastCopy{GetTickCount64()};
    wstring error;
    bool paused = false, quitting = false, confirming = false, deferredFinish = false;

    void addIcon() {
        tray.cbSize = sizeof(tray);
        tray.hWnd = window;
        tray.uID = APP_ICON;
        tray.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        tray.uCallbackMessage = trayEvent;
        wcscpy_s(tray.szTip, L"ClipBridge");
        if (!tray.hIcon)
            check(SUCCEEDED(LoadIconMetric(GetModuleHandleW(nullptr), MAKEINTRESOURCEW(APP_ICON), LIM_SMALL, &tray.hIcon)));
        check(Shell_NotifyIconW(NIM_ADD, &tray), "无法创建托盘图标");
        tray.uVersion = NOTIFYICON_VERSION_4;
        check(Shell_NotifyIconW(NIM_SETVERSION, &tray), "无法设置托盘交互");
    }
    void update() {
        bool online = session && session->online;
        wstring state = L"等待连接";
        if (session) {
            if (session->cancelled) state = L"正在断开…";
            else if (!online) state = L"正在连接，请在 Mac 上确认配对…";
            else if (!paused && session->clipboardError) state = L"剪贴板忙、转换失败或内容过大，请重新复制";
            else state = paused ? L"已连接 · 同步已暂停" : L"已连接 · 正在同步文本和图片";
        } else if (!error.empty()) state = error;
        SetDlgItemTextW(window, STATUS, state.c_str());
        SetDlgItemTextW(window, ACTION, session ? (online ? L"断开" : L"取消") : (profile.trusted ? L"重新连接" : L"连接"));
        SetDlgItemTextW(window, PAUSE_SYNC, paused ? L"恢复同步" : L"暂停同步");
        auto remote = profile.trusted ? L"已配对  " + displayName(*profile.trusted) + L"\n" + wide(profile.trusted->id)
                                      : L"首次配对时，请在两台设备上核对身份。\n默认端口为 34873。";
        SetDlgItemTextW(window, REMOTE, remote.c_str());
        EnableWindow(GetDlgItem(window, ADDRESS), !session);
        EnableWindow(GetDlgItem(window, ACTION), !session || !session->cancelled);
        EnableWindow(GetDlgItem(window, FORGET), !session && profile.trusted.has_value());
        wcsncpy_s(tray.szTip, (L"ClipBridge · " + state).c_str(), _TRUNCATE);
        Shell_NotifyIconW(NIM_MODIFY, &tray);
    }
    void show() {
        NOTIFYICONIDENTIFIER id{sizeof(id), window, APP_ICON, {}};
        RECT anchor{}, rect{}, pos{};
        if (!IsWindowVisible(window) && SUCCEEDED(Shell_NotifyIconGetRect(&id, &anchor))) {
            GetWindowRect(window, &rect);
            SIZE size{rect.right - rect.left, rect.bottom - rect.top};
            POINT point{(anchor.left + anchor.right) / 2, anchor.top};
            if (CalculatePopupWindowPosition(&point, &size, TPM_CENTERALIGN | TPM_BOTTOMALIGN | TPM_WORKAREA,
                                              &anchor, &pos))
                SetWindowPos(window, nullptr, pos.left, pos.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        ShowWindow(window, SW_SHOWNORMAL);
        SetForegroundWindow(window);
    }
    void toggle() {
        if (session) session->stop();
        else {
            wchar_t address[261]{};
            GetDlgItemTextW(window, ADDRESS, address, 261);
            string value = utf8(address);
            value.erase(0, value.find_first_not_of(" \t"));
            value.erase(value.find_last_not_of(" \t") + 1);
            check(!value.empty(), "请输入 Mac 的主机名或 IP 地址");
            error.clear();
            auto next = std::make_unique<Session>(window, profile, value, lastCopy);
            next->paused = paused;
            worker = std::thread(&Session::run, next.get());
            session = std::move(next);
        }
        update();
    }
    void pairing() {
        if (!session || session->cancelled || confirming || !session->candidateReady.exchange(false)) return;
        confirming = true;
        try {
            const auto& peer = session->candidate;
            check(!profile.trusted || profile.trusted->matches(peer),
                  "设备身份不匹配，已拒绝连接。请核对地址和指纹");
            bool allow = profile.trusted.has_value();
            if (!allow) {
                show();
                auto prompt = L"信任这台 Mac 并开始双向同步？\n\n" + displayName(peer) + L"\n" +
                              wide(session->target) + L"\n\n设备 ID 与 SHA-256 指纹\n" +
                              details(peer.id, peer.key) + L"\n\n请与 Mac 设置中的本机身份核对。";
                allow = MessageBoxW(window, prompt.c_str(), L"ClipBridge · 配对确认",
                                    MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION) == IDYES;
            }
            if (allow && !deferredFinish && !session->cancelled) {
                auto record = peer;
                record.name = utf8(displayName(peer));
                profile.remember(record, session->target);
                session->approved = true;
            }
        } catch (const std::exception& e) { error = wide(e.what()); }
        session->answered.signal();
        confirming = false;
        if (deferredFinish) finish();
    }
    void finish() {
        if (!session) return;
        if (confirming) { deferredFinish = true; return; }
        deferredFinish = false;
        worker.join();
        if (error.empty() && !session->cancelled) error = session->failure;
        session.reset();
        if (quitting) DestroyWindow(window);
        else update();
    }
    void quit() {
        quitting = true;
        if (session) session->stop();
        else DestroyWindow(window);
    }
    void command(int cmd) {
        switch (cmd) {
        case IDOK:
        case ACTION: toggle(); break;
        case PAUSE_SYNC:
            paused = !paused;
            if (session) {
                session->paused = paused;
                ++session->generation;
                session->changed.signal();
            }
            update();
            break;
        case FORGET:
            if (!session && profile.trusted &&
                MessageBoxW(window, L"移除这台 Mac 的配对记录？再次连接时需要重新确认。",
                            L"ClipBridge", MB_YESNO | MB_DEFBUTTON2) == IDYES) {
                profile.forget();
                error.clear();
                SetDlgItemTextW(window, ADDRESS, L"");
                update();
            }
            break;
        case QUIT: quit(); break;
        case IDCANCEL: ShowWindow(window, SW_HIDE); break;
        case PANEL: show(); break;
        }
    }
    void menu() {
        auto popup = CreatePopupMenu();
        AppendMenuW(popup, MF_STRING, PANEL, L"打开 ClipBridge");
        AppendMenuW(popup, MF_STRING, PAUSE_SYNC, paused ? L"恢复同步" : L"暂停同步");
        if (session || profile.trusted) AppendMenuW(popup, MF_STRING, ACTION, session ? L"断开连接" : L"重新连接");
        AppendMenuW(popup, MF_SEPARATOR, 0, nullptr);
        AppendMenuW(popup, MF_STRING, QUIT, L"退出");
        POINT pt;
        GetCursorPos(&pt);
        SetForegroundWindow(window);
        auto action = TrackPopupMenu(popup, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, window, nullptr);
        DestroyMenu(popup);
        PostMessageW(window, WM_NULL, 0, 0);
        command(action);
    }
    INT_PTR handle(UINT msg, WPARAM wp, LPARAM lp) {
        switch (msg) {
        case WM_INITDIALOG:
            profile.load(window);
            if (profile.self.id.empty()) { DestroyWindow(window); return TRUE; }
            addIcon();
            check(AddClipboardFormatListener(window), "无法监听剪贴板变化");
            SendDlgItemMessageW(window, ADDRESS, EM_SETLIMITTEXT, 260, 0);
            SetDlgItemTextW(window, ADDRESS, wide(profile.address).c_str());
            SetDlgItemTextW(window, IDENTITY, details(profile.self.id, profile.self.key).c_str());
            update();
            PostMessageW(window, WM_COMMAND, PANEL, 0);
            return TRUE;
        case WM_CLIPBOARDUPDATE:
            lastCopy = GetTickCount64();
            if (session && session->online && !paused) session->changed.signal();
            return TRUE;
        case WM_COMMAND:
            if (HIWORD(wp) == BN_CLICKED) command(LOWORD(wp));
            return TRUE;
        case trayEvent:
            if (!IsWindowEnabled(window)) return TRUE;
            if (LOWORD(lp) == WM_CONTEXTMENU) menu();
            else if (LOWORD(lp) == NIN_SELECT || LOWORD(lp) == NIN_KEYSELECT) show();
            return TRUE;
        case refresh: update(); return TRUE;
        case authenticate: pairing(); return TRUE;
        case finished: finish(); return TRUE;
        case WM_CLOSE: ShowWindow(window, SW_HIDE); return TRUE;
        case WM_DESTROY:
            RemoveClipboardFormatListener(window);
            Shell_NotifyIconW(NIM_DELETE, &tray);
            if (tray.hIcon) DestroyIcon(tray.hIcon);
            PostQuitMessage(0);
            return TRUE;
        default:
            if (msg == taskbarCreated && tray.hIcon) { addIcon(); update(); return TRUE; }
            return FALSE;
        }
    }
public:
    ~App() {
        if (worker.joinable()) { session->stop(); worker.join(); }
    }
    static INT_PTR CALLBACK dialog(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
        if (msg == WM_INITDIALOG) SetWindowLongPtrW(hwnd, DWLP_USER, lp);
        auto app = reinterpret_cast<App*>(GetWindowLongPtrW(hwnd, DWLP_USER));
        if (!app) return FALSE;
        app->window = hwnd;
        try { return app->handle(msg, wp, lp); }
        catch (const std::exception& e) {
            MessageBoxW(hwnd, wide(e.what()).c_str(), L"ClipBridge", MB_ICONERROR);
            if (msg == WM_INITDIALOG) DestroyWindow(hwnd);
            return TRUE;
        }
    }
};
}
}

int WINAPI wWinMain(HINSTANCE instance, HINSTANCE, PWSTR, int) {
    HANDLE guard = CreateMutexW(nullptr, FALSE, L"Local\\ClipBridge.Native");
    if (!guard || GetLastError() == ERROR_ALREADY_EXISTS) {
        MessageBoxW(nullptr, L"ClipBridge 已在运行，请点击系统托盘图标。", L"ClipBridge", MB_OK);
        return 0;
    }
    WSADATA data{};
    if (sodium_init() < 0 || WSAStartup(MAKEWORD(2, 2), &data) != 0) {
        MessageBoxW(nullptr, L"无法初始化网络或加密组件。", L"ClipBridge", MB_ICONERROR);
        return 1;
    }
    cb::App app;
    HWND window = CreateDialogParamW(instance, MAKEINTRESOURCEW(PANEL), nullptr, cb::App::dialog, LPARAM(&app));
    MSG message;
    while (window && GetMessageW(&message, nullptr, 0, 0) > 0) {
        if (!IsDialogMessageW(window, &message)) {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    WSACleanup();
    CloseHandle(guard);
    return 0;
}
