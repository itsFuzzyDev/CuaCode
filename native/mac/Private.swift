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
