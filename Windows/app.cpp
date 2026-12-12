#include "bridge.hpp"
#include <commctrl.h>
#include <dwmapi.h>
#pragma comment(lib, "dwmapi.lib")
#ifndef MICROSOFT_WINDOWSAPPSDK_AUTOINITIALIZE_BOOTSTRAP
#include <appmodel.h>
#include <WindowsAppSDK-VersionInfo.h>
#pragma comment(lib, "onecoreuap.lib")
#endif
// WinUser.h defines GetCurrentTime as a macro that collides with XAML animation APIs.
#undef GetCurrentTime
#include <winrt/Windows.UI.h>
#include <winrt/Windows.Foundation.h>
#include <winrt/Windows.Foundation.Collections.h>
#include <winrt/Windows.UI.ViewManagement.h>
#include <winrt/Windows.UI.Xaml.Interop.h>
#include <winrt/Microsoft.UI.Dispatching.h>
#include <winrt/Microsoft.UI.Windowing.h>
#include <winrt/Microsoft.UI.Xaml.h>
#include <winrt/Microsoft.UI.Xaml.Controls.h>
#include <winrt/Microsoft.UI.Xaml.Controls.Primitives.h>
#include <winrt/Microsoft.UI.Xaml.Markup.h>
#include <winrt/Microsoft.UI.Xaml.Media.h>
#include <winrt/Microsoft.UI.Xaml.Media.Animation.h>
#include <winrt/Microsoft.UI.Xaml.XamlTypeInfo.h>
#include <microsoft.ui.xaml.window.h>
#include "resource.h"

namespace cb {
namespace x = winrt::Microsoft::UI::Xaml;
namespace ui = x::Controls;
namespace animation = x::Media::Animation;
namespace windowing = winrt::Microsoft::UI::Windowing;
using winrt::hstring;
constexpr UINT trayEvent = WM_APP + 1;
constexpr UINT_PTR clockTimer = 175;

static x::FrameworkElement view(int resource) {
    auto module = GetModuleHandleW(nullptr);
    auto file = FindResourceW(module, MAKEINTRESOURCEW(resource), RT_RCDATA);
    check(file != nullptr, "无法找到界面资源");
    auto data = static_cast<const char*>(LockResource(LoadResource(module, file)));
    check(data);
    return x::Markup::XamlReader::Load(wide({data, SizeofResource(module, file)})).as<x::FrameworkElement>();
}
static wstring details(const string& id, const Public& key) {
    auto print = wide(fingerprint(key));
    return L"设备 ID\n" + wide(id) + L"\n\nSHA-256\n" + print.substr(0, 32) + L"\n" + print.substr(32);
}
static wstring relative(ULONGLONG stamp) {
    auto minutes = (GetTickCount64() - stamp) / 60000;
    if (!minutes) return L"刚刚";
    if (minutes < 60) return std::to_wstring(minutes) + L" 分钟前";
    if (minutes < 1440) return std::to_wstring(minutes / 60) + L" 小时前";
    return std::to_wstring(minutes / 1440) + L" 天前";
}
static wstring trimmed(wstring value) {
    value.erase(0, value.find_first_not_of(L" \t\r\n"));
    value.erase(value.find_last_not_of(L" \t\r\n") + 1);
    return value;
}

struct App : x::ApplicationT<App, x::Markup::IXamlMetadataProvider> {
    x::Markup::IXamlMetadataProvider metadata{x::XamlTypeInfo::XamlControlsXamlMetaDataProvider{}};
    x::Markup::IXamlType GetXamlType(auto const& type) { return metadata.GetXamlType(type); }
    auto GetXmlnsDefinitions() { return metadata.GetXmlnsDefinitions(); }

    x::Window window{nullptr};
    ui::ScrollViewer scroll{nullptr};
    x::FrameworkElement page{nullptr};
    HWND hwnd{};
    NOTIFYICONDATAW icon{};
    UINT taskbarCreated = RegisterWindowMessageW(L"TaskbarCreated");
    Bridge bridge;
    int screen = HOME;
    string selected;
    unsigned pending = 0;
    bool visible = false, removing = false, waiting = false;
    wstring input, nameDraft;
    std::map<string, ui::TextBlock> timestamps;

