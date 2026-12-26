// The agent's own cursor: how it looks, how it moves, and the two places it is shown as itself,
// on the desktop and over the live view. The picture for the terminal gets it painted on.
import AppKit

/// What the cursor looks like at one moment. Its place is in the window it works in.
struct Pose { var at = CGPoint.zero; var tilt: CGFloat = 0; var squeeze: CGFloat = 1; var ripple: CGFloat = 1; var seen: CGFloat = 1 }

enum Arrow {
    /// A square with room for the shadow and the ripple. The tip is this far in from its left and top.
    static let box: CGFloat = 80, tip: CGFloat = 28
    private static let space = CGColorSpace(name: CGColorSpace.sRGB)!
    static let light = CGColor(srgbRed: 0.23, green: 0.61, blue: 1, alpha: 1), deep = CGColor(srgbRed: 0.08, green: 0.40, blue: 0.94, alpha: 1)

    /// A kite with every corner rounded, its tip at zero and y growing downward.
    private static let shape: CGPath = {
        let v: [(CGPoint, CGFloat)] = [(CGPoint(x: -1.4, y: -1.4), 2.4), (CGPoint(x: 21.3, y: 7.1), 3), (CGPoint(x: 11, y: 11), 3), (CGPoint(x: 7.1, y: 21.3), 3)]
        let p = CGMutablePath()
        p.move(to: CGPoint(x: (v[3].0.x + v[0].0.x) / 2, y: (v[3].0.y + v[0].0.y) / 2))
        for i in 0..<4 { p.addArc(tangent1End: v[i].0, tangent2End: v[(i + 1) % 4].0, radius: v[i].1) }
        p.closeSubpath()
        return p
    }()

    /// Onto a picture whose y grows upward, as CoreGraphics has it. `k` is pixels to a point.
    static func draw(in c: CGContext, tip: CGPoint, k: CGFloat, _ pose: Pose) {
        c.saveGState(); defer { c.restoreGState() }
        c.setAlpha(pose.seen); c.translateBy(x: tip.x, y: tip.y); c.scaleBy(x: k, y: -k)
        if pose.ripple < 1 {
            let r = 5 + 15 * pose.ripple
            c.setStrokeColor(deep.copy(alpha: 0.75 * (1 - pose.ripple))!); c.setLineWidth(2)
            c.strokeEllipse(in: CGRect(x: -r, y: -r, width: 2 * r, height: 2 * r))
        }
        c.rotate(by: pose.tilt); c.scaleBy(x: pose.squeeze, y: pose.squeeze)
        for (down, blur, color) in [(3, 9, deep.copy(alpha: 0.5)!), (1, 2.5, CGColor(gray: 0, alpha: 0.35))] as [(CGFloat, CGFloat, CGColor)] {
            c.saveGState(); c.setShadow(offset: CGSize(width: 0, height: -down * k), blur: blur * k, color: color)
            c.addPath(shape); c.setFillColor(deep); c.fillPath(); c.restoreGState()
        }
        c.saveGState(); c.addPath(shape); c.clip()
        c.drawLinearGradient(CGGradient(colorsSpace: space, colors: [light, deep] as CFArray, locations: [0, 1])!, start: .zero, end: CGPoint(x: 14, y: 16), options: [.drawsBeforeStartLocation, .drawsAfterEndLocation])
        c.restoreGState()
        c.addPath(shape); c.setStrokeColor(CGColor(gray: 1, alpha: 0.92)); c.setLineWidth(1.2); c.setLineJoin(.round); c.strokePath()
    }

