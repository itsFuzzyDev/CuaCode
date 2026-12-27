// The pill somebody talks to: the words so far, what goes along with them, and what can be done
// about both. In the look of the one that says an app is being used, and all on the main thread.
import AppKit

/// Measured from its top, which is the part that stays where it is.
private class Face: NSView { override var isFlipped: Bool { true } }

/// A round button that takes a click while another app has the keyboard, which it always has here.
private final class Push: NSView {
    enum Look { case plain, main, bare }
    var does: () -> Void = {}
    private let label = NSTextField(labelWithString: ""), look: Look, mark = CAShapeLayer()
    private var over = false { didSet { paint() } }
    private var down = false { didSet { paint() } }
    static let high: CGFloat = 26
    override var isFlipped: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    /// `bare` is only a small cross, or an arrow back once `turned`.
    init(_ look: Look, _ name: String = "") {
        self.look = look
        super.init(frame: .zero)
        wantsLayer = true; layer!.cornerCurve = .continuous
        setAccessibilityElement(true); setAccessibilityRole(.button)
        if look == .bare { layer!.addSublayer(mark); setFrameSize(NSSize(width: 18, height: 18)); turned = false } else { addSubview(label) }
        layer!.cornerRadius = look == .bare ? 9 : Push.high / 2
        self.name(name); paint()
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeAlways, .inVisibleRect], owner: self))
    }
    required init?(coder: NSCoder) { nil }

    func name(_ s: String) {
        setAccessibilityLabel(s)
        guard look != .bare, label.stringValue != s else { return }
        label.stringValue = s; label.font = .systemFont(ofSize: 12.5, weight: look == .main ? .semibold : .medium); label.sizeToFit()
        setFrameSize(NSSize(width: label.frame.width.rounded(.up) + 22, height: Push.high))
        label.setFrameOrigin(NSPoint(x: 11, y: ((Push.high - label.frame.height) / 2).rounded(.down)))
    }
    var turned = false { didSet {
        let p = CGMutablePath()
        if turned { p.move(to: CGPoint(x: 9, y: 5.5)); p.addLine(to: CGPoint(x: 9, y: 12.5)); p.move(to: CGPoint(x: 5.5, y: 9)); p.addLine(to: CGPoint(x: 12.5, y: 9)) } else {
            p.move(to: CGPoint(x: 6.3, y: 6.3)); p.addLine(to: CGPoint(x: 11.7, y: 11.7)); p.move(to: CGPoint(x: 11.7, y: 6.3)); p.addLine(to: CGPoint(x: 6.3, y: 11.7))
        }
        mark.path = p; mark.lineWidth = 1.5; mark.lineCap = .round; mark.fillColor = nil
    } }
    private func paint() {
        CATransaction.begin(); CATransaction.setAnimationDuration(0.12)
        switch look {
        case .main: layer!.backgroundColor = CGColor(srgbRed: 0.16, green: 0.5, blue: 0.98, alpha: down ? 0.75 : over ? 1 : 0.92); label.textColor = .white
        case .plain: layer!.backgroundColor = CGColor(gray: 1, alpha: down ? 0.08 : over ? 0.2 : 0.12); label.textColor = NSColor(white: 1, alpha: 0.92)
        case .bare: layer!.backgroundColor = CGColor(gray: 1, alpha: down ? 0.1 : over ? 0.22 : 0); mark.strokeColor = CGColor(gray: 1, alpha: over ? 0.95 : 0.6)
        }
        CATransaction.commit()
    }
    override func mouseEntered(with e: NSEvent) { over = true }
    override func mouseExited(with e: NSEvent) { over = false }
    override func mouseDown(with e: NSEvent) { down = true }
    override func mouseUp(with e: NSEvent) {
        guard down else { return }
        down = false
        if bounds.contains(convert(e.locationInWindow, from: nil)) { does() }
    }
    override func viewDidHide() { over = false; down = false }
    override func accessibilityPerformPress() -> Bool { does(); return true }
}

