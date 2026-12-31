// What the agent draws over a window to show somebody something, and the card it says something on
// where the chat is not in view. All of it is over the window and none of it in the way: a click
// goes through to what is under it. Pictures of a window are of that window alone, so what was
// drawn is painted into the one that `show` gives back, for the agent to check. What has no window
// to be on is drawn on a board of its own (`Canvas.swift`).
import AppKit
import ApplicationServices

/// One thing to draw. Places are in the window, from its top left corner.
struct Mark {
    enum Kind { case circle, box, highlight, underline, arrow, line, note }
    var kind: Kind
    var note = ""
    /// Words inside a box.
    var label = ""
    /// One of `Paint.names`, or none for the colour of the cursor.
    var color: String?
    var fill = false
    /// A note that is to be at its place, and not beside it.
    var exact = false
    /// What it is on, in words, for the agent.
    var about = ""
    /// What it is around or points at. A note without a place has none.
    var on: CGRect?
    /// Where an arrow comes from and goes to, or every place a line goes through.
    var path: [CGPoint] = []
    /// What the place belongs to, so that it goes along when a page is scrolled.
    var anchor: AXUIElement?
    /// Whether a click on what it is on is what it asks for.
    var press = false

    /// What words should not be put on. A line covers where it goes and not the whole of its frame:
    /// an upright one has a frame with no width, and notes were put right over it.
    var covers: [CGRect] {
        guard kind == .line || kind == .arrow, path.count > 1 else { return on.map { [$0] } ?? [] }
        return zip(path, path.dropFirst()).flatMap { a, b -> [CGRect] in
            let n = max(1, min(80, Int(hypot(b.x - a.x, b.y - a.y) / 14)))
            return (0...n).map { let k = CGFloat($0) / CGFloat(n); return CGRect(x: a.x + (b.x - a.x) * k - 8, y: a.y + (b.y - a.y) * k - 8, width: 16, height: 16) }
        }
    }
    /// Where its words go, among what is there already.
    func card(_ of: String, in size: CGSize, not taken: [CGRect], board: Bool = false) -> CGRect {
        let s = Note.size(note, of, dot: color != nil)
        if exact, let on { return Note.inside(CGRect(x: on.midX - s.width / 2, y: on.midY - s.height / 2, width: s.width, height: s.height), size) }
        let mid = path.count == 2 ? CGPoint(x: (path[0].x + path[1].x) / 2, y: (path[0].y + path[1].y) / 2) : nil
        return Note.place(s, by: on, tail: kind == .arrow ? (board ? mid : path.first) : nil, in: size, not: taken)
    }
    /// In words, for the agent.
    var name: String {
        let what = ["\(kind)", label.isEmpty ? "" : "\"\(label.prefix(40))\"", about.isEmpty ? "" : "on \(about)"].filter { !$0.isEmpty }.joined(separator: " ")
        return note.isEmpty ? what : "\(what) saying \"\(note.prefix(60))\""
    }
    /// From the edge of one thing to the edge of another. Nil when they are too close.
    static func between(_ from: CGRect, _ to: CGRect) -> [CGPoint]? {
        func edge(_ r: CGRect, _ dx: CGFloat, _ dy: CGFloat) -> CGPoint {
            guard r.width > 0 || r.height > 0 else { return CGPoint(x: r.midX, y: r.midY) }
            let k = min(1, min((r.width / 2 + 6) / max(abs(dx), 0.01), (r.height / 2 + 6) / max(abs(dy), 0.01)))
            return CGPoint(x: r.midX + dx * k, y: r.midY + dy * k)
        }
        let dx = to.midX - from.midX, dy = to.midY - from.midY
        let a = edge(from, dx, dy), b = edge(to, -dx, -dy)
        // Past each other, the two of them overlap.
        guard (b.x - a.x) * dx + (b.y - a.y) * dy > 0, hypot(b.x - a.x, b.y - a.y) > 14 else { return nil }
        return [a, b]
    }
}

