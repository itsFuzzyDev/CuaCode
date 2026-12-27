// The agent's own hands: clicks, keys, scrolling and dragging sent to one window of one app.
// None of it goes through the real pointer or the real keyboard.
import AppKit
import ApplicationServices
import Carbon

/// The window that was told it is active while the person is in another app.
enum Awake {
    private static let lock = NSLock()
    private static var id: UInt32 = 0, pid: pid_t = 0
    static func has(_ w: UInt32) -> Bool { lock.lock(); defer { lock.unlock() }; return id == w }
    static func begin(_ w: UInt32, _ p: pid_t) { lock.lock(); (id, pid) = (w, p); lock.unlock() }
    /// The person was in the app, and macOS has told its windows how things are since.
    static func lost(_ p: pid_t) { lock.lock(); if pid == p { (id, pid) = (0, 0) }; lock.unlock() }
    /// Not active any more, unless the person has come to it: it is for them now.
    static func end() {
        lock.lock(); let (w, p) = (id, pid); (id, pid) = (0, 0); lock.unlock()
        if w != 0, Private.frontPid() != p, info(w) != nil { Private.setActive(w, false) }
    }
}

final class Hands {
    let t: Target
    private let source = CGEventSource(stateID: .hidSystemState)

    init(_ t: Target) { self.t = t; source?.localEventsSuppressionInterval = 0 }

    /// Whether the person has this app in front, and in it another window than the agent's. What
    /// is sent to the app then reaches the window they are in.
    private var elsewhere: Bool {
        Private.frontPid() == t.pid && element(attr(t.root, "AXFocusedWindow")).flatMap(Private.windowID) != t.id
    }
    /// Gives them a moment to be done, and then says so. Asked before every step and every key,
    /// since they can come to the app at any time.
    private func clear() throws {
        let end = Date().addingTimeInterval(5)
        while elsewhere {
            guard Date() < end, !stopping() else {
                throw Failure("The person is in another window of \(t.name) right now, and what is typed or clicked here would reach that one. Buttons can still be pressed by their number. Otherwise wait a little and try again.")
            }
            Awake.lost(t.pid); usleep(150_000)
        }
    }

    /// The window is active for as long as the agent is in it, and not for each thing it does.
    /// One that is told it is no longer active closes what was open in it, such as the name of a
    /// file being changed, and a person who can see it sees it blink.
    func wake() throws {
        guard !t.minimized else { throw Failure("This window is minimized, so only steps that name an element by its number work in it.") }
        try clear()
        guard Private.frontPid() != t.pid, !Awake.has(t.id) else { return }
        Awake.end()
        guard Private.wake(t.id) else { throw Failure("macOS did not let \(t.name) take input in the background.") }
        Awake.begin(t.id, t.pid)
    }

    // MARK: pointer

    private func mouse(_ type: CGEventType, _ p: CGPoint, _ button: CGMouseButton, clicks: Int64, phase: Int64, group: Int64, sub: Int64 = 3, flags: CGEventFlags = [], off: Bool = false) {
        let o = t.frame.origin
        guard let e = CGEvent(mouseEventSource: source, mouseType: type, mouseCursorPosition: off ? CGPoint(x: -1, y: -1) : CGPoint(x: o.x + p.x, y: o.y + p.y), mouseButton: button) else { return }
        e.flags = flags          // said even when there are none, or keys the person holds get in
        Private.set(e, 0, phase); Private.set(e, 1, clicks); Private.set(e, 3, Int64(button.rawValue)); Private.set(e, 7, sub)
        Private.set(e, 40, Int64(t.pid)); Private.set(e, 58, group)
        for f: UInt32 in [51, 91, 92] { Private.set(e, f, Int64(t.id)) }
        Private.place(e, off ? CGPoint(x: -10000, y: -10000) : p)
        Private.post(e, to: t.pid)
    }
    private var group: Int64 { Int64(DispatchTime.now().uptimeNanoseconds % 1_000_000_000) }

    /// A click that hits nothing. Chromium believes a click only after one.
    private func prime(_ g: Int64) {
        mouse(.leftMouseDown, .zero, .left, clicks: 1, phase: 1, group: g, off: true); usleep(1_000)
        mouse(.leftMouseUp, .zero, .left, clicks: 1, phase: 2, group: g, off: true); usleep(100_000)
    }

