// CuaCode's hands and eyes on a Mac. One JSON object a line on stdin, one a line on stdout:
//   {"id":1,"op":"act",...}  ->  {"id":1,"ok":{...}} or {"id":1,"error":"..."}
// and, whenever a person presses something on the pill, {"event":"stop"}.
// `tools/_mac.py` is the only thing that talks to it.
import AppKit
import ApplicationServices

setbuf(stdout, nil)
signal(SIGPIPE, SIG_IGN)          // a reader that is gone is an error to handle and not the end
let said = NSLock()
func say(_ o: [String: Any]) {
    guard let d = try? JSONSerialization.data(withJSONObject: o) else { return }
    said.lock(); FileHandle.standardOutput.write(d + Data("\n".utf8)); said.unlock()
}

final class Worker {
    /// What the numbers in the last look at each window stand for, and the size of its picture.
    private var pages: [UInt32: (items: [Item], scale: Double)] = [:]
    private var file: String?
    /// The last request that was called off. A stop can come before the request it is for has begun.
    private let flag = NSLock(); private var off = 0, now = 0
    var stopped: Bool { flag.lock(); defer { flag.unlock() }; return now <= off }
    func halt(_ id: Int?) { flag.lock(); off = max(off, id ?? now); flag.unlock() }

    func run(_ c: [String: Any]) throws -> [String: Any] {
        let op = c["op"] as? String ?? "", id = c["id"] as? Int ?? 0
        flag.lock(); now = id; flag.unlock()
        Style.take(c["looks"] as? [String: Any])
        if op == "release" { Awake.end(); Front.shared.working = nil; Live.shared.stop(); Cursor.shared.leave(); DispatchQueue.main.async { Pill.shared.hide() }; pages = [:]; Marks.shared.turnOver(); return [:] }
        if !Private.missing.isEmpty { throw Failure("This macOS does not have \(Private.missing.joined(separator: ", ")), which working in the background needs.") }
        Apps.blocked = Set((c["blocked"] as? [String] ?? []).map { $0.lowercased() })
        if op == "screen" { return ["image": Camera.data(try Camera.screen()).base64EncodedString(), "windows": Apps.windows()] }
        if op == "windows" { return ["windows": Apps.windows()] }
        guard AXIsProcessTrusted() else { throw Failure(Permission.control) }
        // Every app is without windows then, and that is not what to say about it.
        if (CGSessionCopyCurrentDictionary() as? [String: Any])?["CGSSessionScreenIsLocked"] as? Bool == true {
            throw Failure("The Mac is locked, and no app can be used until the person unlocks it. Files and the shell still work.")
        }
        file = c["file"] as? String
        Apps.chat = file ?? ""
        Marks.shared.from(Apps.chat)
        if stopped { throw Failure("Stopped by the person.") }
        if op == "show", c["clear"] as? Bool == true { Marks.shared.clear() }
        guard let name = c["app"] as? String, !name.isEmpty else {
            if op == "show" { return try card(c) }
            throw Failure("Say which app.")
        }
        if op == "give back" { Apps.giveBack(name, but: (c["keep"] as? [Int] ?? []).map(UInt32.init)); return [:] }
        if op == "use" { try Apps.use(name, UInt32(c["wid"] as? Int ?? 0)); return [:] }
        if op == "whose" { return try Apps.whose(name, c["window"] as? String) }
        // Until the turn is over: an app can come forward long after what made it, such as when a
        // page has loaded.
        Front.shared.working = name
        var out = try work(op, c, name)
        if let person = Apps.person { out["person"] = person }
        return out
    }

    private func work(_ op: String, _ c: [String: Any], _ name: String) throws -> [String: Any] {
        switch op {
        case "open":
            Front.shared.did(); defer { Front.shared.did() }
            try Apps.begin(name, c["open"] as? String, fresh: c["fresh"] as? Bool ?? false, near: c["near"] as? String)
            // Its window can be a moment behind the app, and what is in it a moment behind that.
            let t = try Apps.target(name, window: nil, patience: 10)
            if stopped { throw Failure("Stopped by the person.") }
            using(t); Elements.settle(t)
            return others(t, try look(t, c))
        case "look":
            let t = try Apps.target(name, window: c["window"] as? String); using(t)
            return others(t, try look(t, c))
        case "act": return try act(c, name)
        case "show": return try show(c, name)
        default: throw Failure("There is no \(op).")
        }
    }

