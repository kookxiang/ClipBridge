import SwiftUI

enum Panel: Hashable {
    case add, pair
    var title: String {
        switch self {
        case .add: "添加设备"
        case .pair: "配对确认"
        }
    }
}

struct PanelView: View {
    let panel: Panel
    let bridge: Bridge
    let close: () -> Void

    var body: some View {
        VStack(spacing: 0) {
            switch panel {
            case .add: AddDeviceView(bridge: bridge, close: close)
            case .pair:
                if let request = bridge.requests.first {
                    PairingView(request: request, bridge: bridge).id(request.id)
                }
            }
            if panel != .pair && bridge.error != nil {
                ErrorNotice(bridge: bridge).padding()
            }
        }
        .frame(width: 460)
        .onChange(of: bridge.requests.isEmpty) { _, empty in
            if panel == .pair && empty { close() }
        }
    }
}

struct FingerprintView: View {
    let title: String
    let value: String

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(title).font(.callout).foregroundStyle(.secondary)
            Text(value.prefix(32) + "\n" + value.suffix(32))
                .font(.system(.body, design: .monospaced))
                .textSelection(.enabled)
        }
    }
}