    func click(_ p: CGPoint, button: String = "left", count: Int = 1, flags: CGEventFlags = []) throws {
        try wake()
        let g = group
        let (down, up, b): (CGEventType, CGEventType, CGMouseButton) = button == "right" ? (.rightMouseDown, .rightMouseUp, .right)
            : button == "middle" ? (.otherMouseDown, .otherMouseUp, .center) : (.leftMouseDown, .leftMouseUp, .left)
        mouse(.mouseMoved, p, .left, clicks: 0, phase: 2, group: g); usleep(14_000)
        if t.chromium { prime(g) }
        for i in 1...max(1, min(3, count)) {
            mouse(down, p, b, clicks: Int64(i), phase: 3, group: g, flags: flags); usleep(t.chromium ? 2_000 : 28_000)
            mouse(up, p, b, clicks: Int64(i), phase: 3, group: g, flags: flags); usleep(i < count ? 80_000 : 20_000)
        }
    }

    func drag(_ a: CGPoint, _ b: CGPoint, moving: (Double) -> Void) throws {
        try wake()
        let g = group, n = 24
        mouse(.mouseMoved, a, .left, clicks: 0, phase: 2, group: g); usleep(15_000)
        prime(g)
        mouse(.leftMouseDown, a, .left, clicks: 1, phase: 3, group: g, sub: 0); usleep(40_000)
        moving(Double(n) * 0.016)
        for i in 1...n {
            let k = Double(i) / Double(n)
            mouse(.leftMouseDragged, CGPoint(x: a.x + (b.x - a.x) * k, y: a.y + (b.y - a.y) * k), .left, clicks: 1, phase: 3, group: g, sub: 0); usleep(14_000)
        }
        usleep(60_000)
        mouse(.leftMouseUp, b, .left, clicks: 1, phase: 3, group: g, sub: 0); usleep(60_000)
    }

    /// Down and right are positive, as a person says it.
    func scroll(_ p: CGPoint, dx: Double, dy: Double) throws {
        try wake()
        mouse(.mouseMoved, p, .left, clicks: 0, phase: 2, group: group); usleep(15_000)
        let ticks = max(1, Int((max(abs(dx), abs(dy)) / 60).rounded(.up)))
        for _ in 0..<min(ticks, 80) {
            guard let e = CGEvent(scrollWheelEvent2Source: source, units: .pixel, wheelCount: 2,
                                  wheel1: Int32((-dy / Double(ticks)).rounded()), wheel2: Int32((-dx / Double(ticks)).rounded()), wheel3: 0) else { return }
            let o = t.frame.origin
            e.location = CGPoint(x: o.x + p.x, y: o.y + p.y); e.flags = []
            Private.set(e, 40, Int64(t.pid))
            for f: UInt32 in [51, 91, 92] { Private.set(e, f, Int64(t.id)) }
            Private.place(e, p)
            Private.post(e, to: t.pid); usleep(9_000)
        }
        usleep(120_000)
    }

    // MARK: keys

    private func key(_ code: CGKeyCode, _ text: String, _ mods: NSEvent.ModifierFlags = []) {
        for down in [true, false] {
            // Command is let go before the key: an app in the background that sees it on the way
            // up goes on repeating the shortcut.
            let m = down ? mods : mods.subtracting(.command)
            // Not by way of NSEvent: one made there has no Carbon event behind it, and an app made
            // with Catalyst, such as WhatsApp, asks for that and can go down over it.
            guard let e = CGEvent(keyboardEventSource: source, virtualKey: code, keyDown: down) else { continue }
            e.flags = CGEventFlags(rawValue: UInt64(m.rawValue))
            for f: UInt32 in [51, 91, 92] { Private.set(e, f, Int64(t.id)) }
            let u = Array(text.utf16); e.keyboardSetUnicodeString(stringLength: u.count, unicodeString: u)
            Private.post(e, to: t.pid, keyboard: true)
            usleep(3_000)
        }
    }

    /// The field that has the keyboard, as far as the app says.
    private func focused() -> AXUIElement? { element(attr(t.root, "AXFocusedUIElement")) }

