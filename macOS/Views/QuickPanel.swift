import SwiftUI

struct QuickPanel: View {
    enum Page: Equatable {
        case device(Device)
        case settings
    }

    // Each presentation has one navigation state shared by the hosted pages.
    @Observable final class Navigation {
        var page: Page?
        var viewport: CGSize?
    }

    let bridge: Bridge
    let open: (Panel) -> Void
    let navigation = Navigation()
    @State private var retainedPage: Page?

    func present(in popover: NSPopover, from button: NSStatusBarButton) {
        // NSPopover anchors its first frame using the hosting view's initial
        // size. Resolve SwiftUI's ideal size before AppKit positions the arrow.
        let resizer = PopoverResizer(popover: popover) { [navigation] size in
            navigation.viewport = size
        }
        let content = self
            .onGeometryChange(for: CGSize.self, of: { $0.size }) { resizer.resize(to: $0) }
            .onDisappear { resizer.stop() }
        let host = NSHostingController(rootView: content)
        // AppKit's automatic constraints would immediately snap to the final size.
        host.sizingOptions = []
        let size = host.sizeThatFits(in: NSSize(width: Self.width, height: .greatestFiniteMagnitude))
        navigation.viewport = size
        host.view.setFrameSize(size)
        popover.animates = !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        popover.contentViewController = host
        popover.contentSize = size
        popover.show(relativeTo: button.bounds, of: button, preferredEdge: .minY)
        popover.contentViewController?.view.window?.makeKey()
    }

    private static let width: CGFloat = 304
    private static let detailWidth: CGFloat = 360

    private var selectedPage: Page? {
        if case .device(let device) = navigation.page {
            return bridge.device(device.id).map(Page.device)
        }
        return navigation.page
    }

    var body: some View {
        let selected = selectedPage
        let viewport = navigation.viewport
        let sliding = (viewport?.width ?? Self.width) > Self.width
        SlidingPages(showDetail: selected != nil, viewport: viewport) {
            overview
                .frame(width: Self.width)
                .allowsHitTesting(selected == nil)
                .accessibilityHidden(selected != nil)
            if let page = selected ?? (sliding ? retainedPage : nil) {
                detail(page)
                    .frame(width: Self.detailWidth)
                    .allowsHitTesting(selected != nil)
                    .accessibilityHidden(selected == nil)
            }
        }
        .fixedSize()
        .onChange(of: selected, initial: true) { _, current in
            if let current { retainedPage = current }
        }
    }

    @ViewBuilder
    private func detail(_ page: Page) -> some View {
        switch page {
        case .device(let device):
            DeviceDetail(device: device, bridge: bridge) { navigation.page = nil }
        case .settings:
            Preferences(bridge: bridge) { navigation.page = nil }
        }
    }

    private var overview: some View {
        VStack(alignment: .leading, spacing: 12) {
            header
            if let request = bridge.requests.first {
                Button("查看来自 \(request.device.name) 的配对请求…") { open(.pair) }.lineLimit(1)
            }
            if bridge.ready {
                if bridge.devices.isEmpty {
                    Text("在另一台设备上打开 ClipBridge 即可配对。")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                } else {
                    Divider()
                    DeviceList(bridge: bridge) { navigation.page = .device($0) }
                }
                Button { open(.add) } label: {
                    Label("添加设备…", systemImage: "plus")
                        .frame(maxWidth: .infinity, minHeight: 22)
                }
                .buttonStyle(.bordered)
                .keyboardShortcut("n")
            } else if !bridge.starting {
                if !bridge.registered {
                    Text("仅与已配对的设备同步文本和图片。本机身份保存在这台 Mac 的钥匙串中。")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Button { bridge.start(create: !bridge.registered) } label: {
                    Text(bridge.registered ? "重新启动服务" : "创建本机身份并开始")
                        .frame(maxWidth: .infinity, minHeight: 22)
                }.buttonStyle(.borderedProminent)
            }
            ErrorNotice(bridge: bridge)
            VStack(spacing: 8) {
                Divider()
                HStack {
                    Button { navigation.page = .settings } label: { Label("设置", systemImage: "gearshape") }
                        .keyboardShortcut(",")
                    Spacer()
                    Button { NSApp.terminate(nil) } label: { Label("退出", systemImage: "power") }
                        .keyboardShortcut("q")
                        .accessibilityLabel("退出 ClipBridge")
                }
                .buttonStyle(.borderless)
                .foregroundStyle(.secondary)
                .font(.callout)
                .controlSize(.small)
            }
        }
        .padding(.horizontal, 16).padding(.top, 14).padding(.bottom, 10)
    }

    private var header: some View {
        HStack(spacing: 8) {
            Image(nsImage: NSApp.applicationIconImage)
                .resizable().frame(width: 38, height: 38)
                .padding(.leading, -4)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text("ClipBridge").font(.headline)
                Text(bridge.status).font(.callout).foregroundStyle(.secondary)
            }
            Spacer()
            if bridge.ready {
                Toggle("剪贴板同步", isOn: Binding(get: { !bridge.paused }, set: { bridge.pause(!$0) }))
                    .labelsHidden().toggleStyle(.switch).controlSize(.small)
                    .help(bridge.paused ? "恢复同步" : "暂停同步")
            } else if bridge.starting {
                ProgressView().controlSize(.small)
            }
        }
    }
}

