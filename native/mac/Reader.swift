// The words in a picture: from the careful reader in `read/`, or while that is not ready from the
// quick one that needs no preparing.
import CoreGraphics
import Foundation
import Vision

final class Reader {
    static let shared = Reader()
    typealias Word = (text: String, x: Double, y: Double)
    private let lock = NSLock(), answers = DispatchSemaphore(value: 0)
    private var process: Process?, into: FileHandle?, ready = false, answer: Data?

    /// Started with the helper, so that it is there by the time somebody asks.
    func start() {
        let here = URL(fileURLWithPath: CommandLine.arguments[0]).deletingLastPathComponent()
        let all = (try? FileManager.default.contentsOfDirectory(at: here, includingPropertiesForKeys: [.contentModificationDateKey])) ?? []
        func age(_ u: URL) -> Date { (try? u.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? .distantPast }
        guard let tool = all.filter({ $0.lastPathComponent.hasPrefix("cuacode-read-") }).max(by: { age($0) < age($1) }) else { return }
        let p = Process(), i = Pipe(), o = Pipe()
        p.executableURL = tool; p.standardInput = i; p.standardOutput = o; p.standardError = FileHandle.nullDevice
        guard (try? p.run()) != nil else { return }
        lock.lock(); process = p; into = i.fileHandleForWriting; ready = false; lock.unlock()
        Thread.detachNewThread { [self] in
            var rest = Data()
            while true {
                let got = o.fileHandleForReading.availableData
                if got.isEmpty { break }
                rest.append(got)
                while let end = rest.firstIndex(of: 10) {
                    let line = rest[rest.startIndex..<end]; rest = Data(rest[(end + 1)...])
                    lock.lock()
                    if !ready { ready = true; lock.unlock() } else { answer = Data(line); lock.unlock(); answers.signal() }
                }
            }
            lock.lock(); if process === p { process = nil; into = nil; ready = false }; lock.unlock()
        }
    }

    func words(_ image: CGImage) -> [Word] { careful(image) ?? quick(image) }

    private func careful(_ image: CGImage) -> [Word]? {
        lock.lock(); let to = ready ? into : nil, p = process; lock.unlock()
        guard let to, let c = CGContext(data: nil, width: image.width, height: image.height, bitsPerComponent: 8, bytesPerRow: image.width, space: CGColorSpaceCreateDeviceGray(), bitmapInfo: 0) else { return nil }
        c.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
        let bytes = Data("\(image.width) \(image.height)\n".utf8) + Data(bytes: c.data!, count: image.width * image.height)
        while answers.wait(timeout: .now()) == .success {}
        guard (try? to.write(contentsOf: bytes)) != nil, answers.wait(timeout: .now() + 3) == .success else {
            // Stuck, or gone. Its answer would come at the wrong time, so there is a new one for the next.
            lock.lock(); ready = false; process = nil; into = nil; lock.unlock()
            p?.terminate(); start()
            return nil
        }
        lock.lock(); let line = answer; lock.unlock()
        guard let all = line.flatMap({ try? JSONSerialization.jsonObject(with: $0) }) as? [[Any]] else { return nil }
        return all.compactMap { w in w.count == 3 ? (w[0] as? String).flatMap { t in (w[1] as? Double).flatMap { x in (w[2] as? Double).map { (t, x, $0) } } } : nil }
    }

    private func quick(_ image: CGImage) -> [Word] {
        let done = DispatchSemaphore(value: 0), ask = VNRecognizeTextRequest()
        ask.recognitionLevel = .fast; ask.usesLanguageCorrection = false
        Thread.detachNewThread { try? VNImageRequestHandler(cgImage: image).perform([ask]); done.signal() }
        guard done.wait(timeout: .now() + 2) == .success else { return [] }
        return (ask.results ?? []).prefix(200).compactMap { s in
            s.topCandidates(1).first.flatMap { $0.confidence > 0.25 ? ($0.string, s.boundingBox.midX, 1 - s.boundingBox.midY) : nil }
        }
    }
}
