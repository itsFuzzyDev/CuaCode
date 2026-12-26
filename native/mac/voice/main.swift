// Talking to CuaCode. Hold the right option key, say something and let go: the words come up in a
// pill while they are said and go to the chat a moment later. A tap on the key in that moment puts
// them in the message box instead. Recognized on this Mac by macOS, never kept, and the microphone
// is on only while the key is down.
//
// A chat starts it with --chat <its pid> --state <its state directory>, reads one JSON object a
// line, and ends it by closing its stdin. `rust/clovi` is what does.
import AppKit
import AVFoundation
import Speech

/// Something for the chat that started this.
func tell(_ event: String, _ more: [String: Any] = [:]) {
    guard let d = try? JSONSerialization.data(withJSONObject: more.merging(["event": event]) { a, _ in a }) else { return }
    FileHandle.standardOutput.write(d + Data("\n".utf8))
}
func option(_ name: String) -> String? { CommandLine.arguments.firstIndex(of: name).flatMap { $0 + 1 < CommandLine.arguments.count ? CommandLine.arguments[$0 + 1] : nil } }

let basic = ["CuaCode", "clovi", "cmux", "iTerm", "Firefox", "Safari", "Rust", "Swift", "Python", "GitHub"] + NSWorkspace.shared.runningApplications.filter { $0.activationPolicy == .regular }.compactMap(\.localizedName)
/// Names from the chat: its project and the files in it.
var names: [String] = []
let locale = Locale(identifier: "en-US")

/// One engine listening to one thing being said.
final class Ear {
    let name: String
    private var feed: AsyncStream<AnalyzerInput>.Continuation?, format: AVAudioFormat?, convert: AVAudioConverter?
    private var analyzer: SpeechAnalyzer?, reading: Task<Void, Never>?, done = "", tail = "", first: Date?
    private let lock = NSLock(), dictates: Bool, heard: (String) -> Void
    var text: String { lock.lock(); defer { lock.unlock() }; return (done + tail).trimmingCharacters(in: .whitespacesAndNewlines) }
    var firstWords: Date? { lock.lock(); defer { lock.unlock() }; return first }

    init(dictates: Bool, heard: @escaping (String) -> Void) { self.dictates = dictates; self.heard = heard; name = dictates ? "dictation" : "transcriber" }

    static func module(_ dictates: Bool) -> any SpeechModule {
        dictates ? DictationTranscriber(locale: locale, preset: .progressiveShortDictation)
            : SpeechTranscriber(locale: locale, transcriptionOptions: [], reportingOptions: [.volatileResults, .fastResults], attributeOptions: [])
    }

    private func take(_ s: String, final: Bool) {
        lock.lock()
        if final { done += s; tail = "" } else { tail = s }
        if first == nil, !s.isEmpty { first = Date() }
        lock.unlock()
        heard(text)
    }

    /// Sound can be given to it before this is through. It waits in line.
    func begin(_ format: AVAudioFormat) async throws {
        let module = Ear.module(dictates), analyzer = SpeechAnalyzer(modules: [module])
        let context = AnalysisContext(); context.contextualStrings[.general] = basic + names
        try await analyzer.setContext(context)
        self.analyzer = analyzer
        reading = Task { [weak self] in
            if let m = module as? DictationTranscriber { do { for try await r in m.results { self?.take(String(r.text.characters), final: r.isFinal) } } catch {} }
            if let m = module as? SpeechTranscriber { do { for try await r in m.results { self?.take(String(r.text.characters), final: r.isFinal) } } catch {} }
        }
        try await analyzer.prepareToAnalyze(in: format)
        try await analyzer.start(inputSequence: stream)
    }
    private var stream: AsyncStream<AnalyzerInput> = AsyncStream { $0.finish() }
    func open(from: AVAudioFormat, to: AVAudioFormat) {
        (stream, feed) = AsyncStream<AnalyzerInput>.makeStream()
        format = to; convert = AVAudioConverter(from: from, to: to)
    }