    /// Returns whether the words were seen in the field afterwards, or nothing where that
    /// cannot be told: a code editor draws its text and says little about it.
    func type(_ text: String, into: AXUIElement?) throws -> Bool? {
        try wake()
        for c in text {
            if stopping() { throw Failure("Stopped by the person.") }
            try clear()
            switch c {
            case "\n", "\r", "\r\n": key(36, "\r")
            case "\t": key(48, "\t")
            // The key that it is on, where there is one. What is typed comes from the text, and
            // the key alone says what was let go: a page can listen for that.
            default: key(Hands.layout[c.lowercased()] ?? 0, String(c))
            }
        }
        // The last characters are still on their way, and a return sent now would overtake them.
        let tail = String(text.split(whereSeparator: \.isNewline).last ?? "").suffix(40)
        guard !tail.isEmpty, let field = into ?? focused(), attr(field, "AXSubrole") as? String != "AXSecureTextField" else { usleep(150_000); return nil }
        let end = Date().addingTimeInterval(0.7)
        while Date() < end {
            if (attr(field, "AXValue") as? String ?? "").contains(tail) { usleep(30_000); return true }
            usleep(10_000)
        }
        return t.chromium || into == nil ? nil : false
    }

    private static let named: [String: (CGKeyCode, String)] = [
        "return": (36, "\r"), "enter": (36, "\r"), "tab": (48, "\t"), "space": (49, " "), "backspace": (51, "\u{7f}"), "delete": (51, "\u{7f}"),
        "forwarddelete": (117, "\u{f728}"), "escape": (53, "\u{1b}"), "esc": (53, "\u{1b}"), "left": (123, "\u{f702}"), "right": (124, "\u{f703}"),
        "down": (125, "\u{f701}"), "up": (126, "\u{f700}"), "home": (115, "\u{f729}"), "end": (119, "\u{f72b}"), "pageup": (116, "\u{f72c}"), "pagedown": (121, "\u{f72d}"),
        "f1": (122, "\u{f704}"), "f2": (120, "\u{f705}"), "f3": (99, "\u{f706}"), "f4": (118, "\u{f707}"), "f5": (96, "\u{f708}"), "f6": (97, "\u{f709}"),
        "f7": (98, "\u{f70a}"), "f8": (100, "\u{f70b}"), "f9": (101, "\u{f70c}"), "f10": (109, "\u{f70d}"), "f11": (103, "\u{f70e}"), "f12": (111, "\u{f70f}")]

