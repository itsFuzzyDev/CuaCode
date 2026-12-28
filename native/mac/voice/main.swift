// Talking to CuaCode. Hold the key, say something and let go: the words come up in a
// pill while they are said and go to the chat a moment later. A tap on the key in that moment puts
// them in the message box instead. Where that is how it is set, the key is pressed once to begin
// and once more to stop, and the words can always go to the message box. Recognized on this Mac by macOS, never kept, and the microphone
// is on only while the pill says so.
//
// A chat starts it with --chat <its pid> --state <its state directory>, reads one JSON object a
// line, and ends it by closing its stdin. `rust/clovi` is what does.
//
// `Names.swift` has the names it listens for and puts right, `Pointer.swift` what the mouse was on,
// `Pill.swift` what they see and press, `Mic.swift` the microphone and `Background.swift` what else
// is playing meanwhile.
import AppKit
import AVFoundation
import Speech

/// Something for the chat that started this.
func tell(_ event: String, _ more: [String: Any] = [:]) {
    guard let d = try? JSONSerialization.data(withJSONObject: more.merging(["event": event]) { a, _ in a }) else { return }
    FileHandle.standardOutput.write(d + Data("\n".utf8))
}
func option(_ name: String) -> String? { CommandLine.arguments.firstIndex(of: name).flatMap { $0 + 1 < CommandLine.arguments.count ? CommandLine.arguments[$0 + 1] : nil } }

let basic = ["CuaCode", "clovi", "cmux", "iTerm", "Firefox", "Safari", "Rust", "Swift", "Python", "GitHub"] + NSWorkspace.shared.runningApplications.filter { $0.activationPolicy == .regular }.compactMap(\.localizedName).map { $0.filter { !$0.unicodeScalars.allSatisfy { $0.properties.generalCategory == .format } } }
let known = Names(state: option("--state"))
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
        let context = AnalysisContext(); context.contextualStrings[.general] = known.all(basic + names)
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

final class Talk {
    private let pill = VoicePill(), chat = option("--chat").flatMap { pid_t($0) }, state = option("--state"), pointer = Pointer(chat: option("--chat").flatMap { pid_t($0) })
    /// Whether what the mouse is on goes along. Only the chat says so.
    var points = false
    /// The key: its code, and what is set while it is down. The one on the other side has its own.
    static let keys: [String: (code: UInt16, flag: UInt)] = ["right option": (61, 0x40), "right command": (54, 0x10), "right control": (62, 0x2000), "fn": (63, 0x800000)]
    private var chosen = Talk.keys["right option"]!
    func choose(_ name: String?) {
        guard let k = name.flatMap({ Talk.keys[$0] }), k.code != chosen.code else { return }
        // Nobody would see the old one go up.
        if on { up() }
        chosen = k; pressed = nil
    }
    func flags(_ e: NSEvent) { e.keyCode == chosen.code ? key(e.modifierFlags.rawValue & chosen.flag != 0) : otherKey() }
    /// The key is pressed to begin and again to stop, and need not be held.
    var presses = false
    /// Words go to the chat by themselves, or else to the message box.
    var sends = true
    private var pointed: Pointer.Look?, along = true, ticking: Timer?, lastWords = Date()
    /// A press of the key that may be one for this, and not a part of another shortcut.
    private var pressed: Date?
    /// What a button asked for before all of the words were in.
    private var wish: Bool?, thrown = Set<Int>()
    /// A microphone that was forgotten is off after this long without a word.
    private static let silence = 60.0
    private var ear: Ear?, format: AVAudioFormat?, began = Date(), on = false, starting: Task<Void, Error>?
    /// The last thing said has gone where it goes, which is what a test waits for.
    private var settled = true
    /// The microphone that was chosen, or nothing for the one of the system.
    var chosenMic = ""
    let background = Background(state: option("--state"))
    /// The one that is open, the loudest it has been, and when the bars were last drawn.
    private var mic: Mic?, loudest: Float = 0, drawn = Date.distantPast
    /// One that has said nothing at all for this long does not work.
    private static let dead = 3.0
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

    init() {
        pointer.skips = { [pill] in pill.has($0) }
        pill.onCancel = { [weak self] in self?.cancel() }
        pill.onWrite = { [weak self] in self?.settle(send: false) }
        pill.onSend = { [weak self] in self?.settle(send: true) }
        pill.onAlong = { [weak self] in self?.along = $0 }
    }

