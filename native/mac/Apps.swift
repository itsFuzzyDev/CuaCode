// Which apps there are, which window of one is the agent's to use, and what the person has in front.
import AppKit
import ApplicationServices

/// Keeps the person's app in front. An app that comes forward by itself while the agent works in
/// it is sent back at once, and one that the person went to is not.
final class Front {
    static let shared = Front()
    /// The app the agent is working in or opening, by name.
    var working: String? { get { lock.lock(); defer { lock.unlock() }; return name } set { lock.lock(); name = newValue; back = 0; lock.unlock() } }
    private let lock = NSLock()
    private var name: String?, back = 0
    private var last: NSRunningApplication?
    /// When the person last did what changes apps for sure, and what can but mostly does not, such
    /// as a click on a link in the app they are in.
    private var sure = Date.distantPast, maybe = Date.distantPast, acted = Date.distantPast

    /// The agent has just done something in its app, which can bring that forward.
    func did() { lock.lock(); acted = Date(); lock.unlock() }

    /// Whether the person went to this app, or it came by itself.
    static func theirs(sure: Double, maybe: Double, acted: Double) -> Bool { sure < 0.8 || (maybe < 0.8 && acted > 2) }
    private func theirs() -> Bool {
        lock.lock(); let a = acted; lock.unlock()
        let now = Date()
        return Front.theirs(sure: now.timeIntervalSince(sure), maybe: now.timeIntervalSince(maybe), acted: now.timeIntervalSince(a))
    }
    /// A click in a window of the app in front stays there. One on another window, the Dock or the
    /// menu bar is how a person goes somewhere.
    private func clicked() {
        guard working != nil else { return }
        let at = NSEvent.mouseLocation, p = CGPoint(x: at.x, y: CGDisplayBounds(CGMainDisplayID()).height - at.y)
        // Asked of macOS and not read off the list of windows: some apps have one over the whole
        // screen that nobody sees and no click lands on.
        var hit: AXUIElement?, owner: pid_t = 0
        let all = AXUIElementCreateSystemWide()
        AXUIElementSetMessagingTimeout(all, 0.3)
        if AXUIElementCopyElementAtPosition(all, Float(p.x), Float(p.y), &hit) == .success, let hit { AXUIElementGetPid(hit, &owner) }
        // A panel of ours that clicks go through can be the answer, and it is what is under it.
        if owner == getpid() {
            owner = (CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? [])
                .first { ($0[kCGWindowOwnerPID as String] as? pid_t) != getpid() && ($0[kCGWindowLayer as String] as? Int) == 0 && bounds($0).contains(p) }?[kCGWindowOwnerPID as String] as? pid_t ?? 0
        }
        // Where it cannot say, most clicks are in the app somebody is in.
        if owner == 0 || owner == last?.processIdentifier { maybe = Date() } else { sure = Date() }
    }

    /// On the main thread, once.
    func watch() {
        last = NSWorkspace.shared.frontmostApplication
        NSEvent.addGlobalMonitorForEvents(matching: [.leftMouseDown, .flagsChanged, .keyDown]) { [weak self] e in
            guard let self else { return }
            if e.type == .leftMouseDown {
                self.clicked()
                Marks.shared.clicked(CGPoint(x: NSEvent.mouseLocation.x, y: CGDisplayBounds(CGMainDisplayID()).height - NSEvent.mouseLocation.y))
            }
            else if e.modifierFlags.contains(.command) || (e.type == .flagsChanged && [54, 55].contains(e.keyCode)) { self.sure = Date() }
            else if e.type == .keyDown, [36, 76].contains(e.keyCode) { self.maybe = Date() }        // return, in a launcher
        }
        let c = NSWorkspace.shared.notificationCenter
        c.addObserver(forName: NSWorkspace.activeSpaceDidChangeNotification, object: nil, queue: .main) { [weak self] _ in self?.sure = Date() }
        c.addObserver(forName: NSWorkspace.didDeactivateApplicationNotification, object: nil, queue: .main) { n in
            if let app = n.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication { Awake.lost(app.processIdentifier) }
        }
        c.addObserver(forName: NSWorkspace.didActivateApplicationNotification, object: nil, queue: .main) { [weak self] n in
            guard let self, let app = n.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication else { return }
            // What the card says is in the chat too.
            if app.processIdentifier == Apps.host { Card.shared.hide() }
            if let want = self.working, !self.theirs(), let last = self.last, !last.isTerminated,
               last.processIdentifier != app.processIdentifier, Apps.copies(want).contains(where: { $0.processIdentifier == app.processIdentifier }) {
                self.lock.lock(); self.back += 1; let often = self.back > 3; self.lock.unlock()
                if !often {
                    AXUIElementSetAttributeValue(AXUIElementCreateApplication(last.processIdentifier), "AXFrontmost" as CFString, kCFBooleanTrue)
                    return
                }
            }
            self.last = app
        }
    }
}