/// The marks on one window. Only the queue of `Marks` touches these.
private final class Board {
    struct One { let id: Int, mark: Mark, from: CGPoint, clip: AXUIElement?, page: AXUIElement?; var of = "", card = CGRect.zero, shift = CGPoint.zero, shown = false, later = false, hidden = false, series = 0, turn = 0, lost: Date? }
    let id: UInt32, pid: pid_t, root: AXUIElement, window: AXUIElement, sheet = Sheet()
    var frame: CGRect, marks: [One] = [], missed: Date?
    init(_ t: Target) { id = t.id; pid = t.pid; window = t.window; frame = t.frame; root = AXUIElementCreateApplication(t.pid); AXUIElementSetMessagingTimeout(root, 0.4) }
}

final class Marks {
    static let shared = Marks()
    private let queue = DispatchQueue(label: "marks")
    private var boards: [UInt32: Board] = [:], ended: [Int: String] = [:]
    private var count = 0, chat = "", touched = Date(), timer: DispatchSourceTimer?, quickUntil = Date.distantPast, quick = false, checked = Date.distantPast
    /// More than this is a mess and not an explanation. The oldest go first.
    static let most = 40
    /// How long they stay with nobody saying anything in the chat.
    private static let longest = 1800.0

    // MARK: asked from the queue of requests

    /// The chat a request is from. What another one drew is not for this one.
    func from(_ c: String) { queue.sync { if c != chat { chat = c; drop { _ in true }; Canvas.shared.clear() }; touched = Date() } }

    /// Puts them up, each once the one before it was clicked where that is asked for. Says how many
    /// older ones had to go for it.
    func add(_ marks: [Mark], to t: Target, inTurn: Bool) -> (ids: [Int], gone: Int) {
        queue.sync {
            touched = Date()
            let b = boards[t.id] ?? Board(t); boards[t.id] = b; b.frame = t.frame
            var ids: [Int] = [], taken = b.marks.flatMap { one in ([one.card] + one.mark.covers).map { $0.offsetBy(dx: one.shift.x, dy: one.shift.y) } }.filter { !$0.isEmpty }
            let turns = marks.filter(\.press).count
            // Nothing is put on top of what the others are about.
            taken += inTurn ? [] : marks.flatMap(\.covers)
            var turn = 0
            let first = count + 1
            for (n, m) in marks.enumerated() {
                count += 1; ids.append(count)
                if m.press { turn += 1 }
                let from = m.anchor.flatMap(place).map { CGPoint(x: $0.minX - b.frame.minX, y: $0.minY - b.frame.minY) } ?? .zero
                var one = Board.One(id: count, mark: m, from: from, clip: m.anchor.flatMap { Marks.above($0, "AXScrollArea", last: false) }, page: m.anchor.flatMap { Marks.above($0, "AXWebArea", last: true) })
                // An app that hangs must not hold up all of this for long.
                for e in [one.mark.anchor, one.clip, one.page] { if let e { AXUIElementSetMessagingTimeout(e, 0.3) } }
                one.later = inTurn && turn > 1
                // What comes with a step goes with it.
                if inTurn { (one.series, one.turn) = (first, max(turn, 1)) }
                let of = inTurn && turns > 1 && m.press ? "\(turn) of \(turns)" : ""
                if !m.note.isEmpty {
                    one.of = of
                    one.card = m.card(of, in: b.frame.size, not: taken)
                    if !inTurn { taken.append(one.card) }
                }
                let id = count, card = one.card, after = inTurn ? 0 : Double(n) * min(0.2, 2.4 / Double(marks.count))
                b.marks.append(one)
                DispatchQueue.main.async { b.sheet.make(id, m, of: of, card: card, after: after) }
            }
            let all = boards.values.flatMap { b in b.marks.map { $0.id } }.sorted()
            let gone = max(0, all.count - Marks.most)
            if gone > 0 { let old = Set(all.dropLast(Marks.most)); drop { old.contains($0) } }
            tick(); run(); tell()
            return (ids, gone)
        }
    }