    /// The key, up or down.
    func key(_ isDown: Bool) {
        guard presses else { return isDown ? down() : up() }
        if isDown { pressed = Date(); return }
        // Held it is for writing an ø or for another app's shortcut.
        if let at = pressed, Date().timeIntervalSince(at) < 0.6 { on ? up() : down() }
        pressed = nil
    }
    /// Another key with it is a shortcut of some app. Once there are words it was only a slip.
    func otherKey(typed: Bool = false) {
        pressed = nil
        if typed, !presses, on, lastWords == began { cancel(quiet: true) }
    }

    /// Three times a second while somebody talks: what goes along, for the pill.
    private func tick() {
        guard on else { return }
        if presses, Date().timeIntervalSince(lastWords) > Talk.silence { wish = false; return up() }
        let front = NSWorkspace.shared.frontmostApplication, app = front.flatMap { pointer.host.contains($0.processIdentifier) ? nil : $0 }
        guard points else { return pill.context(nil, in: app, .talking(done: presses)) }
        pointer.peek { [weak self] seen in guard let self, self.on else { return }; self.pill.context(seen, in: app, .talking(done: self.presses)) }
    }
    private func watch() {
        ticking?.invalidate()
        let t = Timer(timeInterval: 0.33, repeats: true) { [weak self] _ in self?.tick() }
        RunLoop.main.add(t, forMode: .common); ticking = t
    }

    private func cancel(quiet: Bool = false) {
        waiting = nil; pointed = nil; wish = nil
        if on {
            on = false; letGo += 1
            quit(); pointer.stop(); drop()
        } else {
            // The words may not be in yet, and are not wanted when they are.
            thrown.insert(turn); tell("dropped")
        }
        if quiet { pill.hide(after: 0) } else { pill.end("Cancelled", after: 0.8) }
    }
    /// Send it now, or put it in the message box.
    private func settle(send: Bool) {
        if waiting != nil, !on { return pass(send: send) }
        wish = send
        if on { up() }
    }

    private func open(_ from: AVAudioFormat) {
        began = Date(); lastWords = began; wish = nil; along = true; known.load(); watch()
        if points { pointer.begin() }
        let e = Ear(dictates: true) { [weak self] text in DispatchQueue.main.async {
            guard let self, self.on, !text.isEmpty else { return }
            self.lastWords = Date(); self.pill.show(text); tell("words", ["text": text])
        } }
        e.open(from: from, to: format!); ear = e
        starting = Task { [format] in try await e.begin(format!) }
        pill.begin(); tell("listening")
    }
    private func heard(_ b: AVAudioPCMBuffer, _ e: Ear?) {
        e?.hear(b)
        guard let p = b.floatChannelData?[0], b.frameLength > 0 else { return }
        var sum: Float = 0
        for i in 0..<Int(b.frameLength) { sum += p[i] * p[i] }
        let loud = (sum / Float(b.frameLength)).squareRoot()
        DispatchQueue.main.async { [self] in
            guard on else { return }
            loudest = max(loudest, loud)
            if Date().timeIntervalSince(drawn) > 0.05 { drawn = Date(); pill.level(loud) }
        }
    }
    /// Listen with the one that was chosen, for what is being said now.
    private func listen() throws {
        guard let device = Mic.named(chosenMic) else { throw NSError(domain: "voice", code: 3) }
        // Headphones that are taken off in the middle of it are not the end of it.
        mic = try Mic(device, hears: { [weak self, ear] in self?.heard($0, ear) }, lost: { [weak self] gone in
            guard let self, self.on, self.mic === gone else { return }
            gone.stop(); self.mic = nil
            do { try self.listen() } catch { self.silent("The microphone stopped") }
        })
    }
    /// The microphone is off, another chat can have it, and the rest can be heard again.
    private func quit() { mic?.stop(); mic = nil; give(); background.back() }
    /// Nothing can be heard. What was said before this has to go somewhere.
    private func silent(_ why: String) {
        on = false; letGo += 1; ticking?.invalidate(); quit(); pointer.stop(); drop()
        if waiting != nil { pass(send: false) }
        pill.end(why, after: 2.4)
    }