    private func others(_ t: Target, _ out: [String: Any]) -> [String: Any] {
        let all = Apps.others(t)
        guard !all.isEmpty else { return out }
        let says = "\(t.name) has other windows too: \(all.map { "\"\($0)\"" }.joined(separator: ", ")). To work in one, give words of its title as `window`."
        return out.merging(["notes": [out["notes"] as? String ?? "", says].filter { !$0.isEmpty }.joined(separator: " ")]) { $1 }
    }

    private func using(_ t: Target, cursor: Bool = true) {
        Apps.hold(t)
        Live.shared.use(t, file: file)
        if cursor, !t.minimized { Cursor.shared.enter(t) }
        let size = t.frame.size
        say(["event": "using", "app": t.name, "window": t.title, "w": Int(size.width), "h": Int(size.height)])
        DispatchQueue.main.async { Pill.shared.show(t.app, shape: size) }
    }

    // MARK: looking

    private func look(_ t: Target, _ c: [String: Any]) throws -> [String: Any] {
        Elements.rouse(t)
        var page = Elements.read(t)
        // A browser makes its list of what is in a page only once somebody has asked for it.
        let end = Date().addingTimeInterval(2.5)
        while page.items.count < 5, Apps.browser(t.app), Date() < end, !stopped { usleep(150_000); page = Elements.read(t) }
        let size = t.frame.size, scale = min(1, 1500 / max(size.width, 1))
        var notes: [String] = []
        let read = c["read"] as? Bool ?? false
        if read || !page.drawn.isEmpty, Elements.readPicture(t, scale: scale, all: read, into: &page), !read {
            notes.append("\(t.name) draws part of this window itself and says nothing about it, so what is called text was read off the picture. What is not a word there is only in the picture: use its place, [x, y].")
        }
        // `keep` is for somebody else's eyes: the numbers the model has stay as they are.
        if c["keep"] as? Bool != true { pages[t.id] = (page.items, scale) }
        if Private.frontPid() == t.pid, !t.minimized, element(attr(t.root, "AXFocusedWindow")).flatMap(Private.windowID) == t.id {
            notes.append("The person has this window in front and may be using it right now.")
        }
        if page.cut { notes.append("The list was cut because the window has a lot in it.") }
        if page.below > 0 { notes.append("\(page.below) more are scrolled out of view.") }
        if t.minimized { notes.append("The window is minimized. Only steps that name an element by its number work.") }
        var out: [String: Any] = ["app": t.name, "window": t.title, "width": Int(size.width * scale), "height": Int(size.height * scale), "elements": page.lines.joined(separator: "\n")]
        let asked = c["picture"] as? Bool ?? true
        if asked {
            do {
                if let z = c["zoom"] as? [Double], z.count == 4 {
                    let part = CGRect(x: z[0] / scale, y: z[1] / scale, width: z[2] / scale, height: z[3] / scale).intersection(CGRect(origin: .zero, size: size))
                    guard !part.isNull, part.width >= 4, part.height >= 4 else { throw Failure("That part is outside the window, which is \(out["width"]!) by \(out["height"]!).") }
                    let k = min(4, max(1, 1400 / part.width))
                    out["image"] = Camera.data(try Camera.take(t.id, size: size, scale: k, part: part)).base64EncodedString()
                    out["zoomed"] = "This picture is the part from \(Int(part.minX * scale)),\(Int(part.minY * scale)), made \(String(format: "%.2g", k / scale)) times larger. Steps still use the places of the whole window."
                } else {
                    out["image"] = Camera.data(try Camera.take(t.id, size: size, scale: scale)).base64EncodedString()
                }
                if t.chromium, !drawsHidden(t), t.hidden {
                    notes.append("This window is covered completely and \(t.name) stops drawing then, so the picture can be out of date. The list is current.")
                }
            } catch let e as Failure { notes.append("There is no picture: \(e.say)") }
        }
        if !notes.isEmpty { out["notes"] = notes.joined(separator: " ") }
        return out
    }

    /// Whether it was started with the words that keep it drawing.
    private func drawsHidden(_ t: Target) -> Bool {
        var mib = [CTL_KERN, KERN_PROCARGS2, t.pid], size = 0
        guard sysctl(&mib, 3, nil, &size, nil, 0) == 0, size > 0 else { return false }
        var buf = [UInt8](repeating: 0, count: size)
        guard sysctl(&mib, 3, &buf, &size, nil, 0) == 0 else { return false }
        return Data(buf[..<size]).range(of: Data("--disable-backgrounding-occluded-windows".utf8)) != nil
    }

    private typealias Seen = (items: [Item], scale: Double)
    private func item(_ v: Any?, _ had: Seen?) throws -> Item? {
        guard let n = v as? Int, !(v is [Any]) else { return nil }
        guard let had, n >= 1, n <= had.items.count else { throw Failure("There is no [\(n)] in the last look at this window.") }
        return had.items[n - 1]
    }
    private func spot(_ v: Any?, _ t: Target, _ had: Seen?) throws -> CGPoint? {
        guard let a = (v as? [Any])?.compactMap({ ($0 as? NSNumber)?.doubleValue }), a.count >= 2 else { return nil }
        guard let had else { throw Failure("This window has not been looked at yet, so there is no picture to have a place in. Look at it first.") }
        let p = CGPoint(x: a[0] / had.scale, y: a[1] / had.scale), z = t.frame.size
        guard p.x >= 0, p.y >= 0, p.x < z.width, p.y < z.height else { throw Failure("\(Int(a[0])),\(Int(a[1])) is outside the window, which is \(Int(z.width * had.scale)) by \(Int(z.height * had.scale)).") }
        return p
    }

    // MARK: showing

    /// A message from the person ends a wait for their click.
    private var spoke = 0
    func hurry(_ id: Int?) { flag.lock(); spoke = id ?? now; flag.unlock() }
    private var hurried: Bool { flag.lock(); defer { flag.unlock() }; return spoke == now }

    /// The marks that can be drawn, and what is wrong with the others. One that is wrong does not
    /// keep the rest off the screen, but a list of steps with one missing would lead nowhere.
    private func sorted(_ asked: [[String: Any]], whole: Bool, _ make: ([String: Any], [Mark]) throws -> Mark) throws -> ([Mark], [String]) {
        var good: [Mark] = [], bad: [String] = []
        for (i, m) in asked.enumerated() {
            do {
                var one = try make(m, good)
                one.color = m["color"] as? String; one.fill = m["fill"] as? Bool ?? false; one.label = m["label"] as? String ?? ""
                good.append(one)
            } catch let e as Failure { bad.append("Mark \(m["n"] as? Int ?? i + 1): \(e.say)") }
        }
        if !bad.isEmpty, whole || good.isEmpty { throw Failure("Nothing was drawn. \(bad.joined(separator: " ")) Correct this and call show again.") }
        return (good, bad)
    }

    /// A drawing on a board of its own, for what is in no window.
    private func board(_ c: [String: Any]) throws -> [String: Any] {
        guard (c["wait"] as? NSNumber)?.doubleValue ?? 0 <= 0, c["in_turn"] as? Bool != true else { throw Failure("wait and in_turn are for clicks in an app, so they need `app`. Nothing was drawn.") }
        let (marks, bad) = try sorted(c["marks"] as? [[String: Any]] ?? [], whole: false) { try Canvas.shared.mark($0, $1) }
        let gone = Canvas.shared.add(marks)
        var out: [String: Any] = ["window": "the board", "showing": Marks.shared.names]
        if !bad.isEmpty { out["failed"] = bad }
        if gone > 0 { out["notes"] = "The \(gone) oldest were taken off, because \(Marks.most) is the most there can be." }
        if c["picture"] as? Bool ?? true, let image = Canvas.shared.picture() { out["image"] = Camera.data(image).base64EncodedString() }
        return out
    }

    /// Something said on a card, for somebody who is not at the chat.
    private func card(_ c: [String: Any]) throws -> [String: Any] {
        let marks = c["marks"] as? [[String: Any]] ?? []
        if marks.isEmpty, c["clear"] as? Bool == true { return ["showing": Marks.shared.names] }
        guard marks.count == 1, Set(marks[0].keys).isSubset(of: ["note", "n", "color"]), let text = marks[0]["note"] as? String, !text.isEmpty else { return try board(c) }
        if Apps.atChat != false { return ["showing": [], "notes": "Not shown. The person is at the chat, so say it there."] }
        DispatchQueue.main.async { Card.shared.show(text) }
        return ["showing": ["a card"]]
    }

    private func show(_ c: [String: Any], _ name: String) throws -> [String: Any] {
        var t = try Apps.target(name, window: c["window"] as? String)
        guard !t.minimized else { throw Failure("This window is minimized, so nothing can be shown on it.") }
        let had = pages[t.id], inTurn = c["in_turn"] as? Bool ?? false, seconds = min(120, (c["wait"] as? NSNumber)?.doubleValue ?? 0)
        let asked = c["marks"] as? [[String: Any]] ?? []
        // Into view before anything is measured, since that moves everything else on the page. The
        // first one last, so that it is the one that is seen.
        for m in (inTurn ? Array(asked.prefix(1)) : asked).reversed() {
            for v in ["circle", "box", "highlight", "underline", "at"].map({ m[$0] }) + (m["arrow"] as? [Any] ?? []).map({ $0 as Any? }) { if let i = try? item(v, had), i.element != nil { _ = try? Hands(t).place(of: i) } }
        }
        let (marks, bad) = asked.isEmpty ? ([], []) : try sorted(asked, whole: inTurn || seconds > 0) { m, _ in try mark(m, t, had) }
        if seconds > 0, !marks.isEmpty, !marks.contains(where: \.press) {
            throw Failure("There is nothing here to wait for: the wait is for a click on a circle, on a box or at the end of an arrow, on something smaller than 160 by 160. Nothing was drawn.")
        }
        // The person is meant to go to the app now, and it is theirs to click in.
        Front.shared.working = nil; Awake.end(); Cursor.shared.leave()
        using(t, cursor: false)
        var windows = now(t); let (ids, gone) = marks.isEmpty ? (Marks.shared.open(nil), 0) : Marks.shared.add(marks, to: t, inTurn: inTurn)
        var out: [String: Any] = ["app": t.name, "window": t.title, "showing": Marks.shared.names]
        if !bad.isEmpty { out["failed"] = bad }
        var notes: [String] = []
        if t.hidden { notes.append("The person cannot see this yet, because the window is behind others. Begin your reply with which window to bring to the front.") }
        if gone > 0 { notes.append("The \(gone) oldest were taken off, because \(Marks.most) is the most there can be.") }
        if seconds <= 0, c["picture"] as? Bool ?? true {
            let scale = min(1, 1500 / max(t.frame.width, 1))
            if let image = try? Camera.take(t.id, size: t.frame.size, scale: scale), let all = Marks.shared.painted(t.id, image, scale) { out["image"] = Camera.data(all).base64EncodedString() }
            else { notes.append("There is no picture to check this in.") }
        }
        if !notes.isEmpty { out["notes"] = notes.joined(separator: " ") }
        guard seconds > 0 else { return out }
        let wait = Marks.shared.open(ids)
        guard !wait.isEmpty else { throw Failure("There is nothing left to wait for.") }
        tellPill(marks.first { $0.press }.map { $0.about.isEmpty ? "Waiting for your click" : "Click \($0.about)" } ?? "Waiting for your click")
        let end = Date().addingTimeInterval(seconds)
        var n = 0
        while !Marks.shared.open(wait).isEmpty, Date() < end, !stopped, !hurried {
            usleep(50_000); n += 1
            // They can open windows of their own meanwhile, and those are not the agent's.
            if n % 5 == 0 { let now = now(t); if !Marks.shared.open(wait).isEmpty { windows = now } }
        }
        tellPill("Thinking")
        if stopped { out["stopped"] = "Stopped by the person."; return out }
        let left = Marks.shared.open(wait), clicked = wait.filter { Marks.shared.end($0) == "clicked" }.count
        out["showing"] = Marks.shared.names; out["clicked"] = "\(clicked) of \(wait.count)"
        if hurried { out["stopped"] = "The person said something. Read that first."; return out }
        if !left.isEmpty { out["stopped"] = "\(Int(seconds)) seconds went by without the click. It is still drawn. Wait again with no marks, or leave it."; return out }
        if clicked < wait.count { out["stopped"] = "Something that was still to be clicked is not in the window any more." }
        usleep(200_000)
        if info(t.id) != nil { Elements.settle(t, patience: 4) }
        // What the click itself brought up, such as the panel behind a button.
        let after = now(t)
        if clicked > 0, after.names.contains(where: { $0.0 == t.id }), let new = fresh(after, since: windows) { Apps.adopt(new.0, from: t) }
        guard Apps.stays(t) else { out["notes"] = "The window is closed."; return out }
        if let now = try? Apps.target(name, window: nil), now.id != t.id { t = now; using(t, cursor: false) }
        return out.merging(try look(t, c)) { $1 }
    }

    private func mark(_ m: [String: Any], _ t: Target, _ had: Seen?) throws -> Mark {
        let hands = Hands(t), size = t.frame.size, scale = had?.scale ?? 1
        /// What is meant, where it is, and what goes along with it.
        func what(_ v: Any?) throws -> (CGRect, String, AXUIElement?, small: Bool)? {
            if let i = try item(v, had) {
                let f = t.frame, whole = CGRect(origin: .zero, size: size)
                let about = i.label.isEmpty ? "the \(i.role.replacingOccurrences(of: "AX", with: "").lowercased())" : "\"\(i.label.prefix(40))\""
                if let e = i.element, let r = rect(attr(e, "AXPosition"), attr(e, "AXSize"))?.offsetBy(dx: -f.minX, dy: -f.minY), r.width > 0 {
                    // One that is out of view comes up when it is scrolled to.
                    return (r.intersects(whole) ? r.intersection(whole) : r, about, e, true)
                }
                let p = try hands.place(of: i)
                // Words read off the picture: their middle is known, and about how wide they are.
                let wide = min(300, CGFloat(i.label.count) * 7.2 + 6)
                return (CGRect(x: p.x - wide / 2, y: p.y - 10, width: wide, height: 20), about, under(p, t), true)
            }
            guard let p = try spot(v, t, had) else { return nil }
            let a = (v as! [Any]).compactMap { ($0 as? NSNumber)?.doubleValue }
            guard a.count == 4 else { return (CGRect(x: p.x - 13, y: p.y - 13, width: 26, height: 26), "", under(p, t), true) }
            let r = CGRect(x: p.x, y: p.y, width: a[2] / scale, height: a[3] / scale).intersection(CGRect(origin: .zero, size: size))
            guard !r.isNull, r.width >= 4, r.height >= 4 else { throw Failure("That part is too small to draw around.") }
            return (r, "", under(CGPoint(x: r.midX, y: r.midY), t), max(r.width, r.height) < 160)
        }
        let note = m["note"] as? String ?? ""
        for (key, kind) in [("circle", .circle), ("box", .box), ("highlight", .highlight), ("underline", .underline)] as [(String, Mark.Kind)] {
            guard let v = m[key] else { continue }
            guard let (r, about, e, small) = try what(v) else { throw Failure("\(key) takes the number of an element, [x, y] or [x, y, width, height].") }
            // Those two are for reading, and a click on the words is not what they ask for.
            return Mark(kind: kind, note: note, about: about, on: r, anchor: e, press: small && (kind == .circle || kind == .box))
        }
        if let v = m["arrow"] {
            guard let a = v as? [Any], a.count == 2, let (from, _, _, _) = try what(a[0]), let (to, about, e, small) = try what(a[1]) else { throw Failure("arrow takes where it comes from and where it goes, and each is the number of an element or [x, y].") }
            // From a place it begins right there, and from an element at its edge.
            let start = a[0] is [Any] ? CGRect(x: from.midX, y: from.midY, width: 0, height: 0) : from
            guard let path = Mark.between(start, to) else { throw Failure("the two ends of the arrow are too close to each other.") }
            return Mark(kind: .arrow, note: note, about: about, on: to, path: path, anchor: e, press: small)
        }
        if let v = m["line"] {
            guard let a = v as? [Any], a.count >= 2, a.count <= 200 else { throw Failure("line takes a list of places it goes through, each [x, y].") }
            let path = try a.map { q -> CGPoint in guard let p = try spot(q, t, had) else { throw Failure("line takes a list of places it goes through, each [x, y].") }; return p }
            let xs = path.map(\.x), ys = path.map(\.y), r = CGRect(x: xs.min()!, y: ys.min()!, width: max(1, xs.max()! - xs.min()!), height: max(1, ys.max()! - ys.min()!))
            return Mark(kind: .line, note: note, on: r, path: path, anchor: under(path[0], t))
        }
        guard !note.isEmpty else { throw Failure("a mark has one of circle, box, highlight, underline, arrow, line or note.") }
        guard let at = m["at"] else { return Mark(kind: .note, note: note) }
        guard let (r, about, e, _) = try what(at) else { throw Failure("at takes the number of an element or [x, y].") }
        return Mark(kind: .note, note: note, exact: at is [Any], about: about, on: r, anchor: e)
    }

    /// What is at a place in this window. In a page that is scrolled, the place goes with it.
    private func under(_ p: CGPoint, _ t: Target) -> AXUIElement? {
        let f = t.frame, there = CGPoint(x: f.minX + p.x, y: f.minY + p.y)
        // A page that nobody has asked about before says for a moment that it is somewhere else.
        for _ in 0..<8 {
            var hit: AXUIElement?
            if AXUIElementCopyElementAtPosition(t.root, Float(there.x), Float(there.y), &hit) == .success, let hit {
                // Another window of the app can be over it there.
                guard attr(hit, "AXRole") as? String != "AXWindow", element(attr(hit, "AXWindow")).flatMap(Private.windowID) == t.id else { return nil }
                if rect(attr(hit, "AXPosition"), attr(hit, "AXSize"))?.insetBy(dx: -2, dy: -2).contains(there) == true { return hit }
            }
            usleep(80_000)
        }
        return nil
    }

    // MARK: doing

    private func act(_ c: [String: Any], _ name: String) throws -> [String: Any] {
        var t = try Apps.target(name, window: c["window"] as? String); using(t)
        guard let steps = c["steps"] as? [[String: Any]], !steps.isEmpty else { throw Failure("There are no steps.") }
        let had = pages[t.id], start = t, before = shade(t)
        let hands = Hands(t); var done: [String] = [], wrong: String?
        var windows = now(t), came: UInt32?
        /// A window that a step brought up, and not the person: they can open one at any time.
        func arrived(_ byStep: Bool) -> String? {
            let after = now(t); defer { windows = after }
            guard byStep, !Apps.starting(t), after.names.contains(where: { $0.0 == t.id }), let new = fresh(after, since: windows) else { return nil }
            came = new.0
            return new.1
        }
        func front() -> Bool {
            // In the app and not at this window, they are at another of its windows.
            Private.frontPid() == t.pid && (!Apps.allowed(t) || info(t.id)?[kCGWindowIsOnscreen as String] as? Bool != true)
        }
        var last = false
        for (i, s) in steps.enumerated() {
            if stopped { wrong = "Stopped by the person."; break }
            let there = front()
            Front.shared.did(); defer { Front.shared.did() }
            tellPill(doing(s, had))
            do { done.append(try step(s, t, hands, had)) } catch let e as Failure { wrong = stopped ? "Stopped by the person." : "Step \(i + 1) did not work: \(e.say)"; break }
            Live.shared.nudge()
            last = ["click", "type", "key", "menu", "drag"].contains { s[$0] != nil } && !there && !front()
            // A window that came up was not in the plan, unless it was the last thing in it.
            if let title = arrived(last), i + 1 < steps.count {
                wrong = "Stopped after step \(i + 1), because a window came up: \"\(title)\". The steps after it were not done."; break
            }
        }
        if !stopped { usleep(150_000); Elements.settle(t, patience: 2.5); if came == nil { _ = arrived(last && !front()) } }
        tellPill("Thinking")
        // Whatever window it ended in is the one to look at.
        if let came { Apps.adopt(came, from: t) }
        if !Apps.stays(t) { return ["app": t.name, "did": done, "notes": "The window is closed. app_open gives you another."].merging(wrong.map { ["stopped": $0] } ?? [:]) { a, _ in a } }
        if let now = try? Apps.target(name, window: nil), now.id != t.id, came != nil || info(t.id) == nil || attr(t.window, "AXRole") == nil { t = now; using(t) }
        var out: [String: Any]
        do { out = try look(t, c) } catch let e as Failure { out = ["app": t.name, "notes": e.say] }
        out["did"] = done
        // Said, because a click that an app ignored looks the same from here as one it took.
        if wrong == nil, t.id == start.id, let before, alike(before, shade(t)) {
            out["notes"] = ["Nothing in the window looks different after this. The steps may not have reached it.", out["notes"] as? String ?? ""].joined(separator: " ").trimmingCharacters(in: .whitespaces)
        }
        if let wrong { out["stopped"] = wrong }
        return out
    }

    private func tellPill(_ text: String) { DispatchQueue.main.async { Pill.shared.say(text) } }

    /// A step in a few words, while it is being done. What is typed is not in it: it can be
    /// anything, and the pill is over whatever else is on the screen.
    private func doing(_ s: [String: Any], _ had: (items: [Item], scale: Double)?) -> String {
        func named(_ v: Any?) -> String? {
            guard let n = v as? Int, let had, n >= 1, n <= had.items.count, !had.items[n - 1].label.isEmpty else { return nil }
            return "\"\(had.items[n - 1].label.prefix(32))\""
        }
        if let c = s["click"] { return named(c).map { "Clicking \($0)" } ?? "Clicking" }
        if s["type"] != nil { return named(s["into"]).map { "Typing into \($0)" } ?? "Typing" }
        if let k = s["key"] as? String { return "Pressing \(k)" }
        if let m = s["menu"] as? String { return "Choosing \(m)" }
        if s["scroll"] != nil { return "Scrolling" }
        if s["drag"] != nil { return "Dragging" }
        for k in ["until", "until_gone"] { if let w = s[k] as? String { return "Waiting for \"\(w.prefix(32))\"\(k == "until" ? "" : " to go")" } }
        return "Waiting"
    }

    private func shade(_ t: Target) -> [UInt8]? {
        guard let i = try? Camera.take(t.id, size: t.frame.size, scale: 1), let c = CGContext(data: nil, width: i.width, height: i.height, bitsPerComponent: 8, bytesPerRow: i.width, space: CGColorSpaceCreateDeviceGray(), bitmapInfo: 0) else { return nil }
        c.draw(i, in: CGRect(x: 0, y: 0, width: i.width, height: i.height))
        return c.data.map { Array(UnsafeRawBufferPointer(start: $0, count: i.width * i.height)) }
    }
    /// The same but for a caret that blinks, which is a line of a few dozen points.
    private func alike(_ a: [UInt8], _ b: [UInt8]?) -> Bool {
        guard let b, a.count == b.count else { return false }
        var n = 0
        for i in a.indices where abs(Int(a[i]) - Int(b[i])) > 20 { n += 1; if n > 90 { return false } }
        return true
    }

    /// The app's windows, and what the window server had of it at that moment.
    private struct Now { let names: [(UInt32, String)], had: Private.Listed }
    private func now(_ t: Target) -> Now { let had = Private.listed(t.pid); return Now(names: names(t), had: had) }
    /// One that was not there before. Not one that was on another desktop all along, or went to
    /// one, and is only listed now because the person moved or because it was found late.
    private func fresh(_ now: Now, since was: Now) -> (UInt32, String)? {
        now.names.first { n in
            !was.names.contains { $0.0 == n.0 } && !was.had.far.contains(n.0) && !(was.had.all.contains(n.0) && now.had.far.contains(n.0))
        }
    }

    private func names(_ t: Target) -> [(UInt32, String)] {
        var out: [(UInt32, String)] = []
        for h in Apps.here(t.app) {
            let w = h.window, id = h.id
            out.append((id, attr(w, "AXTitle") as? String ?? ""))
            for k in attr(w, "AXChildren") as? [AXUIElement] ?? [] where attr(k, "AXRole") as? String == "AXSheet" {
                out.append((Private.windowID(k) ?? id &+ 1, "a sheet"))
            }
        }
        return out
    }

    private func step(_ s: [String: Any], _ t: Target, _ hands: Hands, _ had: (items: [Item], scale: Double)?) throws -> String {
        let scale = had?.scale ?? 1
        func item(_ v: Any?) throws -> Item? { try self.item(v, had) }
        func spot(_ v: Any?) throws -> CGPoint? { try self.spot(v, t, had) }
        /// The cursor gets there first, and then it is done.
        func show(_ p: CGPoint, pressed: Bool) {
            Live.shared.nudge()
            usleep(UInt32(Cursor.shared.go(p, in: t) * 1_000_000))
            if pressed { Cursor.shared.press() }
        }
        func called(_ i: Item) -> String { i.label.isEmpty ? "the \(i.role.replacingOccurrences(of: "AX", with: "").lowercased())" : "\"\(i.label.prefix(60))\"" }

        if let what = s["click"] {
            let button = s["button"] as? String ?? "left", count = s["count"] as? Int ?? 1
            var flags: CGEventFlags = []
            for h in s["holding"] as? [String] ?? [] {
                switch h { case "cmd": flags.insert(.maskCommand); case "shift": flags.insert(.maskShift); case "option": flags.insert(.maskAlternate); case "ctrl": flags.insert(.maskControl)
                default: throw Failure("\(h) cannot be held. It is cmd, shift, option or ctrl.") }
            }
            if let i = try item(what) {
                if let p = try? hands.place(of: i) { show(p, pressed: true) }
                _ = try hands.click(i, button: button, count: count, flags: flags)
                return "clicked \(called(i))"
            }
            guard let p = try spot(what) else { throw Failure("click takes the number of an element, or [x, y].") }
            show(p, pressed: true)
            try hands.click(p, button: button, count: count, flags: flags)
            return "clicked at \(Int(p.x * scale)),\(Int(p.y * scale))"
        }
        if let text = s["type"] as? String {
            var field: AXUIElement?
            if let i = try item(s["into"]) {
                let p = try hands.place(of: i); show(p, pressed: true)
                try hands.click(p); usleep(80_000); field = i.element
                if s["replace"] as? Bool == true { try hands.press("cmd+a"); try hands.press("delete") }
            } else if let p = try spot(s["into"]) { show(p, pressed: true); try hands.click(p); usleep(80_000) }
            let seen = try hands.type(text, into: field)
            if seen == false { throw Failure("the text is not in the field afterwards. It may not have had the keyboard.") }
            return "typed \(text.count) characters" + (seen == nil ? ", which the app does not confirm" : "")
        }
        if let k = s["key"] as? String {
            let n = max(1, min(50, s["count"] as? Int ?? 1))
            for _ in 0..<n where !stopped { try hands.press(k) }
            return "pressed \(k)" + (n > 1 ? " \(n) times" : "")
        }
        if let m = s["menu"] as? String {
            let path = m.split(separator: ">").map { $0.trimmingCharacters(in: .whitespaces) }
            guard path.count > 1 else { throw Failure("menu takes a path, such as \"File > Save\".") }
            try hands.choose(try Elements.menu(t, path: path))
            return "chose \(m)"
        }
        if let v = s["scroll"] {
            if let i = try item(v) {
                guard let e = i.element, AXUIElementPerformAction(e, "AXScrollToVisible" as CFString) == .success else { throw Failure("\(called(i)) cannot be scrolled to. Scroll by an amount instead.") }
                usleep(250_000); return "scrolled to \(called(i))"
            }
            guard let d = (v as? [Any])?.compactMap({ ($0 as? NSNumber)?.doubleValue }), d.count == 2 else { throw Failure("scroll takes [right, down] in pixels, or the number of an element to bring into view.") }
            let z = t.frame.size
            let p = try item(s["at"]).map { try hands.place(of: $0) } ?? (try spot(s["at"])) ?? CGPoint(x: z.width / 2, y: z.height / 2)
            show(p, pressed: false)
            try hands.scroll(p, dx: d[0] / scale, dy: d[1] / scale)
            return "scrolled \(Int(d[0])),\(Int(d[1]))"
        }
        if let d = s["drag"] as? [Any], d.count == 2 {
            func end(_ v: Any) throws -> CGPoint {
                if let i = try item(v) { return try hands.place(of: i) }
                guard let p = try spot(v) else { throw Failure("drag takes two ends, and each is the number of an element or [x, y].") }
                return p
            }
            let a = try end(d[0]), b = try end(d[1])
            show(a, pressed: true)
            try hands.drag(a, b) { Cursor.shared.go(b, in: t, lasting: $0) }
            return "dragged"
        }
        if let ms = (s["wait"] as? NSNumber)?.doubleValue {
            let end = Date().addingTimeInterval(min(ms, 10_000) / 1000)
            while Date() < end, !stopped { usleep(20_000) }
            return "waited"
        }
        for (key, there) in [("until", true), ("until_gone", false)] {
            guard let words = s[key] as? String, !words.isEmpty else { continue }
            let most = min(60, max(0.5, (s["seconds"] as? NSNumber)?.doubleValue ?? 10)), end = Date().addingTimeInterval(most)
            while !stopped {
                Elements.rouse(t)
                var page = Elements.read(t)
                if !page.drawn.isEmpty { _ = Elements.readPicture(t, scale: 1, all: false, into: &page) }
                if (t.title + "\n" + page.words).localizedCaseInsensitiveContains(words) == there { return there ? "saw \"\(words)\"" : "\"\(words)\" is gone" }
                guard Date() < end else { throw Failure("\"\(words)\" was \(there ? "not there" : "still there") after \(Int(most)) seconds.") }
                usleep(150_000)
            }
            return "stopped waiting"
        }
        throw Failure("a step has one of click, text, key, menu, scroll, drag, wait, until or until_gone. This one has \(s.keys.sorted().joined(separator: ", ")).")
    }
}

