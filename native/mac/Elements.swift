// What is in a window, in words: the accessibility tree as a short numbered list. A number is
// how a step names a button or a field, so nothing has to be aimed at by eye.
import AppKit
import ApplicationServices

/// Something a step can name. What the app says nothing about is known only by its words in
/// the picture and where they are.
struct Item { var element: AXUIElement? = nil; let role: String; let label: String; var web = false; var spot = CGPoint.zero }

struct Page { var drawn: [CGRect] = [];
    var lines: [String] = []
    /// By number, from 1. They hold until the window is looked at again.
    var items: [Item] = []
    /// Every word on it, for waiting on some.
    var words = ""
    var below = 0
    var cut = false
}

enum Elements {
    private static let names = ["AXRole", "AXSubrole", "AXTitle", "AXDescription", "AXValue", "AXPosition", "AXSize",
                                "AXEnabled", "AXSelected", "AXFocused", "AXPlaceholderValue", "AXChildren", "AXVisibleRows"] as CFArray
    private static let said: [String: String] = [
        "AXButton": "button", "AXLink": "link", "AXTextField": "field", "AXTextArea": "text area", "AXSearchField": "search field",
        "AXSecureTextField": "password field", "AXCheckBox": "checkbox", "AXRadioButton": "option", "AXPopUpButton": "popup", "AXMenuButton": "menu button",
        "AXComboBox": "combo box", "AXSlider": "slider", "AXTab": "tab", "AXDisclosureTriangle": "disclosure", "AXMenuItem": "menu item",
        "AXIncrementor": "stepper", "AXSwitch": "switch", "AXRow": "row", "AXColorWell": "color", "AXImage": "image", "AXDateField": "date field",
        "AXMenuBarItem": "menu", "AXCell": "cell"]
    private static let whole: Set<String> = ["AXButton", "AXLink", "AXCheckBox", "AXRadioButton", "AXPopUpButton", "AXMenuButton", "AXTab", "AXSwitch", "AXTextField", "AXSearchField", "AXSecureTextField", "AXComboBox", "AXSlider"]
    private static let typed: Set<String> = ["AXTextField", "AXTextArea", "AXSearchField", "AXComboBox", "AXSecureTextField", "AXDateField"]
    private static let most = 260, longest = 14_000

    private static func read(_ e: AXUIElement) -> [CFTypeRef?] {
        var out: CFArray?
        guard AXUIElementCopyMultipleAttributeValues(e, names, [], &out) == .success, let list = out as? [CFTypeRef] else { return Array(repeating: nil, count: 13) }
        return list.map { CFGetTypeID($0) == AXValueGetTypeID() && AXValueGetType($0 as! AXValue) == .axError ? nil : $0 }
    }

    private static func one(_ s: String, _ n: Int = 160) -> String {
        let t = s.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        return t.count > n ? t.prefix(n) + "..." : t
    }

    /// The words inside something that has none of its own.
    private static func inside(_ e: AXUIElement, _ depth: Int = 0, _ got: inout [String]) {
        guard depth < 6, got.count < 8 else { return }
        for c in attr(e, "AXChildren") as? [AXUIElement] ?? [] {
            let v = read(c)
            if v[0] as? String == "AXImage" { continue }
            for s in [v[4] as? String, v[2] as? String, v[3] as? String] {
                if let s, !one(s).isEmpty { if got.last != one(s, 80) { got.append(one(s, 80)) }; break }
            }
            inside(c, depth + 1, &got)
        }
    }

    /// Chromium makes its tree only for somebody who asked, and hands on what changed only when
    /// it draws. A hit test on the page is a question it cannot answer from an old tree.
    static func rouse(_ t: Target) {
        guard t.chromium else { return }
        func page() -> AXUIElement? {
            var stack = [t.window], n = 0
            while let e = stack.popLast(), n < 400 {
                n += 1
                let kids = attr(e, "AXChildren") as? [AXUIElement] ?? []
                if attr(e, "AXRole") as? String == "AXWebArea", !kids.isEmpty { return e }
                stack.append(contentsOf: kids.reversed())
            }
            return nil
        }
        var found = page()
        if found == nil {
            if AXUIElementSetAttributeValue(t.root, "AXManualAccessibility" as CFString, kCFBooleanTrue) == .attributeUnsupported {
                AXUIElementSetAttributeValue(t.root, "AXEnhancedUserInterface" as CFString, kCFBooleanTrue)
            }
            let end = Date().addingTimeInterval(3)
            while found == nil, Date() < end { usleep(100_000); found = page() }
            usleep(200_000)
        }
        if let found, let r = rect(attr(found, "AXPosition"), attr(found, "AXSize")) {
            var hit: AXUIElement?
            AXUIElementCopyElementAtPosition(t.root, Float(r.midX), Float(r.midY), &hit)
        }
    }

