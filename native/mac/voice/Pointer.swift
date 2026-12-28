// What the mouse was on while somebody talked: the words there, and a picture of it where they
// drew a circle around something. "Move these to a new folder" says little without it.
//
// The mouse is followed only while somebody talks. What it is on is shown in the pill meanwhile, and
// nothing of it is sent before they are done and if they leave it out. A
// password field and a password app are left out, and there is no picture where it is not certain
// that none of them is in it.
import AppKit
import ApplicationServices
import ScreenCaptureKit

/// What was found where the mouse was.
struct Seen {
    var app = "", icon: NSImage?, circled = false, words: [String] = [], jpeg: Data?, picture: NSImage?
    /// In a few words, for the pill.
    var said: String {
        let all = words.joined(separator: ", ")
        return circled ? "Circled" + (all.isEmpty ? " in \(app)" : ": " + all) : all
    }
    /// For the chat.
    var told: [String: Any] {
        var out: [String: Any] = ["app": app, "how": circled ? "circled" : "rested", "words": words]
        if let jpeg { out["picture"] = jpeg.base64EncodedString() }
        return out
    }
}

struct Spot { let at: CGPoint, time: Double }

final class Pointer {
    private var path: [Spot] = [], timer: Timer?, began = Date()
    /// The program the chat is in and those above it. Nothing there goes along: the agent cannot use
    /// that app, so what the mouse finds in it cannot be acted on.
    let host: Set<pid_t>
    /// Places that are not meant: those on the pill.
    var skips: (CGPoint) -> Bool = { _ in false }
    private let peeking = DispatchQueue(label: "peek", qos: .userInitiated)
    private var busy = false, last: (Shape, Seen?)?
    /// Where the most of a picture goes: larger ones say no more to a model.
    private static let widest: CGFloat = 1000, words = 700

    init(chat: pid_t?) { host = chat.map(Pointer.above) ?? [] }

    /// From the top left corner of the main display, as windows and their contents are.
    private static var mouse: CGPoint { CGEvent(source: nil)?.location ?? .zero }

    func begin() {
        path = []; last = nil; began = Date(); timer?.invalidate()
        let t = Timer(timeInterval: 1.0 / 40, repeats: true) { [weak self] _ in
            guard let self else { return }
            let at = Pointer.mouse
            if self.skips(at) { return }
            // Of a very long talk the end counts.
            if self.path.count > 40 * 120 { self.path.removeFirst(40 * 20) }
            self.path.append(Spot(at: at, time: Date().timeIntervalSince(self.began)))
        }
        RunLoop.main.add(t, forMode: .common); timer = t
    }
    func stop() { timer?.invalidate(); timer = nil; path = [] }

    /// What would be found if they stopped now, without the picture. Not asked again while an app
    /// is still answering, or when the mouse is where it was.
    func peek(_ then: @escaping (Seen?) -> Void) {
        guard !busy else { return }
        busy = true
        let p = path, host = host, last = last
        peeking.async {
            let shape = Pointer.shape(p), same = shape != nil && shape == last?.0
            let seen = same ? last?.1 : Pointer.look(p, host, picture: false)
            DispatchQueue.main.async { [self] in busy = false; if let shape { self.last = (shape, seen) }; then(seen) }
        }
    }

    /// The key is up. What was pointed at is looked at now, before it changes, and off this thread.
    func end() -> Look {
        let p = path, host = host
        stop()
        let look = Look()
        DispatchQueue.global(qos: .userInitiated).async { look.found = Pointer.look(p, host, picture: true); look.done.signal() }
        return look
    }
    /// An answer that is on its way.
    final class Look {
        fileprivate let done = DispatchSemaphore(value: 0)
        fileprivate var found: Seen?
        /// Not for the main thread.
        func wait(_ seconds: Double) -> Seen? {
            guard done.wait(timeout: .now() + seconds) == .success else { return nil }
            // For whoever asks next.
            done.signal()
            return found
        }
    }

    // MARK: the shape of it

    enum Shape: Equatable { case circled(CGRect), rested([CGPoint]) }

