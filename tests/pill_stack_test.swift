// The pill column: equal gaps, oldest first, and a registry that forgets dead helpers.
import CoreGraphics
import Darwin
import Foundation

@main
struct PillStackTests {
    static func check(_ ok: Bool, _ what: String, _ detail: @autoclosure () -> Any = "") {
        guard ok else {
            FileHandle.standardError.write(Data("FAIL \(what): \(detail())\n".utf8))
            exit(1)
        }
        print("ok   \(what)")
    }

    static func main() {
        let view = CGRect(x: 0, y: 0, width: 1440, height: 875)
        let middle = PillSpot(pid: 101, since: 20, width: 320, height: 38)
        let oldest = PillSpot(pid: 102, since: 10, width: 300, height: 66)
        let newest = PillSpot(pid: 103, since: 30, width: 260, height: 38)
        let input = [newest, middle, oldest]
        let spots = PillStack.frames(for: input, in: view)
        let first = spots[oldest.pid]!, second = spots[middle.pid]!, third = spots[newest.pid]!

        check(first.maxY == view.maxY - 8, "oldest pill sits below the menu bar", first)
        check(second.maxY == first.minY - PillStack.gap, "second pill has one gap below the first", second)
        check(third.maxY == second.minY - PillStack.gap, "third pill has one gap below the second", third)
        check([first, second, third].allSatisfy { abs($0.midX - view.midX) <= 0.5 }, "every row is centred on the same line")
        check(first.width == 300 && first.height == 66 && third.width == 260 && third.height == 38, "each row keeps its own size")
        check(!first.intersects(second) && !second.intersects(third), "rows do not touch")
        check(spots == PillStack.frames(for: input.reversed(), in: view), "the order they were read in does not matter")

        let sameTime = [PillSpot(pid: 22, since: 5, width: 200, height: 38), PillSpot(pid: 21, since: 5, width: 200, height: 38)]
        let tied = PillStack.frames(for: sameTime, in: view)
        check(tied[21]!.minY > tied[22]!.minY, "a tie is broken by pid so it never flips")
        check(PillStack.frames(for: [], in: view).isEmpty, "no pills is an empty column")
        check(PillStack.watcher([oldest, middle, newest]) == nil, "nobody is watching when nobody pressed Watch")
        let firstWatch = PillSpot(pid: 101, since: 1, width: 300, height: 200, watching: 10)
        let laterWatch = PillSpot(pid: 102, since: 2, width: 300, height: 38, watching: 20)
        check(PillStack.watcher([firstWatch, middle, laterWatch]) == 102, "the latest press of Watch owns the live view")
        check(PillStack.watcher([PillSpot(pid: 103, since: 2, width: 300, height: 38, watching: 10), firstWatch]) == 103, "an exact tie goes to the higher pid")

        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("pill-stack-check-\(getpid())", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let stack = PillStack(directory: dir)
        let sleeper = Process()
        sleeper.executableURL = URL(fileURLWithPath: "/bin/sleep")
        sleeper.arguments = ["5"]
        try! sleeper.run()
        defer { if sleeper.isRunning { sleeper.terminate() }; sleeper.waitUntilExit() }
        let mine = PillSpot(pid: getpid(), since: 20, width: 320, height: 38)
        let other = PillSpot(pid: sleeper.processIdentifier, since: 10, width: 300, height: 66)
        stack.write(mine)
        stack.write(other)
        check(stack.spots().sorted { $0.pid < $1.pid } == [mine, other].sorted { $0.pid < $1.pid }, "two helpers see each other's sizes")
        let grown = PillSpot(pid: mine.pid, since: mine.since, width: 360, height: 341)
        stack.write(grown)
        stack.remove(pid: other.pid)
        check(stack.spots() == [grown], "a resize replaces the old size and a gone pill is removed")
        let claimed = PillSpot(pid: mine.pid, since: mine.since, width: 360, height: 341, watching: 123.5)
        stack.write(claimed)
        check(stack.spots() == [claimed], "watching state survives the trip between helpers")

        var argv: [UnsafeMutablePointer<CChar>?] = [strdup("/usr/bin/true"), nil]
        var zombie: pid_t = 0
        check(posix_spawn(&zombie, "/usr/bin/true", nil, nil, argv, environ) == 0, "a short-lived helper starts")
        usleep(250_000)
        let exited = PillSpot(pid: zombie, since: 1, width: 280, height: 38)
        stack.write(exited)
        check(kill(zombie, 0) == 0, "the exited helper is still a pid before it is reaped")
        check(!stack.spots().contains { $0.pid == zombie }, "an exited helper that has not been reaped is not a pill on screen")
        var exitStatus: Int32 = 0
        waitpid(zombie, &exitStatus, 0)

        let finished = Process()
        finished.executableURL = URL(fileURLWithPath: "/usr/bin/true")
        try! finished.run()
        finished.waitUntilExit()
        let dead = PillSpot(pid: finished.processIdentifier, since: 1, width: 280, height: 38)
        stack.write(dead)
        check(!stack.spots().contains { $0.pid == dead.pid }, "a pill whose helper died is not in the column")
        check(!FileManager.default.fileExists(atPath: dir.appendingPathComponent("\(dead.pid).json").path), "its file is cleaned up")

        let leaving = Process()
        leaving.executableURL = URL(fileURLWithPath: "/bin/sleep")
        leaving.arguments = ["0.3"]
        try! leaving.run()
        let gone = PillSpot(pid: leaving.processIdentifier, since: 1, width: 280, height: 38)
        stack.write(gone)
        check(stack.spots().contains { $0.pid == gone.pid }, "a live helper stays in the column")
        leaving.waitUntilExit()
        check(!stack.spots().contains { $0.pid == gone.pid }, "a helper that exits after posting is cleaned up too")
        print("all pill stack checks passed")
    }
}
