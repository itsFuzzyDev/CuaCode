// The picture of the window being used, over and over: for the pill, and as a file for the
// terminal. Quick while something is being done and slow while nothing is.
import AppKit
import os

final class Live {
    static let shared = Live()
    private let queue = DispatchQueue(label: "live"), lock = NSLock()
    private var target: Target?, file: URL?, timer: DispatchSourceTimer?
    private var busyUntil = Date.distantPast, last = 0, taken = Date.distantPast
    /// Since when there has been no picture, for as long as there is none.
    private var without: Date?
    private let log = Logger(subsystem: "cuacode", category: "live")

    func use(_ t: Target, file f: String?) {
        lock.lock()
        if target?.id != t.id { last = 0 }
        target = t; file = f.map { URL(fileURLWithPath: $0) }
        lock.unlock()
        nudge()
        queue.async { [self] in
            guard timer == nil else { return }
            let s = DispatchSource.makeTimerSource(queue: queue)
            s.schedule(deadline: .now(), repeating: .milliseconds(200), leeway: .milliseconds(30))
            s.setEventHandler { [weak self] in self?.tick() }
            timer = s; s.resume()
        }
    }

    func stop() {
        lock.lock(); let f = file; target = nil; file = nil; last = 0; lock.unlock()
        queue.sync { timer?.cancel(); timer = nil }
        if let f { try? FileManager.default.removeItem(at: f) }
    }

    /// Something was just done, so the next few pictures matter.
    func nudge() { lock.lock(); busyUntil = Date().addingTimeInterval(2); lock.unlock() }

    private func tick() {
        lock.lock()
        let t = target, f = file, busy = Date() < busyUntil
        lock.unlock()
        guard let t, busy || Date().timeIntervalSince(taken) > 1 else { return }
        taken = Date()
        let size = t.frame.size
        guard size.width > 1, size.height > 1 else { return }
        let scale = min(1, 1000 / size.width)
        let image: CGImage
        do { image = try Camera.take(t.id, size: size, scale: scale) } catch {
            if without == nil { log.error("no picture: \((error as? Failure)?.say ?? "\(error)", privacy: .public)") }
            let since = without ?? taken; without = since
            // One that is missed is not worth taking the last one away for.
            let may = Permission.records
            guard Date().timeIntervalSince(since) > 2.5 || !may else { return }
            DispatchQueue.main.async { Pill.shared.blank(may ? "No picture of this window right now" : "Allow \(Permission.who) in System Settings > Privacy & Security > Screen & System Audio Recording, then open it again") }
            return
        }
        let took = Date().timeIntervalSince(taken)
        if took > 1 { log.notice("a picture took \(took, format: .fixed(precision: 1)) s") }
        if let since = without { log.notice("pictures again after \(Date().timeIntervalSince(since), format: .fixed(precision: 1)) s"); without = nil }
        guard let data = image.dataProvider?.data else { return }
        DispatchQueue.main.async { Pill.shared.feed(image) }
        guard let f else { return }
        // The same picture with the cursor in the same place is not news.
        let pose = Cursor.shared.pose()
        var h = Hasher(); h.combine(bytes: UnsafeRawBufferPointer(start: CFDataGetBytePtr(data), count: CFDataGetLength(data)))
        for v in [pose?.at.x, pose?.at.y, pose?.ripple] { h.combine(v) }
        h.combine(Style.size); h.combine(Style.color)
        let sum = h.finalize()
        guard sum != last else { return }
        last = sum
        guard let c = CGContext(data: nil, width: image.width, height: image.height, bitsPerComponent: 8, bytesPerRow: 0,
                                space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue) else { return }
        c.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
        // Larger than life: a terminal shows this a few hundred points wide.
        if let pose { Arrow.draw(in: c, tip: CGPoint(x: pose.at.x * scale, y: CGFloat(image.height) - pose.at.y * scale), k: 1.6 * Style.size, pose) }
        guard let done = c.makeImage() else { return }
        // By rename, so that a reader has the whole of the old one or the whole of the new.
        let part = f.appendingPathExtension("part")
        if (try? Camera.data(done, jpeg: 0.72).write(to: part)) != nil { rename(part.path, f.path) }
    }
}