    func hear(_ b: AVAudioPCMBuffer) {
        guard let format, let convert, let out = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(Double(b.frameLength) * format.sampleRate / b.format.sampleRate) + 64) else { return }
        var given = false
        convert.convert(to: out, error: nil) { _, s in
            if given { s.pointee = .noDataNow; return nil }
            given = true; s.pointee = .haveData; return b
        }
        if out.frameLength > 0 { feed?.yield(AnalyzerInput(buffer: out)) }
    }

    func end() async -> String {
        feed?.finish()
        try? await analyzer?.finalizeAndFinishThroughEndOfInput()
        await reading?.value
        return text
    }
    func drop() async { feed?.finish(); await analyzer?.cancelAndFinishNow(); reading?.cancel() }
}

/// The pill, in the look of the one that says an app is being used.
final class VoicePill {
    private let panel: NSPanel, face = NSView(), words = NSTextField(labelWithString: ""), bars = (0..<5).map { _ in CALayer() }
    private var gone = 0
    init() {
        panel = NSPanel(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        panel.isOpaque = false; panel.backgroundColor = .clear; panel.level = .statusBar; panel.hasShadow = true; panel.ignoresMouseEvents = true
        panel.hidesOnDeactivate = false; panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
        face.wantsLayer = true; face.layer!.backgroundColor = NSColor(white: 0.08, alpha: 0.97).cgColor
        face.layer!.cornerRadius = 19; face.layer!.cornerCurve = .continuous
        words.font = .systemFont(ofSize: 14, weight: .medium); words.maximumNumberOfLines = 4; words.lineBreakMode = .byWordWrapping; words.cell!.wraps = true
        for b in bars { b.backgroundColor = CGColor(srgbRed: 0.23, green: 0.61, blue: 1, alpha: 1); b.cornerRadius = 1.5; face.layer!.addSublayer(b) }
        face.addSubview(words); panel.contentView = face
    }
    func show(_ text: String, quiet: Bool = false) {
        gone += 1
        guard let screen = NSScreen.main?.visibleFrame else { return }
        words.stringValue = text; words.textColor = quiet ? NSColor(white: 1, alpha: 0.6) : .white
        let fit = words.sizeThatFits(NSSize(width: 520, height: 400)), w = min(520, max(120, fit.width.rounded(.up))) + 66, h = max(38, fit.height.rounded(.up) + 20)
        panel.setFrame(NSRect(x: (screen.midX - w / 2).rounded(), y: screen.maxY - 8 - h - under(screen), width: w, height: h), display: true)
        words.frame = NSRect(x: 48, y: ((h - fit.height) / 2).rounded(), width: w - 66, height: fit.height.rounded(.up))
        level(0)
        // It can be fading out from the last time, and would stay as faint as it was by then.
        NSAnimationContext.runAnimationGroup { $0.duration = 0; panel.animator().alphaValue = 1 }
        panel.alphaValue = 1; panel.orderFrontRegardless()
    }
    /// The other pill has the same place while an app is being used. This one goes below it.
    private func under(_ screen: NSRect) -> CGFloat {
        let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
        let top = CGDisplayBounds(CGMainDisplayID()).height - screen.maxY
        for w in all where (w[kCGWindowOwnerName as String] as? String)?.hasPrefix("cuacode-mac") == true && (w[kCGWindowLayer as String] as? Int ?? 0) > 0 {
            guard let d = w[kCGWindowBounds as String] as! CFDictionary?, let b = CGRect(dictionaryRepresentation: d) else { continue }
            if b.width < 700, b.minY < top + 40 { return b.maxY - top }
        }
        return 0
    }
    func level(_ v: Float) {
        CATransaction.begin(); CATransaction.setAnimationDuration(0.08)
        for (i, b) in bars.enumerated() {
            let tall = 4 + CGFloat(min(1, v * 9)) * 16 * [0.55, 0.85, 1, 0.8, 0.5][i]
            b.frame = CGRect(x: 16 + CGFloat(i) * 5, y: (face.bounds.height - tall) / 2, width: 3, height: tall)
        }
        CATransaction.commit()
    }
    func hide(after s: Double) {
        gone += 1; let mine = gone
        DispatchQueue.main.asyncAfter(deadline: .now() + s) { [self] in
            guard gone == mine else { return }
            NSAnimationContext.runAnimationGroup({ $0.duration = 0.2; panel.animator().alphaValue = 0 }, completionHandler: { [self] in if gone == mine { panel.orderOut(nil) } })
        }
    }
}

final class Talk {
    private let pill = VoicePill(), engine = AVAudioEngine(), chat = option("--chat").flatMap { pid_t($0) }, state = option("--state")
    private var ear: Ear?, format: AVAudioFormat?, began = Date(), on = false, starting: Task<Void, Error>?
    /// What was said and has not gone to the chat yet.
    private var waiting: String?, turn = 0, letGo = 0, lock: Int32 = -1