    static let image: CGImage = {
        let k: CGFloat = 3, side = Int(box * k)
        let c = CGContext(data: nil, width: side, height: side, bitsPerComponent: 8, bytesPerRow: 0, space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        draw(in: c, tip: CGPoint(x: tip * k, y: (box - tip) * k), k: k, Pose())
        return c.makeImage()!
    }()
}

/// The cursor as layers, turning and shrinking around its tip.
final class ArrowLayer: CALayer {
    private let glyph = CALayer(), ring = CAShapeLayer()
    override init() {
        super.init()
        let whole = CGRect(x: 0, y: 0, width: Arrow.box, height: Arrow.box), at = CGPoint(x: Arrow.tip, y: Arrow.box - Arrow.tip)
        bounds = whole; anchorPoint = CGPoint(x: at.x / Arrow.box, y: at.y / Arrow.box)
        glyph.bounds = whole; glyph.anchorPoint = anchorPoint; glyph.position = at; glyph.contents = Arrow.image; glyph.contentsGravity = .resize
        ring.position = at; ring.fillColor = nil; ring.strokeColor = Arrow.deep; ring.lineWidth = 2; ring.opacity = 0
        addSublayer(ring); addSublayer(glyph)
    }
    override init(layer: Any) { super.init(layer: layer) }
    required init?(coder: NSCoder) { nil }

    /// Its place is its owner's to set, inside a transaction without animations.
    func take(_ p: Pose) {
        opacity = Float(p.seen)
        glyph.setAffineTransform(CGAffineTransform(rotationAngle: -p.tilt).scaledBy(x: p.squeeze, y: p.squeeze))
        let r = 5 + 15 * p.ripple
        ring.path = CGPath(ellipseIn: CGRect(x: -r, y: -r, width: 2 * r, height: 2 * r), transform: nil)
        ring.opacity = p.ripple < 1 ? Float(0.75 * (1 - p.ripple)) : 0
    }
}

/// Where the cursor is and where it is going. Asked from any thread.
final class Cursor {
    static let shared = Cursor()
    private let lock = NSLock()
    private var window: UInt32 = 0, origin = CGPoint.zero
    private var from = CGPoint.zero, to = CGPoint.zero, bend = CGPoint.zero, start = 0.0, lasts = 0.0, shownAt = 0.0, pressedAt = -9.0
    private var panel: NSPanel?, layer: ArrowLayer?, timer: Timer?, keeper: Timer?
    private var now: Double { ProcessInfo.processInfo.systemUptime }

    /// Comes up in the middle of a window it has not been in, before it has anything to do there.
    func enter(_ t: Target) {
        let f = t.frame, n = now
        guard f.width > 1, f.height > 1 else { return }
        lock.lock()
        let new = window != t.id
        if new {
            window = t.id; origin = f.origin; shownAt = n; start = n; lasts = 0; pressedAt = -9
            to = CGPoint(x: f.width / 2, y: f.height / 2); from = to; bend = to
        }
        lock.unlock()
        if new { DispatchQueue.main.async { self.appear() } }
    }

    /// Sets off for a place in a window and says how long it takes to get there.
    @discardableResult func go(_ p: CGPoint, in t: Target, lasting: Double? = nil) -> Double {
        let here = pose()?.at, o = t.frame.origin, n = now
        lock.lock()
        let new = window != t.id || here == nil
        if new { shownAt = n }
        window = t.id; origin = o
        from = new ? CGPoint(x: p.x + 46, y: p.y + 58) : here!; to = p; start = n
        let dx = to.x - from.x, dy = to.y - from.y, far = hypot(dx, dy)
        // Far takes longer, though not by much. Somebody is waiting for the click.
        lasts = lasting ?? (far < 2 ? 0 : min(0.34, 0.13 + far / 4200))
        let bow = lasting == nil ? min(44, far * 0.13) : 0
        bend = far < 2 ? to : CGPoint(x: (from.x + to.x) / 2 + dy / far * bow, y: (from.y + to.y) / 2 - dx / far * bow)
        let takes = lasts
        lock.unlock()
        DispatchQueue.main.async { self.appear() }
        return takes
    }

    func press() { lock.lock(); pressedAt = now; lock.unlock(); DispatchQueue.main.async { self.run() } }

    func leave() {
        lock.lock(); window = 0; lock.unlock()
        DispatchQueue.main.async { self.timer?.invalidate(); self.timer = nil; self.keeper?.invalidate(); self.keeper = nil; self.panel?.orderOut(nil); Pill.shared.cursor(nil) }
    }

