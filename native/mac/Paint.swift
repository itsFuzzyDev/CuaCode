// What a mark looks like. One description of it is used twice: as layers on the screen, and in the
// picture that the agent checks its drawing in.
import AppKit

enum Paint {
    struct Ink { var path: CGPath, stroke: CGColor?, fill: CGColor?, wide: CGFloat = 0, shadow = false, late = 0.0 }

    /// Those that the cursor can have, and two that only a drawing needs.
    static let names = ["blue", "purple", "pink", "orange", "green", "red", "yellow"]
    static func pair(_ name: String?) -> (light: CGColor, deep: CGColor) {
        switch name {
        case "red": return (CGColor(srgbRed: 1, green: 0.45, blue: 0.42, alpha: 1), CGColor(srgbRed: 0.88, green: 0.16, blue: 0.16, alpha: 1))
        case "yellow": return (CGColor(srgbRed: 1, green: 0.86, blue: 0.30, alpha: 1), CGColor(srgbRed: 0.93, green: 0.70, blue: 0.02, alpha: 1))
        default: return Style.pair(name.flatMap { names.contains($0) ? $0 : nil } ?? Style.color)
        }
    }

    static func inks(_ m: Mark, board: Bool) -> [Ink] {
        let (light, deep) = pair(m.kind == .highlight ? m.color ?? "yellow" : m.color), line = board ? light : deep
        var out: [Ink] = []
        if m.kind == .highlight, let on = m.on {
            let r = on.insetBy(dx: -3, dy: -2), c = min(5, r.width / 2, r.height / 2)
            return [Ink(path: CGPath(roundedRect: r, cornerWidth: c, cornerHeight: c, transform: nil), stroke: nil, fill: light.copy(alpha: 0.38))]
        }
        let paths = paths(m, board: board)
        // A label is white, so what is under it has to be dark enough for that.
        if m.fill || !m.label.isEmpty, let p = paths.first, m.kind != .arrow, m.kind != .underline {
            out.append(Ink(path: p, stroke: nil, fill: deep.copy(alpha: board ? (m.fill ? 0.75 : 0.28) : m.label.isEmpty ? 0.22 : 0.92)))
        }
        for (i, p) in paths.enumerated() {
            // White under the colour, so that it shows on any colour. The board is always dark.
            if !board { out.append(Ink(path: p, stroke: CGColor(gray: 1, alpha: 0.85), fill: nil, wide: 6.5, shadow: true, late: i > 0 ? 0.3 : 0)) }
            out.append(Ink(path: p, stroke: line, fill: nil, wide: board ? 2.5 : 3.5, late: i > 0 ? 0.3 : 0))
        }
        return out
    }

    private static func paths(_ m: Mark, board: Bool) -> [CGPath] {
        let p = CGMutablePath()
        switch m.kind {
        case .note, .highlight: return []
        case .box:
            guard let on = m.on else { return [] }
            // Around an element, and right where it was asked for otherwise.
            let r = m.about.isEmpty ? on : on.insetBy(dx: -6, dy: -5), c = min(9, r.width / 2, r.height / 2)
            p.addRoundedRect(in: r, cornerWidth: c, cornerHeight: c)
            return [p]
        case .underline:
            guard let on = m.on else { return [] }
            p.move(to: CGPoint(x: on.minX - 2, y: on.maxY + 4))
            p.addQuadCurve(to: CGPoint(x: on.maxX + 2, y: on.maxY + 3), control: CGPoint(x: on.midX, y: on.maxY + 4 + min(4, on.width * 0.02)))
            return [p]
        case .circle:
            guard let on = m.on else { return [] }
            let long = max(on.width, on.height) / max(1, min(on.width, on.height))
            guard long < 2.4, max(on.width, on.height) < 260 else {
                let r = on.insetBy(dx: -8, dy: -7), c = min(14, r.height / 2, r.width / 2)
                p.addRoundedRect(in: r, cornerWidth: c, cornerHeight: c)
                return [p]
            }
            // Past where it began and a little further out, as one drawn with a pen is.
            let a = max(17, on.width * 0.64 + 5), b = max(17, on.height * 0.64 + 5)
            for i in 0...72 {
                let x = Double(i) / 72, t = -2.0 + x * (2 * .pi + 0.45), k = 1 + 0.07 * x
                let q = CGPoint(x: on.midX + a * k * cos(t), y: on.midY + b * k * sin(t))
                if i == 0 { p.move(to: q) } else { p.addLine(to: q) }
            }
            return [p]
        case .arrow:
            guard m.path.count == 2 else { return [] }
            let a = m.path[0], b = m.path[1], dx = b.x - a.x, dy = b.y - a.y, far = max(1, hypot(dx, dy)), bow = board ? 0 : min(34, far * 0.16)
            let c = CGPoint(x: (a.x + b.x) / 2 - dy / far * bow, y: (a.y + b.y) / 2 + dx / far * bow)
            p.move(to: a); p.addQuadCurve(to: b, control: c)
            let turn = atan2(b.y - c.y, b.x - c.x), side = min(board ? 11 : 15, far * 0.4), head = CGMutablePath()
            head.move(to: CGPoint(x: b.x - side * cos(turn - 0.52), y: b.y - side * sin(turn - 0.52)))
            head.addLine(to: b)
            head.addLine(to: CGPoint(x: b.x - side * cos(turn + 0.52), y: b.y - side * sin(turn + 0.52)))
            return [p, head]
        case .line:
            guard m.path.count > 1 else { return [] }
            p.move(to: m.path[0])
            for i in 1..<m.path.count {
                let q = m.path[i], was = m.path[i - 1]
                guard i < m.path.count - 1 else { p.addLine(to: q); break }
                let n = m.path[i + 1]
                var turn = abs(atan2(n.y - q.y, n.x - q.x) - atan2(q.y - was.y, q.x - was.x))
                if turn > .pi { turn = 2 * .pi - turn }
                // A corner that was meant as one stays one, and the bends of a curve are smooth.
                if turn > 0.7 { p.addLine(to: q) } else { p.addQuadCurve(to: CGPoint(x: (q.x + n.x) / 2, y: (q.y + n.y) / 2), control: q) }
            }
            if let last = m.path.last, m.path.count > 3, hypot(last.x - m.path[0].x, last.y - m.path[0].y) < 3 { p.closeSubpath() }
            return [p]
        }
    }