struct PopoverPage<Header: View, Controls: View>: View {
    let back: () -> Void
    @ViewBuilder let header: () -> Header
    @ViewBuilder let controls: () -> Controls

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 10) {
                Button(action: back) {
                    Image(systemName: "chevron.backward").fontWeight(.semibold)
                        .frame(width: 18, height: 22)
                }
                .buttonStyle(.bordered)
                .buttonBorderShape(.circle)
                .keyboardShortcut("[", modifiers: .command)
                .accessibilityLabel("返回设备列表")
                .help("返回设备列表")
                header()
            }

            Divider()
            ViewThatFits(in: .vertical) {
                controls().fixedSize(horizontal: false, vertical: true)
                ScrollView { controls() }
            }.frame(maxHeight: 420)
        }
        .padding(16)
    }
}

// Report the destination size to AppKit immediately, while sliding both
// pages along one shared boundary. They have different widths and heights.
private struct SlidingPages: Layout {
    let showDetail: Bool
    let viewport: CGSize?

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        subviews[showDetail && subviews.count > 1 ? 1 : 0].sizeThatFits(.unspecified)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let home = subviews[0].sizeThatFits(.unspecified)
        // Use the live popover width as the only animation clock. A reversal
        // therefore continues from the exact position of the preceding frame.
        let visible = viewport ?? bounds.size
        let travel = subviews.count > 1 ? subviews[1].sizeThatFits(.unspecified).width - home.width : 0
        let progress = travel > 0 ? min(1, max(0, (visible.width - home.width) / travel)) : 0
        let top = CGPoint(x: bounds.midX - visible.width / 2 + home.width * (1 - progress),
                          y: bounds.midY - visible.height / 2)
        subviews[0].place(at: top, anchor: .topTrailing, proposal: .unspecified)
        if subviews.count > 1 {
            subviews[1].place(at: top, anchor: .topLeading, proposal: .unspecified)
        }
    }
}

private struct DeviceList: View {
    let bridge: Bridge
    let select: (Device) -> Void

    var body: some View {
        ViewThatFits(in: .vertical) {
            rows
            ScrollView { rows }
        }.frame(maxHeight: 260)
    }

    private var rows: some View {
        VStack(spacing: 10) {
            ForEach(bridge.devices) { device in
                let online = bridge.connected.contains(device.id)
                HStack(spacing: 10) {
                    Button { select(device) } label: {
                        HStack(spacing: 10) {
                            Image(systemName: "desktopcomputer").font(.title3).frame(width: 30)
                                .foregroundStyle(online ? Color.accentColor : Color.secondary)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(device.name).fontWeight(.medium).lineLimit(1).truncationMode(.middle)
                                Text(subtitle(device)).font(.callout).foregroundStyle(.secondary)
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                            if let date = bridge.lastClipboardUpdate[device.id] {
                                ClipboardUpdateTime(date: date)
                            }
                            Image(systemName: "chevron.right").font(.caption).foregroundStyle(.secondary)
                        }.contentShape(Rectangle())
                    }.buttonStyle(.plain).help("查看设备详情")
                    if bridge.busy.contains(device.id) {
                        ProgressView().controlSize(.small)
                    } else if !online {
                        Button("连接") { bridge.connect(device.id) }.controlSize(.small)
                    }
                }
            }
        }
    }

    private func subtitle(_ device: Device) -> String {
        if bridge.busy.contains(device.id) { return "正在连接…" }
        guard bridge.connected.contains(device.id) else { return "未连接" }
        if !device.syncing || bridge.paused { return "已连接 · 同步已暂停" }
        return "已连接"
    }
}

struct ClipboardUpdateTime: View {
    let date: Date

    static func label(elapsed: TimeInterval) -> String {
        let minutes = Int(max(0, elapsed) / 60)
        switch minutes {
        case 0: return "刚刚"
        case 1..<60: return "\(minutes) 分钟前"
        case 60..<1440: return "\(minutes / 60) 小时前"
        default: return "\(minutes / 1440) 天前"
        }
    }

    var body: some View {
        TimelineView(.periodic(from: date, by: 60)) { context in
            let text = Self.label(elapsed: context.date.timeIntervalSince(date))
            Text(text).accessibilityLabel("上次剪贴板更新，\(text)")
        }
        .font(.callout).monospacedDigit().foregroundStyle(.secondary)
        .fixedSize()
        .help("上次剪贴板更新：\(date.formatted())")
    }
}

struct ErrorNotice: View {
    let bridge: Bridge
    var body: some View {
        if let message = bridge.error {
            HStack(alignment: .top) {
                Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
                Text(message).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 0)
                Button { bridge.error = nil } label: { Image(systemName: "xmark.circle.fill") }
                    .accessibilityLabel("关闭提示").buttonStyle(.plain)
            }.font(.callout)
        }
    }
}