enum Apps {
    /// The apps that the person never lets the agent use. The worker refuses them by name, and
    /// here they are left out of what is seen of the whole screen.
    static var blocked: Set<String> = []
    /// Every running copy of an app. Two profiles of a browser are two programs with one name.
    static func copies(_ name: String) -> [NSRunningApplication] {
        // By number too, for one of them.
        if name.hasPrefix("pid:"), let pid = pid_t(name.dropFirst(4)) { return NSRunningApplication(processIdentifier: pid).map { [$0] } ?? [] }
        // By where it is, that very app and no other of the same name.
        if name.contains("/") {
            let at = URL(fileURLWithPath: (name as NSString).expandingTildeInPath).resolvingSymlinksInPath().path
            return NSWorkspace.shared.runningApplications.filter { $0.activationPolicy != .prohibited && $0.bundleURL?.resolvingSymlinksInPath().path == at }
        }
        let low = name.lowercased(), want = low.hasSuffix(".app") ? String(low.dropLast(4)) : low
        let all = NSWorkspace.shared.runningApplications.filter { $0.activationPolicy != .prohibited }
        func names(_ a: NSRunningApplication) -> [String] {
            [a.localizedName, a.bundleIdentifier, a.bundleURL?.deletingPathExtension().lastPathComponent].compactMap { $0?.lowercased() }
        }
        guard let first = all.first(where: { names($0).contains(want) }) ?? all.first(where: { a in a.activationPolicy == .regular && names(a).contains { $0.contains(want) } }) else { return [] }
        return [first] + all.filter { $0.processIdentifier != first.processIdentifier && $0.activationPolicy == .regular && $0.bundleIdentifier != nil && $0.bundleIdentifier == first.bundleIdentifier }
    }
    /// The copy meant: the one with a window of this title, the one the agent is in, or the one
    /// whose window is nearest the front, which is the one the person used last.
    static func running(_ name: String, _ title: String? = nil) -> NSRunningApplication? {
        let all = copies(name)
        guard all.count > 1 else { return all.first }
        if let title, !title.isEmpty, let app = all.first(where: { titled(title, here($0)) != nil }) { return app }
        if let id = all[0].bundleIdentifier, let pid = mine.last[id], let app = all.first(where: { $0.processIdentifier == pid }), current(pid) != nil { return app }
        return order().lazy.compactMap { w in all.first { $0.processIdentifier == w.pid } }.first ?? all.first
    }
    /// The windows on this desktop from the front to the back.
    private static func order() -> [(id: UInt32, pid: pid_t)] {
        (CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []).compactMap { w in
            guard w[kCGWindowLayer as String] as? Int == 0, let id = w[kCGWindowNumber as String] as? UInt32, let pid = w[kCGWindowOwnerPID as String] as? pid_t else { return nil }
            return (id, pid)
        }
    }

    /// The program this one was started from: a terminal, or an app with one in it.
    static let host: pid_t = {
        var pid = getppid()
        while pid > 1 {
            if let app = NSRunningApplication(processIdentifier: pid), app.activationPolicy == .regular { return pid }
            var k = kinfo_proc(), size = MemoryLayout<kinfo_proc>.stride, mib = [CTL_KERN, KERN_PROC, KERN_PROC_PID, pid]
            guard sysctl(&mib, 4, &k, &size, nil, 0) == 0, size > 0, k.kp_eproc.e_ppid != pid else { break }
            pid = k.kp_eproc.e_ppid
        }
        return 0
    }()