/// The words. It keeps to the last line until somebody scrolls up, and again once they are back.
private final class Reel: NSScrollView {
    private(set) var follows = true
    let words = NSTextField(labelWithString: ""), inside = Face(), fade = CAGradientLayer()
    init() {
        super.init(frame: .zero)
        drawsBackground = false; hasVerticalScroller = false; hasHorizontalScroller = false; borderType = .noBorder
        verticalScrollElasticity = .none; horizontalScrollElasticity = .none; automaticallyAdjustsContentInsets = false
        words.font = .systemFont(ofSize: 14, weight: .medium); words.maximumNumberOfLines = 0; words.lineBreakMode = .byWordWrapping; words.cell!.wraps = true
        inside.addSubview(words); documentView = inside
        wantsLayer = true; fade.colors = [CGColor(gray: 0, alpha: 0.1), CGColor(gray: 0, alpha: 1)]
        fade.startPoint = CGPoint(x: 0.5, y: 0); fade.endPoint = CGPoint(x: 0.5, y: 1)
        contentView.postsBoundsChangedNotifications = true
        NotificationCenter.default.addObserver(self, selector: #selector(shade), name: NSView.boundsDidChangeNotification, object: contentView)
    }
    required init?(coder: NSCoder) { nil }
    private var most: CGFloat { max(0, inside.frame.height - contentView.bounds.height) }
    override func scrollWheel(with e: NSEvent) { super.scrollWheel(with: e); follows = contentView.bounds.minY >= most - 2 }
    func again() { follows = true }
    /// Lay the words out this wide, and show as much of them as there is room for.
    func lay(_ frame: NSRect, tall: CGFloat) {
        self.frame = frame
        inside.frame = NSRect(x: 0, y: 0, width: frame.width, height: max(tall, frame.height))
        words.frame = NSRect(x: 0, y: 0, width: frame.width, height: tall)
        if follows { contentView.scroll(to: NSPoint(x: 0, y: most)); reflectScrolledClipView(contentView) }
        shade()
    }
    /// The line at the top is fainter while there are more above it.
    @objc private func shade() {
        CATransaction.begin(); CATransaction.setDisableActions(true)
        layer!.mask = contentView.bounds.minY > 1 ? fade : nil
        fade.frame = bounds
        // Which way up a layer is depends on the view it is of.
        let up = layer!.contentsAreFlipped()
        fade.startPoint = CGPoint(x: 0.5, y: up ? 0 : 1); fade.endPoint = CGPoint(x: 0.5, y: up ? 0.3 : 0.7)
        CATransaction.commit()
    }
}

final class VoicePill {
    /// What there is to press, for what is going on.
    enum Stage { case talking(done: Bool), waiting, over }
    var onCancel: () -> Void = {}, onWrite: () -> Void = {}, onSend: () -> Void = {}
    /// Whether what they point at goes along with this one.
    var onAlong: (Bool) -> Void = { _ in }

    static let lines: CGFloat = 4
    private let panel: NSPanel, face = Face(), reel = Reel(), bars = (0..<5).map { _ in CALayer() }
    private let icon = NSImageView(), about = NSTextField(labelWithString: ""), chip = Face()
    private let along = Push(.bare, "Leave this out"), cancel = Push(.plain, "Cancel"), write = Push(.plain, "Edit"), send = Push(.main, "Send")
    private var gone = 0, widest: CGFloat = 0, bar: CGFloat = 38, stage = Stage.over, seen: Seen?, app: NSRunningApplication?, left = false

