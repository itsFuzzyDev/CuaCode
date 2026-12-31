// The board: a drawing that is on no app's window, such as how the parts of something fit together.
// It is over everything, can be dragged, and stays until the person closes it or the agent clears it.
import AppKit

final class Canvas: NSObject {
    static let shared = Canvas()
    static let size = CGSize(width: 900, height: 560), back = CGColor(gray: 0.11, alpha: 1)
    private typealias One = (mark: Mark, card: CGRect)
    private let lock = NSLock()
    private var up: [One] = []
    // Only on the main thread.
    private var panel: NSPanel?, sheet: NSView?

    private var all: [One] { lock.lock(); defer { lock.unlock() }; return up }
    var names: [String] { all.map { $0.mark.name + " on the board" } }

    /// One mark as it was asked for, or what is wrong with it. `before` are those of the same call.
    func mark(_ m: [String: Any], _ before: [Mark]) throws -> Mark {
        let whole = CGRect(origin: .zero, size: Canvas.size), note = m["note"] as? String ?? ""
        let boxes = all.map(\.mark) + before
        func numbers(_ v: Any?) -> [Double]? { (v as? [Any]).flatMap { a in let n = a.compactMap { ($0 as? NSNumber)?.doubleValue }; return n.count == a.count ? n : nil } }
        func point(_ v: Any?) throws -> CGPoint {
            guard let a = numbers(v), a.count == 2 else { throw Failure("a place on the board is [x, y]. There are no numbered elements on it.") }
            let p = CGPoint(x: a[0], y: a[1])
            guard whole.contains(p) else { throw Failure("\(Int(a[0])),\(Int(a[1])) is off the board, which is \(Int(whole.width)) by \(Int(whole.height)).") }
            return p
        }
        func part(_ v: Any?) throws -> CGRect {
            if let a = numbers(v), a.count == 4 {
                let r = CGRect(x: a[0], y: a[1], width: a[2], height: a[3])
                guard a[2] >= 4, a[3] >= 4, whole.contains(r) else { throw Failure("[x, y, width, height] has to be on the board, which is \(Int(whole.width)) by \(Int(whole.height)).") }
                return r
            }
            let p = try point(v)
            return CGRect(x: p.x - 13, y: p.y - 13, width: 26, height: 26)
        }
        func end(_ v: Any) throws -> CGRect {
            if let s = v as? String {
                guard let r = boxes.last(where: { $0.label == s })?.on else { throw Failure("there is no box with the label \"\(s)\". Boxes come before the arrows between them.") }
                return r
            }
            let p = try point(v)
            return CGRect(x: p.x, y: p.y, width: 0, height: 0)
        }
        for (key, kind) in [("circle", .circle), ("box", .box), ("highlight", .highlight), ("underline", .underline)] as [(String, Mark.Kind)] {
            if let v = m[key] { return Mark(kind: kind, note: note, on: try part(v)) }
        }
        if let v = m["arrow"] {
            guard let a = v as? [Any], a.count == 2 else { throw Failure("arrow takes where it comes from and where it goes.") }
            let from = try end(a[0]), to = try end(a[1])
            guard let path = Mark.between(from, to) else { throw Failure("the two ends of the arrow are too close to each other.") }
            return Mark(kind: .arrow, note: note, on: to, path: path)
        }
        if let v = m["line"] {
            guard let a = v as? [Any], a.count >= 2, a.count <= 200 else { throw Failure("line takes a list of places it goes through, each [x, y].") }
            let path = try a.map(point), xs = path.map(\.x), ys = path.map(\.y)
            return Mark(kind: .line, note: note, on: CGRect(x: xs.min()!, y: ys.min()!, width: max(1, xs.max()! - xs.min()!), height: max(1, ys.max()! - ys.min()!)), path: path)
        }
        guard !note.isEmpty else { throw Failure("a mark has one of circle, box, highlight, underline, arrow, line or note.") }
        guard let at = m["at"] else { return Mark(kind: .note, note: note) }
        return Mark(kind: .note, note: note, exact: true, on: try part(at))
    }

    /// Adds to what is there, and says how many of the oldest had to go for it.
    func add(_ marks: [Mark]) -> Int {
        lock.lock()
        var taken = up.flatMap { [$0.card] + $0.mark.covers }.filter { !$0.isEmpty } + marks.flatMap(\.covers)
        for m in marks {
            let card = m.note.isEmpty ? .zero : m.card("", in: Canvas.size, not: taken, board: true)
            if !card.isEmpty { taken.append(card) }
            up.append((m, card))
        }
        let gone = max(0, up.count - Marks.most)
        up.removeFirst(gone)
        let now = up
        lock.unlock()
        DispatchQueue.main.async { self.draw(now, new: marks.count) }
        return gone
    }
    func picture() -> CGImage? { Paint.picture(all.map { ($0.mark, $0.card, "", .zero) }, over: nil, wide: Int(Canvas.size.width), high: Int(Canvas.size.height), scale: 1) }
    func clear() {
        lock.lock(); let had = !up.isEmpty; up = []; lock.unlock()
        if had { DispatchQueue.main.async { self.hide() } }
    }

    // MARK: on the main thread

    private func draw(_ marks: [One], new: Int) {
        // Cleared again before this had its turn.
        guard !all.isEmpty else { return }
        let p = panel ?? build()
        sheet?.removeFromSuperview()
        let whole = Upright(frame: NSRect(origin: .zero, size: Canvas.size)); whole.wantsLayer = true
        for (i, one) in marks.enumerated() {
            let v = Upright(frame: whole.bounds); v.wantsLayer = true
            Paint.fill(v, one.mark, "", one.card, board: true)
            whole.addSubview(v)
            let n = i - (marks.count - new)
            if n >= 0 { Paint.animate(v, after: Double(n) * min(0.2, 2.4 / Double(max(1, new)))) }
        }
        p.contentView!.addSubview(whole, positioned: .below, relativeTo: p.contentView!.subviews.last); sheet = whole
        p.orderFrontRegardless()
    }

    private func build() -> NSPanel {
        let on = (NSScreen.main ?? NSScreen.screens[0]).visibleFrame, s = Canvas.size
        let p = clearPanel(NSRect(x: on.midX - s.width / 2, y: on.midY - s.height / 2, width: s.width, height: s.height))
        p.level = .floating; p.hasShadow = true; p.isMovableByWindowBackground = true
        p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle]
        let v = Upright(frame: NSRect(origin: .zero, size: s)); v.wantsLayer = true
        v.layer!.backgroundColor = Canvas.back; v.layer!.cornerRadius = 16; v.layer!.cornerCurve = .continuous; v.layer!.masksToBounds = true
        v.layer!.borderColor = NSColor(white: 1, alpha: 0.14).cgColor; v.layer!.borderWidth = 0.5
        let x = NSButton(image: NSImage(systemSymbolName: "xmark.circle.fill", accessibilityDescription: "Close")!, target: self, action: #selector(closed))
        x.isBordered = false; x.contentTintColor = NSColor(white: 1, alpha: 0.5); x.toolTip = "Close"; x.frame = NSRect(x: 8, y: 8, width: 22, height: 22)
        v.addSubview(x); p.contentView = v
        panel = p
        return p
    }
    @objc private func closed() { clear() }
    private func hide() {
        // Something new was drawn meanwhile.
        guard all.isEmpty, let p = panel else { return }
        panel = nil; sheet = nil
        NSAnimationContext.runAnimationGroup({ $0.duration = 0.2; p.animator().alphaValue = 0 }, completionHandler: { p.orderOut(nil) })
    }
}