    /// Whether the person has the chat in front, and not some app. Nothing where that is not known.
    static var atChat: Bool? { host == 0 ? nil : Private.frontPid() == host }
    /// Where the person is, for the agent to know whether they see what it says in the chat.
    static var person: String? {
        atChat.map { $0 ? "at this chat" : "in \(NSRunningApplication(processIdentifier: Private.frontPid())?.localizedName ?? "another app"), and does not see this chat" }
    }

    private static func location(_ name: String) -> URL? {
        if name.contains("/") { let u = URL(fileURLWithPath: (name as NSString).expandingTildeInPath); return u.pathExtension == "app" ? u : nil }
        if name.contains("."), let u = NSWorkspace.shared.urlForApplication(withBundleIdentifier: name) { return u }
        let file = (name as NSString).deletingPathExtension + ".app", home = NSHomeDirectory()
        return ["/Applications", "/System/Applications", "/System/Applications/Utilities", "/Applications/Utilities", home + "/Applications", "/System/Library/CoreServices"]
            .map { URL(fileURLWithPath: $0).appendingPathComponent(file) }.first { FileManager.default.fileExists(atPath: $0.path) }
    }

    /// Has macOS open the app, or something in it, without bringing it forward.
    private static func start(_ name: String, _ what: String?) throws -> NSRunningApplication {
        let already = running(name)
        guard let url = already?.bundleURL ?? location(name) else {
            throw Failure("There is no app called \(name) here. app_list has the names.")
        }
        let c = NSWorkspace.OpenConfiguration()
        c.activates = false; c.addsToRecentItems = false
        // Only a start takes arguments, and only then can Chromium be told to go on drawing
        // while it is covered. One that was running already is dealt with in `look`.
        if already == nil, Target.isChromium(url, nil) {
            c.arguments = ["--disable-backgrounding-occluded-windows", "--disable-renderer-backgrounding",
                           "--disable-features=MacWebContentsOcclusion,CalculateNativeWinOcclusion"]
        }
        let done = DispatchSemaphore(value: 0)
        var got: NSRunningApplication?, wrong: Error?
        let finish = { (a: NSRunningApplication?, e: Error?) in got = a; wrong = e; done.signal() }
        if let what, !what.isEmpty {
            let path = (what as NSString).expandingTildeInPath
            guard let thing = what.contains("://") ? URL(string: what) : URL(fileURLWithPath: path) else { throw Failure("\(what) is not an address or a file.") }
            if thing.isFileURL, !FileManager.default.fileExists(atPath: thing.path) { throw Failure("There is no file at \(thing.path).") }
            NSWorkspace.shared.open([thing], withApplicationAt: url, configuration: c, completionHandler: finish)
        } else {
            NSWorkspace.shared.openApplication(at: url, configuration: c, completionHandler: finish)
        }
        let end = Date().addingTimeInterval(20)
        while done.wait(timeout: .now() + 0.05) != .success {
            if stopping() { throw Failure("Stopped by the person.") }
            guard Date() < end else { throw Failure("\(name) did not open within 20 seconds.") }
        }
        if let wrong { throw Failure("\(name) could not be opened: \(wrong.localizedDescription)") }
        guard let got else { throw Failure("\(name) did not open.") }
        return got
    }

    // MARK: whose window it is

    struct Held { let window: AXUIElement, id: UInt32 }
    /// What one chat may use. `made` are windows the agent opened, and what came up out of them.
    /// `may` are windows of the person's that they said yes to.
    private struct Rights { var made: Set<UInt32> = [], may: Set<UInt32> = [], at: [pid_t: [Held]] = [:], last: [String: pid_t] = [:] }
    private static var rights: [String: Rights] = [:]
    /// The chat that the request which is running came from. Only that one queue touches any of this.
    static var chat = ""
    private static var mine: Rights { get { rights[chat] ?? Rights() } set { rights[chat] = newValue } }