    /// The picture of a window with what is drawn on it.
    func painted(_ window: UInt32, _ image: CGImage, _ scale: Double) -> CGImage? {
        let up = queue.sync { boards[window].map { b in b.marks.filter { $0.shown && !$0.later }.map { ($0.mark, $0.card, $0.of, $0.shift) } } } ?? []
        return Paint.picture(up, over: image, wide: image.width, high: image.height, scale: scale)
    }

    /// Those that wait for a click, of these or of all there are.
    func open(_ ids: [Int]?) -> [Int] { queue.sync { boards.values.flatMap(\.marks).filter { $0.mark.press && (ids?.contains($0.id) ?? true) }.map(\.id) } }
    /// What became of one that is gone.
    func end(_ id: Int) -> String? { queue.sync { ended[id] } }
    /// What is up, in words.
    var names: [String] {
        queue.sync { boards.values.flatMap(\.marks).sorted { $0.id < $1.id }.filter { !$0.later }.map(\.mark.name) } + Canvas.shared.names
    }
    /// Not waited for: the Stop on the pill does this, and an app that hangs would hold that up.
    func clear() { queue.async { self.drop { _ in true } }; Canvas.shared.clear(); DispatchQueue.main.async { Card.shared.hide() } }
    func turnOver() { queue.sync { touched = Date() } }

    // MARK: on its own queue

    private func drop(_ why: String = "cleared", _ which: (Int) -> Bool) {
        for b in boards.values {
            let out = b.marks.filter { which($0.id) }.map(\.id)
            guard !out.isEmpty else { continue }
            out.forEach { ended[$0] = why }
            b.marks.removeAll { out.contains($0.id) }
            advance(b)
            let empty = b.marks.isEmpty
            if empty { boards[b.id] = nil }
            DispatchQueue.main.async { out.forEach(b.sheet.drop); if empty { b.sheet.close() } }
        }
        if boards.isEmpty { timer?.cancel(); timer = nil }
        tell()
    }
    /// The next step of each list comes up once nothing of the one before it is left to click.
    private func advance(_ b: Board) {
        for series in Set(b.marks.filter(\.later).map(\.series)) {
            guard !b.marks.contains(where: { $0.series == series && !$0.later && $0.mark.press }),
                  let turn = b.marks.filter({ $0.series == series && $0.later }).map(\.turn).min() else { continue }
            for i in b.marks.indices where b.marks[i].series == series && b.marks[i].turn == turn {
                b.marks[i].later = false
                // Further down in the page it would be up where nobody sees it.
                if b.marks[i].mark.press, let a = b.marks[i].mark.anchor, let r = place(a), !b.frame.contains(CGPoint(x: r.midX, y: r.midY)) {
                    AXUIElementPerformAction(a, "AXScrollToVisible" as CFString)
                }
            }
        }
    }
    private func tell() { let any = !boards.isEmpty; DispatchQueue.main.async { Pill.shared.drawings(any) } }

    /// Whether the app says that this is no longer there. One that does not answer says nothing.
    private func gone(_ e: AXUIElement) -> Bool {
        var v: CFTypeRef?
        return [.invalidUIElement, .noValue].contains(AXUIElementCopyAttributeValue(e, "AXRole" as CFString, &v))
    }
    private func place(_ e: AXUIElement) -> CGRect? { rect(attr(e, "AXPosition"), attr(e, "AXSize")) }
    /// The nearest thing of this role that it is in, or the outermost.
    private static func above(_ e: AXUIElement, _ role: String, last: Bool) -> AXUIElement? {
        var at: AXUIElement? = e, found: AXUIElement?, n = 0
        while let here = at, n < 60 {
            n += 1
            if attr(here, "AXRole") as? String == role { found = here; if !last { break } }
            at = element(attr(here, "AXParent"))
        }
        return found
    }