    void OnLaunched(x::LaunchActivatedEventArgs const&) {
        Resources().MergedDictionaries().Append(ui::XamlControlsResources{});
        window = x::Window();
        window.Title(L"ClipBridge");
        winrt::check_hresult(window.as<IWindowNative>()->get_WindowHandle(&hwnd));
        bridge.owner = hwnd;
        auto appWindow = window.AppWindow();
        auto presenter = appWindow.Presenter().as<windowing::OverlappedPresenter>();
        presenter.IsResizable(false);
        presenter.IsMaximizable(false);
        presenter.IsMinimizable(false);
        presenter.SetBorderAndTitleBar(false, false);
        // The presenter can leave a dialog frame around the acrylic client area.
        auto style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        SetWindowLongPtrW(hwnd, GWL_STYLE, style & ~(WS_CAPTION | WS_THICKFRAME | WS_SYSMENU));
        SetWindowPos(hwnd, nullptr, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        const COLORREF border = DWMWA_COLOR_NONE;
        DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &border, sizeof(border));
        appWindow.IsShownInSwitchers(false);
        window.SystemBackdrop(x::Media::DesktopAcrylicBackdrop{});
        check(SetWindowSubclass(hwnd, subclass, 1, reinterpret_cast<DWORD_PTR>(this)));
        addIcon();
        guarded([&] { bridge.start(false); });
        if (!bridge.ready || !bridge.error.empty()) show();
        else updateIcon();
    }

