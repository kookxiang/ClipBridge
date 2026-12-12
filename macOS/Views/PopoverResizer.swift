import AppKit
import QuartzCore

/// Keep the arrow attached to the status item by letting AppKit position every
/// intermediate size. The display link exists only during the transition.
@MainActor
final class PopoverResizer: NSObject {
    static let duration: TimeInterval = 0.22
    private weak var popover: NSPopover?
    private var link: CADisplayLink?
    private var start: CFTimeInterval = 0
    private var from = CGSize.zero
    private var target = CGSize.zero
    private var restoreAnimation = false

    private let didResize: (CGSize) -> Void

    init(popover: NSPopover, didResize: @escaping (CGSize) -> Void) {
        self.didResize = didResize
        self.popover = popover
    }

    func resize(to size: CGSize) {
        guard let popover, popover.isShown, let view = popover.contentViewController?.view,
              size.width > 0, size.height > 0, size != target else { return }
        target = size
        from = popover.contentSize
        didResize(from)
        guard from != target, !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion else {
            stop()
            popover.contentSize = size
            didResize(size)
            return
        }
        start = CACurrentMediaTime()
        guard link == nil else { return }
        restoreAnimation = popover.animates
        popover.animates = false
        let display = view.displayLink(target: self, selector: #selector(step(_:)))
        link = display
        display.add(to: .main, forMode: .common)
    }

    @objc private func step(_ display: CADisplayLink) {
        guard let popover, popover.isShown else { stop(); return }
        let t = max(0, (display.targetTimestamp - start) / Self.duration)
        if t >= 1 {
            popover.contentSize = target
            didResize(target)
            stop()
            return
        }
        let progress = t * t * (3 - 2 * t)
        popover.contentSize = CGSize(
            width: (from.width + (target.width - from.width) * progress).rounded(),
            height: (from.height + (target.height - from.height) * progress).rounded()
        )
        didResize(popover.contentSize)
    }

    func stop() {
        guard let link else { return }
        link.invalidate()
        self.link = nil
        popover?.animates = restoreAnimation
    }
}
