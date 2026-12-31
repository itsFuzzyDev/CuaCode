// Apps and their windows: finding one, opening one behind everything, and its picture.
import AppKit
import ApplicationServices
import ScreenCaptureKit

struct Failure: Error { let say: String; init(_ say: String) { self.say = say } }

func attr(_ e: AXUIElement, _ name: String) -> CFTypeRef? {
    var v: CFTypeRef?
    return AXUIElementCopyAttributeValue(e, name as CFString, &v) == .success ? v : nil
}
func element(_ v: CFTypeRef?) -> AXUIElement? {
    guard let v, CFGetTypeID(v) == AXUIElementGetTypeID() else { return nil }
    return (v as! AXUIElement)
}
func rect(_ position: CFTypeRef?, _ size: CFTypeRef?) -> CGRect? {
    guard let position, let size, CFGetTypeID(position) == AXValueGetTypeID(), CFGetTypeID(size) == AXValueGetTypeID() else { return nil }
    var o = CGPoint.zero, z = CGSize.zero
    guard AXValueGetValue(position as! AXValue, .cgPoint, &o), AXValueGetValue(size as! AXValue, .cgSize, &z) else { return nil }
    return CGRect(origin: o, size: z)
}
/// A window as a person counts them. The box a file's name is changed in is one to macOS too.
func ordinary(_ w: AXUIElement) -> Bool {
    guard attr(w, "AXRole") as? String == "AXWindow", Private.windowID(w) != nil else { return false }
    return ["AXStandardWindow", "AXDialog", "AXSystemDialog", "AXFloatingWindow"].contains(attr(w, "AXSubrole") as? String ?? "") || !(attr(w, "AXTitle") as? String ?? "").isEmpty
}
func info(_ id: UInt32) -> [String: Any]? { (CGWindowListCopyWindowInfo([.optionIncludingWindow], id) as? [[String: Any]])?.first }
func bounds(_ d: [String: Any]) -> CGRect { (d[kCGWindowBounds as String] as! CFDictionary?).flatMap { CGRect(dictionaryRepresentation: $0) } ?? .zero }

/// One window of one app, which is all the agent ever has its hands on.
final class Target {
    let app: NSRunningApplication, root: AXUIElement, window: AXUIElement, id: UInt32
    var pid: pid_t { app.processIdentifier }
    var name: String { app.localizedName ?? "the app" }
    /// Chromium inside: it drops public events, and stops drawing once nothing of it shows.
    let chromium: Bool
    /// Its keys go to the page as keys. Every other app gets a shortcut through its menu.
    var takesShortcuts: Bool { chromium || app.bundleIdentifier == "com.apple.Safari" }

    init(app: NSRunningApplication, root: AXUIElement, window: AXUIElement, id: UInt32) {
        (self.app, self.root, self.window, self.id) = (app, root, window, id)
        chromium = Target.isChromium(app.bundleURL, app.bundleIdentifier)
    }

    static func isChromium(_ url: URL?, _ id: String?) -> Bool {
        if let id, ["com.google.Chrome", "com.brave.Browser", "com.microsoft.edgemac", "org.chromium.Chromium", "com.vivaldi.Vivaldi",
                    "com.operasoftware.Opera", "company.thebrowser.Browser"].contains(where: id.hasPrefix) { return true }
        guard let parts = url?.appendingPathComponent("Contents/Frameworks") else { return false }
        return ["Electron Framework.framework", "Chromium Embedded Framework.framework"].contains {
            FileManager.default.fileExists(atPath: parts.appendingPathComponent($0).path)
        }
    }

    var title: String { attr(window, "AXTitle") as? String ?? "" }
    var frame: CGRect { info(id).map(bounds) ?? .zero }
    var minimized: Bool { attr(window, "AXMinimized") as? Bool ?? false }

    /// Whether nothing of the window shows, by looking at points of it: exact enough for
    /// "part of it is visible", which is the question Chromium asks.
    var hidden: Bool {
        let me = frame, list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
        guard let at = list.firstIndex(where: { ($0[kCGWindowNumber as String] as? UInt32) == id }) else { return true }
        let above = list[..<at].filter { ($0[kCGWindowAlpha as String] as? Double ?? 0) >= 1 && ($0[kCGWindowLayer as String] as? Int ?? 1) == 0
            && ($0[kCGWindowOwnerPID as String] as? pid_t) != getpid() }.map(bounds)
        for x in stride(from: me.minX + 2, to: me.maxX, by: 12) {
            for y in stride(from: me.minY + 2, to: me.maxY, by: 12) where !above.contains(where: { $0.contains(CGPoint(x: x, y: y)) }) { return false }
        }
        return true
    }
}

enum Camera {
    private static var known: [UInt32: SCWindow] = [:]
    private static let lock = NSLock()