    private static func box(_ p: ArraySlice<Spot>) -> CGRect {
        var r = CGRect(origin: p.first!.at, size: .zero)
        for s in p { r = r.union(CGRect(origin: s.at, size: .zero)) }
        return r
    }

    /// The last circle in it, or else the places where the mouse stayed for a moment.
    static func shape(_ all: [Spot]) -> Shape? {
        guard let last = all.last else { return nil }
        // Only where it moved, or a mouse that lies still counts for a lot of nothing.
        var p: [Spot] = []
        for s in all where p.last.map({ hypot($0.at.x - s.at.x, $0.at.y - s.at.y) >= 3 }) ?? true { p.append(s) }
        // Every time round, by when it was over.
        var rounds: [(end: Double, box: CGRect)] = []
        // Every third place is close enough, and a long talk has thousands.
        for i in stride(from: 0, to: p.count, by: 3) {
            var long = 0.0, r = CGRect(origin: p[i].at, size: .zero)
            for j in (i + 1)..<max(i + 1, p.count) {
                long += hypot(p[j].at.x - p[j - 1].at.x, p[j].at.y - p[j - 1].at.y)
                r = r.union(CGRect(origin: p[j].at, size: .zero))
                if p[j].time - p[i].time > 6 { break }
                let size = hypot(r.width, r.height), gap = hypot(p[j].at.x - p[i].at.x, p[j].at.y - p[i].at.y)
                // Back where it began, with room inside. There and back along a line has none.
                guard min(r.width, r.height) >= 24, size >= 50, gap < size * 0.25, long > size * 1.9 else { continue }
                if abs(Pointer.area(p[i...j])) > r.width * r.height * 0.45 { rounds.append((p[j].time, r)) }
                break
            }
        }
        // Many go round the same thing more than once, and never in quite the same place. All of
        // those are one circle, and it is the last of them that is meant.
        if var one = rounds.last?.box {
            for (_, r) in rounds.dropLast().reversed() {
                let both = one.intersection(r)
                guard !both.isNull, both.width * both.height > 0.5 * min(one.width * one.height, r.width * r.height) else { break }
                one = one.union(r)
            }
            return .circled(one)
        }
        var stays: [CGPoint] = [], from = all[0]
        for (i, s) in all.enumerated() {
            let left = hypot(s.at.x - from.at.x, s.at.y - from.at.y) > 14
            if left || i == all.count - 1 {
                if s.time - from.time >= 0.5, stays.last.map({ hypot($0.x - from.at.x, $0.y - from.at.y) > 14 }) ?? true { stays.append(from.at) }
                if left { from = s }
            }
        }
        return .rested(stays.isEmpty ? [last.at] : Array(stays.suffix(4)))
    }
    private static func area(_ p: ArraySlice<Spot>) -> Double {
        var sum = 0.0, before = p.last!.at
        for s in p { sum += before.x * s.at.y - s.at.x * before.y; before = s.at }
        return sum / 2
    }

    // MARK: what is there

    static func look(_ p: [Spot], _ host: Set<pid_t>, picture wanted: Bool) -> Seen? {
        guard let shape = shape(p) else { return nil }
        let at: CGPoint
        switch shape { case .circled(let r): at = CGPoint(x: r.midX, y: r.midY); case .rested(let all): at = all.last! }
        let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
        func frame(_ w: [String: Any]) -> CGRect { (w[kCGWindowBounds as String] as! CFDictionary?).flatMap { CGRect(dictionaryRepresentation: $0) } ?? .zero }
        guard let w = all.first(where: { ($0[kCGWindowLayer as String] as? Int) == 0 && ($0[kCGWindowAlpha as String] as? Double ?? 1) > 0 && frame($0).contains(at) }),
              let pid = w[kCGWindowOwnerPID as String] as? pid_t, let id = w[kCGWindowNumber as String] as? UInt32 else { return nil }
        let app = NSRunningApplication(processIdentifier: pid), name = app?.localizedName ?? w[kCGWindowOwnerName as String] as? String ?? ""
        guard !secret(app?.bundleIdentifier ?? "", name) else { return nil }
        if host.contains(pid) { return nil }

        let root = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(root, 0.25)
        var out = Seen(app: name, icon: app?.icon)
        switch shape {
        case .rested(let spots):
            // Only the places in this window, one after the other.
            let texts = spots.filter(frame(w).contains).compactMap { under($0, root) }
            guard !texts.isEmpty else { return nil }
            out.words = distinct(texts)
        case .circled(let r):
            var page = Page(region: r)
            page.read(root, pid, at)
            guard !page.secret else { return nil }
            out.circled = true; out.words = distinct(page.words)
            if wanted, page.whole, let jpeg = picture(id, frame(w), r, p) { out.jpeg = jpeg; out.picture = NSImage(data: jpeg) }
            // Before the picture is taken there is the circle to speak of.
            if page.words.isEmpty, out.jpeg == nil, wanted || !page.whole { return nil }
        }
        return out
    }

