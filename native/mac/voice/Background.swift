// What else is playing while somebody talks: left alone, muted, or paused and played again after.
import AppKit
import CoreAudio

func address(_ which: AudioObjectPropertySelector, _ scope: AudioObjectPropertyScope = kAudioObjectPropertyScopeGlobal) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress(mSelector: which, mScope: scope, mElement: kAudioObjectPropertyElementMain)
}

final class Background {
    enum Way: String { case play, mute, pause }
    var way = Way.play
    /// Where it says which output is muted, for the next helper if this one is ended meanwhile.
    private let note: URL?
    private let output: () -> AudioObjectID
    private let tell: (UInt32) -> Void
    /// Who was playing when it was paused, and whether one of them has stopped since.
    private var paused: Set<AudioObjectID> = [], stopped = false, looking: Timer?

    init(state: String?, output: @escaping () -> AudioObjectID = { Background.number(AudioObjectID(kAudioObjectSystemObject), address(kAudioHardwarePropertyDefaultOutputDevice)) ?? 0 }, tell: @escaping (UInt32) -> Void = Background.command) {
        note = state.map { URL(fileURLWithPath: $0 + "/voice-muted") }
        self.output = output; self.tell = tell
        unmute()
    }

    // ---- both ends of talking

    func quiet() {
        looking?.invalidate(); looking = nil
        // Still paused from a moment ago.
        guard paused.isEmpty else { return watch() }
        switch way {
        case .play: break
        case .mute: mute()
        case .pause:
            paused = Background.playing()
            // With nothing playing there is nothing to pause, and nothing is played after.
            guard !paused.isEmpty else { return }
            stopped = false; tell(1); watch()
        }
    }
    /// It is played again only when something did stop, which can be seen about two seconds late.
    /// What was paused by the person before all of this had stopped already, and stays paused.
    func back(within: Double = 10) {
        unmute()
        guard !paused.isEmpty else { return }
        looking?.invalidate()
        let until = Date().addingTimeInterval(within)
        look()
        if stopped { return play() }
        every { [weak self] in
            guard let self else { return }
            look()
            if stopped { play() } else if Date() > until { forget() }
        }
    }
    /// This helper is about to end.
    func leave() { unmute(); look(); if stopped { play() } }

    // ---- pausing

    private func play() { forget(); tell(0) }
    private func forget() { looking?.invalidate(); looking = nil; paused = []; stopped = false }
    private func watch() { every { [weak self] in self?.look() } }
    private func look() { if !paused.isEmpty, !paused.isSubset(of: Background.playing()) { stopped = true } }
    private func every(_ does: @escaping () -> Void) {
        looking?.invalidate()
        let t = Timer(timeInterval: 0.2, repeats: true) { _ in does() }
        RunLoop.main.add(t, forMode: .common); looking = t
    }

    /// The apps with sound going out. One that listens too is a call, which nobody wants paused.
    static func playing() -> Set<AudioObjectID> {
        var at = address(kAudioHardwarePropertyProcessObjectList), size: UInt32 = 0
        let system = AudioObjectID(kAudioObjectSystemObject)
        guard AudioObjectGetPropertyDataSize(system, &at, 0, nil, &size) == noErr, size > 0 else { return [] }
        var all = [AudioObjectID](repeating: 0, count: Int(size) / MemoryLayout<AudioObjectID>.size)
        guard AudioObjectGetPropertyData(system, &at, 0, nil, &size, &all) == noErr else { return [] }
        return Set(all.filter { number($0, address(kAudioProcessPropertyIsRunningOutput)) == 1 && number($0, address(kAudioProcessPropertyIsRunningInput)) != 1 })
    }
    /// What the play and pause keys do, but each of them only one way: 0 plays and 1 pauses.
    static func command(_ which: UInt32) {
        guard let lib = dlopen("/System/Library/PrivateFrameworks/MediaRemote.framework/MediaRemote", RTLD_NOW), let send = dlsym(lib, "MRMediaRemoteSendCommand") else { return }
        _ = unsafeBitCast(send, to: (@convention(c) (UInt32, CFDictionary?) -> Bool).self)(which, nil)
    }

    // ---- muting

    private func mute() {
        let device = output()
        // One that is muted already stays so after.
        guard device != 0, Background.number(device, Background.muted) == 0, let id = Background.id(device) else { return }
        if let note { try? id.write(to: note, atomically: true, encoding: .utf8) } else { return }
        if !set(device, 1) { unmute() }
    }
    private func unmute() {
        guard let note, let id = try? String(contentsOf: note, encoding: .utf8) else { return }
        // Headphones that are gone are for the next time, when they may be back.
        if let device = Background.device(id), set(device, 0) { try? FileManager.default.removeItem(at: note) }
    }
    private static let muted = address(kAudioDevicePropertyMute, kAudioDevicePropertyScopeOutput)
    private func set(_ device: AudioObjectID, _ on: UInt32) -> Bool {
        var at = Background.muted, on = on
        return AudioObjectSetPropertyData(device, &at, 0, nil, UInt32(MemoryLayout<UInt32>.size), &on) == noErr
    }

    // ---- asking macOS

    static func number(_ of: AudioObjectID, _ what: AudioObjectPropertyAddress) -> UInt32? {
        var at = what, size = UInt32(MemoryLayout<UInt32>.size), n: UInt32 = 0
        return AudioObjectGetPropertyData(of, &at, 0, nil, &size, &n) == noErr ? n : nil
    }
    private static func id(_ of: AudioObjectID) -> String? {
        var at = address(kAudioDevicePropertyDeviceUID), size = UInt32(MemoryLayout<CFString?>.size), s: Unmanaged<CFString>?
        return AudioObjectGetPropertyData(of, &at, 0, nil, &size, &s) == noErr ? s?.takeRetainedValue() as String? : nil
    }
    private static func device(_ id: String) -> AudioObjectID? {
        var at = address(kAudioHardwarePropertyTranslateUIDToDevice), size = UInt32(MemoryLayout<AudioObjectID>.size), device: AudioObjectID = 0
        var uid = id as CFString
        let ok = withUnsafeMutablePointer(to: &uid) { AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &at, UInt32(MemoryLayout<CFString>.size), $0, &size, &device) }
        return ok == noErr && device != 0 ? device : nil
    }
}
