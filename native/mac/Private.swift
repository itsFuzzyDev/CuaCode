// The private calls that reach a window without bringing it forward, looked up by name so that
// a macOS that dropped one is an error message and not a crash.
//
// The recipes (the post path, the keyboard authentication message, the focus records and which
// event fields are stamped) follow trycua/cua and Mars-CRM-Agent/OpenSkydive, both MIT licensed.
import AppKit
import ApplicationServices

enum Private {
    private static let loaded = dlopen("/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight", RTLD_NOW) != nil
    private static func find<T>(_ name: String, _: T.Type) -> T? {
        _ = loaded
        guard let p = dlsym(UnsafeMutableRawPointer(bitPattern: -2), name) else { return nil }
        return unsafeBitCast(p, to: T.self)
    }

    private static let postToPid = find("SLEventPostToPid", (@convention(c) (pid_t, CGEvent) -> Void).self)
    private static let setAuth = find("SLEventSetAuthenticationMessage", (@convention(c) (CGEvent, UnsafeMutableRawPointer) -> Void).self)
    private static let setLocation = find("CGEventSetWindowLocation", (@convention(c) (CGEvent, Double, Double) -> Void).self)
    private static let postRecord = find("SLPSPostEventRecordTo", (@convention(c) (UnsafeRawPointer, UnsafeRawPointer) -> Int32).self)
    private static let spacesOf = find("SLSCopySpacesForWindows", (@convention(c) (UInt32, Int32, CFArray) -> Unmanaged<CFArray>?).self)
    private static let captureOf = find("CGSHWCaptureWindowList", (@convention(c) (UInt32, UnsafePointer<UInt32>, UInt32, UInt32) -> Unmanaged<CFArray>?).self)
    private static let connection = find("CGSMainConnectionID", (@convention(c) () -> UInt32).self)
    private static let ownerOf = find("SLSGetWindowOwner", (@convention(c) (UInt32, UInt32, UnsafeMutablePointer<UInt32>) -> Int32).self)
    private static let psnOf = find("SLSGetConnectionPSN", (@convention(c) (UInt32, UnsafeMutableRawPointer) -> Int32).self)
    private static let frontPSN = find("_SLPSGetFrontProcess", (@convention(c) (UnsafeMutableRawPointer) -> Int32).self)
    private static let pidOf = find("GetProcessPID", (@convention(c) (UnsafeRawPointer, UnsafeMutablePointer<pid_t>) -> Int32).self)
    private static let axWindow = find("_AXUIElementGetWindow", (@convention(c) (AXUIElement, UnsafeMutablePointer<UInt32>) -> Int32).self)
    private static let send = find("objc_msgSend", (@convention(c) (UnsafeMutableRawPointer, UnsafeMutableRawPointer, UnsafeMutableRawPointer, Int32, UInt32) -> UnsafeMutableRawPointer?).self)

    /// What this macOS no longer has, or nothing.
    static var missing: [String] {
        [("SLEventPostToPid", postToPid != nil), ("CGEventSetWindowLocation", setLocation != nil),
         ("SLPSPostEventRecordTo", postRecord != nil), ("_AXUIElementGetWindow", axWindow != nil)].filter { !$0.1 }.map(\.0)
    }

    static func post(_ event: CGEvent, to pid: pid_t, keyboard: Bool = false) {
        guard let postToPid else { return }
        if keyboard { authenticate(event, pid) }
        postToPid(pid, event)
    }

    /// Chromium takes a key that was made up only with this on it.
    private static func authenticate(_ event: CGEvent, _ pid: pid_t) {
        let selector = NSSelectorFromString("messageWithEventRecord:pid:version:")
        guard let maker = NSClassFromString("SLSEventAuthenticationMessage"),
              class_respondsToSelector(object_getClass(maker), selector), let send, let setAuth,
              // The record is the third field of the event, after its header and a number.
              let record = Unmanaged.passUnretained(event).toOpaque().load(fromByteOffset: 24, as: UnsafeMutableRawPointer?.self),
              let message = send(Unmanaged.passUnretained(maker as AnyObject).toOpaque(),
                                 unsafeBitCast(selector, to: UnsafeMutableRawPointer.self), record, pid, 0) else { return }
        setAuth(event, message)
    }

    /// Where in the window an event is, from its top left corner.
    static func place(_ event: CGEvent, _ p: CGPoint) { setLocation?(event, p.x, p.y) }

    static func set(_ event: CGEvent, _ field: UInt32, _ value: Int64) {
        event.setIntegerValueField(unsafeBitCast(field, to: CGEventField.self), value: value)
    }