    private static func secret(_ bundle: String, _ name: String) -> Bool {
        let b = bundle.lowercased()
        return ["com.apple.passwords", "com.apple.keychainaccess", "1password", "bitwarden", "lastpass", "dashlane", "keepass", "enpass", "nordpass", "protonpass", "proton.pass"].contains { b.contains($0) } || name == "Passwords"
    }
    private static func distinct(_ all: [String]) -> [String] {
        var seen = Set<String>(), left = words
        return all.filter { s in guard left > 0, seen.insert(s).inserted else { return false }; left -= s.count; return true }
    }

    /// The words of the smallest thing at this place, or of what it is in.
    private static func under(_ p: CGPoint, _ root: AXUIElement) -> String? {
        var hit: AXUIElement?
        guard AXUIElementCopyElementAtPosition(root, Float(p.x), Float(p.y), &hit) == .success, var e = hit else { return nil }
        for _ in 0..<4 {
            let n = Node(e)
            if n.secure || n.role == "AXWindow" { return nil }
            // What is as large as this is not what somebody points at.
            if let f = n.frame, f.height > 400 { return nil }
            if let s = n.said { return s }
            var up: CFTypeRef?
            guard AXUIElementCopyAttributeValue(e, "AXParent" as CFString, &up) == .success, let up, CFGetTypeID(up) == AXUIElementGetTypeID() else { return nil }
            e = up as! AXUIElement
        }
        return nil
    }

    private struct Node {
        let role: String, secure: Bool, said: String?, frame: CGRect?, kids: [AXUIElement]
        init(_ e: AXUIElement) {
            let names = ["AXRole", "AXSubrole", "AXTitle", "AXDescription", "AXValue", "AXPosition", "AXSize", "AXChildren"] as CFArray
            var got: CFArray?
            AXUIElementCopyMultipleAttributeValues(e, names, [], &got)
            let v = got as? [CFTypeRef] ?? []
            func text(_ i: Int) -> String { i < v.count ? (v[i] as? String ?? "").split(whereSeparator: \.isWhitespace).joined(separator: " ") : "" }
            role = text(0); secure = role == "AXSecureTextField" || text(1) == "AXSecureTextField"
            let own = secure ? "" : [text(4), text(2), text(3)].first { !$0.isEmpty } ?? ""
            said = own.isEmpty ? nil : own.count > 200 ? own.prefix(200) + "..." : own
            var p = CGPoint.zero, s = CGSize.zero
            if v.count == 8, CFGetTypeID(v[5]) == AXValueGetTypeID(), CFGetTypeID(v[6]) == AXValueGetTypeID(), AXValueGetValue(v[5] as! AXValue, .cgPoint, &p), AXValueGetValue(v[6] as! AXValue, .cgSize, &s) { frame = CGRect(origin: p, size: s) } else { frame = nil }
            kids = v.count == 8 ? v[7] as? [AXUIElement] ?? [] : []
        }
    }

    /// Everything in a region of a window.
    private struct Page {
        let region: CGRect
        var words: [String] = [], secret = false
        /// All of it was gone through. A page that says nothing about itself was not.
        var whole = false
        init(region: CGRect) { self.region = region }