    private func run() {
        let want = Date() < quickUntil
        if timer != nil, want == quick { return }
        timer?.cancel(); quick = want
        guard !boards.isEmpty else { timer = nil; return }
        let s = DispatchSource.makeTimerSource(queue: queue)
        // Nobody says when a window of another app has moved or was scrolled, so it is looked at,
        // and more often for as long as it goes on.
        s.schedule(deadline: .now() + (want ? 0.016 : 0.1), repeating: want ? 0.016 : 0.1, leeway: .milliseconds(4))
        s.setEventHandler { [weak self] in self?.tick(); self?.run() }
        timer = s; s.resume()
    }

    private func tick() {
        if Date().timeIntervalSince(touched) > Marks.longest { return drop("cleared") { _ in true } }
        let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
        // Slow to ask, and only a change of tab makes it matter.
        let check = Date().timeIntervalSince(checked) > 0.5
        if check { checked = Date() }
        for b in Array(boards.values) {
            guard let at = all.firstIndex(where: { ($0[kCGWindowNumber as String] as? UInt32) == b.id }) else {
                // Closed is one thing. On another desktop, minimized or hidden it comes back, and
                // macOS lists the last two as little as one that is gone.
                // Many apps keep a window that was closed, and then it is on no desktop at all.
                // So is one on its way to the Dock, for a moment.
                let asleep = attr(b.window, "AXMinimized") as? Bool == true || (NSRunningApplication(processIdentifier: b.pid)?.isHidden == true && attr(b.window, "AXRole") != nil)
                let kept = asleep || (info(b.id) != nil && Private.onSomeSpace(b.id))
                b.missed = kept ? nil : b.missed ?? Date()
                DispatchQueue.main.async { b.sheet.away() }
                if let since = b.missed, Date().timeIntervalSince(since) > 2 { let ids = Set(b.marks.map(\.id)); drop("gone", ids.contains) }
                continue
            }
            b.missed = nil
            let frame = bounds(all[at]), sheet = b.sheet, id = b.id
            if frame != b.frame { b.frame = frame; quickUntil = Date().addingTimeInterval(0.6) }
            let over = !Marks.over(all, at, sheet.number)
            DispatchQueue.main.async { sheet.follow(frame, id, order: over) }
            var lost: [Int] = []
            for i in b.marks.indices where !b.marks[i].later {
                let was = b.marks[i]
                var shift = was.shift, shows = true
                if let a = was.mark.anchor {
                    guard let r = place(a) else {
                        guard gone(a) else { continue }
                        // A page that draws itself again can be without it for a moment.
                        if let since = was.lost { if Date().timeIntervalSince(since) > 1.5 { lost.append(was.id) } } else { b.marks[i].lost = Date() }
                        if was.shown { b.marks[i].shown = false; DispatchQueue.main.async { sheet.move(was.id, by: shift, shown: false) } }
                        continue
                    }
                    b.marks[i].lost = nil
                    shift = CGPoint(x: r.minX - frame.minX - was.from.x, y: r.minY - frame.minY - was.from.y)
                }
                if let on = was.mark.on {
                    let mid = CGPoint(x: on.midX + shift.x, y: on.midY + shift.y), there = CGPoint(x: mid.x + frame.minX, y: mid.y + frame.minY)
                    shows = CGRect(origin: .zero, size: frame.size).contains(mid)
                    if shows, let clip = was.clip.flatMap(place), !clip.contains(there) { shows = false }
                    // Another tab in front leaves the page of this one where it was, as far as it says.
                    if shows, let page = was.page {
                        if check {
                            var hit: AXUIElement?
                            AXUIElementCopyElementAtPosition(b.root, Float(there.x), Float(there.y), &hit)
                            b.marks[i].hidden = hit.flatMap { Marks.above($0, "AXWebArea", last: true) }.map { !CFEqual($0, page) } ?? false
                        }
                        if b.marks[i].hidden { shows = false }
                    }
                }
                guard shift != was.shift || shows != was.shown else { continue }
                if shift != was.shift { quickUntil = Date().addingTimeInterval(0.6) }
                b.marks[i].shift = shift; b.marks[i].shown = shows
                DispatchQueue.main.async { sheet.move(was.id, by: shift, shown: shows) }
            }
            if !lost.isEmpty { drop("gone", lost.contains) }
        }
    }
    /// Whether a panel of ours is right over the window, with nothing between but more of ours.
    static func over(_ all: [[String: Any]], _ at: Int, _ number: Int) -> Bool {
        var i = at - 1
        while i >= 0, (all[i][kCGWindowOwnerPID as String] as? pid_t) == getpid() {
            if (all[i][kCGWindowNumber as String] as? Int) == number { return true }
            i -= 1
        }
        return false
    }