    static func windowID(_ element: AXUIElement) -> UInt32? {
        var id: UInt32 = 0
        guard let axWindow, axWindow(element, &id) == 0, id != 0 else { return nil }
        return id
    }

    /// Asked of the window server: NSWorkspace's answer can be a second old.
    /// What a window has drawn, wherever it is, at the screen's own sharpness and without its shadow.
    static func picture(_ window: UInt32) -> CGImage? {
        guard let connection else { return nil }
        var id = window
        return (captureOf?(connection(), &id, 1, 1 << 11 | 1 << 8)?.takeRetainedValue() as? [CGImage])?.first
    }

    private static let displays = find("CGSCopyManagedDisplaySpaces", (@convention(c) (UInt32) -> Unmanaged<CFArray>?).self)
    private static let remote = find("_AXUIElementCreateWithRemoteToken", (@convention(c) (CFData) -> Unmanaged<AXUIElement>?).self)

    private static let shownOn = find("SLSCopyWindowsWithOptionsAndTags", (@convention(c) (UInt32, UInt32, CFArray, UInt32, UnsafeMutablePointer<UInt64>, UnsafeMutablePointer<UInt64>) -> Unmanaged<CFArray>?).self)

    /// The space in view on each display, and whether something fills it.
    private static func inView() -> [(id: UInt64, full: Bool, display: String)] {
        guard let connection, let all = displays?(connection())?.takeRetainedValue() as? [[String: Any]] else { return [] }
        return all.compactMap { d in
            guard let now = d["Current Space"] as? [String: Any], let id = (now["id64"] as? NSNumber)?.uint64Value else { return nil }
            return (id, (now["type"] as? NSNumber)?.intValue == 4, d["Display Identifier"] as? String ?? "")
        }
    }
    /// Whether the person has something full screen on this screen.
    static func fullScreen(on screen: NSScreen?) -> Bool {
        let view = inView()
        // Without a space for each display there is one entry, and it is not named after any.
        if view.count == 1 { return view[0].full }
        guard let n = screen?.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber,
              let uuid = CGDisplayCreateUUIDFromDisplayID(n.uint32Value)?.takeRetainedValue(), let name = CFUUIDCreateString(nil, uuid) as String? else { return false }
        return view.contains { $0.full && $0.display == name }
    }