    /// Every picture comes from one service of macOS, for all programs. When that is stuck a
    /// request never comes back, and more of them make it worse. So there are never more than two
    /// on their way, each has its time, and after one that did not come back there is a pause.
    private static var out = 0, notBefore = Date.distantPast
    private static func wait<T>(_ seconds: Double, _ body: @escaping () async throws -> T) throws -> T {
        lock.lock()
        let free = out < 2 && Date() >= notBefore
        if free { out += 1 }
        lock.unlock()
        guard free else { throw Failure(stuck) }
        let done = DispatchSemaphore(value: 0)
        var got: Result<T, Error>?
        // A thread of its own: a call that hangs must not hold one that Swift shares.
        Thread.detachNewThread {
            let over = DispatchSemaphore(value: 0)
            Task.detached { do { got = .success(try await body()) } catch { got = .failure(error) }; over.signal() }
            over.wait()
            lock.lock(); out -= 1; lock.unlock()
            done.signal()
        }
        guard done.wait(timeout: .now() + seconds) == .success, let got else {
            lock.lock(); notBefore = Date().addingTimeInterval(4); lock.unlock()
            throw Failure(stuck)
        }
        return try got.get()
    }
    private static let stuck = "macOS is not giving out pictures of the screen right now. The list is current, so go on by numbers."

    private static func window(_ id: UInt32, fresh: Bool) throws -> SCWindow {
        lock.lock(); let have = fresh ? nil : known[id]; lock.unlock()
        if let have { return have }
        let all = try wait(2) { try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: false).windows }
        guard let w = all.first(where: { $0.windowID == id }) else { throw Failure("The window is gone.") }
        lock.lock(); known[id] = w; lock.unlock()
        return w
    }

    /// One window by itself, whatever is over it. `part` is in points from its top left corner.
    static func take(_ id: UInt32, size: CGSize, scale: Double, part: CGRect? = nil) throws -> CGImage {
        guard Permission.records else { throw Failure(Permission.screen) }
        let of = part?.size ?? size, wide = max(1, Int((of.width * scale).rounded())), high = max(1, Int((of.height * scale).rounded()))
        // ScreenCaptureKit has what hangs out of the window too, such as an open menu. It gives
        // nothing for a window on another desktop, and that is every window while the person has
        // something full screen. It took 3 seconds to say so each time.
        if info(id)?[kCGWindowIsOnscreen as String] as? Bool == true {
            let c = SCStreamConfiguration()
            c.width = wide; c.height = high
            if let part { c.sourceRect = part }
            c.showsCursor = false; c.ignoreShadowsSingleWindow = true
            if let w = try? window(id, fresh: false),
               let image = try? wait(1.2, { try await SCScreenshotManager.captureImage(contentFilter: SCContentFilter(desktopIndependentWindow: w), configuration: c) }) { return image }
            lock.lock(); known[id] = nil; lock.unlock()
        }
        if let whole = try wait(1.5, { Private.picture(id) }), size.width > 0, size.height > 0,
           let c = CGContext(data: nil, width: wide, height: high, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue) {
            c.interpolationQuality = .high
            let from = part ?? CGRect(origin: .zero, size: size)
            c.draw(whole, in: CGRect(x: -from.minX * scale, y: Double(high) - (size.height - from.minY) * scale, width: size.width * scale, height: size.height * scale))
            if let image = c.makeImage() { return image }
        }
        throw Failure("macOS gave no picture of this window.")
    }

    /// The whole main display, in points.
    static func screen() throws -> CGImage {
        guard Permission.records else { throw Failure(Permission.screen) }
        return try wait(5) {
            let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
            guard let d = content.displays.first(where: { $0.displayID == CGMainDisplayID() }) ?? content.displays.first else { throw Failure("There is no display.") }
            let c = SCStreamConfiguration(); c.width = d.width; c.height = d.height; c.showsCursor = false
            let own = content.applications.filter { $0.processID == getpid() || Apps.blocked.contains($0.bundleIdentifier.lowercased()) }
            return try await SCScreenshotManager.captureImage(contentFilter: SCContentFilter(display: d, excludingApplications: own, exceptingWindows: []), configuration: c)
        }
    }

    static func data(_ image: CGImage, jpeg: Double? = nil) -> Data {
        let rep = NSBitmapImageRep(cgImage: image)
        return (jpeg.map { rep.representation(using: .jpeg, properties: [.compressionFactor: $0]) } ?? rep.representation(using: .png, properties: [:])) ?? Data()
    }
}

enum Permission {
    static var who: String { NSRunningApplication(processIdentifier: Apps.host)?.localizedName ?? "the terminal" }
    /// Whether pictures may be taken. Two threads that ask for the first time at once can get a no
    /// between them where the answer is yes, so a no is asked about again.
    static var records: Bool {
        if CGPreflightScreenCaptureAccess() { return true }
        usleep(60_000)
        return CGPreflightScreenCaptureAccess()
    }
    static var screen: String { "macOS does not let \(who) record the screen. The person has to allow it in System Settings > Privacy & Security > Screen & System Audio Recording, then open \(who) again. Tell them; trying again changes nothing." }
    static var control: String { "macOS does not let \(who) control other apps. The person has to allow it in System Settings > Privacy & Security > Accessibility. Tell them; trying again changes nothing." }
}