    private static func label(_ m: Mark) -> (words: NSAttributedString, at: CGRect)? {
        guard !m.label.isEmpty, let on = m.on else { return nil }
        let middle = NSMutableParagraphStyle(); middle.alignment = .center
        let s = NSAttributedString(string: m.label, attributes: [.font: NSFont.systemFont(ofSize: 13, weight: .semibold), .foregroundColor: NSColor.white, .paragraphStyle: middle])
        let wide = max(20, on.width - 12), high = min(on.height, ceil(s.boundingRect(with: CGSize(width: wide - 5, height: 2000), options: [.usesLineFragmentOrigin, .usesFontLeading]).height))
        return (s, CGRect(x: on.midX - wide / 2, y: on.midY - high / 2, width: wide, height: high))
    }
    private static func dot(_ m: Mark) -> CGColor? { m.color == nil ? nil : pair(m.color).light }

    /// Puts it into a view, on the main thread.
    static func fill(_ v: NSView, _ m: Mark, _ of: String, _ card: CGRect, board: Bool) {
        for ink in inks(m, board: board) {
            let l = CAShapeLayer()
            l.path = ink.path; l.fillColor = ink.fill; l.strokeColor = ink.stroke; l.lineWidth = ink.wide; l.lineCap = .round; l.lineJoin = .round
            if ink.shadow { l.shadowColor = .black; l.shadowOpacity = 0.3; l.shadowRadius = 4; l.shadowOffset = CGSize(width: 0, height: 1) }
            l.setValue(ink.late, forKey: "late")
            v.layer!.addSublayer(l)
        }
        if let (words, at) = label(m) {
            let l = NSTextField(wrappingLabelWithString: ""); l.attributedStringValue = words; l.isSelectable = false; l.frame = at; l.wantsLayer = true
            v.addSubview(l)
        }
        if !m.note.isEmpty { v.addSubview(Note.view(m.note, of, card, dot: dot(m))) }
    }

    /// Drawn as a hand would, the first time it is seen, and one after another.
    static func animate(_ v: NSView, after: Double) {
        guard !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion else { return }
        for l in v.layer?.sublayers ?? [] {
            let stroke = (l as? CAShapeLayer)?.strokeColor != nil, a = CABasicAnimation(keyPath: stroke ? "strokeEnd" : "opacity")
            a.fromValue = 0; a.duration = stroke ? 0.42 : 0.25; a.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
            a.beginTime = l.convertTime(CACurrentMediaTime(), from: nil) + after + (l.value(forKey: "late") as? Double ?? 0.15); a.fillMode = .backwards
            l.add(a, forKey: "draw")
        }
    }

    /// The same in a picture. `scale` is pixels to a point, and without a picture it is on the board.
    static func picture(_ marks: [(Mark, CGRect, String, CGPoint)], over image: CGImage?, wide: Int, high: Int, scale: Double) -> CGImage? {
        guard let c = CGContext(data: nil, width: wide, height: high, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue) else { return nil }
        let all = CGRect(x: 0, y: 0, width: wide, height: high), board = image == nil
        if let image { c.draw(image, in: all) } else { c.setFillColor(Canvas.back); c.fill(all) }
        c.translateBy(x: 0, y: CGFloat(high)); c.scaleBy(x: scale, y: -scale)
        c.setLineCap(.round); c.setLineJoin(.round)
        let had = NSGraphicsContext.current; NSGraphicsContext.current = NSGraphicsContext(cgContext: c, flipped: true); defer { NSGraphicsContext.current = had }
        for (m, card, of, shift) in marks {
            c.saveGState(); c.translateBy(x: shift.x, y: shift.y)
            for ink in inks(m, board: board) {
                if let f = ink.fill { c.addPath(ink.path); c.setFillColor(f); c.fillPath() }
                if let s = ink.stroke { c.addPath(ink.path); c.setStrokeColor(s); c.setLineWidth(ink.wide); c.strokePath() }
            }
            if let (words, at) = label(m) { words.draw(with: at, options: [.usesLineFragmentOrigin, .usesFontLeading]) }
            if !m.note.isEmpty {
                c.addPath(CGPath(roundedRect: card, cornerWidth: 11, cornerHeight: 11, transform: nil)); c.setFillColor(CGColor(gray: 0.08, alpha: 0.95)); c.fillPath()
                Note.words(m.note, of, dot: dot(m)).draw(with: card.insetBy(dx: Note.air.width, dy: Note.air.height), options: [.usesLineFragmentOrigin, .usesFontLeading])
            }
            c.restoreGState()
        }
        return c.makeImage()
    }
}