        mutating func read(_ root: AXUIElement, _ pid: pid_t, _ at: CGPoint) {
            // Chromium says what is in a page only to somebody who asked for it.
            for name in ["AXManualAccessibility", "AXEnhancedUserInterface"] where AXUIElementSetAttributeValue(root, name as CFString, kCFBooleanTrue) == .success { break }
            for _ in 0..<4 {
                walk(root, at)
                if whole || secret { return }
                usleep(120_000)
            }
        }
        private mutating func walk(_ root: AXUIElement, _ at: CGPoint) {
            words = []; whole = false
            var hit: AXUIElement?, top: CFTypeRef?
            guard AXUIElementCopyElementAtPosition(root, Float(at.x), Float(at.y), &hit) == .success, let hit else { return }
            // Where there is nothing it is the window itself, which is in no other.
            if Node(hit).role == "AXWindow" { top = hit } else { AXUIElementCopyAttributeValue(hit, "AXWindow" as CFString, &top) }
            guard let top, CFGetTypeID(top) == AXUIElementGetTypeID() else { return }
            var stack = [top as! AXUIElement], n = 0, silent = false
            let end = Date().addingTimeInterval(0.6)
            while let e = stack.popLast() {
                n += 1
                if n > 4000 || Date() > end { return }
                let node = Node(e)
                // A box around nothing still has things in it on some pages.
                if let f = node.frame, f.width > 0, f.height > 0, !f.intersects(region) { continue }
                if node.secure { secret = true; words = []; return }
                if node.role == "AXWebArea", node.kids.isEmpty { silent = true }
                if node.role != "AXWindow", let said = node.said, let f = node.frame, region.insetBy(dx: -4, dy: -4).contains(CGPoint(x: f.midX, y: f.midY)) { words.append(said) }
                stack.append(contentsOf: node.kids.reversed())
            }
            whole = !silent
        }
    }

    // MARK: the picture

    /// The part of the window that was circled, with the circle on it. Only where macOS lets this
    /// take pictures already: nobody is asked for that in the middle of a sentence.
    private static func picture(_ id: UInt32, _ window: CGRect, _ region: CGRect, _ path: [Spot]) -> Data? {
        guard CGPreflightScreenCaptureAccess() else { return nil }
        let part = region.insetBy(dx: -28, dy: -28).intersection(window), scale = min(2, widest / max(part.width, part.height))
        guard part.width > 1, part.height > 1 else { return nil }
        let done = DispatchSemaphore(value: 0)
        var got: CGImage?
        Task.detached {
            defer { done.signal() }
            guard let w = try? await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true).windows.first(where: { $0.windowID == id }) else { return }
            let c = SCStreamConfiguration()
            c.width = Int(part.width * scale); c.height = Int(part.height * scale)
            c.sourceRect = part.offsetBy(dx: -window.minX, dy: -window.minY); c.showsCursor = false; c.ignoreShadowsSingleWindow = true
            got = try? await SCScreenshotManager.captureImage(contentFilter: SCContentFilter(desktopIndependentWindow: w), configuration: c)
        }
        guard done.wait(timeout: .now() + 1.2) == .success, let got,
              let c = CGContext(data: nil, width: got.width, height: got.height, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue) else { return nil }
        c.draw(got, in: CGRect(x: 0, y: 0, width: got.width, height: got.height))
        c.setStrokeColor(CGColor(srgbRed: 0.23, green: 0.61, blue: 1, alpha: 0.9)); c.setLineWidth(3 * scale); c.setLineCap(.round); c.setLineJoin(.round)
        let line = path.map(\.at).filter(region.insetBy(dx: -1, dy: -1).contains).map { CGPoint(x: ($0.x - part.minX) * scale, y: CGFloat(got.height) - ($0.y - part.minY) * scale) }
        c.addLines(between: line); c.strokePath()
        return c.makeImage().flatMap { NSBitmapImageRep(cgImage: $0).representation(using: .jpeg, properties: [.compressionFactor: 0.75]) }
    }

    /// Every process this one was started by.
    private static func above(_ pid: pid_t) -> Set<pid_t> {
        var at = pid, out = Set<pid_t>()
        while at > 1, out.insert(at).inserted {
            var info = proc_bsdinfo()
            guard proc_pidinfo(at, PROC_PIDTBSDINFO, 0, &info, Int32(MemoryLayout<proc_bsdinfo>.size)) > 0 else { break }
            at = pid_t(info.pbi_ppid)
        }
        return out
    }
}