    /// Which key makes a character on the keyboard this Mac is set to. Read once, on the main
    /// thread, which is the only one macOS allows it on.
    static let layout: [String: CGKeyCode] = {
        var out: [String: CGKeyCode] = [:]
        guard let source = TISCopyCurrentASCIICapableKeyboardLayoutInputSource()?.takeRetainedValue(),
              let raw = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData) else { return out }
        let data = Unmanaged<CFData>.fromOpaque(raw).takeUnretainedValue() as Data
        data.withUnsafeBytes { p in
            let keys = p.bindMemory(to: UCKeyboardLayout.self).baseAddress!
            for code in UInt16(0)..<UInt16(51) {
                var dead: UInt32 = 0, n = 0, chars = [UniChar](repeating: 0, count: 4)
                UCKeyTranslate(keys, code, UInt16(kUCKeyActionDisplay), 0, UInt32(LMGetKbdType()), OptionBits(kUCKeyTranslateNoDeadKeysBit), &dead, 4, &n, &chars)
                let s = String(utf16CodeUnits: chars, count: n).lowercased()
                if !s.isEmpty, out[s] == nil { out[s] = code }
            }
        }
        return out
    }()

    func press(_ combo: String) throws {
        // "cmd++" is command and plus.
        var parts = combo.lowercased().split(separator: "+", omittingEmptySubsequences: true).map { $0.trimmingCharacters(in: .whitespaces) }
        if combo.hasSuffix("+") { parts.append("=") ; if !parts.contains("shift") { parts.insert("shift", at: 0) } }
        guard let last = parts.popLast() else { throw Failure("There is no key in \"\(combo)\".") }
        var mods: NSEvent.ModifierFlags = []
        for m in parts {
            switch m {
            case "cmd", "command", "super", "meta": mods.insert(.command)
            case "ctrl", "control": mods.insert(.control)
            case "alt", "option", "opt": mods.insert(.option)
            case "shift": mods.insert(.shift)
            case "fn": mods.insert(.function)
            default: throw Failure("\"\(m)\" is not a modifier. They are cmd, ctrl, option, shift and fn.")
            }
        }
        let name = last.replacingOccurrences(of: "_", with: "").replacingOccurrences(of: " ", with: "")
        if let (code, text) = Hands.named[name] { try wake(); key(code, text, mods); usleep(40_000); return }
        guard last.count == 1, let code = Hands.layout[last] else {
            throw Failure("There is no key called \"\(last)\". It is one character, or one of: \(Hands.named.keys.sorted().joined(separator: ", ")).")
        }
        // A key sent to an app behind the others reaches its window and never its menus.
        if mods.contains(.command), !t.takesShortcuts, Private.frontPid() != t.pid,
           let item = Elements.shortcut(t.root, last, shift: mods.contains(.shift), option: mods.contains(.option), control: mods.contains(.control)) {
            return try choose(item)
        }
        try wake()
        key(code, mods.contains(.shift) ? last.uppercased() : last, mods); usleep(40_000)
    }

    // MARK: by element

    /// A menu item is off while its app thinks it is in the background, and comes on a moment
    /// after it was woken.
    func choose(_ item: AXUIElement) throws {
        try wake()
        // An app looks at which items can be used after something has come in. A click outside
        // the window hits nothing and is enough.
        let end = Date().addingTimeInterval(1.5)
        while attr(item, "AXEnabled") as? Bool == false {
            guard Date() < end else { throw Failure("\"\(attr(item, "AXTitle") as? String ?? "It")\" is grayed out in the menu.") }
            prime(group)
            usleep(120_000)
        }
        try press(item)
        usleep(60_000)
    }

    private func press(_ e: AXUIElement) throws {
        let r = AXUIElementPerformAction(e, "AXPress" as CFString)
        // Some controls do it and then answer with one of these.
        guard [.success, .failure, .attributeUnsupported, .actionUnsupported, .cannotComplete].contains(r) else {
            throw Failure(r == .invalidUIElement ? "It is not there any more. Look again for the new numbers." : "\(t.name) did not take the press (\(r.rawValue)).")
        }
    }

    /// Where it is in the window, moved into view first when it is not.
    func place(of item: Item) throws -> CGPoint {
        func spot() -> CGPoint? {
            guard let e = item.element, let r = rect(attr(e, "AXPosition"), attr(e, "AXSize")), r.width > 0 else { return nil }
            let f = t.frame, seen = r.intersection(f)
            guard !seen.isNull, seen.width > 1, seen.height > 1 else { return nil }
            return CGPoint(x: seen.midX - f.minX, y: seen.midY - f.minY)
        }
        guard let element = item.element else { return item.spot }
        guard attr(element, "AXRole") != nil else { throw Failure("It is not there any more. Look again for the new numbers.") }
        if let p = spot() { return p }
        AXUIElementPerformAction(element, "AXScrollToVisible" as CFString); usleep(250_000)
        guard let p = spot() else { throw Failure("It is outside the part of the window that shows, and could not be scrolled to.") }
        return p
    }

    func click(_ item: Item, button: String, count: Int, flags: CGEventFlags) throws -> CGPoint? {
        guard let element = item.element else { try click(item.spot, button: button, count: count, flags: flags); return item.spot }
        var actions: CFArray?
        AXUIElementCopyActionNames(element, &actions)
        let presses = (actions as? [String] ?? []).contains("AXPress")
        if attr(element, "AXEnabled") as? Bool == false { throw Failure("\"\(item.label)\" is disabled.") }
        let plain = button == "left" && count == 1 && flags.isEmpty
        // A control of the app's own takes a press by name, wherever its window is. A page is
        // given a real click, since it may look at where that was and whether it has focus.
        if plain, presses, t.minimized || item.role == "AXMenuItem" || (!item.web && !t.chromium && !["AXRow", "AXTextField", "AXTextArea", "AXSearchField", "AXImage"].contains(item.role)) {
            // This reaches the button itself, whichever window the person is in.
            if !t.minimized, !elsewhere { try wake() }
            let p = try? place(of: item)
            try press(element); usleep(60_000)
            return p
        }
        let p = try place(of: item)
        try click(p, button: button, count: count, flags: flags)
        return p
    }
}