    /// Until what is in the window has stopped changing and a page in it has loaded, or for as
    /// long as this waits. Most of the time it has done both when this is asked.
    static func settle(_ t: Target, patience: Double = 6) {
        let end = Date().addingTimeInterval(patience), soon = Date().addingTimeInterval(min(patience, 0.8))
        var before: Int?
        while Date() < end, !stopping() {
            var stack = [t.window], n = 0, loading = false, sum = Hasher()
            while let e = stack.popLast(), n < 500 {
                n += 1
                let role = attr(e, "AXRole") as? String ?? "", kids = attr(e, "AXChildren") as? [AXUIElement] ?? []
                // A page that is all one drawing never has anything in it, so empty is only waited on for a moment.
                if role == "AXWebArea", attr(e, "AXLoaded") as? Bool == false || (kids.isEmpty && Date() < soon) { loading = true }
                sum.combine(role); sum.combine(kids.count)
                stack.append(contentsOf: kids.reversed())
            }
            let now = sum.finalize()
            if !loading, now == before { return }
            before = now
            usleep(loading ? 120_000 : 60_000)
        }
    }

    static func read(_ t: Target, patience: Double = 1.6) -> Page {
        var page = Page(), size = 0, seen = 0, words: [String] = [], last = ""
        let frame = t.frame, end = Date().addingTimeInterval(patience)
        func add(_ line: String) {
            if page.lines.count >= most || size > longest { page.cut = true; return }
            page.lines.append(line); size += line.count
        }
        var stack: [(AXUIElement, Bool)] = [(t.window, false)]
        while let (e, web) = stack.popLast() {
            seen += 1
            if seen > 4000 || Date() > end { page.cut = true; break }
            let v = read(e)
            guard let role = v[0] as? String else { continue }
            let at = rect(v[5], v[6])
            var kids = (v[12] as? [AXUIElement]) ?? (v[11] as? [AXUIElement]) ?? []
            let onWeb = web || role == "AXWebArea"
            // Large, and with nothing in it that the app can name: it drew that part by itself.
            if kids.isEmpty, !typed.contains(role), role != "AXWindow", let at {
                let shows = at.intersection(frame)
                if !shows.isNull, shows.width * shows.height > 0.25 * frame.width * frame.height { page.drawn.append(shows.offsetBy(dx: -frame.minX, dy: -frame.minY)) }
            }
            // A menu that is open hangs out of its window, so it is never too far down.
            let menu = role == "AXMenu" || role == "AXMenuItem"
            if !menu, let at, at.width > 0, at.height > 0, !at.intersects(frame) {
                if said[role] != nil { page.below += 1 }
                // Its children can still show: a list is as tall as everything in it.
                if whole.contains(role) || role == "AXRow" || role == "AXStaticText" { continue }
            }
            let title = one(v[2] as? String ?? ""), desc = one(v[3] as? String ?? "")
            let value = (v[4] as? String).map { one($0, typed.contains(role) ? 400 : 300) } ?? ""
            for w in [title, desc, value] where !w.isEmpty { words.append(w) }
            if role == "AXStaticText" || role == "AXHeading" {
                let text = [value, title, desc].first { !$0.isEmpty } ?? ""
                if !text.isEmpty, text != last { add((role == "AXHeading" ? "# " : "") + text); last = text }
                if role == "AXHeading", !text.isEmpty { continue }
            } else if let kind = said[role], !(role == "AXImage" && title.isEmpty && desc.isEmpty), role != "AXCell" {
                var label = title.isEmpty ? desc : title
                if label.isEmpty, let own = ["AXCloseButton": "close window", "AXMinimizeButton": "minimize window", "AXZoomButton": "zoom window", "AXFullScreenButton": "full screen"][v[1] as? String ?? ""] { label = own }
                if label.isEmpty, !typed.contains(role) {
                    var got: [String] = []; inside(e, 0, &got); label = one(got.joined(separator: " | "), 200)
                    words.append(label)
                }
                if label.isEmpty, let p = v[10] as? String, typed.contains(role) { label = one(p) }
                page.items.append(Item(element: e, role: role, label: label, web: onWeb))
                var line = "[\(page.items.count)] \(kind)"
                if !label.isEmpty { line += " \"\(label)\"" }
                if role == "AXSecureTextField" { line += " (its text is not read)" }
                else if typed.contains(role) { line += " = \"\(value)\"" }
                else if !value.isEmpty, value != label { line += " = \(value)" }
                else if let n = v[4] as? NSNumber {
                    line += ["AXCheckBox", "AXSwitch", "AXRadioButton", "AXTab"].contains(role) ? (n.intValue == 0 ? " off" : " on") : " = \(n)"
                }
                if v[7] as? Bool == false { line += " disabled" }
                if v[8] as? Bool == true { line += " selected" }
                if v[9] as? Bool == true, typed.contains(role) { line += " focused" }
                // Something without a name is told from the next one by where it is in the picture.
                if label.isEmpty, let at { line += " at \(Int(at.midX - frame.minX)),\(Int(at.midY - frame.minY))" }
                add(line); last = label
                if whole.contains(role) && role != "AXPopUpButton" && role != "AXMenuButton" && role != "AXComboBox" { kids = [] }
                // A row said all its words already; what is left in it is what can be pressed.
                if role == "AXRow" {
                    var stackOf = kids; kids = []
                    var n = 0
                    while let k = stackOf.popLast(), n < 40 {
                        n += 1
                        let r = attr(k, "AXRole") as? String ?? ""
                        if ["AXButton", "AXCheckBox", "AXPopUpButton", "AXLink", "AXSwitch", "AXDisclosureTriangle", "AXSlider"].contains(r) { kids.append(k) }
                        else { stackOf.append(contentsOf: attr(k, "AXChildren") as? [AXUIElement] ?? []) }
                    }
                }
            }
            if ["AXScrollBar", "AXSplitter", "AXColumn", "AXValueIndicator"].contains(role) { continue }
            stack.append(contentsOf: kids.reversed().map { ($0, onWeb) })
        }
        page.words = words.joined(separator: "\n")
        // Or it named nothing at all but the window's own buttons.
        if page.drawn.isEmpty, !page.items.contains(where: { !["close window", "minimize window", "zoom window", "full screen"].contains($0.label) }) { page.drawn = [CGRect(origin: .zero, size: frame.size)] }
        return page
    }

