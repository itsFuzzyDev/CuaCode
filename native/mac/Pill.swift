// What a person sees of the agent's work: the pill that says an app is being used, the live
// view it opens into. All of it on the main thread.
import AppKit

/// Measured from its top, which is the part that stays where it is.
private final class Face: NSView { override var isFlipped: Bool { true } }

final class Pill: NSObject {
    static let shared = Pill()
    var onStop: () -> Void = {}, onChat: () -> Void = {}
    private(set) var watching = false

    private var panel: NSPanel?, face: NSView = Face(), icon = NSImageView(), words = NSTextField(labelWithString: "")
    private var watch = NSButton(), stop = NSButton(), chat = NSButton(), view = NSView(), picture = CALayer(), arrow = ArrowLayer()
    private var shape = CGSize(width: 900, height: 620), moved = false
    private var since: Double = 0, stacked = false, posted: PillSpot?, stackTimer: Timer?
    private var watchClaim: Double?

    private let excuse = NSTextField(wrappingLabelWithString: "")
    private var more = NSTextField(labelWithString: ""), greeting = false, ending = 0, resting = false, drawn = false, hidden = Date.distantPast, edge: NSPanel?, using = "", doing = "", widest: CGFloat = 0, goal = NSRect.zero

    private let high: CGFloat = 38, wide: CGFloat = 440

    private func button(_ title: String, _ color: NSColor, _ weight: NSFont.Weight, _ action: Selector) -> NSButton {
        let b = NSButton(title: title, target: self, action: action)
        b.isBordered = false; b.setButtonType(.momentaryChange)
        name(b, title, color, weight)
        return b
    }
    private func name(_ b: NSButton, _ title: String, _ color: NSColor, _ weight: NSFont.Weight) {
        b.setAccessibilityLabel(title)
        b.attributedTitle = NSAttributedString(string: title, attributes: [.foregroundColor: color, .font: NSFont.systemFont(ofSize: 13, weight: weight)])
        b.sizeToFit()
    }

