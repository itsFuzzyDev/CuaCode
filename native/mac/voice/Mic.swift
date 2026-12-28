// The microphone, open only while somebody talks. It is opened anew every time. One that is kept
// holds on to the sample rate of the microphone it began with, and hears nothing once headphones
// with another rate are connected.
import AVFoundation
import CoreAudio

final class Mic: NSObject, AVCaptureAudioDataOutputSampleBufferDelegate {
    /// What it hears comes in this, whichever microphone it is.
    static let format = AVAudioFormat(standardFormatWithSampleRate: 48000, channels: 1)!
    /// Starting and stopping takes a moment, and one has to be through before the next.
    private static let line = DispatchQueue(label: "voice.mic")

    static var all: [AVCaptureDevice] { AVCaptureDevice.DiscoverySession(deviceTypes: [.microphone, .external], mediaType: .audio, position: .unspecified).devices }
    static var system: AVCaptureDevice? { AVCaptureDevice.default(for: .audio) }
    /// The one that was chosen, or the one of the system where that is not connected.
    static func named(_ id: String) -> AVCaptureDevice? { all.first { $0.uniqueID == id } ?? system }

    let name: String
    private let session = AVCaptureSession(), sound = DispatchQueue(label: "voice.sound"), hears: (AVAudioPCMBuffer) -> Void

    /// `lost` is called on the main thread when it stops by itself.
    init(_ device: AVCaptureDevice, hears: @escaping (AVAudioPCMBuffer) -> Void, lost: @escaping (Mic) -> Void) throws {
        name = device.localizedName; self.hears = hears
        super.init()
        let input = try AVCaptureDeviceInput(device: device), output = AVCaptureAudioDataOutput()
        output.audioSettings = [AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: Mic.format.sampleRate, AVNumberOfChannelsKey: 1,
                                AVLinearPCMBitDepthKey: 32, AVLinearPCMIsFloatKey: true, AVLinearPCMIsNonInterleaved: true, AVLinearPCMIsBigEndianKey: false]
        guard session.canAddInput(input), session.canAddOutput(output) else { throw NSError(domain: "voice", code: 2) }
        session.addInput(input); session.addOutput(output)
        output.setSampleBufferDelegate(self, queue: sound)
        let over: (Notification) -> Void = { [weak self] _ in if let self { lost(self) } }
        watching = [NotificationCenter.default.addObserver(forName: AVCaptureSession.runtimeErrorNotification, object: session, queue: .main, using: over),
                    NotificationCenter.default.addObserver(forName: AVCaptureDevice.wasDisconnectedNotification, object: device, queue: .main, using: over)]
        Mic.line.async { [session] in session.startRunning() }
    }
    private var watching: [NSObjectProtocol] = []

    func stop() {
        watching.forEach(NotificationCenter.default.removeObserver); watching = []
        Mic.line.async { [session] in session.stopRunning() }
    }

    func captureOutput(_ output: AVCaptureOutput, didOutput s: CMSampleBuffer, from connection: AVCaptureConnection) {
        let n = s.numSamples
        guard n > 0, let b = AVAudioPCMBuffer(pcmFormat: Mic.format, frameCapacity: AVAudioFrameCount(n)) else { return }
        b.frameLength = AVAudioFrameCount(n)
        if CMSampleBufferCopyPCMDataIntoAudioBufferList(s, at: 0, frameCount: Int32(n), into: b.mutableAudioBufferList) == noErr { hears(b) }
    }

    /// Say which there are, now and whenever that changes.
    static func watch(_ say: @escaping ([[String: String]], String) -> Void) {
        var last: ([[String: String]], String)?
        let look = {
            let now = (all.map { ["id": $0.uniqueID, "name": $0.localizedName] }.sorted { $0["name"]! < $1["name"]! }, system?.localizedName ?? "")
            if last == nil || last! != now { last = now; say(now.0, now.1) }
        }
        look()
        for which in [kAudioHardwarePropertyDevices, kAudioHardwarePropertyDefaultInputDevice] {
            var at = address(which)
            // The list of them is a little later than the word that it has changed.
            AudioObjectAddPropertyListenerBlock(AudioObjectID(kAudioObjectSystemObject), &at, .main) { _, _ in DispatchQueue.main.asyncAfter(deadline: .now() + 0.5, execute: look) }
        }
    }
}
