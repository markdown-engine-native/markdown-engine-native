import Foundation

/// The editing scenarios `tests/editing/*.cases` as the demo apps' runners read them (macOS and iOS;
/// the format is the one `mdcore::testkit` reads).
enum CaseFile {
    enum Key {
        case enter, shiftEnter, tab, shiftTab, backspace, delete, wordBackspace
        case left(Bool), right(Bool), up(Bool), down(Bool), home(Bool), end(Bool)
        case wordLeft(Bool), wordRight(Bool), docStart(Bool), docEnd(Bool)
        case marked(String), commit(String), paste(String), undo, redo, selectAll, tableOp(Int), fold(Bool)
        case char(Character)
    }

    struct Case {
        var title = "", options: [String: String] = [:], before = "", after = "", keys: [Key] = [], line = 0
    }

    // MARK: Parsing (same rules as mdcore::testkit)

    static func unescape(_ s: String) -> String {
        var out = "", it = s.makeIterator()
        while let c = it.next() {
            if c == "\\", let n = it.next() { out.append(n == "n" ? "\n" : n == "t" ? "\t" : n) } else { out.append(c) }
        }
        return out
    }

    static func parseKeys(_ s: String) throws -> [Key] {
        var keys: [Key] = []
        let chars = Array(s)
        var i = 0
        while i < chars.count {
            let c = chars[i]
            if c == "\\", i + 1 < chars.count {
                let n = chars[i + 1]
                keys.append(.char(n == "n" ? "\n" : n == "t" ? "\t" : n))
                i += 2
                continue
            }
            guard c == "<" else { keys.append(.char(c)); i += 1; continue }
            var j = i + 1, raw = ""
            while j < chars.count, chars[j] != ">" {
                if chars[j] == "\\", j + 1 < chars.count { raw.append(chars[j]); raw.append(chars[j + 1]); j += 2; continue }
                raw.append(chars[j]); j += 1
            }
            guard j < chars.count else { throw NSError(domain: "cases", code: 1, userInfo: [NSLocalizedDescriptionKey: "unterminated <\(raw)"]) }
            i = j + 1
            let parts = raw.split(separator: ":", maxSplits: 1, omittingEmptySubsequences: false).map(String.init)
            let name = parts[0], arg = parts.count > 1 ? unescape(parts[1]) : nil
            let shift = name.hasPrefix("S-")
            let base = shift ? String(name.dropFirst(2)) : name
            switch (base, arg) {
            case ("Enter", nil): keys.append(shift ? .shiftEnter : .enter)
            case ("Tab", nil): keys.append(shift ? .shiftTab : .tab)
            case ("BS", nil): keys.append(.backspace)
            case ("Del", nil): keys.append(.delete)
            case ("M-BS", nil): keys.append(.wordBackspace)
            case ("Left", nil): keys.append(.left(shift))
            case ("Right", nil): keys.append(.right(shift))
            case ("Up", nil): keys.append(.up(shift))
            case ("Down", nil): keys.append(.down(shift))
            case ("Home", nil): keys.append(.home(shift))
            case ("End", nil): keys.append(.end(shift))
            case ("M-Left", nil): keys.append(.wordLeft(shift))
            case ("M-Right", nil): keys.append(.wordRight(shift))
            case ("DocStart", nil): keys.append(.docStart(shift))
            case ("DocEnd", nil): keys.append(.docEnd(shift))
            case ("Marked", let a?): keys.append(.marked(a))
            case ("Commit", let a?): keys.append(.commit(a))
            case ("Paste", let a?): keys.append(.paste(a))
            case ("Undo", nil): keys.append(.undo)
            case ("Redo", nil): keys.append(.redo)
            case ("SelectAll", nil): keys.append(.selectAll)
            case ("TableOp", let a?): keys.append(.tableOp(Int(a.trimmingCharacters(in: .whitespaces)) ?? 0))
            case ("Fold", nil): keys.append(.fold(true))
            case ("Unfold", nil): keys.append(.fold(false))
            default: throw NSError(domain: "cases", code: 2, userInfo: [NSLocalizedDescriptionKey: "unknown key <\(raw)>"])
            }
        }
        return keys
    }

    static func isDirective(_ l: String) -> Bool {
        l.hasPrefix("===") || l == "before:" || l == "after:" || l.hasPrefix("keys:") || l.hasPrefix("ref:") || l.hasPrefix("options:")
    }

    static func blockText(_ lines: ArraySlice<String>) -> String {
        var lines = Array(lines)
        while lines.last == "" { lines.removeLast() }
        let newline = lines.last == "⏎"
        if newline { lines.removeLast() }
        return lines.joined(separator: "\n") + (newline ? "\n" : "")
    }

    static func parse(_ src: String) throws -> [Case] {
        let lines = src.components(separatedBy: "\n")
        var cases: [Case] = []
        var i = 0
        while i < lines.count {
            guard lines[i].hasPrefix("===") else { i += 1; continue }
            var c = Case()
            c.line = i + 1
            c.title = lines[i].drop(while: { $0 == "=" }).trimmingCharacters(in: .whitespaces)
            i += 1
            while i < lines.count, !lines[i].hasPrefix("===") {
                let l = lines[i]
                if l.hasPrefix("options:") {
                    for kv in l.dropFirst(8).split(separator: " ") {
                        let p = kv.split(separator: "=", maxSplits: 1).map(String.init)
                        c.options[p[0]] = p.count > 1 ? p[1] : "on"
                    }
                    i += 1
                } else if l.hasPrefix("keys:") {
                    c.keys = try parseKeys(String(l.dropFirst(5)).trimmingCharacters(in: .init(charactersIn: " ")))
                    i += 1
                } else if l == "before:" || l == "after:" {
                    let isBefore = l == "before:"
                    i += 1
                    let start = i
                    while i < lines.count, !isDirective(lines[i]) { i += 1 }
                    let text = blockText(lines[start..<i])
                    if isBefore { c.before = text } else { c.after = text }
                } else {
                    i += 1
                }
            }
            cases.append(c)
        }
        return cases
    }

    /// Marked text → (plain text, selection as UTF-16).
    static func split(_ s: String) -> (String, NSRange) {
        var text = ""
        var caret: Int?, a: Int?, f: Int?
        for ch in s {
            switch ch {
            case "‸": caret = text.utf16.count
            case "⟦": a = text.utf16.count
            case "⟧": f = text.utf16.count
            default: text.append(ch)
            }
        }
        if let caret { return (text, NSRange(location: caret, length: 0)) }
        if let a, let f { return (text, NSRange(location: min(a, f), length: abs(f - a))) }
        return (text, NSRange(location: text.utf16.count, length: 0))
    }

    static func marked(_ text: String, _ sel: NSRange) -> String {
        let u = Array(text.utf16)
        func str(_ r: Range<Int>) -> String { String(decoding: u[r], as: UTF16.self) }
        let lo = min(sel.location, u.count), hi = min(NSMaxRange(sel), u.count)
        if sel.length == 0 { return str(0..<lo) + "‸" + str(lo..<u.count) }
        return str(0..<lo) + "⟦" + str(lo..<hi) + "⟧" + str(hi..<u.count)
    }
}
