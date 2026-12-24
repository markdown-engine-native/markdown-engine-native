import AppKit
import CMarkdownEngineNative
import MarkdownEngineNative

/// Runs the editing scenarios in `tests/editing/*.cases` through the real editor view:
/// synthesized key events go through `keyDown` → input context / key bindings → `doCommand` /
/// `insertText` → engine, exactly like typing. Input-method steps call the `NSTextInputClient`
/// methods the input method would call. The format is the one `mdcore::testkit` reads.
///
///     MdDemo --cases <dir or file>
///
/// Checks after every step that the caret has a rectangle; at the end the result (text and
/// selection) and that undoing everything restores the original. Exit status 1 if any fails.
@MainActor
enum CaseRunner {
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

    // MARK: Running

    static func run(path: String) -> Int32 {
        _ = NSApplication.shared
        var files: [String] = []
        var isDir: ObjCBool = false
        if FileManager.default.fileExists(atPath: path, isDirectory: &isDir), isDir.boolValue {
            files = ((try? FileManager.default.contentsOfDirectory(atPath: path)) ?? [])
                .filter { $0.hasSuffix(".cases") }.sorted().map { (path as NSString).appendingPathComponent($0) }
        } else {
            files = [path]
        }
        var pass = 0, fail = 0
        for file in files {
            let name = (file as NSString).lastPathComponent
            guard let src = try? String(contentsOfFile: file, encoding: .utf8) else { print("✗ \(name): cannot read"); fail += 1; continue }
            do {
                for c in try parse(src) {
                    let problems = runCase(c)
                    if problems.isEmpty {
                        pass += 1
                        print("✓ \(name): \(c.title)")
                    } else {
                        fail += 1
                        print("✗ \(name): \(c.title) (line \(c.line))")
                        problems.forEach { print("  - \($0)") }
                    }
                }
            } catch {
                fail += 1
                print("✗ \(name): \(error.localizedDescription)")
            }
        }
        print("key-path scenarios: \(pass) passed, \(fail) failed")
        return fail == 0 ? 0 : 1
    }