    func ready() async throws {
        let m = Ear.module(true)
        if let r = try await AssetInventory.assetInstallationRequest(supporting: [m]) { try await r.downloadAndInstall() }
        format = await SpeechAnalyzer.bestAvailableAudioFormat(compatibleWith: [m])
        if format == nil { throw NSError(domain: "voice", code: 1, userInfo: [NSLocalizedDescriptionKey: "This Mac has no speech model for English."]) }
        // The first one takes a moment longer, and that should not be while somebody talks.
        let first = Ear(dictates: true) { _ in }
        first.open(from: format!, to: format!)
        try await first.begin(format!); await first.drop()
    }

    /// Whether what is said is for this chat: the one last used, as long as it is there.
    private var ours: Bool {
        guard let chat, let state, let text = try? String(contentsOfFile: state + "/voice-chat", encoding: .utf8), let last = pid_t(text.trimmingCharacters(in: .whitespacesAndNewlines)) else { return true }
        return last == chat || kill(last, 0) != 0
    }
    /// Only one of several listens, also when none of them is the one last used.
    private func take() -> Bool {
        guard let state else { return true }
        lock = Darwin.open(state + "/voice-lock", O_CREAT | O_RDWR | O_CLOEXEC, 0o600)
        if lock >= 0, flock(lock, LOCK_EX | LOCK_NB) != 0 { close(lock); lock = -1; return false }
        return true
    }
    private func give() { if lock >= 0 { close(lock); lock = -1 } }

    private func open(_ from: AVAudioFormat) {
        began = Date()
        let e = Ear(dictates: true) { [weak self] text in DispatchQueue.main.async {
            guard let self, self.on, !text.isEmpty else { return }
            self.pill.show(text); tell("words", ["text": text])
        } }
        e.open(from: from, to: format!); ear = e
        starting = Task { [format] in try await e.begin(format!) }
        pill.show("Listening", quiet: true); tell("listening")
    }
    private func heard(_ b: AVAudioPCMBuffer, _ e: Ear?) {
        e?.hear(b)
        guard let p = b.floatChannelData?[0], b.frameLength > 0 else { return }
        var sum: Float = 0
        for i in 0..<Int(b.frameLength) { sum += p[i] * p[i] }
        let loud = (sum / Float(b.frameLength)).squareRoot()
        DispatchQueue.main.async { [self] in if on { pill.level(loud) } }
    }

    func down() {
        // Down again before the last of it was in: it is one thing being said.
        letGo += 1
        guard !on, format != nil, ours, take() else { return }
        let input = engine.inputNode, f = input.outputFormat(forBus: 0)
        guard f.sampleRate > 0, f.channelCount > 0 else { give(); pill.show("No microphone", quiet: true); pill.hide(after: 2); return }
        on = true; open(f)
        input.installTap(onBus: 0, bufferSize: 1024, format: f) { [weak self, ear] b, _ in self?.heard(b, ear) }
        engine.prepare()
        do { try engine.start() } catch {
            on = false; input.removeTap(onBus: 0); give(); drop()
            // What was said before this has to go somewhere.
            if waiting != nil { pass(send: false) }
            pill.show("The microphone did not start", quiet: true); pill.hide(after: 2)
        }
    }
    /// From the chat, about what became of it.
    func show(_ text: String) {
        guard !on, waiting == nil else { return }
        pill.show(text, quiet: true); pill.hide(after: 2.4)
    }
    func up() {
        guard on else { return }
        // The last sound is still on its way out of the microphone.
        letGo += 1; let mine = letGo
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.12) { [self] in
            guard on, letGo == mine else { return }
            on = false
            engine.inputNode.removeTap(onBus: 0); engine.stop(); give()
            finish(Date().timeIntervalSince(began) - 0.12)
        }
    }
    private func drop() {
        let e = ear, s = starting
        Task { _ = try? await s?.value; await e?.drop() }
        tell("dropped")
    }