    /// The person pressed somewhere. What a mark was on has been found then, and the next one
    /// has its turn.
    func clicked(_ p: CGPoint) {
        queue.async { [self] in
            guard !boards.isEmpty else { return }
            let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
            // Its own window, or a menu that hangs over it. Some apps have an empty one over everything.
            let top = all.first { ($0[kCGWindowOwnerPID as String] as? pid_t) != getpid() && [0, 101].contains($0[kCGWindowLayer as String] as? Int ?? -1) && bounds($0).contains(p) }
            guard let id = top?[kCGWindowNumber as String] as? UInt32, let b = boards[id] else { return }
            let at = CGPoint(x: p.x - b.frame.minX, y: p.y - b.frame.minY)
            let hit = b.marks.filter { m in m.mark.press && m.shown && m.mark.on.map { $0.offsetBy(dx: m.shift.x, dy: m.shift.y).insetBy(dx: -6, dy: -6).contains(at) } ?? false }
            guard !hit.isEmpty else { return }
            let done = b.marks.filter { m in hit.contains { $0.id == m.id || $0.series != 0 && $0.series == m.series && $0.turn == m.turn } }.map(\.id)
            drop("clicked", done.contains)
            tick(); run()
        }
    }
}

// MARK: how it looks, on the main thread

/// Words on a dark card, the same one as the pill.
enum Note {
    static let font = NSFont.systemFont(ofSize: 13, weight: .medium), most: CGFloat = 250, air = CGSize(width: 12, height: 8)
    static func words(_ s: String, _ of: String, _ size: CGFloat = 13, dot: CGColor? = nil) -> NSAttributedString {
        let out = NSMutableAttributedString()
        // Ties the words to the mark of that colour.
        if let dot { out.append(NSAttributedString(string: "\u{25cf} ", attributes: [.font: NSFont.systemFont(ofSize: size, weight: .semibold), .foregroundColor: NSColor(cgColor: dot)!])) }
        if !of.isEmpty { out.append(NSAttributedString(string: of + "  ", attributes: [.font: NSFont.systemFont(ofSize: size, weight: .semibold), .foregroundColor: NSColor(cgColor: Arrow.light)!])) }
        out.append(NSAttributedString(string: s, attributes: [.font: NSFont.systemFont(ofSize: size, weight: .medium), .foregroundColor: NSColor.white]))
        return out
    }
    static func size(_ s: String, _ of: String, _ size: CGFloat = 13, _ widest: CGFloat = most, dot: Bool = false) -> CGSize {
        let r = words(s, of, size, dot: dot ? .white : nil).boundingRect(with: CGSize(width: widest, height: 2000), options: [.usesLineFragmentOrigin, .usesFontLeading])
        // The label wants a little more than the words do.
        return CGSize(width: ceil(r.width) + 5 + 2 * air.width, height: ceil(r.height) + 2 * air.height)
    }
    private static let edge: CGFloat = 10
    static func inside(_ r: CGRect, _ window: CGSize) -> CGRect {
        let whole = CGRect(origin: .zero, size: window).insetBy(dx: edge, dy: edge)
        var r = r
        r.origin.x = max(whole.minX, min(r.minX, whole.maxX - r.width)); r.origin.y = max(whole.minY, min(r.minY, whole.maxY - r.height))
        return r
    }
    /// Beside what it is about, where it covers the least of everything else.
    static func place(_ s: CGSize, by on: CGRect?, tail: CGPoint?, in window: CGSize, not taken: [CGRect]) -> CGRect {
        func inside(_ r: CGRect) -> CGRect { Note.inside(r, window) }
        // Scrolled out of view for now, it has its words where they will be right once it is back.
        if let on, !CGRect(origin: .zero, size: window).contains(CGPoint(x: on.midX, y: on.midY)) {
            return CGRect(x: max(edge, on.midX - s.width / 2), y: on.maxY + 20, width: s.width, height: s.height)
        }
        let r: CGRect, gap: CGFloat
        if let tail { r = CGRect(x: tail.x - 4, y: tail.y - 4, width: 8, height: 8); gap = 4 } else if let on { r = on; gap = 20 } else {
            return inside(CGRect(x: (window.width - s.width) / 2, y: window.height - s.height - 28, width: s.width, height: s.height))
        }
        // Straight beside it first, then at its corners, then the same a little further out.
        let spots = [gap, gap + 26, gap + 60].flatMap { g -> [CGPoint] in
            let left = r.minX - g - s.width, right = r.maxX + g, up = r.minY - g - s.height, down = r.maxY + g, x = r.midX - s.width / 2, y = r.midY - s.height / 2
            return [CGPoint(x: x, y: down), CGPoint(x: x, y: up), CGPoint(x: right, y: y), CGPoint(x: left, y: y),
                    CGPoint(x: right, y: down), CGPoint(x: left, y: down), CGPoint(x: right, y: up), CGPoint(x: left, y: up)]
        }.map { inside(CGRect(origin: $0, size: s)) }
        func cost(_ c: CGRect) -> CGFloat {
            (taken + [r.insetBy(dx: -gap / 2, dy: -gap / 2)] + (on.map { [$0] } ?? [])).reduce(0) { let i = $1.intersection(c); return $0 + (i.isNull ? 0 : i.width * i.height) }
        }
        return spots.min { cost($0) < cost($1) }!
    }