    /// The window the agent is in. One on another desktop is not in the app's own list there, and
    /// it is still the one. When a window closes, the one before it is where the agent is again.
    private static func current(_ pid: pid_t) -> Held? {
        while let h = mine.at[pid]?.last {
            if attr(h.window, "AXRole") != nil, info(h.id) != nil { return h }
            mine.at[pid]!.removeLast()
        }
        return nil
    }
    private static func hold(_ h: Held, _ pid: pid_t, made: Bool) {
        mine.at[pid, default: []].removeAll { $0.id == h.id }
        mine.at[pid, default: []].append(h)
        if let id = NSRunningApplication(processIdentifier: pid)?.bundleIdentifier { mine.last[id] = pid }
        if made { mine.made.insert(h.id) } else if !mine.made.contains(h.id) { mine.may.insert(h.id) }
    }
    static func hold(_ t: Target) { hold(Held(window: t.window, id: t.id), t.pid, made: false) }
    /// A window that a step in another one brought up is as much the agent's as that one is.
    static func adopt(_ id: UInt32, from t: Target) {
        if let h = here(t.app).first(where: { $0.id == id }) { hold(h, t.pid, made: mine.made.contains(t.id)) }
    }
    /// Whether the app is still starting, when windows come up that no step asked for.
    static func starting(_ t: Target) -> Bool { t.app.launchDate.map { Date().timeIntervalSince($0) < 6 } ?? false }
    static func allowed(_ t: Target) -> Bool { mine.may.contains(t.id) }