    void guarded(auto action) {
        try { action(); }
        catch (const winrt::hresult_error& e) { bridge.error = e.message().c_str(); }
        catch (const std::exception& e) { bridge.error = wide(e.what()); }
    }
    void addIcon() {
        icon.cbSize = sizeof(icon);
        icon.hWnd = hwnd;
        icon.uID = APP_ICON;
        icon.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        icon.uCallbackMessage = trayEvent;
        wcscpy_s(icon.szTip, L"ClipBridge");
        if (!icon.hIcon)
            winrt::check_hresult(LoadIconMetric(GetModuleHandleW(nullptr), MAKEINTRESOURCEW(APP_ICON), LIM_SMALL, &icon.hIcon));
        check(Shell_NotifyIconW(NIM_ADD, &icon), "无法显示系统托盘图标");
        icon.uVersion = NOTIFYICON_VERSION_4;
        check(Shell_NotifyIconW(NIM_SETVERSION, &icon));
    }
    wstring status() const {
        if (!bridge.ready) return L"服务未启动";
        if (bridge.profile.paused) return L"已暂停同步";
        unsigned online = 0, syncing = 0;
        for (auto& [_, link] : bridge.links) if (link->online && !link->cancelled) {
            ++online;
            if (!link->paused) ++syncing;
        }
        if (syncing) return L"正在与 " + std::to_wstring(syncing) + L" 台设备同步";
        return online ? L"设备同步已关闭" : L"等待设备连接";
    }
    void updateIcon() {
        auto tip = L"ClipBridge · " + status();
        if (tip == icon.szTip) return;
        wcsncpy_s(icon.szTip, tip.c_str(), _TRUNCATE);
        Shell_NotifyIconW(NIM_MODIFY, &icon);
    }
    void show() {
        visible = true;
        render();
        window.Activate();
        SetForegroundWindow(hwnd);
        resize();
    }
    void hide() {
        if (bridge.request()) return;
        visible = false;
        ShowWindow(hwnd, SW_HIDE);
        KillTimer(hwnd, clockTimer);
        timestamps.clear();
        window.Content(nullptr);
        previous = 0;
        scroll = nullptr;
        page = nullptr;
        screen = HOME;
        selected.clear();
        removing = false;
    }
    void quit() {
        Shell_NotifyIconW(NIM_DELETE, &icon);
        if (icon.hIcon) DestroyIcon(icon.hIcon);
        RemoveWindowSubclass(hwnd, subclass, 1);
        Exit();
    }
    void resize() {
        if (!visible || !page) return;
        NOTIFYICONIDENTIFIER id{sizeof(id), hwnd, APP_ICON, {}};
        RECT anchor{}, pos{};
        if (FAILED(Shell_NotifyIconGetRect(&id, &anchor))) GetWindowRect(GetDesktopWindow(), &anchor);
        POINT p{(anchor.left + anchor.right) / 2, anchor.top - 8};
        MONITORINFO monitor{};
        monitor.cbSize = sizeof(monitor);
        GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST), &monitor);
        float scale = GetDpiForWindow(hwnd) / 96.f;
        float width = screen == HOME ? 368.f : 410.f;
        page.Measure({width, 100000.f});
        SIZE size{LONG(width * scale), (std::min)(LONG((page.DesiredSize().Height + 2) * scale),
                    (std::min)(LONG(620 * scale), monitor.rcWork.bottom - monitor.rcWork.top - 16))};
        if (CalculatePopupWindowPosition(&p, &size, TPM_CENTERALIGN | TPM_BOTTOMALIGN | TPM_WORKAREA, &anchor, &pos))
            SetWindowPos(hwnd, HWND_TOPMOST, pos.left, pos.top, size.cx, size.cy, SWP_NOACTIVATE);
    }

    template<class T> T get(const wchar_t* name) { return page.FindName(name).as<T>(); }
    void text(const wchar_t* name, const wstring& title) { get<ui::TextBlock>(name).Text(title); }
    void click(ui::Button const& button, auto action) {
        button.Click([this, action](auto const&, auto const&) {
            bridge.error.clear();
            guarded(action);
            if (visible) render();
        });
    }
    void button(const wchar_t* name, auto action) { click(get<ui::Button>(name), action); }
    void toggle(const wchar_t* name, bool on, auto action) {
        auto control = get<ui::ToggleSwitch>(name);
        control.IsOn(on);
        control.Toggled([this, action](winrt::Windows::Foundation::IInspectable const& sender, auto const&) {
            bridge.error.clear();
            guarded([&] { action(sender.as<ui::ToggleSwitch>().IsOn()); });
            if (visible) render();
        });
    }
    void row(const string& id, const string& name, const wstring& subtitle, bool nearby) {
        auto item = view(ROW);
        item.FindName(L"Title").as<ui::TextBlock>().Text(displayName(name));
        item.FindName(L"Subtitle").as<ui::TextBlock>().Text(subtitle);
        auto open = item.FindName(L"Open").as<ui::Button>();
        auto label = item.FindName(L"Trailing").as<ui::TextBlock>();
        if (nearby) {
            label.Text(L"配对");
            open.IsEnabled(!bridge.adding());
        } else {
            if (bridge.updates.contains(id)) {
                label.Text(relative(bridge.updates.at(id)));
                timestamps.emplace(id, label);
            }
            if (auto link = bridge.find(id); !link) {
                auto connect = item.FindName(L"Connect").as<ui::Button>();
                connect.Visibility(x::Visibility::Visible);
                click(connect, [this, id] { bridge.dial(id); });
            } else if (link->online) {
                auto glyph = item.FindName(L"Icon").as<ui::FontIcon>();
                glyph.Opacity(1);
                glyph.Foreground(page.ActualTheme() == x::ElementTheme::Dark ?
                    x::Media::SolidColorBrush(winrt::Windows::UI::Color{255, 107, 189, 255}) : x::Media::SolidColorBrush(winrt::Windows::UI::Color{255, 0, 95, 184}));
            }
        }
        click(open, [this, id, nearby] {
            if (nearby) { bridge.dial(id); waiting = true; }
            else { selected = id; screen = DETAIL; }
        });
        get<ui::StackPanel>(L"Devices").Children().Append(item);
    }
    wstring subtitle(const string& id) {
        if (auto link = bridge.find(id)) {
            if (!link->online) return L"正在连接…";
            if (link->paused) return L"已连接 · 同步已暂停";
            if (link->clipboardError) return L"已连接 · 无法读写剪贴板";
            return L"已连接";
        }
        return bridge.errors.contains(id) ? L"连接失败" : L"未连接";
    }
    void empty(const wchar_t* value) {
        ui::TextBlock hint;
        hint.Text(value);
        hint.TextWrapping(x::TextWrapping::Wrap);
        hint.Opacity(.72);
        get<ui::StackPanel>(L"Devices").Children().Append(hint);
    }
    void home() {
        text(L"Status", status());
        toggle(L"Sync", !bridge.profile.paused, [this](bool on) { bridge.pause(!on); });
        for (auto& [id, d] : bridge.profile.devices) row(id, d.peer.name, subtitle(id), false);
        if (bridge.profile.devices.empty()) empty(L"在另一台设备上打开 ClipBridge，然后添加设备。");
        button(L"Add", [this] { screen = ADD_DEVICE; input.clear(); });
        button(L"Settings", [this] { screen = PREFERENCES; nameDraft = wide(bridge.profile.name); });
        button(L"Quit", [this] { visible = false; quit(); });
        if (!timestamps.empty()) SetTimer(hwnd, clockTimer, 60000, nullptr);
    }
    void detail() {
        const auto& d = bridge.profile.devices.at(selected);
        auto link = bridge.find(selected);
        bool busy = link && !link->online;
        text(L"Title", displayName(d.peer.name));
        text(L"Status", subtitle(selected));
        text(L"Address", L"上次连接地址   " + wide(d.address));
        text(L"Fingerprint", details(selected, d.peer.key));
        auto connect = get<ui::Button>(L"Connect"), disconnect = get<ui::Button>(L"Disconnect");
        connect.Content(winrt::box_value(hstring(link ? L"重新连接" : L"连接")));
        disconnect.Content(winrt::box_value(hstring(busy ? L"取消连接" : L"断开连接")));
        connect.IsEnabled(!busy);
        disconnect.IsEnabled(link != nullptr);
        button(L"Connect", [this] { bridge.reconnect(selected); });
        button(L"Disconnect", [this] { bridge.disconnect(selected); });
        toggle(L"Auto", d.automatic, [this](bool value) {
            bridge.edit(selected, value, bridge.profile.devices.at(selected).syncing);
        });
        toggle(L"Sync", d.syncing, [this](bool value) {
            bridge.edit(selected, bridge.profile.devices.at(selected).automatic, value);
        });
        get<ui::Expander>(L"Identity").Expanding([this](auto const&, auto const&) {
            window.DispatcherQueue().TryEnqueue([this] { resize(); });
        });
        get<ui::Expander>(L"Identity").Collapsed([this](auto const&, auto const&) { resize(); });
        if (removing) {
            get<ui::Button>(L"Remove").Visibility(x::Visibility::Collapsed);
            get<ui::StackPanel>(L"Confirmation").Visibility(x::Visibility::Visible);
        }
        button(L"Remove", [this] { removing = true; });
        button(L"Cancel", [this] { removing = false; });
        button(L"Confirm", [this] { bridge.remove(selected); removing = false; screen = HOME; });
    }
    void add() {
        auto busy = bridge.adding();
        button(L"Scan", [this] { bridge.scan(); });
        for (auto& [id, peer] : bridge.nearby)
            if (!bridge.profile.devices.contains(id)) row(id, peer.name, wide(peer.address), true);
        if (!get<ui::StackPanel>(L"Devices").Children().Size())
            empty(L"未发现新设备，请确认双方已连接同一局域网。");
        auto box = get<ui::TextBox>(L"Address");
        box.Text(input);
        box.IsEnabled(!busy);
        box.TextChanged([this](auto const& sender, auto const&) { input = sender.template as<ui::TextBox>().Text().c_str(); });
        get<ui::Button>(L"Connect").Content(winrt::box_value(hstring(busy ? L"取消" : L"连接")));
        button(L"Connect", [this] {
            if (auto link = bridge.adding()) { link->stop(); waiting = false; }
            else { bridge.dial({}, true, utf8(trimmed(input))); waiting = true; }
        });
        text(L"Status", busy ? L"正在连接，请留意两台设备的配对提示。" : L"默认端口为 34873。首次配对需要双方确认。");
        text(L"Fingerprint", details(bridge.profile.self.id, bridge.profile.self.key));
    }
    void preferences() {
        auto box = get<ui::TextBox>(L"NameBox");
        box.Text(nameDraft);
        box.TextChanged([this](auto const& sender, auto const&) { nameDraft = sender.template as<ui::TextBox>().Text().c_str(); });
        button(L"Save", [this] {
            nameDraft = trimmed(nameDraft);
            bridge.profile.rename(utf8(nameDraft));
            bridge.discovery.advertise(bridge.profile);
        });
        toggle(L"Login", Profile::atLogin(), [](bool on) { Profile::atLogin(on); });
        text(L"Fingerprint", details(bridge.profile.self.id, bridge.profile.self.key));
    }
    void pairing(Session& link) {
        auto& peer = link.candidate;
        auto record = bridge.profile.devices.find(peer.id);
        bool changed = record != bridge.profile.devices.end();
        text(L"Title", changed ? L"设备身份已变更" : L"允许此设备连接？");
        text(L"Status", displayName(peer.name) + L"  ·  " + wide(link.target) + L"\n请在对方设备上核对指纹。");
        auto identity = details(peer.id, peer.key);
        if (changed) identity += L"\n\n上次信任的指纹\n" + wide(fingerprint(record->second.peer.key));
        text(L"Fingerprint", identity);
        get<ui::Button>(L"Approve").Content(winrt::box_value(hstring(changed ? L"替换并信任" : L"允许并信任")));
        button(L"Approve", [this, ticket = link.ticket] { bridge.respond(ticket, true); });
        button(L"Reject", [this, ticket = link.ticket] { bridge.respond(ticket, false); });
    }

    void render() {
        updateIcon();
        auto request = bridge.request();
        if (!visible) return;
        if (!bridge.ready) screen = SETUP;
        else if (screen == SETUP) screen = HOME;
        if (screen == ADD_DEVICE && waiting && !bridge.adding()) {
            waiting = false;
            if (bridge.error.empty() && !request) screen = HOME;
        }
        int route = request ? PAIRING : screen;
        bool navigate = !page || route != previous;
        pending = request ? request->ticket : 0;
        timestamps.clear();
        KillTimer(hwnd, clockTimer);
        page = view(route);
        if (navigate) {
            scroll = ui::ScrollViewer();
            scroll.HorizontalScrollMode(ui::ScrollMode::Disabled);
            scroll.HorizontalScrollBarVisibility(ui::ScrollBarVisibility::Disabled);
            scroll.VerticalScrollBarVisibility(ui::ScrollBarVisibility::Auto);
            window.Content(scroll);
        }
        if (navigate && previous && winrt::Windows::UI::ViewManagement::UISettings().AnimationsEnabled()) {
            animation::EntranceThemeTransition motion;
            motion.FromHorizontalOffset(route == HOME ? -368 : 410);
            motion.FromVerticalOffset(0);
            animation::TransitionCollection effects;
            effects.Append(motion);
            page.Transitions(effects);
        }
        previous = route;
        scroll.Content(page);
        if (route != HOME && route != PAIRING && route != SETUP)
            button(L"Back", [this] { screen = HOME; removing = false; });
        switch (route) {
        case HOME: home(); break;
        case DETAIL: detail(); break;
        case ADD_DEVICE: add(); break;
        case PREFERENCES: preferences(); break;
        case PAIRING: pairing(*request); break;
        case SETUP:
            get<ui::Button>(L"Start").Content(winrt::box_value(hstring(bridge.profile.self.id.empty() ? L"创建本机身份并开始" : L"重新启动服务")));
            button(L"Start", [this] { bridge.start(bridge.profile.self.id.empty()); });
            button(L"Quit", [this] { visible = false; quit(); });
            break;
        }
        wstring error = bridge.error;
        if (route == DETAIL && error.empty() && bridge.errors.contains(selected)) error = bridge.errors.at(selected);
        if (!error.empty()) {
            text(L"ErrorNotice", error);
            get<ui::TextBlock>(L"ErrorNotice").Visibility(x::Visibility::Visible);
        }
        resize();
    }
    int previous = 0;

    void menu() {
        auto popup = CreatePopupMenu();
        AppendMenuW(popup, MF_STRING, 1, L"打开 ClipBridge");
        if (bridge.ready) AppendMenuW(popup, MF_STRING, 2, bridge.profile.paused ? L"恢复同步" : L"暂停同步");
        AppendMenuW(popup, MF_SEPARATOR, 0, nullptr);
        AppendMenuW(popup, MF_STRING, 3, L"退出");
        POINT point;
        GetCursorPos(&point);
        SetForegroundWindow(hwnd);
        auto action = TrackPopupMenu(popup, TPM_RETURNCMD | TPM_RIGHTBUTTON, point.x, point.y, 0, hwnd, nullptr);
        DestroyMenu(popup);
        if (action == 1) show();
        if (action == 2) { bridge.pause(!bridge.profile.paused); render(); }
        if (action == 3) quit();
    }
    LRESULT handle(UINT msg, WPARAM wp, LPARAM lp) {
        if (msg == taskbarCreated) { addIcon(); updateIcon(); return 0; }
        if (msg == WM_CLOSE) {
            if (pending) { bridge.respond(pending, false); render(); }
            else hide();
            return 0;
        }
        if (msg == trayEvent) {
            if (LOWORD(lp) == WM_CONTEXTMENU) menu();
            else if (LOWORD(lp) == NIN_SELECT || LOWORD(lp) == NIN_KEYSELECT) {
                if (visible && !pending) hide(); else show();
            }
            return 0;
        }
        if (msg == WM_ACTIVATEAPP && !wp && visible && screen == HOME && !pending) hide();
        if (msg == WM_TIMER && wp == clockTimer) {
            for (auto& [id, label] : timestamps)
                if (bridge.updates.contains(id)) label.Text(relative(bridge.updates.at(id)));
            return 0;
        }
        if ((msg >= refresh && msg <= activity) || (msg == WM_TIMER && wp == retryTimer) || msg == WM_CLIPBOARDUPDATE) {
            guarded([&] { bridge.handle(msg, wp); });
            if (msg == WM_CLIPBOARDUPDATE || msg == acceptPeer) return 0;
            if (msg == activity) {
                if (visible && screen == HOME && !pending && bridge.links.contains(unsigned(wp))) {
                    const auto& id = bridge.links.at(unsigned(wp))->peerID;
                    if (timestamps.contains(id) && bridge.updates.contains(id))
                        timestamps.at(id).Text(relative(bridge.updates.at(id)));
                    else render();
                }
                return 0;
            }
            if (msg == discoveryChanged && screen != ADD_DEVICE && bridge.error.empty()) return 0;
            if (auto link = bridge.request(); link && link->ticket != pending) show();
            else if (pending || screen == HOME || screen == DETAIL || screen == ADD_DEVICE) render();
            else updateIcon();
            return 0;
        }
        return DefSubclassProc(hwnd, msg, wp, lp);
    }
    static LRESULT CALLBACK subclass(HWND window, UINT msg, WPARAM wp, LPARAM lp, UINT_PTR, DWORD_PTR context) {
        auto app = reinterpret_cast<App*>(context);
        try { return app->handle(msg, wp, lp); }
        catch (const winrt::hresult_error& e) { app->bridge.error = e.message().c_str(); }
        catch (const std::exception& e) { app->bridge.error = wide(e.what()); }
        return DefSubclassProc(window, msg, wp, lp);
    }
};
}