    /// What the window server has of an app, whether or not the app can be asked about it. `far`
    /// is what is only on spaces that are not in view, and `away` the part of that which is shown
    /// there: not a tab behind another one, and not a window that is minimized or only kept.
    struct Listed { var all: Set<UInt32> = [], far: Set<UInt32> = [], away: [UInt32] = [] }
    static func listed(_ pid: pid_t) -> Listed {
        var out = Listed()
        let view = Set(inView().map(\.id))
        guard let connection else { return out }
        var ids: [UInt32] = [], spaces: Set<UInt64> = []
        for w in CGWindowListCopyWindowInfo([.optionAll, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? [] {
            guard w[kCGWindowOwnerPID as String] as? pid_t == pid, w[kCGWindowLayer as String] as? Int == 0, let id = w[kCGWindowNumber as String] as? UInt32 else { continue }
            out.all.insert(id)
            guard !view.isEmpty, w[kCGWindowIsOnscreen as String] as? Bool != true else { continue }
            let on = (spacesOf?(connection(), 7, [NSNumber(value: id)] as CFArray)?.takeRetainedValue() as? [NSNumber] ?? []).map(\.uint64Value)
            guard !on.isEmpty, view.isDisjoint(with: on) else { continue }
            out.far.insert(id)
            if bounds(w).width > 100, bounds(w).height > 80 { ids.append(id); spaces.formUnion(on) }
        }
        if !ids.isEmpty, let shownOn {
            var set: UInt64 = 0, clear: UInt64 = 0
            let shown = Set((shownOn(connection(), 0, spaces.map { NSNumber(value: $0) } as CFArray, 2, &set, &clear)?.takeRetainedValue() as? [NSNumber] ?? []).map(\.uint32Value))
            out.away = ids.filter(shown.contains)
        }
        return out
    }

    private static var known: [UInt32: AXUIElement] = [:], missed: [UInt32: (at: Date, times: Int)] = [:]
    /// The windows of the app that are shown on spaces not in view, which the app itself does not
    /// list. They are found by going through its elements by number: a window is among the first
    /// of them. The way that AltTab and yabai do it. On the one queue that looks for windows.
    static func windowsAway(_ pid: pid_t) -> [AXUIElement] {
        let ids = listed(pid).away
        guard !ids.isEmpty else { return [] }
        for id in ids {
            var v: CFTypeRef?
            if let e = known[id], AXUIElementCopyAttributeValue(e, "AXRole" as CFString, &v) == .invalidUIElement { known[id] = nil }
        }
        known = known.filter { info($0.key) != nil }; missed = missed.filter { info($0.key) != nil }
        // What is not found, such as a sheet, is looked for less and less often.
        var left = Set(ids.filter { id in known[id] == nil && missed[id].map { Date().timeIntervalSince($0.at) >= min(30, pow(2, Double($0.times - 1))) } ?? true })
        // A window has no number until the app has been asked about it. In front or not, on this
        // space or not, it does say which one it would type into.
        let root = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(root, 0.3)
        if !left.isEmpty {
            for key in ["AXFocusedWindow", "AXMainWindow"] {
                if let w = element(attr(root, key)), let id = windowID(w), left.remove(id) != nil { AXUIElementSetMessagingTimeout(w, 2); known[id] = w }
            }
        }
        let end = Date().addingTimeInterval(0.4)
        var n: UInt64 = 0
        while !left.isEmpty, n < 4000, Date() < end {
            var token = Data()
            withUnsafeBytes(of: pid) { token.append(contentsOf: $0) }
            withUnsafeBytes(of: Int32(0)) { token.append(contentsOf: $0) }
            withUnsafeBytes(of: Int32(0x636f_636f)) { token.append(contentsOf: $0) }
            withUnsafeBytes(of: n) { token.append(contentsOf: $0) }
            n += 1
            guard let e = remote?(token as CFData)?.takeRetainedValue() else { continue }
            AXUIElementSetMessagingTimeout(e, 0.3)
            guard attr(e, "AXRole") as? String == "AXWindow", let id = windowID(e), left.remove(id) != nil else { continue }
            AXUIElementSetMessagingTimeout(e, 2)
            known[id] = e; missed[id] = nil
        }
        left.forEach { missed[$0] = (Date(), (missed[$0]?.times ?? 0) + 1) }
        return ids.compactMap { known[$0] }
    }

    /// A window that an app keeps and does not show is on none. Where macOS does not say, no.
    static func onSomeSpace(_ window: UInt32) -> Bool {
        guard let connection, let got = spacesOf?(connection(), 7, [NSNumber(value: window)] as CFArray)?.takeRetainedValue() else { return false }
        return CFArrayGetCount(got) > 0
    }

    static func frontPid() -> pid_t {
        var psn: (UInt32, UInt32) = (0, 0), pid: pid_t = 0
        guard let frontPSN, let pidOf else { return NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0 }
        _ = withUnsafeMutableBytes(of: &psn) { frontPSN($0.baseAddress!) }
        _ = withUnsafeBytes(of: &psn) { pidOf($0.baseAddress!, &pid) }
        return pid
    }

    // MARK: waking a window
    //
    // Records that tell one app its window is active, and nobody else. The person's own app is
    // never sent one: telling it to stop being active loses what they type until they click.

    private static func record(_ window: UInt32, _ fill: (inout [UInt8]) -> Void) -> Bool {
        guard let postRecord, let connection, let ownerOf, let psnOf else { return false }
        var bytes = [UInt8](repeating: 0, count: 0xF8)
        bytes[0x04] = 0xF8
        withUnsafeBytes(of: window.littleEndian) { bytes.replaceSubrange(0x3C..<0x40, with: $0) }
        fill(&bytes)
        var owner: UInt32 = 0, psn: (UInt32, UInt32) = (0, 0)
        guard ownerOf(connection(), window, &owner) == 0, owner != 0,
              withUnsafeMutableBytes(of: &psn, { psnOf(owner, $0.baseAddress!) }) == 0 else { return false }
        return withUnsafeBytes(of: &psn) { p in bytes.withUnsafeBytes { postRecord(p.baseAddress!, $0.baseAddress!) } } == 0
    }

    @discardableResult static func setActive(_ window: UInt32, _ on: Bool) -> Bool {
        record(window) { $0[0x08] = 0x0D; $0[0x8A] = on ? 1 : 2 }
    }

    /// Active, and the window its app sends keys to. The pauses are for the app: it drops a
    /// record that arrives while it still handles the one before.
    static func wake(_ window: UInt32) -> Bool {
        guard setActive(window, true) else { return false }
        usleep(120_000)
        var ok = true
        for kind: UInt8 in [1, 2] {
            ok = record(window) { b in b[0x08] = kind; b[0x3A] = 0x10; for i in 0x20..<0x30 { b[i] = 0xFF } } && ok
        }
        usleep(50_000)
        return ok
    }
}