    /// The words in the picture, numbered after everything the app named. Read on this Mac, by
    /// macOS itself. `scale` is from the window to the picture the model has, and only the parts
    /// the app drew by itself are read unless all of it is asked for.
    static func readPicture(_ t: Target, scale: Double, all: Bool, into page: inout Page) -> Bool {
        let size = t.frame.size
        guard let image = try? Camera.take(t.id, size: size, scale: 2) else { return false }
        let known = Set(page.words.lowercased().split(separator: "\n").map(String.init)), before = page.items.count
        for text in Reader.shared.words(image) {
            let p = CGPoint(x: text.x * size.width, y: text.y * size.height)
            guard all ? !known.contains(text.text.lowercased()) : page.drawn.contains(where: { $0.contains(p) }) else { continue }
            page.items.append(Item(role: "text", label: one(text.text), spot: p))
            page.lines.append("[\(page.items.count)] text \"\(one(text.text))\" at \(Int(p.x * scale)),\(Int(p.y * scale))")
            page.words += "\n" + text.text
        }
        return page.items.count > before
    }

    /// A menu by its path, "File > Export > PDF", or by the shortcut written beside it.
    static func menu(_ t: Target, path: [String]) throws -> AXUIElement {
        guard let bar = element(attr(t.root, "AXMenuBar")) else { throw Failure("\(t.name) has no menus.") }
        func plain(_ s: String) -> String { s.replacingOccurrences(of: "…", with: "").replacingOccurrences(of: "...", with: "").trimmingCharacters(in: .whitespaces).lowercased() }
        var at = bar
        for part in path {
            var kids = attr(at, "AXChildren") as? [AXUIElement] ?? []
            if kids.count == 1, attr(kids[0], "AXRole") as? String == "AXMenu" { kids = attr(kids[0], "AXChildren") as? [AXUIElement] ?? [] }
            let titles = kids.map { attr($0, "AXTitle") as? String ?? "" }
            guard let i = titles.firstIndex(where: { plain($0) == plain(part) }) ?? titles.firstIndex(where: { !$0.isEmpty && plain($0).hasPrefix(plain(part)) }) else {
                throw Failure("There is no \"\(part)\" in this menu. It has: \(titles.filter { !$0.isEmpty }.joined(separator: ", "))")
            }
            at = kids[i]
        }
        return at
    }

    /// "New Window", or "New Finder Window". In a browser cmd+N is that in any language, and in
    /// other apps it can be a new note or a new message, which nobody asked for.
    static func newWindow(_ root: AXUIElement, _ app: NSRunningApplication) -> AXUIElement? {
        guard let bar = element(attr(root, "AXMenuBar")) else { return nil }
        for menu in (attr(bar, "AXChildren") as? [AXUIElement] ?? []).dropFirst().prefix(4) {
            for list in attr(menu, "AXChildren") as? [AXUIElement] ?? [] {
                for i in attr(list, "AXChildren") as? [AXUIElement] ?? [] {
                    let s = (attr(i, "AXTitle") as? String ?? "").lowercased()
                    if s.hasPrefix("new "), s.hasSuffix("window"), !s.contains("private"), !s.contains("incognito") { return i }
                }
            }
        }
        guard Apps.browser(app) else { return nil }
        return shortcut(root, "n", shift: false, option: false, control: false)
    }

    static func shortcut(_ root: AXUIElement, _ char: String, shift: Bool, option: Bool, control: Bool) -> AXUIElement? {
        guard let bar = element(attr(root, "AXMenuBar")) else { return nil }
        let want = (shift ? 1 : 0) | (option ? 2 : 0) | (control ? 4 : 0)
        var stack = Array((attr(bar, "AXChildren") as? [AXUIElement] ?? []).dropFirst()), n = 0
        while let e = stack.popLast(), n < 2000 {
            n += 1
            if let c = attr(e, "AXMenuItemCmdChar") as? String, c.lowercased() == char.lowercased(), (attr(e, "AXMenuItemCmdModifiers") as? Int ?? 0) == want { return e }
            stack.append(contentsOf: attr(e, "AXChildren") as? [AXUIElement] ?? [])
        }
        return nil
    }
}
