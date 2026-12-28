// The pills of every open chat, on one screen. Each helper writes its own size to a small
// directory in the user's temp folder, and places its pill in the column made from all of them.
import CoreGraphics
import Darwin
import Foundation

struct PillSpot: Codable, Equatable {
    let pid: Int32
    let since: Double
    let width: Double
    let height: Double
    /// When this pill last asked to show the live view. Nil means it is not watching.
    let watching: Double?

    init(pid: Int32, since: Double, width: Double, height: Double, watching: Double? = nil) {
        self.pid = pid; self.since = since; self.width = width; self.height = height; self.watching = watching
    }
}

struct PillStack {
    static let gap: CGFloat = 8
    static let shared = PillStack(directory: FileManager.default.temporaryDirectory
        .appendingPathComponent("cuacode-pills-\(getuid())", isDirectory: true))

    let directory: URL

    private func file(_ pid: Int32) -> URL { directory.appendingPathComponent("\(pid).json") }

    /// Says how big this pill is now. Other helpers read it on their next look.
    func write(_ spot: PillSpot) {
        let fm = FileManager.default
        do {
            try fm.createDirectory(at: directory, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
            try JSONEncoder().encode(spot).write(to: file(spot.pid), options: .atomic)
        } catch {}
    }

    /// The pill has gone, so its row is free at once.
    func remove(pid: Int32) {
        try? FileManager.default.removeItem(at: file(pid))
    }

    /// Every pill that is still on screen. One whose helper died is cleaned up here.
    func spots() -> [PillSpot] {
        let fm = FileManager.default
        guard let files = try? fm.contentsOfDirectory(at: directory, includingPropertiesForKeys: nil) else { return [] }
        var out: [PillSpot] = []
        for at in files where at.pathExtension == "json" {
            guard let data = try? Data(contentsOf: at), let spot = try? JSONDecoder().decode(PillSpot.self, from: data),
                  spot.pid > 0, spot.width.isFinite, spot.height.isFinite, spot.width > 0, spot.height > 0,
                  spot.width < 10_000, spot.height < 10_000 else { continue }
            if spot.pid != getpid(), !alive(spot.pid) {
                try? fm.removeItem(at: at)
                continue
            }
            out.append(spot)
        }
        return out
    }

    /// A helper that has exited but not been reaped yet is still a pid, and not a pill on screen.
    private func alive(_ pid: Int32) -> Bool {
        var path = [CChar](repeating: 0, count: 4096)
        return proc_pidpath(pid, &path, UInt32(path.count)) > 0
    }

    /// The pill that has the live view: the latest press of Watch, with pid breaking an exact tie.
    static func watcher(_ spots: [PillSpot]) -> Int32? {
        var best: (pid: Int32, at: Double)?
        for spot in spots {
            guard let at = spot.watching else { continue }
            if let was = best, was.at > at || (was.at == at && was.pid > spot.pid) { continue }
            best = (spot.pid, at)
        }
        return best?.pid
    }

    /// One centred column, oldest pill first, with the same air above and between them.
    static func frames(for spots: [PillSpot], in view: CGRect, gap: CGFloat = gap) -> [Int32: CGRect] {
        let ordered = spots.sorted {
            $0.since == $1.since ? $0.pid < $1.pid : $0.since < $1.since
        }
        var top = view.maxY - 8
        var out: [Int32: CGRect] = [:]
        for spot in ordered {
            let w = CGFloat(spot.width).rounded(.up), h = CGFloat(spot.height)
            let x = max(view.minX + 4, min((view.midX - w / 2).rounded(), view.maxX - w - 4))
            let y = top - h
            out[spot.pid] = CGRect(x: x, y: y, width: w, height: h)
            top = y - gap
        }
        return out
    }
}