    /// Nothing before it has been anywhere.
    func pose() -> Pose? {
        lock.lock(); defer { lock.unlock() }
        guard window != 0 else { return nil }
        let n = now, x = lasts > 0 ? min(1, (n - start) / lasts) : 1
        let e = CGFloat(x * x * x * (x * (x * 6 - 15) + 10)), u = 1 - e
        var p = Pose()
        p.at = CGPoint(x: u * u * from.x + 2 * u * e * bend.x + e * e * to.x, y: u * u * from.y + 2 * u * e * bend.y + e * e * to.y)
        let far = hypot(to.x - from.x, to.y - from.y)
        if far > 30 { p.tilt = (to.x - from.x) / far * 0.26 * CGFloat(sin(.pi * x)) }
        let since = n - pressedAt
        if since < 0.2 { p.squeeze = 1 - 0.16 * CGFloat(sin(.pi * since / 0.2)) }
        p.ripple = CGFloat(min(1, since / 0.42))
        p.seen = CGFloat(min(1, (n - shownAt) / 0.12))
        return p
    }
    private var busy: Bool { lock.lock(); defer { lock.unlock() }; let n = now; return n - start < lasts + 0.05 || n - pressedAt < 0.5 || n - shownAt < 0.2 }

    // MARK: on the desktop, on the main thread

    /// Right over the window it works in and under everything that is over that, so it shows
    /// where the window shows and nowhere else.
    private func appear() {
        let p = panel ?? {
            let p = NSPanel(contentRect: NSRect(x: 0, y: 0, width: Arrow.box, height: Arrow.box), styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
            p.isOpaque = false; p.backgroundColor = .clear; p.hasShadow = false; p.ignoresMouseEvents = true; p.isFloatingPanel = false
            p.hidesOnDeactivate = false; p.isReleasedWhenClosed = false; p.level = .normal; p.animationBehavior = .none
            p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle, .transient]
            let v = NSView(frame: NSRect(x: 0, y: 0, width: Arrow.box, height: Arrow.box)); v.wantsLayer = true
            let l = ArrowLayer(); l.position = CGPoint(x: Arrow.tip, y: Arrow.box - Arrow.tip)
            v.layer!.addSublayer(l); p.contentView = v; layer = l
            return p
        }()
        panel = p
        keep()
        draw()
        run()
        guard keeper == nil else { return }
        // The person clicks the window, and it goes over the cursor. They move it, and the cursor
        // is where it was. Nobody says when, for a window of another app, so it is looked at.
        let t = Timer(timeInterval: 0.1, repeats: true) { [weak self] _ in self?.keep() }
        RunLoop.main.add(t, forMode: .common); keeper = t
    }

    /// Where the window is now, and right over it.
    private func keep() {
        lock.lock(); let id = window, was = origin; lock.unlock()
        guard let panel, id != 0 else { return }
        let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
        func place(_ n: Int) -> Int? { all.firstIndex { ($0[kCGWindowNumber as String] as? Int) == n } }
        // On another desktop, minimized or gone: over a window that is not there it would land
        // over everything.
        guard let at = place(Int(id)) else { if panel.isVisible { panel.orderOut(nil) }; return }
        let here = bounds(all[at]).origin
        if here != was {
            lock.lock(); if window == id { origin = here }; lock.unlock()
            draw()
        }
        if !Marks.over(all, at, panel.windowNumber) { panel.order(.above, relativeTo: Int(id)) }
    }

    private func run() {
        guard timer == nil else { return }
        let t = Timer(timeInterval: 1 / 60, repeats: true) { [weak self] t in
            guard let self else { return t.invalidate() }
            self.draw()
            if !self.busy { t.invalidate(); self.timer = nil }
        }
        RunLoop.main.add(t, forMode: .common); timer = t
    }

    private func draw() {
        guard let pose = pose() else { return }
        lock.lock(); let o = origin; lock.unlock()
        CATransaction.begin(); CATransaction.setDisableActions(true)
        layer?.take(pose)
        panel?.setFrameOrigin(NSPoint(x: o.x + pose.at.x - Arrow.tip, y: CGDisplayBounds(CGMainDisplayID()).height - o.y - pose.at.y - Arrow.box + Arrow.tip))
        Pill.shared.cursor(pose)
        CATransaction.commit()
    }
}