#ifndef MICROSOFT_WINDOWSAPPSDK_AUTOINITIALIZE_BOOTSTRAP
// Windows 11 keeps the framework in the package graph until this process exits.
static HRESULT addAppRuntime() {
    PWSTR id = nullptr;
    auto result = TryCreatePackageDependency(nullptr, WINDOWSAPPSDK_RUNTIME_PACKAGE_FRAMEWORK_PACKAGEFAMILYNAME_W,
        PACKAGE_VERSION{WINDOWSAPPSDK_RUNTIME_VERSION_UINT64}, PackageDependencyProcessorArchitectures_X64,
        PackageDependencyLifetimeKind_Process, nullptr, CreatePackageDependencyOptions_None, &id);
    if (FAILED(result)) return result;
    PACKAGEDEPENDENCY_CONTEXT context{};
    result = AddPackageDependency(id, PACKAGE_DEPENDENCY_RANK_DEFAULT, AddPackageDependencyOptions_None, &context, nullptr);
    HeapFree(GetProcessHeap(), 0, id);
    return result;
}
#endif

int WINAPI wWinMain(HINSTANCE, HINSTANCE, PWSTR, int) {
    HANDLE guard = CreateMutexW(nullptr, FALSE, L"Local\\ClipBridge.Native");
    if (!guard || GetLastError() == ERROR_ALREADY_EXISTS) return 0;
#ifndef MICROSOFT_WINDOWSAPPSDK_AUTOINITIALIZE_BOOTSTRAP
    if (auto hr = addAppRuntime(); FAILED(hr)) {
        wchar_t message[256];
        swprintf_s(message, L"无法加载 Windows App Runtime 1.8 (x64)，请安装或更新运行时。\n错误代码 0x%08X", unsigned(hr));
        MessageBoxW(nullptr, message, L"ClipBridge", MB_ICONERROR);
        return 1;
    }
#endif
    WSADATA data{};
    if (sodium_init() < 0 || WSAStartup(MAKEWORD(2, 2), &data) != 0) return 1;
    try {
        winrt::init_apartment(winrt::apartment_type::single_threaded);
        winrt::Microsoft::UI::Xaml::Application::Start([](auto&&) { winrt::make<cb::App>(); });
    } catch (const winrt::hresult_error& e) {
        MessageBoxW(nullptr, e.message().c_str(), L"ClipBridge", MB_ICONERROR);
        return 1;
    }
    WSACleanup();
    CloseHandle(guard);
    return 0;
}