    static func runCase(_ c: Case) -> [String] {
        var problems: [String] = []
        let (text, sel) = split(c.before)
        let (wantText, wantSel) = split(c.after)
        let engine = MDEngine(dark: false, baseSize: 15)
        engine.setEditable(true, revealMarkers: c.options["reveal"] != "off")
        engine.setAutoPair(c.options["auto_pair"] != "off")
        // `cjk=on`: the gap between CJK and Latin text (as mdcore::testkit has it).
        engine.setCJKLatinSpacing(c.options["cjk"] == "on")
        // `link_urls=collapse`: links' addresses drawn as icons (as mdcore::testkit has it).
        engine.collapseLinkURLs = c.options["link_urls"] == "collapse"
        // `long_math=10`: formulas longer than 10 characters collapsed (as mdcore::testkit has it).
        engine.hideContent = c.options["hide"] == "on"
        if let n = c.options["long_math"].flatMap(Int.init) {
            engine.longMathLength = n
            engine.collapseLongMath = true
        }
        // `cards=320`: 320 wide, wide tables as cards (as mdcore::testkit has it).
        let cards = c.options["cards"].flatMap(Int.init)
        engine.setTableCards(cards == nil ? 0 : 1)
        engine.setText(text)
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: cards ?? 700, height: 600), styleMask: [.titled], backing: .buffered, defer: false)
        let scroll = NSScrollView(frame: window.contentLayoutRect)
        let view = MarkdownEditorView(engine: engine)
        view.spellCheck = false
        // ![[note]] boxes, as mdcore::testkit has them (no note given).
        view.resolveEmbed = { _ in nil }
        // `custom=anim:80`: a custom block language measured at 80 pt (as mdcore::testkit does).
        if let v = c.options["custom"] {
            let parts = v.split(separator: ":").map(String.init)
            let host = MDCustomBlocks(engine: engine)
            host.register(parts[0], FixedHeightProvider(height: CGFloat(Double(parts.count > 1 ? parts[1] : "") ?? 60)))
            view.customBlocks = host
        }
        // `images=WxH` / `images=missing`: answer as the engine runner does (mdcore::testkit).
        if let v = c.options["images"] {
            let p = v.split(separator: "x").compactMap { Double($0) }
            view.images = MDImageLoader(engine: engine, mode: p.count == 2 ? .fixed(CGSize(width: p[0], height: p[1])) : .missing)
        }
        scroll.documentView = view
        window.contentView = scroll
        view.refresh()
        window.makeFirstResponder(view)
        // `fold=all` / `fold=N` (the Nth heading of the outline), as mdcore::testkit does.
        if let f = c.options["fold"] {
            if f == "all" {
                engine.foldAll(true)
            } else if let n = Int(f), n >= 1, n <= engine.outline().count {
                engine.folds = [engine.outline()[n - 1].position]
            }
            view.refresh()
        }
        engine.selectedRange = sel
        if engine.selectedRange != sel {
            problems.append("`before` puts the caret where it cannot be: wanted \(marked(text, sel).debugDescription), got \(marked(text, engine.selectedRange).debugDescription)")
        }

        func key(_ chars: String, _ code: UInt16, _ flags: NSEvent.ModifierFlags = []) {
            guard let ev = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0,
                                            windowNumber: window.windowNumber, context: nil, characters: chars,
                                            charactersIgnoringModifiers: chars, isARepeat: false, keyCode: code)
            else { return }
            view.keyDown(with: ev)
        }
        let arrows: NSEvent.ModifierFlags = [.numericPad, .function]
        func sh(_ s: Bool) -> NSEvent.ModifierFlags { s ? [.shift] : [] }
        let none = NSRange(location: NSNotFound, length: 0)
        for (n, k) in c.keys.enumerated() {
            switch k {
            case .enter: key("\r", 36)
            case .shiftEnter: key("\r", 36, .shift)
            case .tab: key("\t", 48)
            case .shiftTab: key("\u{19}", 48, .shift)
            case .backspace: key("\u{7f}", 51)
            case .delete: key("\u{F728}", 117, .function)
            case .wordBackspace: key("\u{7f}", 51, .option)
            case .left(let s): key("\u{F702}", 123, arrows.union(sh(s)))
            case .right(let s): key("\u{F703}", 124, arrows.union(sh(s)))
            case .up(let s): key("\u{F700}", 126, arrows.union(sh(s)))
            case .down(let s): key("\u{F701}", 125, arrows.union(sh(s)))
            case .home(let s): key("\u{F702}", 123, arrows.union([.command]).union(sh(s)))
            case .end(let s): key("\u{F703}", 124, arrows.union([.command]).union(sh(s)))
            case .wordLeft(let s): key("\u{F702}", 123, arrows.union([.option]).union(sh(s)))
            case .wordRight(let s): key("\u{F703}", 124, arrows.union([.option]).union(sh(s)))
            case .docStart(let s): key("\u{F700}", 126, arrows.union([.command]).union(sh(s)))
            case .docEnd(let s): key("\u{F701}", 125, arrows.union([.command]).union(sh(s)))
            case .marked(let t): view.setMarkedText(t, selectedRange: NSRange(location: (t as NSString).length, length: 0), replacementRange: none)
            case .commit(let t), .paste(let t): view.insertText(t, replacementRange: none)
            case .undo: view.undo(nil)
            case .redo: view.redo(nil)
            case .selectAll: view.selectAll(nil)
            case .tableOp(let op):
                if engine.tableOp(op) { view.engineDidChange() }
            case .fold(let f):
                // ⌘⌥[ / ⌘⌥] through the view's key equivalents.
                if let ev = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [.command, .option], timestamp: 0,
                                             windowNumber: window.windowNumber, context: nil, characters: f ? "[" : "]",
                                             charactersIgnoringModifiers: f ? "[" : "]", isARepeat: false, keyCode: f ? 33 : 30) {
                    _ = view.performKeyEquivalent(with: ev)
                }
            case .char(let ch): key(String(ch), 0)
            }
            if engine.caretRect == nil {
                problems.append("after key \(n + 1): no caret rectangle at \(engine.selectedRange)")
            }
        }
        let got = marked(engine.source, engine.selectedRange)
        let want = marked(wantText, wantSel)
        if got != want {
            problems.append("result differs\n    want: \(want.debugDescription)\n    got:  \(got.debugDescription)")
        }
        var guardCount = 0
        while engine.canUndo, guardCount < 10_000 { engine.undo(); guardCount += 1 }
        if engine.source != text {
            problems.append("undoing everything gives \(engine.source.debugDescription), not the original")
        }
        return problems
    }
}