    func down() {
        // Down again before the last of it was in: it is one thing being said.
        letGo += 1
        guard !on, format != nil, ours, take() else { return }
        guard Mic.named(chosenMic) != nil else { give(); pill.end("No microphone", after: 2); return }
        on = true; loudest = 0; open(Mic.format)
        do { try listen() } catch { return silent("The microphone did not start") }
        background.quiet()
        let mine = letGo
        DispatchQueue.main.asyncAfter(deadline: .now() + Talk.dead) { [self] in
            if on, letGo == mine, loudest == 0 { silent("No sound from \(mic?.name ?? "the microphone")") }
        }
    }
    /// From the chat, about what became of it.
    func show(_ text: String) {
        guard !on, waiting == nil else { return }
        pill.end(text, after: 2.4)
    }
    func up() {
        guard on else { return }
        // The last sound is still on its way out of the microphone.
        letGo += 1; let mine = letGo
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.12) { [self] in
            guard on, letGo == mine else { return }
            on = false
            quit()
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
        ticking?.invalidate()
        // A tap: what is waiting goes in the message box, and otherwise it was for something else.
        if held < 0.3 {
            pointer.stop(); drop()
            if waiting != nil { pass(send: false) } else { pill.hide(after: 0) }
            return
        }
        // Somebody who goes on talking within that moment is saying one thing.
        let before = waiting; waiting = nil
        pointed = points ? pointer.end() : nil
        turn += 1; let mine = turn
        if let look = pointed {
            let front = NSWorkspace.shared.frontmostApplication, app = front.flatMap { pointer.host.contains($0.processIdentifier) ? nil : $0 }
            DispatchQueue.global(qos: .userInitiated).async {
                let seen = look.wait(1.5)
                DispatchQueue.main.async { [self] in if turn == mine, !on, waiting != nil { pill.context(seen, in: app, .waiting) } }
            }
        }
        Task {
            var text = ""
            do { try await s.value; text = await e.end() } catch { text = "" }
            await MainActor.run { [heard = text] in
                if thrown.remove(mine) != nil { return }
                // What was spelled is learned from the words as they came.
                let new = known.learn(heard)
                let text = [before ?? "", known.fix(heard, basic + names)].filter { !$0.isEmpty }.joined(separator: " ")
                if !new.isEmpty { tell("learned", ["names": new]) }
                guard !text.isEmpty else { settled = true; tell("dropped"); if turn == mine, !on { pill.end(loudest == 0 ? "No sound from the microphone" : "Didn't catch that", after: 1.4) }; return }
                guard turn == mine, !on else { tell("said", ["text": text, "send": sends]); return }
                waiting = text
                let asked = wish; wish = nil
                // Nobody takes back a yes or a stop.
                if let way = asked ?? (sends ? text.split(separator: " ").count <= 3 ? true : nil : false) { return pass(send: way) }
                pill.show(text); pill.stage(.waiting)
                leave(mine, 1.2, NSEvent.mouseLocation)
            }
        }
    }
    /// Send it in a moment, unless somebody has gone to the pill to do something about it. A mouse
    /// that was there all along has not.
    private func leave(_ mine: Int, _ after: Double, _ was: NSPoint) {
        DispatchQueue.main.asyncAfter(deadline: .now() + after) { [self] in
            guard turn == mine, waiting != nil, !on else { return }
            let at = NSEvent.mouseLocation
            if at != was, pill.has(CGPoint(x: at.x, y: CGDisplayBounds(CGMainDisplayID()).height - at.y)) { return leave(mine, 0.4, was) }
            pass(send: true)
        }
    }
    private func pass(send: Bool) {
        guard let text = waiting else { return }
        waiting = nil
        // It was looked at since the key went up, so there is hardly ever anything to wait for.
        // What goes in the message box is sent later or never, and nothing of the screen with it.
        let look = send && points && along ? pointed : nil
        pointed = nil
        if let look {
            DispatchQueue.global(qos: .userInitiated).async {
                let seen = look.wait(1.5)
                DispatchQueue.main.async {
                    if let seen { tell("pointed", ["at": seen.told]) }
                    tell("said", ["text": text, "send": send]); self.settled = true
                }
            }
        } else { tell("said", ["text": text, "send": send]); settled = true }
        pill.end(send ? text : "In the message box", after: 0.9)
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
        await MainActor.run { on = false; settled = false; finish(9) }
        // A busy Mac can take a while over the last words.
        for _ in 0..<100 { try await Task.sleep(nanoseconds: 100_000_000); if await MainActor.run(body: { settled }) { break } }
        try await Task.sleep(nanoseconds: 200_000_000)
    }
}