    static func view(_ s: String, _ of: String, _ frame: CGRect, size: CGFloat = 13, round: CGFloat = 11, dot: CGColor? = nil) -> NSView {
        let v = Upright(frame: frame); v.wantsLayer = true
        v.layer!.backgroundColor = NSColor(white: 0.08, alpha: 0.95).cgColor; v.layer!.cornerRadius = round; v.layer!.cornerCurve = .continuous
        v.layer!.borderColor = NSColor(white: 1, alpha: 0.14).cgColor; v.layer!.borderWidth = 0.5
        v.layer!.shadowColor = .black; v.layer!.shadowOpacity = 0.35; v.layer!.shadowRadius = 9; v.layer!.shadowOffset = CGSize(width: 0, height: 3)
        let l = NSTextField(wrappingLabelWithString: ""); l.attributedStringValue = words(s, of, size, dot: dot); l.isSelectable = false
        l.frame = NSRect(x: air.width, y: air.height, width: frame.width - 2 * air.width, height: frame.height - 2 * air.height)
        v.addSubview(l)
        return v
    }
}

final class Upright: NSView { override var isFlipped: Bool { true } }

func clearPanel(_ frame: NSRect) -> NSPanel {
    let p = NSPanel(contentRect: frame, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
    p.isOpaque = false; p.backgroundColor = .clear; p.hasShadow = false
    p.hidesOnDeactivate = false; p.isReleasedWhenClosed = false; p.animationBehavior = .none
    p.setAccessibilityElement(false)
    return p
}

/// The glass over one window that its marks are on.
private final class Sheet {
    /// Room around the window, so that a circle at its edge is a whole one.
    private static let room: CGFloat = 26
    private var panel: NSPanel?, views: [Int: NSView] = [:], afters: [Int: Double] = [:], drawn: Set<Int> = []
    private(set) var number = 0

    private func build() -> NSPanel {
        let p = clearPanel(.zero)
        p.ignoresMouseEvents = true; p.isFloatingPanel = false; p.level = .normal
        p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle, .transient]
        let v = Upright(); v.wantsLayer = true; p.contentView = v
        panel = p; number = p.windowNumber
        return p
    }

    func follow(_ f: CGRect, _ window: UInt32, order: Bool) {
        let p = panel ?? build(), r = f.insetBy(dx: -Sheet.room, dy: -Sheet.room)
        let to = NSRect(x: r.minX, y: CGDisplayBounds(CGMainDisplayID()).height - r.maxY, width: r.width, height: r.height)
        if p.frame != to { p.setFrame(to, display: true) }
        if order || !p.isVisible { p.order(.above, relativeTo: Int(window)); number = p.windowNumber }
    }
    func away() { if panel?.isVisible == true { panel?.orderOut(nil) } }
    func close() { DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { [self] in panel?.orderOut(nil); panel = nil } }

    func make(_ id: Int, _ m: Mark, of: String, card: CGRect, after: Double) {
        let p = panel ?? build(), v = Upright(frame: NSRect(x: Sheet.room, y: Sheet.room, width: 4000, height: 4000))
        v.wantsLayer = true; v.alphaValue = 0
        Paint.fill(v, m, of, card, board: false)
        p.contentView!.addSubview(v); views[id] = v; afters[id] = after
    }

    func move(_ id: Int, by d: CGPoint, shown: Bool) {
        guard let v = views[id] else { return }
        v.setFrameOrigin(NSPoint(x: Sheet.room + d.x, y: Sheet.room + d.y))
        if shown, drawn.insert(id).inserted {
            Paint.animate(v, after: afters[id] ?? 0)
        }
        NSAnimationContext.runAnimationGroup { $0.duration = 0.18; v.animator().alphaValue = shown ? 1 : 0 }
    }
    func drop(_ id: Int) {
        guard let v = views.removeValue(forKey: id) else { return }
        afters[id] = nil
        NSAnimationContext.runAnimationGroup({ $0.duration = 0.22; v.animator().alphaValue = 0 }, completionHandler: { v.removeFromSuperview() })
    }
}