    init() {
        panel = NSPanel(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        panel.isOpaque = false; panel.backgroundColor = .clear; panel.level = .statusBar; panel.hasShadow = true; panel.ignoresMouseEvents = true
        panel.hidesOnDeactivate = false; panel.isReleasedWhenClosed = false; panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
        panel.appearance = NSAppearance(named: .darkAqua)
        face.wantsLayer = true; face.layer!.backgroundColor = NSColor(white: 0.08, alpha: 0.97).cgColor
        face.layer!.cornerRadius = 19; face.layer!.borderWidth = 0.5; face.layer!.borderColor = CGColor(gray: 1, alpha: 0.14); face.layer!.cornerCurve = .continuous; face.layer!.masksToBounds = true
        for b in bars { b.backgroundColor = CGColor(srgbRed: 0.23, green: 0.61, blue: 1, alpha: 1); b.cornerRadius = 1.5; face.layer!.addSublayer(b) }
        chip.wantsLayer = true; chip.layer!.backgroundColor = CGColor(gray: 1, alpha: 0.07); chip.layer!.cornerCurve = .continuous
        about.font = .systemFont(ofSize: 12); about.lineBreakMode = .byTruncatingTail; about.maximumNumberOfLines = 1; about.cell!.usesSingleLineMode = true
        icon.imageScaling = .scaleProportionallyUpOrDown; icon.wantsLayer = true; icon.layer!.cornerRadius = 5; icon.layer!.cornerCurve = .continuous; icon.layer!.masksToBounds = true
        write.toolTip = "Put it in the message box"
        cancel.does = { [weak self] in self?.onCancel() }; write.does = { [weak self] in self?.onWrite() }; send.does = { [weak self] in self?.onSend() }
        along.does = { [weak self] in guard let self else { return }; self.left.toggle(); self.onAlong(!self.left); self.lay() }
        [icon, about, along].forEach(chip.addSubview); [reel, chip, cancel, write, send].forEach(face.addSubview)
        panel.contentView = face
    }

    /// Whether this place, from the top left of the main display, is on the pill.
    func has(_ p: CGPoint) -> Bool {
        guard panel.isVisible, !panel.ignoresMouseEvents else { return false }
        return panel.frame.insetBy(dx: -4, dy: -4).contains(NSPoint(x: p.x, y: CGDisplayBounds(CGMainDisplayID()).height - p.y))
    }

    /// Somebody begins to talk. The buttons come with the first `context`, a moment later: a key
    /// pressed for something else should not have all of it jump up.
    func begin() { widest = 0; seen = nil; app = nil; left = false; stage = .over; reel.again(); show("Listening", quiet: true) }

    /// What would go along if they stopped here.
    func context(_ s: Seen?, in front: NSRunningApplication?, _ stage: Stage) { seen = s; app = front; self.stage = stage; lay() }

    func stage(_ s: Stage) { stage = s; lay() }

    func show(_ text: String, quiet: Bool = false) {
        gone += 1
        reel.words.stringValue = text; reel.words.textColor = quiet ? NSColor(white: 1, alpha: 0.6) : .white
        lay(); level(0)
        // It can be fading out from the last time, and would stay as faint as it was by then.
        NSAnimationContext.runAnimationGroup { $0.duration = 0; panel.animator().alphaValue = 1 }
        panel.alphaValue = 1; panel.orderFrontRegardless()
    }
    /// The last thing it says. Nothing on it can be pressed any more.
    func end(_ text: String, after s: Double) { stage = .over; widest = 0; reel.again(); show(text, quiet: true); hide(after: s) }

    private func lay() {
        guard let screen = NSScreen.main?.visibleFrame else { return }
        var pushes: [Push] = []
        switch stage {
        case .over: break
        case .talking(let done): pushes = done ? [cancel, write, send] : [cancel]
        case .waiting: pushes = [cancel, write, send]
        }
        for b in [cancel, write, send] { b.isHidden = !pushes.contains(b) }
        panel.ignoresMouseEvents = pushes.isEmpty

        let picture = left ? nil : seen?.picture, foot: CGFloat = pushes.isEmpty ? 0 : picture == nil ? 36 : 56
        let said = pushes.isEmpty ? "" : (left ? nil : seen?.said) ?? app?.localizedName.map { "In \($0)" } ?? ""
        about.stringValue = said; about.textColor = NSColor(white: 1, alpha: left || seen == nil ? 0.5 : 0.8); about.toolTip = seen?.words.joined(separator: "\n")
        icon.image = picture ?? (left ? nil : seen?.icon) ?? app?.icon
        along.isHidden = seen == nil; along.turned = left; along.name(left ? "Put it back" : "Leave this out"); along.toolTip = left ? "Put it back" : "Leave this out"
        chip.isHidden = said.isEmpty
        // The chip is as high as the buttons, or as the picture with a little air.
        let high: CGFloat = picture == nil ? Push.high : 46, pad: CGFloat = picture == nil ? 7 : 4
        let pic: CGFloat = icon.image == nil ? 0 : picture.map { min(72, (high - 2 * pad) * $0.size.width / max(1, $0.size.height)) } ?? 16
        let right = pushes.reduce(0) { $0 + $1.frame.width + 6 } + 4, extra: CGFloat = along.isHidden ? 10 : 24
        let whole = pad + (pic > 0 ? pic + 7 : 3) + ceil(about.attributedStringValue.size().width) + 5 + extra
        let want = foot == 0 ? 0 : 10 + (said.isEmpty ? 0 : min(330, whole) + 14) + right
        let fit = reel.words.sizeThatFits(NSSize(width: 520, height: 10_000)), line = ceil(reel.words.font!.boundingRectForFont.height)
        let one = reel.words.cell!.cellSize(forBounds: NSRect(x: 0, y: 0, width: 10_000, height: 100)).height, most = ceil(min(line, one) * VoicePill.lines)
        // As wide as the widest so far, or it would move with every word.
        widest = max(widest, min(520, max(120, fit.width.rounded(.up))) + 66, want)
        let w = min(widest, 586, screen.width - 16), text = w - 66
        let tall = reel.words.sizeThatFits(NSSize(width: text, height: 10_000)).height.rounded(.up), part = min(tall, most)
        bar = max(38, part + 20)
        let frame = NSRect(x: (screen.midX - w / 2).rounded(), y: screen.maxY - 8 - bar - foot - under(screen), width: w, height: bar + foot)
        if panel.frame != frame { panel.setFrame(frame, display: true) }
        reel.lay(NSRect(x: 48, y: ((bar - part) / 2).rounded(), width: text, height: part), tall: tall)

        let mid = bar + (foot - 10) / 2
        var x = w - 10
        for b in pushes.reversed() { x -= b.frame.width; b.setFrameOrigin(NSPoint(x: x, y: mid - b.frame.height / 2)); x -= 6 }
        chip.frame = NSRect(x: 10, y: mid - high / 2, width: max(0, min(whole, x - 18)), height: high); chip.layer!.cornerRadius = picture == nil ? high / 2 : 10
        icon.isHidden = pic == 0; icon.frame = NSRect(x: pad, y: picture == nil ? 5 : pad, width: pic, height: picture == nil ? 16 : high - 2 * pad)
        let from = pad + (pic > 0 ? pic + 7 : 3), tallest = ceil(about.attributedStringValue.size().height)
        about.frame = NSRect(x: from, y: ((high - tallest) / 2).rounded(), width: max(0, chip.frame.width - from - extra), height: tallest)
        along.setFrameOrigin(NSPoint(x: chip.frame.width - 22, y: (high - 18) / 2))
        level(0)
    }

    /// The other pill has the same place while an app is being used. This one goes below it.
    private func under(_ screen: NSRect) -> CGFloat {
        let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
        let top = CGDisplayBounds(CGMainDisplayID()).height - screen.maxY
        for w in all where (w[kCGWindowOwnerName as String] as? String)?.hasPrefix("cuacode-mac") == true && (w[kCGWindowLayer as String] as? Int ?? 0) > 0 {
            guard let d = w[kCGWindowBounds as String] as! CFDictionary?, let b = CGRect(dictionaryRepresentation: d) else { continue }
            if b.width < 700, b.minY < top + 40 { return b.maxY - top }
        }
        return 0
    }
    func level(_ v: Float) {
        CATransaction.begin(); CATransaction.setAnimationDuration(0.08)
        for (i, b) in bars.enumerated() {
            let tall = 4 + CGFloat(min(1, v * 9)) * 16 * [0.55, 0.85, 1, 0.8, 0.5][i]
            b.frame = CGRect(x: 16 + CGFloat(i) * 5, y: (bar - tall) / 2, width: 3, height: tall)
        }
        CATransaction.commit()
    }
    func hide(after s: Double) {
        gone += 1; let mine = gone
        DispatchQueue.main.asyncAfter(deadline: .now() + s) { [self] in
            guard gone == mine else { return }
            NSAnimationContext.runAnimationGroup({ $0.duration = 0.2; panel.animator().alphaValue = 0 }, completionHandler: { [self] in if gone == mine { panel.orderOut(nil) } })
        }
    }
}