setbuf(stdout, nil)
signal(SIGPIPE, SIG_DFL)
let app = NSApplication.shared
app.setActivationPolicy(.accessory)
// For a test without a microphone or a mouse: what is made of these words, and of this path.
if let said = option("--fix") {
    let new = known.learn(said)
    tell("fixed", ["text": known.fix(said, basic), "learned": new]); exit(0)
}
if let path = option("--shape") {
    let p = ((try? JSONSerialization.jsonObject(with: Data(path.utf8))) as? [[Double]] ?? []).map { Spot(at: CGPoint(x: $0[0], y: $0[1]), time: $0[2]) }
    switch Pointer.shape(p) {
    case .circled(let r): tell("circled", ["box": [r.minX, r.minY, r.width, r.height]])
    case .rested(let all): tell("rested", ["at": all.map { [$0.x, $0.y] }])
    case nil: tell("nothing")
    }
    exit(0)
}
let talk = Talk()
if let state = option("--state") {
    DispatchQueue.global(qos: .utility).async {
        let found = Names.inChats(state)
        DispatchQueue.main.async { known.take(found) }
    }
}
Task {
    func fail(_ say: String) -> Never { tell("error", ["say": say]); exit(1) }
    /// Say what macOS has to allow. Somebody who just turned this on gets the page for it too.
    func need(_ page: String, _ say: String) -> Never {
        if CommandLine.arguments.contains("--asked"), let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?" + page) { NSWorkspace.shared.open(url) }
        fail(say)
    }
    if let i = CommandLine.arguments.firstIndex(of: "--play") {
        do { try await talk.ready() } catch { fail(error.localizedDescription) }
        for f in CommandLine.arguments[(i + 1)...] { do { try await talk.play(f) } catch { fail(error.localizedDescription) } }
        exit(0)
    }
    let who = "the terminal this chat is in"
    // Both before the speech model, which can take a minute to arrive. A no they give right here
    // is an answer, and the page is only for one from before.
    let before = AVCaptureDevice.authorizationStatus(for: .audio)
    if await !AVCaptureDevice.requestAccess(for: .audio) {
        let say = "macOS does not let \(who) use the microphone. Allow it in System Settings > Privacy & Security > Microphone, then turn voice on again."
        if before == .notDetermined { fail(say) } else { need("Privacy_Microphone", say) }
    }
    // The key is seen in other apps only with this.
    guard AXIsProcessTrusted() else {
        // Asked for, the terminal is in the list there, to be turned on.
        if CommandLine.arguments.contains("--asked") { _ = AXIsProcessTrustedWithOptions([kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary); try? await Task.sleep(nanoseconds: 500_000_000) }
        need("Privacy_Accessibility", "macOS does not let \(who) see the key in other apps. Allow it in System Settings > Privacy & Security > Accessibility, then turn voice on again.")
    }
    do { try await talk.ready() } catch { fail(error.localizedDescription) }
    await MainActor.run {
        let key: (NSEvent) -> Void = { talk.flags($0) }
        NSEvent.addGlobalMonitorForEvents(matching: .flagsChanged, handler: key)
        NSEvent.addLocalMonitorForEvents(matching: .flagsChanged) { key($0); return $0 }
        NSEvent.addGlobalMonitorForEvents(matching: [.keyDown, .leftMouseDown, .rightMouseDown]) { talk.otherKey(typed: $0.type == .keyDown) }
        Mic.watch { tell("mics", ["all": $0, "system": $1]) }
        tell("ready")
    }
}
if !CommandLine.arguments.contains("--play") {
    Thread {
        while let line = readLine() {
            guard let c = (try? JSONSerialization.jsonObject(with: Data(line.utf8))) as? [String: Any] else { continue }
            if c["op"] as? String == "show", let text = c["text"] as? String { DispatchQueue.main.async { talk.show(text) } }
            if c["op"] as? String == "names" { let all = c["names"] as? [String] ?? []; DispatchQueue.main.async { names = Array(all.prefix(60)) } }
            if c["op"] as? String == "set" {
                DispatchQueue.main.async { talk.choose(c["key"] as? String); talk.presses = c["press"] as? Bool == true; talk.sends = c["send"] as? Bool != false; talk.points = c["point"] as? Bool == true
                    talk.chosenMic = c["mic"] as? String ?? ""; talk.background.way = (c["background"] as? String).flatMap(Background.Way.init) ?? .play }
            }
        }
        // The chat is gone.
        DispatchQueue.main.async { talk.background.leave(); exit(0) }
    }.start()
}
app.run()