/// An answer for somebody who is in another app. Under the pill, and gone at a click, when they
/// come to the chat or once there was time enough to read it.
final class Card: NSObject {
    static let shared = Card()
    private var panel: NSPanel?, turn = 0

    /// How long there is to read this.
    static func lasts(_ text: String) -> Double { min(60, 8 + 0.45 * Double(text.split(whereSeparator: \.isWhitespace).count)) }

    func show(_ text: String) {
        guard let screen = NSScreen.main else { return }
        let s = Note.size(text, "", 14, 400), top = Pill.shared.foot(screen)
        let room: CGFloat = 20, f = NSRect(x: top.x - s.width / 2 - room, y: top.y - 10 - s.height - room, width: s.width + 2 * room, height: s.height + 2 * room)
        let p = clearPanel(f)
        p.level = .statusBar; p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
        let whole = Upright(frame: NSRect(origin: .zero, size: f.size)), v = Note.view(text, "", CGRect(x: room, y: room, width: s.width, height: s.height), size: 14, round: 14)
        v.addGestureRecognizer(NSClickGestureRecognizer(target: self, action: #selector(hide)))
        v.toolTip = "Click to close"
        whole.addSubview(v); p.contentView = whole
        hide()
        panel = p; turn += 1; let mine = turn
        p.alphaValue = 0; p.orderFrontRegardless()
        NSAnimationContext.runAnimationGroup { $0.duration = 0.18; p.animator().alphaValue = 1 }
        DispatchQueue.main.asyncAfter(deadline: .now() + Card.lasts(text)) { [self] in if turn == mine { hide() } }
    }
    @objc func hide() {
        guard let p = panel else { return }
        panel = nil
        NSAnimationContext.runAnimationGroup({ $0.duration = 0.2; p.animator().alphaValue = 0 }, completionHandler: { p.orderOut(nil) })
    }
}
