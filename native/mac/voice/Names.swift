// The names speech recognition does not know, and putting them back where it wrote down something
// that sounds like one.
//
// They come from the chats on this Mac and from what somebody spelled out loud. The spelled ones
// are in `voice-names.txt` in the state directory, one a line, and can be written there by hand:
//
//     Tydo = tidy, tied
//
// is a name and the words it was heard as. None of them leaves this Mac but in what is said.
import AppKit

final class Names {
    /// The name, and the ordinary words it was heard as.
    private(set) var spelled: [(name: String, heard: [String])] = []
    private(set) var chats: [String] = []
    private let file: URL?
    /// What the recognizer takes before it stops minding any of them.
    static let most = 100

    init(state: String?) {
        file = state.map { URL(fileURLWithPath: $0).appendingPathComponent("voice-names.txt") }
        load()
    }

    /// Read each time somebody talks, so that a line added by hand counts at once.
    func load() {
        guard let file, let text = try? String(contentsOf: file, encoding: .utf8) else { return }
        spelled = text.split(separator: "\n").compactMap { line in
            let parts = line.split(separator: "=", maxSplits: 1).map { $0.trimmingCharacters(in: .whitespaces) }
            guard let name = parts.first, !name.isEmpty, !name.hasPrefix("#") else { return nil }
            return (name, parts.count < 2 ? [] : parts[1].split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces).lowercased() }.filter { !$0.isEmpty })
        }
    }

    /// What to listen for, the surest first.
    func all(_ more: [String]) -> [String] {
        var seen = Set<String>()
        return Array((spelled.map(\.name) + chats + more).filter { seen.insert($0.lowercased()).inserted }.prefix(Names.most))
    }

    // MARK: from the chats

    /// Names in the newest chats that no dictionary has, and what was spoken in them that has a
    /// word in capitals. Slow enough to be asked off the main thread.
    static func inChats(_ state: String, newest: Int = 200) -> (names: [String], spoken: [String]) {
        let root = URL(fileURLWithPath: state).appendingPathComponent("sessions"), fm = FileManager.default
        let dated = ((try? fm.contentsOfDirectory(at: root, includingPropertiesForKeys: nil)) ?? []).compactMap { d -> (URL, Date)? in
            let f = d.appendingPathComponent("messages.jsonl")
            return ((try? f.resourceValues(forKeys: [.contentModificationDateKey]))?.contentModificationDate).map { (f, $0) }
        }
        let word = try! NSRegularExpression(pattern: "(?<![\\w./@\\\\-])[A-Z][A-Za-z]{3,19}(?![\\w/@'’-]|\\.\\w)"), code = try! NSRegularExpression(pattern: "(?s)```.*?```|`[^`]*`|https?://\\S+")
        var count: [String: Int] = [:], order: [String: Int] = [:], spoken: [String] = []
        for (f, _) in dated.sorted(by: { $0.1 > $1.1 }).prefix(newest) {
            autoreleasepool {
                guard let data = try? Data(contentsOf: f, options: .mappedIfSafe), data.count < 20_000_000 else { return }
                var here = Set<String>()
                for line in data.split(separator: 10) where line.prefix(20).range(of: Data("\"user\"".utf8)) != nil || line.prefix(24).range(of: Data("\"assistant\"".utf8)) != nil {
                    // What was spoken has the very mistakes in it that this is for.
                    guard let r = (try? JSONSerialization.jsonObject(with: line)) as? [String: Any], r["note"] == nil,
                          var s = (r["text"] ?? r["content"]) as? String, s.utf16.count < 40_000 else { continue }
                    if r["voice"] != nil { if s.range(of: "[A-Z]{4}", options: .regularExpression) != nil { spoken.append(s) }; continue }
                    s = code.stringByReplacingMatches(in: s, range: NSRange(s.startIndex..., in: s), withTemplate: " ")
                    for m in word.matches(in: s, range: NSRange(s.startIndex..., in: s)) { here.insert(String(s[Range(m.range, in: s)!])) }
                }
                for w in here { count[w, default: 0] += 1; if order[w] == nil { order[w] = order.count } }
            }
        }
        // All capitals is mostly shouting, and the letters of a short name are heard well enough.
        let odd = count.filter { $0.key != $0.key.uppercased() && !real($0.key) }
        return (odd.sorted { ($0.value, order[$1.key]!) > ($1.value, order[$0.key]!) }.prefix(50).map(\.key), spoken.reversed())
    }

    /// What the chats have. The first time there is no file yet, and what was spelled in them is learned.
    func take(_ found: (names: [String], spoken: [String])) {
        chats = found.names
        if let file, !FileManager.default.fileExists(atPath: file.path) { for s in found.spoken { _ = learn(s) } }
    }

    // MARK: spelled out loud

    /// Keep what was spelled in this: it comes as capitals, `with tidy TYDO`. Gives what is new.
    func learn(_ said: String) -> [String] {
        let words = Names.words(said)
        var new: [String] = []
        for (i, w) in words.enumerated() where w.count > 3 && w.count < 16 && w == w.uppercased() && w.allSatisfy(\.isLetter) && !Names.real(w.lowercased()) {
            // The word it was heard as is close by.
            let near = words[max(0, i - 8)..<min(words.count, i + 5)].filter { $0.count > 3 && $0 != $0.uppercased() && Names.far($0, w) <= 0.34 }
            guard let first = near.first else { continue }
            let known = spelled.firstIndex { $0.name.lowercased() == w.lowercased() }
            let heard = near.map { $0.lowercased() }.filter { $0 != w.lowercased() }
            if let known { spelled[known].heard = Array(Set(spelled[known].heard + heard)).sorted() } else {
                let name = first.lowercased() == w.lowercased() ? first : w.capitalized
                spelled.append((chats.first { $0.lowercased() == w.lowercased() } ?? name, Array(Set(heard)).sorted()))
                new.append(spelled.last!.name)
            }
            save()
        }
        return new
    }
    private func save() {
        guard let file else { return }
        // Notes somebody wrote in it stay.
        let notes = ((try? String(contentsOf: file, encoding: .utf8)) ?? "").split(separator: "\n").filter { $0.hasPrefix("#") }.map(String.init)
        let lines = notes + spelled.map { $0.heard.isEmpty ? $0.name : "\($0.name) = \($0.heard.joined(separator: ", "))" }
        try? Data((lines.joined(separator: "\n") + "\n").utf8).write(to: file, options: .atomic)
        try? FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: file.path)
    }

    // MARK: putting them back

    /// Words that a name follows more often than anything else does.
    private static let before: Set<String> = ["from", "with", "to", "for", "find", "message", "tell", "ask", "call", "text", "and", "by"]

    private static let small: Set<String> = ["a", "an", "the", "i", "my", "me", "it", "is", "in", "on", "to", "of", "and", "or", "go", "for", "at", "up", "so", "do", "we", "you", "he", "she", "with", "from", "not", "no", "yes", "see"]

    /// The same words with the names in them that were meant. An ordinary word stays what it is,
    /// unless it was heard for a name before and stands where a name would.
    func fix(_ said: String, _ more: [String] = []) -> String {
        var parts = said.split(separator: " ", omittingEmptySubsequences: false).map(String.init)
        let known = all(more).filter { $0.count > 3 && $0.allSatisfy(\.isLetter) }, own = Set(known.map { $0.lowercased() })
        // One that is only from a chat has to be nearer, unless it is long.
        let sure = Set((spelled.map(\.name) + more).map { $0.lowercased() })
        var i = 0
        while i < parts.count {
            var best: (Double, Int, String)?
            for n in 1...3 where i + n <= parts.count {
                let some = parts[i..<(i + n)].map(Names.bare)
                // A name does not go on over a comma or the end of a sentence.
                if some.contains("") || parts[i..<(i + n - 1)].contains(where: { $0.last?.isPunctuation == true }) { break }
                if n == 1, let name = known.first(where: { $0.lowercased() == some[0].lowercased() }) {
                    // Heard right, and written `C-Mux`.
                    if !Names.real(some[0]) { best = (0, 1, name) }
                    break
                }
                if some.contains(where: { own.contains($0.lowercased()) }) { break }
                // Spelled out it is what they mean, and a small word at an end is one of its own.
                if some.contains(where: { $0.count > 3 && $0 == $0.uppercased() }) { break }
                if n > 1, Names.small.contains(some[0].lowercased()) || Names.small.contains(some[n - 1].lowercased()) { continue }
                let joined = some.joined(), odd = some.contains { !Names.real($0) }
                for name in known where abs(name.count - joined.count) <= 3 {
                    let d = Names.far(joined, name)
                    let limit = odd ? (!sure.contains(name.lowercased()) && name.count < 8 ? 0.2 : n == 1 ? 0.3 : 0.26) : n > 1 && (name.count > 4 || some.contains { $0.count == 1 && !["a", "i"].contains($0.lowercased()) }) ? 0.17 : -1
                    if d <= limit, d < best?.0 ?? 1 { best = (d, n, name) }
                }
            }
            if let (_, n, name) = best { parts.replaceSubrange(i..<(i + n), with: [Names.put(name, for: parts[i], parts[i + n - 1])]) }
            i += 1
        }
        for (name, heard) in spelled where !heard.isEmpty {
            let at = parts.indices.filter { heard.contains(Names.bare(parts[$0]).lowercased()) }
            // One of them that can only be the name says what the others are too.
            let meant = at.contains { i in
                guard i > 0, Names.before.contains(Names.bare(parts[i - 1]).lowercased()) else { return false }
                return parts[i].last?.isPunctuation == true || i + 1 == parts.count || !Names.describes(parts, i)
            }
            if meant { for i in at { parts[i] = Names.put(name, for: parts[i], parts[i]) } }
        }
        return parts.joined(separator: " ")
    }

    /// Whether what follows is a thing, which an ordinary word in front of it would be about.
    private static func describes(_ parts: [String], _ i: Int) -> Bool {
        let next = bare(parts[i + 1]).lowercased()
        return !["when", "and", "that", "if", "about", "into", "in", "on", "to", "for", "from", "a", "the", "he", "she", "they", "i", "who", "is", "was", "at", "or", "not", "please", "with", "then", "how", "what", "saying"].contains(next)
    }
    private static func put(_ name: String, for first: String, _ last: String) -> String {
        first.prefix { $0.isPunctuation } + name + (last.lowercased().hasSuffix("'s") || last.lowercased().hasSuffix("’s") ? "'s" : String(last.reversed().prefix { $0.isPunctuation }.reversed()))
    }
    private static func words(_ s: String) -> [String] { s.split(separator: " ").map { bare(String($0)) }.filter { !$0.isEmpty } }
    private static func bare(_ s: String) -> String {
        // An app can have a mark in its name that nobody sees, as WhatsApp does.
        var t = s.filter { !$0.unicodeScalars.allSatisfy { $0.properties.generalCategory == .format } }.trimmingCharacters(in: .punctuationCharacters)
        for end in ["'s", "’s"] where t.lowercased().hasSuffix(end) { t = String(t.dropLast(2)) }
        return t.replacingOccurrences(of: "-", with: "")
    }

    /// How differently two words sound, from 0. What is easily heard for the other counts half.
    static func far(_ a: String, _ b: String) -> Double {
        let a = sound(a), b = sound(b)
        guard !a.isEmpty, !b.isEmpty else { return 1 }
        var row = (0...b.count).map(Double.init)
        for i in 1...a.count {
            var last = row[0]; row[0] = Double(i)
            for j in 1...b.count {
                let swap = last + cost(a[i - 1], b[j - 1])
                last = row[j]
                row[j] = min(swap, row[j] + drop(a[i - 1]), row[j - 1] + drop(b[j - 1]))
            }
        }
        return row[b.count] / Double(max(a.count, b.count))
    }
    private static let alike: [Set<Character>] = [["a", "e", "i", "o", "u"], ["g", "j"], ["k", "g"], ["s", "z"], ["b", "p"], ["t", "d"], ["f", "v"], ["m", "n"], ["l", "r"]]
    private static func cost(_ a: Character, _ b: Character) -> Double { a == b ? 0 : alike.contains { $0.contains(a) && $0.contains(b) } ? 0.5 : 1 }
    private static func drop(_ c: Character) -> Double { "aeiouh".contains(c) ? 0.5 : 1 }
    private static func sound(_ s: String) -> [Character] {
        var t = s.lowercased().folding(options: .diacriticInsensitive, locale: nil)
        for (a, b) in [("ough", "o"), ("augh", "a"), ("igh", "i"), ("ph", "f"), ("ck", "k"), ("x", "ks"), ("q", "k"), ("ce", "se"), ("ci", "si"), ("c", "k"), ("ee", "i"), ("ea", "i"), ("oo", "u"), ("aw", "o"), ("y", "i"), ("w", "u")] { t = t.replacingOccurrences(of: a, with: b) }
        var out: [Character] = []
        for c in t where c.isLetter && out.last != c { out.append(c) }
        return out
    }

    private static var checked: [String: Bool] = [:]
    private static let checking = NSLock()
    /// Whether a dictionary has it.
    static func real(_ w: String) -> Bool {
        checking.lock(); defer { checking.unlock() }
        if let known = checked[w] { return known }
        // It lets anything pass that is all capitals.
        let plain = w.count > 1 && w == w.uppercased() ? w.capitalized : w
        let r = NSSpellChecker.shared.checkSpelling(of: plain, startingAt: 0, language: "en", wrap: false, inSpellDocumentWithTag: 0, wordCount: nil)
        checked[w] = r.length == 0
        return r.length == 0
    }
}