let worker = Worker()
func stopping() -> Bool { worker.stopped }
let jobs = DispatchQueue(label: "jobs")
let app = NSApplication.shared
app.setActivationPolicy(.accessory)
_ = Hands.layout
Front.shared.watch()
Reader.shared.start()
Pill.shared.onStop = { worker.halt(nil); Marks.shared.clear(); say(["event": "stop"]) }
Pill.shared.onChat = {
    guard let url = NSRunningApplication(processIdentifier: Apps.host)?.bundleURL else { return }
    let c = NSWorkspace.OpenConfiguration(); c.activates = true
    NSWorkspace.shared.openApplication(at: url, configuration: c)
}
Thread {
    while let line = readLine() {
        guard let c = (try? JSONSerialization.jsonObject(with: Data(line.utf8))) as? [String: Any] else { continue }
        // Read here and not in turn: it is for the one that is running.
        if c["op"] as? String == "status" { let text = c["text"] as? String ?? ""; DispatchQueue.main.async { Pill.shared.say(text) }; continue }
        if c["op"] as? String == "looks" {
            Style.take(c["looks"] as? [String: Any]); Live.shared.nudge()
            if c["show"] as? Bool == true { DispatchQueue.main.async { Cursor.shared.sample() } }
            continue
        }
        if c["op"] as? String == "hurry" { worker.hurry(c["id"] as? Int); continue }
        if c["op"] as? String == "clear" { Marks.shared.clear(); continue }
        if c["op"] as? String == "where" { DispatchQueue.global().async { say(["event": "where", "drawings": Marks.shared.names]) }; continue }
        if c["op"] as? String == "halt" { worker.halt(c["id"] as? Int); continue }
        jobs.async {
            let id = c["id"] ?? 0
            do { say(["id": id, "ok": try worker.run(c)]) }
            catch let e as Failure { say(["id": id, "error": e.say]) }
            catch { say(["id": id, "error": error.localizedDescription]) }
        }
    }
    Awake.end()
    exit(0)          // whoever started this is gone, and the pill goes with it
}.start()
app.run()