    private func build() -> NSPanel {
        let p = NSPanel(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        p.isOpaque = false; p.backgroundColor = .clear; p.level = .statusBar; p.hasShadow = true
        p.hidesOnDeactivate = false; p.isReleasedWhenClosed = false; p.isMovableByWindowBackground = true
        p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
        p.appearance = NSAppearance(named: .darkAqua)
        face.wantsLayer = true
        face.layer!.backgroundColor = NSColor(white: 0.08, alpha: 0.97).cgColor
        face.layer!.cornerRadius = high / 2; face.layer!.cornerCurve = .continuous; face.layer!.masksToBounds = true
        icon.imageScaling = .scaleProportionallyUpOrDown
        words.font = .systemFont(ofSize: 13, weight: .medium); words.textColor = .white; words.lineBreakMode = .byTruncatingTail
        watch = button("Watch", NSColor(white: 1, alpha: 0.75), .medium, #selector(toggle))
        stop = button("Stop", .systemRed, .semibold, #selector(halt))
        chat = button("Open chat", NSColor(white: 1, alpha: 0.75), .medium, #selector(open))
        view.wantsLayer = true
        picture.contentsGravity = .resizeAspect; picture.backgroundColor = NSColor(white: 0.03, alpha: 1).cgColor
        picture.cornerRadius = 8; picture.masksToBounds = true
        view.layer!.addSublayer(picture)
        picture.addSublayer(arrow); arrow.isHidden = true
        more.font = .systemFont(ofSize: 12.5); more.textColor = NSColor(white: 1, alpha: 0.62); more.lineBreakMode = .byTruncatingTail
        view.addSubview(chat); view.addSubview(excuse)
        excuse.alignment = .center; excuse.font = .systemFont(ofSize: 12); excuse.textColor = NSColor(white: 1, alpha: 0.6); excuse.maximumNumberOfLines = 4; excuse.isHidden = true
        [icon, words, more, watch, stop, view].forEach(face.addSubview)
        for s in [watch, stop] { s.autoresizingMask = [.minXMargin] }
        view.autoresizingMask = [.minXMargin, .maxXMargin]; view.isHidden = true
        p.contentView = face
        return p
    }

    func show(_ app: NSRunningApplication, shape s: CGSize) {
        let p = panel ?? build(), first = panel == nil || !p.isVisible || ending != 0
        panel = p; ending = 0
        if first { since = Date().timeIntervalSince1970 }
        if resting { resting = false; name(stop, "Stop", .systemRed, .semibold) }
        icon.image = app.icon; using = app.localizedName ?? "an app"
        if s.width > 0, s.height > 0 { shape = s }
        // A small pill turning up says nothing to somebody who is looking elsewhere. So it says
        // it large first, and again whenever it has been away for a while.
        // Not over a film: with something full screen the small one is enough.
        let alone = PillStack.shared.spots().allSatisfy { $0.pid == getpid() }
        if first, alone, Style.announce, Date().timeIntervalSince(hidden) > 120, !Private.fullScreen(on: p.screen ?? NSScreen.main) { greet() }
        lay(animated: !first, first: first)
        if first {
            p.alphaValue = 0; p.orderFrontRegardless()
            NSAnimationContext.runAnimationGroup { $0.duration = 0.18; p.animator().alphaValue = 1 }
        }
    }

    /// What is being done or thought about right now, for somebody who is not at the chat.
    func say(_ text: String) {
        let line = text.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        guard line != doing, panel?.isVisible == true, ending == 0 else { return }
        doing = line
        // Under the large one it is too much to read at once.
        if !greeting { lay(animated: true) }
    }

    private func greet() {
        greeting = true
        glow()
        DispatchQueue.main.asyncAfter(deadline: .now() + 3.2) { [self] in
            greeting = false
            if ending == 0, panel?.isVisible == true { lay(animated: true) }
        }
    }

    /// The edge of the screen, lit for as long as the large pill is there. Nothing in it can be
    /// clicked, and everything under it can.
    private func glow() {
        guard let screen = NSScreen.main else { return }
        let g = NSPanel(contentRect: screen.frame, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        g.isOpaque = false; g.backgroundColor = .clear; g.hasShadow = false; g.ignoresMouseEvents = true; g.level = .statusBar
        g.hidesOnDeactivate = false; g.isReleasedWhenClosed = false; g.animationBehavior = .none
        g.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
        let v = NSView(frame: NSRect(origin: .zero, size: screen.frame.size)), w = v.frame.width, h = v.frame.height, deep: CGFloat = 54
        v.wantsLayer = true
        for (frame, from, to) in [(CGRect(x: 0, y: 0, width: w, height: deep), CGPoint(x: 0.5, y: 0), CGPoint(x: 0.5, y: 1)), (CGRect(x: 0, y: h - deep, width: w, height: deep), CGPoint(x: 0.5, y: 1), CGPoint(x: 0.5, y: 0)),
                                  (CGRect(x: 0, y: 0, width: deep, height: h), CGPoint(x: 0, y: 0.5), CGPoint(x: 1, y: 0.5)), (CGRect(x: w - deep, y: 0, width: deep, height: h), CGPoint(x: 1, y: 0.5), CGPoint(x: 0, y: 0.5))] {
            let l = CAGradientLayer(); l.frame = frame; l.startPoint = from; l.endPoint = to
            l.colors = [0.75, 0.24, 0.0].map { Arrow.light.copy(alpha: $0)! }; l.locations = [0, 0.35, 1]
            v.layer!.addSublayer(l)
        }
        g.contentView = v; g.alphaValue = 0
        edge?.orderOut(nil); edge = g
        g.orderFrontRegardless()
        NSAnimationContext.runAnimationGroup { $0.duration = 0.3; g.animator().alphaValue = 1 }
        DispatchQueue.main.asyncAfter(deadline: .now() + 2.7) { [self] in dim(g) }
    }
    private func dim(_ g: NSPanel) {
        NSAnimationContext.runAnimationGroup({ $0.duration = 0.6; g.animator().alphaValue = 0 }, completionHandler: { [self] in g.orderOut(nil); if edge === g { edge = nil } })
    }

    /// Says that it is over before it goes, so that nobody has to wonder.
    func hide() {
        guard let p = panel, p.isVisible, ending == 0 else { return }
        ending = Int.random(in: 1...Int.max); let mine = ending
        greeting = false; watching = false; watchClaim = nil; hidden = Date(); doing = ""; widest = 0
        if let edge { dim(edge) }
        lay(animated: true)
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.6) { [self] in
            guard ending == mine else { return }
            // What was drawn outlasts the turn, and this is where it is taken away.
            if drawn { resting = true; name(stop, "Clear", NSColor(white: 1, alpha: 0.75), .medium); lay(animated: true) } else { fade() }
        }
    }
    private func fade() {
        guard let p = panel else { return }
        let mine = ending
        NSAnimationContext.runAnimationGroup({ $0.duration = 0.25; p.animator().alphaValue = 0 }, completionHandler: { [self] in
            guard ending == mine else { return }
            p.orderOut(nil); ending = 0; picture.contents = nil; resting = false
            stackTimer?.invalidate(); stackTimer = nil; PillStack.shared.remove(pid: getpid()); posted = nil; stacked = false; since = 0; watching = false; watchClaim = nil
            name(watch, "Watch", NSColor(white: 1, alpha: 0.75), .medium); name(stop, "Stop", .systemRed, .semibold)
        })
    }

    /// Whether there are drawings on some window.
    func drawings(_ any: Bool) { drawn = any; if resting, !any { fade() } }
    /// The middle of its lower edge, or where that would be.
    func foot(_ screen: NSScreen) -> NSPoint {
        if let panel, panel.isVisible { return NSPoint(x: goal.midX, y: goal.minY) }
        return NSPoint(x: screen.visibleFrame.midX, y: screen.visibleFrame.maxY)
    }

    private func lay(animated: Bool, first: Bool = false) {
        guard let p = panel, let screen = p.screen ?? NSScreen.main else { return }
        let over = ending != 0, large = greeting && !watching
        words.stringValue = resting ? "Drawings are still up" : over ? "CuaCode is done" : large ? "CuaCode is using your computer" : doing.isEmpty ? "CuaCode is using \(using)" : doing
        words.font = .systemFont(ofSize: large ? 17 : 13, weight: large ? .semibold : .medium)
        more.stringValue = "Working in \(using) in the background"
        words.sizeToFit(); more.sizeToFit()
        if !over, !large {
            // As wide as the widest so far: a pill that changes its size with every word is a thing
            // that keeps moving at the edge of somebody's eye.
            widest = max(widest, min(words.frame.width.rounded(.up), 300))
            words.setFrameSize(NSSize(width: widest, height: words.frame.height))
        }
        let bar: CGFloat = large ? 66 : high, left: CGFloat = large ? 66 : 38
        let small = resting ? left + words.frame.width + 18 + stop.frame.width + 18 : over ? left + words.frame.width + 18
            : left + max(words.frame.width, large ? more.frame.width : 0) + 18 + watch.frame.width + 14 + stop.frame.width + 18
        let w = (watching ? max(wide, small) : small).rounded(.up)
        let tall = min((max(wide, small) - 16) * shape.height / shape.width, screen.visibleFrame.height * 0.5).rounded()
        let h = watching ? high + tall + 8 + 30 : bar
        let v = screen.visibleFrame
        // Every visible pill posts its size, and the column is laid out from those sizes. The
        // oldest chat stays on top, and a pill that grows pushes the ones below it down.
        let spot = PillSpot(pid: getpid(), since: since, width: Double(w), height: Double(h), watching: watchClaim)
        if spot != posted { PillStack.shared.write(spot); posted = spot }
        let spots = PillStack.shared.spots(), crowded = spots.count > 1
        let slots = PillStack.frames(for: spots, in: v)
        var f: NSRect
        if crowded || stacked, let slot = slots[spot.pid] {
            f = slot
            moved = true
        } else {
            // Alone, it keeps its middle and its top, wherever it was dragged to.
            let mid = first && !moved ? v.midX : goal.midX, top = first && !moved ? v.maxY - 8 : p.frame.maxY
            moved = moved || !first
            f = NSRect(x: (mid - w / 2).rounded(), y: top - h, width: w, height: h)
            f.origin.x = max(v.minX + 4, min(f.origin.x, v.maxX - f.width - 4)); f.origin.y = max(v.minY + 4, f.origin.y)
        }
        stacked = crowded
        p.isMovableByWindowBackground = !crowded
        watchStack()
        more.isHidden = !large; watch.isHidden = over; stop.isHidden = over && !resting
        if !animated { p.setFrame(f, display: false) }
        goal = f
        // Everything goes to its place at once, held to the top and to its own side, and then only
        // the window's edge moves. Two things that moved by themselves would not keep step.
        let now = face.bounds.width
        func level(_ s: NSView) -> CGFloat { ((bar - s.frame.height) / 2).rounded() }
        icon.frame = large ? NSRect(x: 16, y: 14, width: 38, height: 38) : NSRect(x: 11, y: 10, width: 18, height: 18)
        words.setFrameOrigin(NSPoint(x: left, y: large ? 13 : level(words)))
        more.setFrameOrigin(NSPoint(x: left, y: 36))
        stop.setFrameOrigin(NSPoint(x: now - 18 - stop.frame.width, y: level(stop)))
        watch.setFrameOrigin(NSPoint(x: stop.frame.minX - 14 - watch.frame.width, y: level(watch)))
        if watching || !animated {
            view.frame = NSRect(x: ((now - max(wide, small) + 16) / 2).rounded(), y: high, width: max(wide, small) - 16, height: tall + 38)
            chat.setFrameOrigin(NSPoint(x: 8, y: 15 - chat.frame.height / 2))
            CATransaction.begin(); CATransaction.setDisableActions(true); picture.frame = CGRect(x: 0, y: 38, width: view.bounds.width, height: tall); excuse.frame = CGRect(x: 24, y: 38 + tall / 2 - 32, width: view.bounds.width - 48, height: 64); CATransaction.commit()
        }
        let round = large ? 24 : high / 2
        guard animated else { face.layer!.cornerRadius = round; view.alphaValue = watching ? 1 : 0; return }
        if watching { view.isHidden = false }
        let turn = CABasicAnimation(keyPath: "cornerRadius")
        turn.fromValue = face.layer!.cornerRadius; turn.duration = 0.24
        face.layer!.cornerRadius = round; face.layer!.add(turn, forKey: "round")
        NSAnimationContext.runAnimationGroup({
            $0.duration = 0.24; $0.timingFunction = CAMediaTimingFunction(controlPoints: 0.2, 0.8, 0.2, 1)
            p.animator().setFrame(f, display: true)
            view.animator().alphaValue = watching ? 1 : 0
        }, completionHandler: { [self] in
            if !watching { view.isHidden = true }
            p.invalidateShadow()
        })
    }

    private func watchStack() {
        guard stackTimer == nil else { return }
        let t = Timer(timeInterval: 0.1, repeats: true) { [weak self] _ in self?.stackMoved() }
        RunLoop.main.add(t, forMode: .common); stackTimer = t
    }

    /// Another chat joined or left, changed its pill's height, or asked for the live view. Take
    /// this pill's row in the new column, and make sure only one pill shows the live view.
    private func stackMoved() {
        guard let p = panel, p.isVisible, let screen = p.screen ?? NSScreen.main else { return }
        let spots = PillStack.shared.spots(), crowded = spots.count > 1
        if watchClaim != nil {
            if let winner = PillStack.watcher(spots), winner != getpid() {
                // A newer press of Watch takes over. The other pill expands once this one lets go.
                watchClaim = nil; watching = false
                name(watch, "Watch", NSColor(white: 1, alpha: 0.75), .medium)
                lay(animated: true)
                CATransaction.begin(); CATransaction.setDisableActions(true); cursor(Cursor.shared.pose()); CATransaction.commit()
                return
            }
            if !watching, !spots.contains(where: { $0.pid != getpid() && $0.watching != nil }) {
                // Every older watcher has let go, so this one can open its live view now.
                watching = true
                lay(animated: true)
                CATransaction.begin(); CATransaction.setDisableActions(true); cursor(Cursor.shared.pose()); CATransaction.commit()
                Live.shared.nudge()
                return
            }
        }
        guard crowded || stacked else { return }
        guard let slot = PillStack.frames(for: spots, in: screen.visibleFrame)[getpid()] else { return }
        guard slot != goal || crowded != stacked else { return }
        lay(animated: true)
    }

    /// Why there is nothing to see, where the picture would be.
    func blank(_ why: String) { picture.contents = nil; excuse.stringValue = why; excuse.isHidden = false }

    /// Kept while it is closed too, so that it opens on a picture and not on black.
    func feed(_ image: CGImage) {
        CATransaction.begin(); CATransaction.setDisableActions(true); picture.contents = image; CATransaction.commit()
        excuse.isHidden = true
    }

    /// Over the live view, where the picture is that much smaller than the window. The cursor is
    /// not made as small as that, or nobody would see it.
    func cursor(_ p: Pose?) {
        arrow.isHidden = p == nil || !watching
        guard let p, watching, shape.width > 0, shape.height > 0 else { return }
        let b = picture.bounds, k = min(b.width / shape.width, b.height / shape.height), size = CGSize(width: shape.width * k, height: shape.height * k)
        arrow.position = CGPoint(x: (b.width - size.width) / 2 + p.at.x * k, y: b.height - (b.height - size.height) / 2 - p.at.y * k)
        arrow.take(p); arrow.transform = CATransform3DMakeScale(0.8 * Style.size, 0.8 * Style.size, 1)
    }
    func restyle() { arrow.restyle() }

    @objc private func toggle() {
        if watchClaim == nil {
            watchClaim = Date().timeIntervalSince1970
            // If another pill has the live view, this one waits for it to let go. No two are open.
            watching = !PillStack.shared.spots().contains { $0.pid != getpid() && $0.watching != nil }
        } else {
            watchClaim = nil; watching = false
        }
        name(watch, watchClaim == nil ? "Watch" : "Hide", NSColor(white: 1, alpha: 0.75), .medium)
        lay(animated: true)
        CATransaction.begin(); CATransaction.setDisableActions(true); cursor(Cursor.shared.pose()); CATransaction.commit()
        Live.shared.nudge()
    }
    @objc private func halt() { if resting { return Marks.shared.clear() }; greeting = false; words.stringValue = "Stopping"; onStop() }
    @objc private func open() { onChat() }
}
