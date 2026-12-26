// Reads the words in a picture. A program of its own, because macOS prepares its text model once
// for every program that asks and takes most of a minute over it. The helper changes with every
// version of CuaCode, and this hardly ever does. `build.sh` runs it once with --prepare.
//
// On stdin a line "width height" and then that many gray bytes. On stdout one line of JSON for
// each, [["words", x, y], ...] with places from 0 to 1 from the top left, and first of all "ready".
import CoreGraphics
import Foundation
import Vision

func read(_ image: CGImage) -> [[Any]] {
    let ask = VNRecognizeTextRequest()
    ask.recognitionLevel = .accurate; ask.usesLanguageCorrection = false; ask.automaticallyDetectsLanguage = true
    // On the processor: a tenth of a second there, and the neural engine's own preparation takes longer still.
    for (stage, devices) in (try? ask.supportedComputeStageDevices) ?? [:] {
        for d in devices { if case .cpu = d { ask.setComputeDevice(d, for: stage) } }
    }
    try? VNImageRequestHandler(cgImage: image).perform([ask])
    return (ask.results ?? []).prefix(200).compactMap { seen in
        guard let text = seen.topCandidates(1).first, text.confidence > 0.25 else { return nil }
        return [text.string, seen.boundingBox.midX, 1 - seen.boundingBox.midY]
    }
}
func gray(_ bytes: Data, _ w: Int, _ h: Int) -> CGImage? {
    CGDataProvider(data: bytes as CFData).flatMap {
        CGImage(width: w, height: h, bitsPerComponent: 8, bitsPerPixel: 8, bytesPerRow: w, space: CGColorSpaceCreateDeviceGray(), bitmapInfo: [], provider: $0, decode: nil, shouldInterpolate: false, intent: .defaultIntent)
    }
}
func say(_ o: Any) { FileHandle.standardOutput.write((try! JSONSerialization.data(withJSONObject: o, options: .fragmentsAllowed)) + Data("\n".utf8)) }

// A picture with something like a word in it, so that every part of the model is made ready.
var test = Data(repeating: 255, count: 240 * 60)
for x in 0..<8 { for y in 15..<45 { for dx in 0..<5 { test[y * 240 + 20 + x * 22 + dx] = 0; if y == 15 || y == 30 { for k in 0..<14 { test[y * 240 + 20 + x * 22 + k] = 0 } } } } }
_ = read(gray(test, 240, 60)!)
if CommandLine.arguments.contains("--prepare") { exit(0) }
say("ready")
while let line = readLine(strippingNewline: true) {
    let size = line.split(separator: " ").compactMap { Int($0) }
    guard size.count == 2, size[0] > 0, size[1] > 0 else { exit(1) }
    var bytes = Data(), left = size[0] * size[1], part = [UInt8](repeating: 0, count: 1 << 16)
    while left > 0 {
        // The same buffer that readLine reads ahead into.
        let n = fread(&part, 1, min(left, part.count), stdin)
        if n == 0 { exit(0) }
        bytes.append(part, count: n); left -= n
    }
    say(gray(bytes, size[0], size[1]).map(read) ?? [])
}