    /// The app's windows, on this desktop and on others.
    static func here(_ app: NSRunningApplication) -> [Held] { (try? list(app)) ?? [] }
    private static func list(_ app: NSRunningApplication) throws -> [Held] {
        let root = AXUIElementCreateApplication(app.processIdentifier)
        AXUIElementSetMessagingTimeout(root, 2)
        var v: CFTypeRef?
        let r = AXUIElementCopyAttributeValue(root, "AXWindows" as CFString, &v)
        // Not the same as having none: nobody would be asked about the window it does have.
        if r == .cannotComplete { throw Failure("\(app.localizedName ?? "The app") is not answering. Try again in a moment.") }
        let near = (v as? [AXUIElement] ?? []).filter(ordinary).compactMap { w in Private.windowID(w).map { Held(window: w, id: $0) } }
        let far = Private.windowsAway(app.processIdentifier).filter(ordinary).compactMap { w in Private.windowID(w).map { Held(window: w, id: $0) } }
        return near + far.filter { f in !near.contains { $0.id == f.id } }
    }
    /// Whether it has a window on another desktop that could not be reached.
    private static func elsewhere(_ app: NSRunningApplication) -> Bool {
        (CGWindowListCopyWindowInfo([.optionAll, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []).contains { w in
            (w[kCGWindowOwnerPID as String] as? pid_t) == app.processIdentifier && (w[kCGWindowLayer as String] as? Int) == 0
                && (w[kCGWindowIsOnscreen as String] as? Bool) != true && bounds(w).width > 200 && bounds(w).height > 150
                && Private.onSomeSpace(w[kCGWindowNumber as String] as? UInt32 ?? 0)
        }
    }
    private static func focused(_ app: NSRunningApplication, _ all: [Held]) -> Held? {
        let root = AXUIElementCreateApplication(app.processIdentifier)
        for key in ["AXFocusedWindow", "AXMainWindow"] {
            if let w = element(attr(root, key)), let id = Private.windowID(w), let h = all.first(where: { $0.id == id }) { return h }
        }
        return all.first { attr($0.window, "AXMinimized") as? Bool != true } ?? all.first
    }
    private static func titled(_ title: String, _ all: [Held]) -> Held? {
        let fits = all.filter { (attr($0.window, "AXTitle") as? String ?? "").localizedCaseInsensitiveContains(title) }
        return fits.first { mine.made.contains($0.id) || mine.may.contains($0.id) } ?? fits.first
    }

    /// The person's windows of this app are theirs again, and are asked about.
    static func giveBack(_ name: String, but keep: [UInt32]) {
        guard let pid = running(name)?.processIdentifier else { return }
        // Also one that the agent is not in any more, or that did not answer for a while.
        let ids = mine.may.filter { id in
            !keep.contains(id) && (mine.at[pid, default: []].contains { $0.id == id } || info(id)?[kCGWindowOwnerPID as String] as? pid_t == pid)
        }
        mine.at[pid, default: []].removeAll { ids.contains($0.id) }
        mine.may.subtract(ids)
    }

    /// Whether the next thing done in this app would be done in a window of the person's that
    /// they have not been asked about.
    static func whose(_ name: String, _ title: String?) throws -> [String: Any] {
        guard let app = running(name, title) else {
            // Which app would be started, so that one that is blocked never is.
            guard let url = location(name), let b = Bundle(url: url) else { return ["theirs": false] }
            return ["theirs": false, "app": url.deletingPathExtension().lastPathComponent, "id": b.bundleIdentifier ?? ""]
        }
        guard app.processIdentifier != host else { return ["theirs": false] }
        let own = current(app.processIdentifier) != nil
        // What they have full screen is what they are looking at, and a new window or tab of that
        // app comes up over it. Only a browser opens things in the window the agent is in, so only
        // there is another window, or one that it made itself, out of the way.
        let front = Private.frontPid() == app.processIdentifier ? element(attr(AXUIElementCreateApplication(app.processIdentifier), "AXFocusedWindow")) : nil
        let full = front.flatMap { attr($0, "AXFullScreen") as? Bool == true ? Private.windowID($0) : nil }
        let aside = browser(app) && current(app.processIdentifier).map { $0.id != full || mine.made.contains($0.id) } ?? false
        let watched = full != nil && !aside
        var out: [String: Any] = ["theirs": false, "own": own, "watched": watched, "app": app.localizedName ?? name, "pid": Int(app.processIdentifier), "window": "", "id": app.bundleIdentifier ?? ""]
        let all = try list(app), named = title.map { !$0.isEmpty } ?? false
        if own, !named { return out }
        if all.isEmpty {
            // It cannot be used from here, so there is nothing to ask: the agent gets another.
            if elsewhere(app) { out["theirs"] = true; out["elsewhere"] = true }
            return out
        }
        guard let h = named ? titled(title!, all) : focused(app, all) else { return out }
        out["theirs"] = !mine.made.contains(h.id) && !mine.may.contains(h.id)
        out["window"] = attr(h.window, "AXTitle") as? String ?? ""
        out["wid"] = Int(h.id)
        out["away"] = Private.listed(app.processIdentifier).away.contains(h.id)
        // More than one that could be meant, and only the person knows which.
        let every = named ? [] : windows(name)
        if every.count > 1 { out["choices"] = every.prefix(8).map { ["wid": Int($0.held.id), "title": $0.title] as [String: Any] }; out["copies"] = Set(every.map(\.pid)).count }
        // An app that shows a file as a tab puts it in a window that is there already.
        out["tabs"] = browser(app) || Target.isChromium(app.bundleURL, app.bundleIdentifier)
        return out
    }

    /// The windows of every copy of the app here, the front one first, each with a title of its own.
    private static func windows(_ name: String) -> [(held: Held, pid: pid_t, title: String)] {
        let place = Dictionary(order().enumerated().map { ($1.id, $0) }, uniquingKeysWith: { a, _ in a })
        var all = copies(name).flatMap { app in here(app).map { ($0, app.processIdentifier, attr($0.window, "AXTitle") as? String ?? "") } }
        all.sort { place[$0.0.id] ?? .max < place[$1.0.id] ?? .max }
        var seen: [String: Int] = [:]
        return all.map { h, pid, title in
            let short = title.isEmpty ? "A window without a name" : title.count > 70 ? title.prefix(69) + "\u{2026}" : title
            seen[short, default: 0] += 1
            return (h, pid, seen[short]! > 1 ? "\(short) (\(seen[short]!))" : short)
        }
    }
    /// The one the person picked.
    static func use(_ name: String, _ id: UInt32) throws {
        guard let w = windows(name).first(where: { $0.held.id == id }) else { throw Failure("That window is gone. Look again.") }
        hold(w.held, w.pid, made: false)
    }
    /// The titles of the app's other windows, so that the agent knows they are there.
    static func others(_ t: Target) -> [String] {
        guard let id = t.app.bundleIdentifier else { return [] }
        return windows(id).filter { $0.held.id != t.id }.prefix(6).map(\.title)
    }

    static func browser(_ app: NSRunningApplication) -> Bool {
        guard let url = app.bundleURL, let web = URL(string: "https://example.com") else { return false }
        return NSWorkspace.shared.urlsForApplications(toOpen: web).contains { $0.standardizedFileURL == url.standardizedFileURL }
    }

    // MARK: opening

    /// Opens the app, or something in it, and leaves the agent in the window it is in. With
    /// `fresh` that is a new one, for a person who wants theirs left alone.
    static func begin(_ name: String, _ what: String?, fresh: Bool, near: String? = nil) throws {
        let what = what.flatMap { $0.isEmpty ? nil : $0 }
        let was = running(name, near)
        if let was, was.processIdentifier == host { _ = try find(name, nil) }
        let open = try was.map { try !list($0).isEmpty || elsewhere($0) } ?? false
        guard let app = was, open else {
            // Nothing of the person's is open in it, so what comes up is the agent's.
            let got = try start(name, what), pid = got.processIdentifier
            guard var h = new(got, not: [], 15) else { return }
            // An app that starts can bring back what the person had open the last time. The file
            // that was asked for can be a moment behind that.
            if let what, !what.contains("://") {
                let file = URL(fileURLWithPath: (what as NSString).expandingTildeInPath).deletingPathExtension().lastPathComponent, end = Date().addingTimeInterval(4)
                func its(_ h: Held) -> Bool { (attr(h.window, "AXTitle") as? String ?? "").localizedCaseInsensitiveContains(file) }
                while !its(h), Date() < end, !stopping() { if let own = here(got).first(where: its) { h = own } else { usleep(80_000) } }
            }
            hold(h, pid, made: true)
            return
        }
        let pid = app.processIdentifier, own = current(pid).map { mine.made.contains($0.id) } ?? false
        guard fresh || own else {
            // A window they said yes to. What is opened can be a tab in any of theirs.
            guard what != nil || here(app).isEmpty else { return }
            // In a tab of its own in that very window, and not over the page they have there.
            if let what, browser(app), let h = current(pid) ?? focused(app, here(app)) {
                hold(h, pid, made: false)
                try visit(what, in: Target(app: app, root: AXUIElementCreateApplication(pid), window: h.window, id: h.id), tab: true)
                return
            }
            // In a window of its own, or in one they have. Their yes was not for all of those.
            let had = there(app), stem = what.map { URL(fileURLWithPath: $0).deletingPathExtension().lastPathComponent } ?? ""
            let end = Date().addingTimeInterval(Target.isChromium(app.bundleURL, app.bundleIdentifier) ? 1 : 4)
            _ = try start(name, what)
            repeat {
                usleep(80_000)
                if let h = here(app).first(where: { !had.contains($0.id) }) { return hold(h, pid, made: true) }
                if !stem.isEmpty, let h = focused(app, here(app)), (attr(h.window, "AXTitle") as? String ?? "").localizedCaseInsensitiveContains(stem) { break }
            } while Date() < end && !stopping()
            guard let h = focused(app, here(app)) else { return }
            guard mine.made.contains(h.id) || mine.may.contains(h.id) else { throw Failure(inTheirs(what ?? name)) }
            hold(h, pid, made: false)
            return
        }
        let isBrowser = browser(app), had = there(app)
        if fresh, what == nil || isBrowser || Target.isChromium(app.bundleURL, app.bundleIdentifier) {
            let root = AXUIElementCreateApplication(pid)
            if let item = Elements.newWindow(root, app) { AXUIElementPerformAction(item, "AXPress" as CFString) }
            guard let h = new(app, not: had, 5) else {
                if Private.listed(pid).away.contains(where: { !had.contains($0) }) {
                    throw Failure("\(app.localizedName ?? name) opened a new window on another desktop, and it cannot be reached from here. It is still open. Do not open more: say so and ask them what to do.")
                }
                throw Failure("\(app.localizedName ?? name) did not open another window, and the person's own is left alone. Nothing was done. Say so and ask them what to do.")
            }
            hold(h, pid, made: true)
        }
        guard let what else { return }
        if isBrowser {
            try visit(what, in: try target(name, window: nil, patience: 2), tab: false)
            return
        }
        let before = there(app)
        _ = try start(name, what)
        if let h = new(app, not: before, 4) { hold(h, pid, made: true) }
        else if fresh, !Target.isChromium(app.bundleURL, app.bundleIdentifier) {
            throw Failure(inTheirs(what))
        }
    }

    private static func inTheirs(_ what: String) -> String {
        "\(what) was opened, but not in a window of its own, so it is in one the person has. Look at that window by its title to go on. They are asked if you can use it."
    }

    /// Typed into this window. macOS would hand the address to whichever window it likes, and that
    /// can be another one of the person's, or one in another profile.
    private static func visit(_ what: String, in t: Target, tab: Bool) throws {
        let url = what.contains("://") ? what : URL(fileURLWithPath: (what as NSString).expandingTildeInPath).absoluteString, hands = Hands(t)
        Elements.settle(t, patience: 2)
        if tab { try hands.press("cmd+t"); usleep(350_000) }
        try hands.press("cmd+l"); usleep(150_000)
        _ = try hands.type(url, into: nil)
        try hands.press("return"); usleep(400_000)
    }

    /// What it has already, also where it is on another desktop and could not be reached.
    private static func there(_ app: NSRunningApplication) -> Set<UInt32> {
        Private.listed(app.processIdentifier).far.union(here(app).map(\.id))
    }
    private static func new(_ app: NSRunningApplication, not had: Set<UInt32>, _ seconds: Double) -> Held? {
        let end = Date().addingTimeInterval(seconds)
        repeat {
            if let h = here(app).first(where: { !had.contains($0.id) }) { return h }
            usleep(60_000)
        } while Date() < end && !stopping()
        return nil
    }

    static func target(_ name: String, window: String?, patience: Double = 0) throws -> Target {
        let end = Date().addingTimeInterval(patience)
        while true {
            do { return try find(name, window) } catch { if Date() >= end || stopping() { throw error }; usleep(80_000) }
        }
    }

    /// The window to work in: the one named, the one the agent is in, or the one the app itself
    /// would type into.
    private static func find(_ name: String, _ title: String?) throws -> Target {
        guard let app = running(name, title) else { throw Failure("\(name) is not open. app_open opens it, behind the person's own windows.") }
        let pid = app.processIdentifier, called = app.localizedName ?? name
        guard pid != host else { throw Failure("\(called) is where this chat is running, so it is left alone. The shell tool runs commands.") }
        let root = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(root, 2)
        var pick: Held?
        if let title, !title.isEmpty {
            let all = try list(app)
            pick = titled(title, all)
            if pick == nil {
                throw Failure("\(called) has no window with \"\(title)\" in its title. It has: "
                              + windows(name).prefix(8).map { "\"\($0.title)\"" }.joined(separator: ", "))
            }
        } else { pick = try current(pid) ?? focused(app, list(app)) }
        guard let pick else { throw Failure("\(called) has no window. app_open gives it one.") }
        return Target(app: app, root: root, window: pick.window, id: pick.id)
    }
    static func stays(_ t: Target) -> Bool { current(t.pid) != nil }

    /// Every ordinary window on this desktop, the front one first.
    static func windows() -> [[String: Any]] {
        (CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? [])
            .filter { ($0[kCGWindowLayer as String] as? Int) == 0 && bounds($0).width > 60 && bounds($0).height > 60 }
            .filter { w in
                blocked.isEmpty || !blocked.contains((w[kCGWindowOwnerPID as String] as? pid_t).flatMap { NSRunningApplication(processIdentifier: $0)?.bundleIdentifier }?.lowercased() ?? "")
            }
            .map { w in
                ["app": w[kCGWindowOwnerName as String] ?? "", "window": w[kCGWindowName as String] ?? "",
                 "yours": (w[kCGWindowOwnerPID as String] as? pid_t) == host]
            }
    }
}