    private func finish(_ held: Double) {
        guard let e = ear, let s = starting else { return }
        // A tap: what is waiting goes in the message box, and otherwise it was for something else.
        if held < 0.3 {
            drop()
            if waiting != nil { pass(send: false) } else { pill.hide(after: 0) }
            return
        }
        // Somebody who goes on talking within that moment is saying one thing.
        let before = waiting; waiting = nil
        turn += 1; let mine = turn
        Task {
            var text = ""
            do { try await s.value; text = await e.end() } catch { text = "" }
            text = [before ?? "", text].filter { !$0.isEmpty }.joined(separator: " ")
            await MainActor.run { [text] in
                guard !text.isEmpty else { tell("dropped"); if turn == mine, !on { pill.show("Didn't catch that", quiet: true); pill.hide(after: 1.4) }; return }
                guard turn == mine, !on else { tell("said", ["text": text, "send": true]); return }
                waiting = text; pill.show(text)
                // Nobody takes back a yes or a stop.
                let short = text.split(separator: " ").count <= 3
                DispatchQueue.main.asyncAfter(deadline: .now() + (short ? 0 : 1.2)) { [self] in if turn == mine, waiting != nil, !on { pass(send: true) } }
            }
        }
    }
    private func pass(send: Bool) {
        guard let text = waiting else { return }
        waiting = nil
        tell("said", ["text": text, "send": send])
        pill.show(send ? text : "In the message box", quiet: true); pill.hide(after: 0.9)
    }

    /// The same with a recording in place of the microphone, for a test without anybody there.
    func play(_ path: String) async throws {
        let file = try AVAudioFile(forReading: URL(fileURLWithPath: path)), n = AVAudioFrameCount(file.processingFormat.sampleRate / 20)
        await MainActor.run { on = true; open(file.processingFormat) }
        while file.framePosition < file.length {
            guard let b = AVAudioPCMBuffer(pcmFormat: file.processingFormat, frameCapacity: n) else { break }
            try file.read(into: b, frameCount: n); heard(b, ear)
            try await Task.sleep(nanoseconds: 50_000_000)
        }
        await MainActor.run { on = false; finish(9) }
        try await Task.sleep(nanoseconds: 2_600_000_000)
    }
}

setbuf(stdout, nil)
signal(SIGPIPE, SIG_DFL)
let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let talk = Talk()
Task {
    func fail(_ say: String) -> Never { tell("error", ["say": say]); exit(1) }
    do { try await talk.ready() } catch { fail(error.localizedDescription) }
    if let i = CommandLine.arguments.firstIndex(of: "--play") {
        for f in CommandLine.arguments[(i + 1)...] { do { try await talk.play(f) } catch { fail(error.localizedDescription) } }
        exit(0)
    }
    let who = "the terminal this chat is in"
    guard await AVCaptureDevice.requestAccess(for: .audio) else { fail("macOS does not let \(who) use the microphone. Allow it in System Settings > Privacy & Security > Microphone, then turn voice on again.") }
    // The key is seen in other apps only with this.
    guard AXIsProcessTrusted() else { fail("macOS does not let \(who) see the key in other apps. Allow it in System Settings > Privacy & Security > Accessibility, then turn voice on again.") }
    await MainActor.run {
        let key: (NSEvent) -> Void = { e in if e.keyCode == 61 { e.modifierFlags.contains(.option) ? talk.down() : talk.up() } }
        NSEvent.addGlobalMonitorForEvents(matching: .flagsChanged, handler: key)
        NSEvent.addLocalMonitorForEvents(matching: .flagsChanged) { key($0); return $0 }
        tell("ready")
    }
}
if !CommandLine.arguments.contains("--play") {
    Thread {
        while let line = readLine() {
            guard let c = (try? JSONSerialization.jsonObject(with: Data(line.utf8))) as? [String: Any] else { continue }
            if c["op"] as? String == "show", let text = c["text"] as? String { DispatchQueue.main.async { talk.show(text) } }
            if c["op"] as? String == "names" { let all = c["names"] as? [String] ?? []; DispatchQueue.main.async { names = Array(all.prefix(60)) } }
        }
        exit(0)          // the chat is gone
    }.start()
}
app.run()
