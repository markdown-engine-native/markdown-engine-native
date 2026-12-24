import CMarkdownEngineNative
@testable import MarkdownEngineNative
import UIKit

/// Checks of the iOS editor: the shared editing scenarios through the calls the system's keyboard
/// makes (`UITextInput`), then what those do not cover (part of `SelfTest`).
@MainActor
enum EditorTest {
    /// What the system's keyboard would hear.
    private final class Listener: NSObject, UITextInputDelegate {
        var text = 0, selection = 0
        func selectionWillChange(_ textInput: UITextInput?) {}
        func selectionDidChange(_ textInput: UITextInput?) { selection += 1 }
        func textWillChange(_ textInput: UITextInput?) {}
        func textDidChange(_ textInput: UITextInput?) { text += 1 }
        #if !targetEnvironment(macCatalyst)
        @available(iOS 18.4, *)
        func conversationContext(_ context: UIConversationContext?, didChange textInput: UITextInput?) {}
        #endif
    }

    private static func check(_ ok: Bool, _ what: String) { SelfTest.check(ok, what) }

    private static func make(_ root: UIView, _ text: String, width: CGFloat = 390, height: CGFloat = 600) -> (UIScrollView, MarkdownEditorView) {
        let v = MarkdownEditorView(engine: MDEngine(dark: false, baseSize: 16))
        let s = v.makeScrollView()
        s.contentInsetAdjustmentBehavior = .never
        s.frame = CGRect(x: 0, y: 0, width: width, height: height)
        root.addSubview(s)
        v.setText(text)
        s.layoutIfNeeded()
        return (s, v)
    }

    private static func type(_ v: MarkdownEditorView, _ s: String) { for c in s { v.insertText(String(c)) } }

    static func run(_ window: UIWindow) async {
        let root = window.rootViewController!.view!
        scenarios(root)
        await typing(root)
        await systemCaret(root)
        await selecting(root)
        await surroundings(root, window)
    }

    // MARK: The shared scenarios

    private static func scenarios(_ root: UIView) {
        guard let dir = Bundle.main.url(forResource: "editing", withExtension: nil) else { return check(false, "the scenarios are in the app") }
        let files = ((try? FileManager.default.contentsOfDirectory(atPath: dir.path)) ?? []).filter { $0.hasSuffix(".cases") }.sorted()
        var pass = 0, fail = 0
        let t0 = CACurrentMediaTime()
        for f in files {
            let src = (try? String(contentsOf: dir.appendingPathComponent(f), encoding: .utf8)) ?? ""
            guard let cases = try? CaseFile.parse(src) else { check(false, "\(f) can be read"); continue }
            for c in cases {
                let problems = runCase(c, root)
                if problems.isEmpty { pass += 1 } else {
                    fail += 1
                    check(false, "\(f): \(c.title) (line \(c.line))\n  - " + problems.joined(separator: "\n  - "))
                }
            }
        }
        check(fail == 0 && pass > 200, "ios key-path scenarios: \(pass) passed, \(fail) failed (\(Int((CACurrentMediaTime() - t0) * 1000)) ms)")
    }

    private static func runCase(_ c: CaseFile.Case, _ root: UIView) -> [String] {
        var problems: [String] = []
        let (text, sel) = CaseFile.split(c.before)
        let (wantText, wantSel) = CaseFile.split(c.after)
        let engine = MDEngine(dark: false, baseSize: 15)
        let view = MarkdownEditorView(engine: engine)
        // As on the Mac: a 700 × 600 editor. `cards=320`: 320 wide, wide tables as cards.
        let cards = c.options["cards"].flatMap(Double.init)
        view.tableCards = cards == nil ? 0 : 1
        engine.setEditable(true, revealMarkers: c.options["reveal"] != "off")
        engine.setAutoPair(c.options["auto_pair"] != "off")
        engine.setCJKLatinSpacing(c.options["cjk"] == "on")
        engine.collapseLinkURLs = c.options["link_urls"] == "collapse"
        engine.hideContent = c.options["hide"] == "on"
        if let n = c.options["long_math"].flatMap(Int.init) {
            engine.longMathLength = n
            engine.collapseLongMath = true
        }
        view.resolveEmbed = { _ in nil }
        if let v = c.options["custom"] {
            let parts = v.split(separator: ":").map(String.init)
            let blocks = MDCustomBlocks(engine: engine)
            blocks.register(parts[0], FixedHeight(CGFloat(Double(parts.count > 1 ? parts[1] : "") ?? 60)))
            view.customBlocks = blocks
        }
        if let v = c.options["images"] {
            let p = v.split(separator: "x").compactMap { Double($0) }
            view.images = MDImageLoader(engine: engine, mode: p.count == 2 ? .fixed(CGSize(width: p[0], height: p[1])) : .missing)
        }
        let scroll = view.makeScrollView()
        scroll.contentInsetAdjustmentBehavior = .never
        scroll.frame = CGRect(x: 0, y: 0, width: cards ?? 700, height: 600)
        root.addSubview(scroll)
        defer { scroll.removeFromSuperview() }
        view.setText(text)
        scroll.layoutIfNeeded()
        if let f = c.options["fold"] {
            if f == "all" { engine.foldAll(true) } else if let n = Int(f), n >= 1, n <= engine.outline().count { engine.folds = [engine.outline()[n - 1].position] }
            view.refresh()
        }
        view.select(sel)
        if engine.selectedRange != sel {
            problems.append("`before` puts the caret where it cannot be: wanted \(CaseFile.marked(text, sel).debugDescription), got \(CaseFile.marked(text, engine.selectedRange).debugDescription)")
        }
        let (l, r, u, d) = (UIKeyCommand.inputLeftArrow, UIKeyCommand.inputRightArrow, UIKeyCommand.inputUpArrow, UIKeyCommand.inputDownArrow)
        func press(_ input: String, _ m: UIKeyModifierFlags = [], _ shift: Bool = false) {
            if !view.press(input, shift ? m.union(.shift) : m) { problems.append("no key \(input) \(m)") }
        }
        for (n, k) in c.keys.enumerated() {
            switch k {
            case .enter: view.insertText("\n")
            case .shiftEnter: press("\r", .shift)
            case .tab: view.insertText("\t")
            case .shiftTab: press("\t", .shift)
            case .backspace: view.deleteBackward()
            case .delete: _ = view.deletes(.keyboardDeleteForward, [])
            case .wordBackspace: _ = view.deletes(.keyboardDeleteOrBackspace, .alternate)
            case .left(let s): press(l, [], s)
            case .right(let s): press(r, [], s)
            case .up(let s): press(u, [], s)
            case .down(let s): press(d, [], s)
            case .home(let s): press(l, .command, s)
            case .end(let s): press(r, .command, s)
            case .wordLeft(let s): press(l, .alternate, s)
            case .wordRight(let s): press(r, .alternate, s)
            case .docStart(let s): press(u, .command, s)
            case .docEnd(let s): press(d, .command, s)
            case .marked(let t): view.setMarkedText(t, selectedRange: NSRange(location: (t as NSString).length, length: 0))
            case .commit(let t): view.insertText(t)
            case .paste(let t):
                MDTextSurface.pasteboard.string = t
                view.paste(nil)
            case .undo: view.undoManager?.undo()
            case .redo: view.undoManager?.redo()
            case .selectAll: view.selectAll(nil)
            case .tableOp(let op): if engine.tableOp(op) { view.engineDidChange() }
            case .fold(let f): f ? view.foldHere(nil) : view.unfoldHere(nil)
            case .char(let ch): view.insertText(String(ch))
            }
            // What the system asks after every key.
            guard let now = view.selectedTextRange as? MDTextRange, now.range == engine.selectedRange else { problems.append("after key \(n + 1): selectedTextRange"); break }
            let caret = view.caretRect(for: now.end)
            if caret.height < 6 || engine.caretRect == nil { problems.append("after key \(n + 1): no caret rectangle at \(now.range)") }
            if (view.markedTextRange as? MDTextRange)?.range != engine.markedRange { problems.append("after key \(n + 1): markedTextRange") }
        }
        let got = CaseFile.marked(engine.source, engine.selectedRange)
        let want = CaseFile.marked(wantText, wantSel)
        if got != want { problems.append("result differs\n    want: \(want.debugDescription)\n    got:  \(got.debugDescription)") }
        var guardCount = 0
        while view.undoManager?.canUndo == true, guardCount < 10_000 {
            view.undoManager?.undo()
            guardCount += 1
        }
        if engine.source != text { problems.append("undoing everything gives \(engine.source.debugDescription), not the original") }
        return problems
    }

    private final class FixedHeight: MDCustomBlockProvider {
        let h: CGFloat
        init(_ h: CGFloat) { self.h = h }
        func height(source: String, width: CGFloat) -> CGFloat { h }
        func makeView(source: String, width: CGFloat, context: MDCustomBlockContext) -> UIView { UIView() }
    }

    // MARK: Typing and input methods

    private static func typing(_ root: UIView) async {
        let (scroll, v) = make(root, "")
        defer { scroll.removeFromSuperview() }
        var changes: [String] = []
        v.onTextChange = { changes.append($0) }
        let ear = Listener()
        v.inputDelegate = ear
        type(v, "abc 你好")
        check(v.text == "abc 你好" && changes.count == 6 && ear.text == 0 && ear.selection == 6, "plain typing: onTextChange each time, the keyboard hears only of the caret (\(changes.count), \(ear.text), \(ear.selection))")
        v.insertText("(")
        check(v.text == "abc 你好()" && ear.text == 1, "a bracket closes itself and the keyboard reads the text again (\(v.text), \(ear.text))")
        v.setText("- 一")
        v.select(NSRange(location: 3, length: 0))
        let heard = ear.text
        v.insertText("\n")
        check(v.text == "- 一\n- " && ear.text > heard, "Return continues the list, the keyboard hears of it (\(v.text.debugDescription))")

        // Pinyin: a composition, a candidate chosen; another given up; another kept as typed.
        v.setText("# 标题\n\n正文")
        v.select(NSRange(location: 6, length: 0))
        ear.text = 0
        ear.selection = 0
        for s in ["n", "ni", "ni h", "ni hao"] { v.setMarkedText(s, selectedRange: NSRange(location: (s as NSString).length, length: 0)) }
        let m = (v.markedTextRange as? MDTextRange)?.range
        check(m == NSRange(location: 6, length: 6) && v.text == "# 标题\n\nni hao正文", "the composition is in the text, marked (\(String(describing: m)), \(v.text.debugDescription))")
        check(ear.text == 0 && ear.selection == 4, "composing, the keyboard hears of the caret, never that the text changed (it would give the composition up)")
        v.insertText("你好")
        check(v.text == "# 标题\n\n你好正文" && v.markedTextRange == nil && v.selectedRange() == NSRange(location: 8, length: 0), "a candidate takes its place (\(v.text.debugDescription))")
        v.setMarkedText("shi", selectedRange: NSRange(location: 3, length: 0))
        v.setMarkedText("", selectedRange: NSRange(location: 0, length: 0))
        check(v.text == "# 标题\n\n你好正文" && v.markedTextRange == nil, "deleting the composition leaves the text as it was")
        v.setMarkedText("abc", selectedRange: NSRange(location: 3, length: 0))
        v.unmarkText()
        check(v.text == "# 标题\n\n你好abc正文" && v.markedTextRange == nil, "unmarkText keeps it as typed")
        v.setMarkedText("xyz", selectedRange: NSRange(location: 3, length: 0))
        v.deleteBackward()
        check(v.text == "# 标题\n\n你好abcxy正文" && v.markedTextRange != nil, "Delete inside a composition shortens it")
        v.deleteBackward()
        v.deleteBackward()
        check(v.text == "# 标题\n\n你好abc正文" && v.markedTextRange == nil, "down to nothing")

        // Korean: the keyboard deletes and types the growing syllable again.
        v.setText("")
        ear.text = 0
        ear.selection = 0
        var between = 0
        for s in ["ㅎ", "하", "한"] {
            if v.text.count > 0 {
                await SelfTest.settle()
                let heard = ear.selection
                v.deleteBackward()
                v.insertText(s)
                between += ear.selection - heard
            } else {
                v.insertText(s)
            }
        }
        await SelfTest.settle()
        check(v.text == "한" && ear.text == 0 && between == 0 && ear.selection == 3, "a Korean syllable grows undisturbed (\(v.text), \(ear.text), \(between), \(ear.selection))")

        // Autocorrection, dictation: a range replaced.
        v.setText("teh cat")
        v.select(NSRange(location: 7, length: 0))
        v.replace(MDTextRange(NSRange(location: 0, length: 3)), withText: "the")
        check(v.text == "the cat", "a correction replaces its range (\(v.text))")
        check(v.undoManager?.canUndo == true, "the system can undo")
        v.undoManager?.undo()
        check(v.text == "teh cat" && v.undoManager?.canRedo == true, "undo through the system's undo manager (\(v.text))")
        check(v.smartDashesType == .no && v.smartQuotesType == .no, "no curly quotes, no long dashes (they change Markdown)")

        // A completion list keeps Return and arrows.
        var keys: [String] = []
        v.keyInterceptor = { keys.append($0.input); return true }
        v.insertText("\n")
        v.press(UIKeyCommand.inputDownArrow, [])
        v.press(UIKeyCommand.inputEscape, [])
        check(keys == ["\r", UIKeyCommand.inputDownArrow, UIKeyCommand.inputEscape] && v.text == "teh cat", "keyInterceptor sees them first (\(keys.count))")
        v.keyInterceptor = nil
        v.setMarkedText("n", selectedRange: NSRange(location: 1, length: 0))
        check(v.keyCommands == nil, "arrows are the input method's while it composes")
        v.unmarkText()
        check((v.keyCommands?.count ?? 0) > 20, "and the editor's otherwise")

        // How long a key takes in a long document.
        let long = String(repeating: Samples.text("demo.md") + "\n\n", count: 20)
        v.onTextChange = nil
        v.setText(long)
        v.select(NSRange(location: (long as NSString).length / 2, length: 0))
        let t0 = CACurrentMediaTime()
        for _ in 0..<20 { v.insertText("字") }
        SelfTest.note(String(format: "a key in a %d KB document: %.1f ms", long.utf8.count / 1024, (CACurrentMediaTime() - t0) * 1000 / 20))
    }

    // MARK: The system's caret

    /// The caret the system draws stands where the engine's is, after every kind of change.
    private static func systemCaret(_ root: UIView) async {
        let (scroll, v) = make(root, "# 标题\n\n正文\n")
        defer {
            v.resignFirstResponder()
            scroll.removeFromSuperview()
        }
        v.becomeFirstResponder()
        v.select(NSRange(location: 7, length: 0))
        guard let display = v.interactions.compactMap({ $0 as? UITextSelectionDisplayInteraction }).first else { return check(false, "the system's selection display") }
        var log: [String] = []
        func stands(_ what: String) async -> Bool {
            try? await Task.sleep(nanoseconds: 250_000_000)
            let drawn = display.cursorView.convert(display.cursorView.bounds, to: v), want = v.engine.caretRect ?? .zero
            log.append("\(what): \(Int(drawn.minX)),\(Int(drawn.midY)) / \(Int(want.minX)),\(Int(want.midY))")
            return abs(drawn.midX - want.minX) < 3 && abs(drawn.midY - want.midY) < 4
        }
        var ok = await stands("select")
        for m in ["n", "ni", "ni\u{2006}h", "ni\u{2006}ha", "ni\u{2006}hao"] {
            v.setMarkedText(m, selectedRange: NSRange(location: (m as NSString).length, length: 0))
            ok = await stands(m) && ok
        }
        v.insertText("你好")
        ok = await stands("你好") && ok
        v.insertText("\n")
        ok = await stands("return") && ok
        v.undo(nil)
        ok = await stands("undo") && ok
        v.press(UIKeyCommand.inputLeftArrow, [])
        ok = await stands("left") && ok
        check(ok, "the system's caret follows the engine's (\(log.joined(separator: "; ")))")
    }

    // MARK: Selecting, tapping

    private static func selecting(_ root: UIView) async {
        // The end of a wrapped line: the caret stays on the line that was tapped.
        do {
            let (scroll, v) = make(root, String(repeating: "很长的一段文字会折行，", count: 12))
            let first = v.engine.rangeRects(NSRange(location: 0, length: v.text.count)).first!
            let p = v.closestPosition(to: CGPoint(x: first.maxX + 4, y: first.midY))!
            v.selectedTextRange = v.textRange(from: p, to: p)
            let c = v.caretRect(for: p)
            check(abs(c.midY - first.midY) < 4 && c.minX > first.midX, "a tap at the end of a wrapped line leaves the caret there (\(c), line \(first))")
            scroll.removeFromSuperview()
        }
        // Right of a line's text: the system goes on to the next end of a word, past the line break.
        do {
            let (scroll, v) = make(root, "- one\n\n短\n\n下一段")
            for (line, end) in [("one", 5), ("短", 8)] {
                let r = v.engine.rangeRects((v.text as NSString).range(of: line)).first!
                let p = v.closestPosition(to: CGPoint(x: r.maxX + 60, y: r.midY)) as! MDTextPosition
                v.selectedTextRange = MDTextRange(NSRange(location: end + 1, length: 0))
                check(p.offset == end && v.selectedRange().location == end, "a tap right of \(line) leaves the caret at the line's end (\(p.offset), \(v.selectedRange().location))")
            }
            scroll.removeFromSuperview()
        }
        // In a table shown as cards: right of a cell's text the system's place is among the hidden bars.
        do {
            let text = "| 概念 | 提出者 | 年代 | 主要内容 |\n|---|---|---|---|\n| 边际效用 | 杰文斯 |  | 消费者每增加一单位商品所得到的增量 |\n"
            let (scroll, v) = make(root, text)
            let at = (text as NSString).range(of: "杰文斯")
            let r = v.engine.rangeRects(at).first!
            for k in 1...3 {
                _ = v.closestPosition(to: CGPoint(x: r.maxX + 60, y: r.midY))
                v.selectedTextRange = MDTextRange(NSRange(location: NSMaxRange(at) + k, length: 0))
                check(v.selectedRange().location == NSMaxRange(at), "a tap right of a cell's text stays in the cell (+\(k): \(v.selectedRange().location), \(at))")
            }
            scroll.removeFromSuperview()
        }
        // Dragging the caret or a handle: markers show when the finger is lifted.
        do {
            let text = "前面一段\n\n这里有 **重点** 文字\n"
            let (scroll, v) = make(root, text)
            v.select(NSRange(location: 0, length: 0))
            let at = (text as NSString).range(of: "重点").location
            func width() -> CGFloat { v.engine.firstRect(NSRange(location: (text as NSString).range(of: "文字").location, length: 0))!.minX }
            let hidden = width()
            v.fingers(down: true)
            v.selectedTextRange = MDTextRange(NSRange(location: at, length: 0))
            check(v.selectedRange().location == at && abs(width() - hidden) < 0.5, "while the finger is down nothing moves (\(hidden) → \(width()))")
            v.fingers(down: false)
            await SelfTest.settle()
            check(width() > hidden + 10, "lifted: the markers at the caret show (\(width()))")
            var told = 0
            v.onSelectionChange = { told += 1 }
            v.selectedTextRange = MDTextRange(NSRange(location: at, length: 2))
            check(v.selectedText == "重点" && told == 1, "a selection by the system, onSelectionChange")
            scroll.removeFromSuperview()
        }
        // Taps on what is drawn.
        do {
            let text = "- [ ] 待办\n\n看 [链接](https://e.com/a) 和 #标签\n\n正文\n"
            let (scroll, v) = make(root, text)
            v.select(NSRange(location: (text as NSString).range(of: "正文").location, length: 0))
            func mid(_ s: String) -> CGPoint {
                let r = v.engine.rangeRects((v.text as NSString).range(of: s)).first ?? .zero
                return CGPoint(x: r.midX, y: r.midY)
            }
            var link: String?, tag: String?
            v.onLinkClick = { link = $0.target; return true }
            v.onTagClick = { tag = $0 }
            let todo = v.engine.firstRect(NSRange(location: 6, length: 0))!
            check(v.tap(at: CGPoint(x: todo.minX - 14, y: todo.midY)) && v.text.hasPrefix("- [x] 待办"), "a tap on a checkbox ticks it (\(v.text.prefix(8)))")
            check(!v.isFirstResponder, "without bringing the keyboard")
            check(v.tap(at: mid("链接")) && link == "https://e.com/a", "a tap on a link opens it (\(link ?? "nil"))")
            check(v.tap(at: mid("#标签")) && tag == "标签", "a tap on a tag")
            check(!v.tap(at: mid("正文")), "a tap on text is the system's (it puts the caret there)")
            check(v.becomeFirstResponder() && v.isFirstResponder, "the editor takes the focus")
            v.select(NSRange(location: (v.text as NSString).range(of: "链接").location + 1, length: 0))
            check(!v.tap(at: mid("链接")), "with the caret in the link a tap edits it")
            check(v.inputView == nil, "an editor brings the system's keyboard")
            let bar = UIView(frame: CGRect(x: 0, y: 0, width: 100, height: 44))
            v.inputAccessoryView = bar
            check(v.inputAccessoryView === bar, "the host's toolbar above it")
            v.resignFirstResponder()
            scroll.removeFromSuperview()
        }
        // Collapsed link addresses and formulas are the host's to edit.
        do {
            let text = "看 [链接](https://e.com/a) 吧，$\\frac{a+b+c+d+e+f+g+h}{x+y+z+u+v+w}+1+2+3$ 完\n"
            let (scroll, v) = make(root, text)
            v.collapseLinkURLs = true
            v.collapseLongMath = true
            v.longMathLength = 10
            v.select(NSRange(location: 4, length: 0))
            var url: MDLinkURLClick?, math: MDMathClick?
            v.onLinkURLClick = { url = $0; return true }
            v.onMathClick = { math = $0; return true }
            var icon: CGRect?
            for x in stride(from: 0.0, to: 380, by: 3) where icon == nil { icon = v.engine.linkURL(at: CGPoint(x: x, y: v.engine.caretRect!.midY))?.rect }
            check(icon.map { v.tap(at: CGPoint(x: $0.midX, y: $0.midY)) } == true && url?.url == "https://e.com/a", "a tap on a link's address icon (\(url?.url ?? "nil"))")
            var formula: CGRect?
            for y in stride(from: 4.0, to: Double(v.engine.docHeight), by: 6) where formula == nil {
                for x in stride(from: 0.0, to: 380, by: 6) where formula == nil { formula = v.engine.collapsedMath(at: CGPoint(x: x, y: y))?.rect }
            }
            check(formula.map { v.tap(at: CGPoint(x: $0.midX, y: $0.midY)) } == true && math?.tex.hasPrefix("\\frac") == true, "a tap on a collapsed formula (\(math?.tex.prefix(8) ?? "nil"))")
            if let math { v.replaceMath(math, tex: "x") }
            check(v.text.contains("$x$"), "replaceMath writes it back")
            scroll.removeFromSuperview()
        }
    }

    // MARK: Keyboard on screen, pasteboard, menus, read-only

    private static func surroundings(_ root: UIView, _ window: UIWindow) async {
        // The keyboard covers the lower part: the caret stays in sight.
        do {
            let (scroll, v) = make(root, String(repeating: "一行文字\n\n", count: 60))
            v.becomeFirstResponder()
            let last = NSRange(location: v.text.utf16.count - 2, length: 0)
            v.select(last)
            func seen() -> Bool {
                let r = v.engine.caretRect!.offsetBy(dx: 0, dy: -scroll.contentOffset.y)
                return r.minY >= 0 && r.maxY <= scroll.bounds.height - scroll.contentInset.bottom + 0.5
            }
            check(seen(), "select scrolls the caret into view")
            v.select(NSRange(location: v.engine.index(at: CGPoint(x: 20, y: scroll.contentOffset.y + 560)), length: 0), scrollToVisible: false)
            #if targetEnvironment(macCatalyst)
            let below = scroll.contentInset.bottom
            func keyboard(_ frame: CGRect, _ name: Notification.Name) {
                NotificationCenter.default.post(name: name, object: nil, userInfo: [UIResponder.keyboardFrameEndUserInfoKey: window.convert(frame, to: window.screen.coordinateSpace), UIResponder.keyboardAnimationDurationUserInfoKey: 0.0])
            }
            keyboard(CGRect(x: 0, y: 300, width: 390, height: 300), UIResponder.keyboardWillChangeFrameNotification)
            await SelfTest.settle()
            check(abs(scroll.contentInset.bottom - below - 300) < 1 && seen(), "the keyboard's height is added below, the caret stays in sight (\(scroll.contentInset.bottom))")
            v.insertText("字")
            check(seen(), "and while typing")
            keyboard(CGRect(x: 0, y: 900, width: 390, height: 300), UIResponder.keyboardWillHideNotification)
            await SelfTest.settle()
            check(abs(scroll.contentInset.bottom - below) < 1, "it goes: the room goes too")
            #else
            // The system's own keyboard.
            try? await Task.sleep(nanoseconds: 900_000_000)
            check(scroll.contentInset.bottom > 60 && seen(), "the keyboard's height is added below, the caret stays in sight (\(scroll.contentInset.bottom))")
            v.insertText("字")
            check(seen(), "and while typing")
            v.resignFirstResponder()
            try? await Task.sleep(nanoseconds: 900_000_000)
            check(scroll.contentInset.bottom < 1, "it goes: the room goes too (\(scroll.contentInset.bottom))")
            #endif
            v.scrollTo(position: 0)
            check(abs(scroll.contentOffset.y) < 1, "scrollTo(position:)")
            v.resignFirstResponder()
            scroll.removeFromSuperview()
        }
        // Pasteboard.
        do {
            let (scroll, v) = make(root, "a\n")
            let pb = MDTextSurface.pasteboard
            pb.setItems([["public.html": "<p>一个 <b>重点</b></p>", "public.utf8-plain-text": "一个 重点"]])
            v.select(NSRange(location: 1, length: 0))
            v.paste(nil)
            check(v.text == "a一个 **重点**\n", "HTML from another app comes in as Markdown (\(v.text.debugDescription))")
            v.setText("")
            v.pasteAndMatchStyle(nil)
            check(v.text == "一个 重点", "Paste and Match Style: the plain text (\(v.text))")
            v.selectAll(nil)
            v.cut(nil)
            check(v.text.isEmpty && pb.string == "一个 重点" && pb.contains(pasteboardTypes: [MDTextSurface.markdownType]), "Cut")
            pb.setItems([["public.png": UIGraphicsImageRenderer(size: CGSize(width: 4, height: 4)).image { _ in }.pngData()!]])
            check(!v.canPerformAction(#selector(UIResponderStandardEditActions.paste(_:)), withSender: nil), "no picture is pasted without onPasteImage")
            var ext: String?
            v.onPasteImage = { ext = $0.fileExtension; return "img/a b.png" }
            check(v.canPerformAction(#selector(UIResponderStandardEditActions.paste(_:)), withSender: nil), "with it Paste is offered")
            v.paste(nil)
            check(v.text == "![](<img/a b.png>)" && ext == "png", "a picture goes through onPasteImage (\(v.text))")
            scroll.removeFromSuperview()
        }
        // The edit menu: Hide, the table's rows and columns; hosts change it.
        do {
            let text = "单位 牛顿\n\n| a | b |\n|---|---|\n| 1 | 2 |\n"
            let (scroll, v) = make(root, text)
            v.hideContent = true
            func menu(_ r: NSRange) -> [String] {
                v.select(r)
                return (v.editMenu(for: MDTextRange(r), suggestedActions: [UIAction(title: "Copy") { _ in }])?.children ?? []).compactMap { ($0 as? UIMenu)?.title ?? ($0 as? UIAction)?.title }
            }
            let hide = menu((text as NSString).range(of: "牛顿"))
            check(hide.count == 2 && hide[1] == MDStrings.localize("Hide"), "Hide for a selection (\(hide))")
            v.toggleSpoiler(nil)
            check(v.text.hasPrefix("单位 ||牛顿||"), "and it hides it")
            let table = menu(NSRange(location: (v.text as NSString).range(of: "1").location, length: 0))
            check(table.last == MDStrings.localize("Table"), "Table in a table (\(table))")
            scroll.removeFromSuperview()
        }
        // A custom block's view, a read-only editor, the placeholder.
        do {
            let (scroll, v) = make(root, "")
            v.placeholder = "写点什么"
            let empty = SelfTest.picture(v, CGRect(x: 0, y: 0, width: 200, height: 80))
            v.placeholder = nil
            check(SelfTest.difference(empty, SelfTest.picture(v, CGRect(x: 0, y: 0, width: 200, height: 80))) > 0.005, "the placeholder shows in an empty document")
            let blocks = MDCustomBlocks(engine: v.engine)
            blocks.register("swatch", SwatchProvider())
            v.customBlocks = blocks
            v.setText("上\n\n```swatch\n#ff0000 红\n#00ff00 绿\n```\n\n下\n")
            let block = v.subviews.first { $0 is UIStackView }
            check(block != nil && abs((block?.frame.height ?? 0) - 68) < 1, "a custom block's own view lies in its place (\(block?.frame ?? .zero))")
            v.engine.setEditable(false)
            v.refresh()
            check(v.interaction.textInteractionMode == .nonEditable && v.inputView != nil, "engine.setEditable(false): selecting only, no keyboard")
            v.insertText("x")
            check(!v.text.contains("x"), "typing changes nothing")
            v.engine.setEditable(true)
            v.refresh()
            check(v.interaction.textInteractionMode == .editable && v.inputView == nil, "and back")
            scroll.removeFromSuperview()
        }
        // A picture of it at work: the caret in bold text, markers showing.
        do {
            let (scroll, v) = Samples.editor(Samples.text("demo.md"), dark: false)
            scroll.contentInsetAdjustmentBehavior = .never
            scroll.frame = CGRect(x: 0, y: 0, width: 390, height: 700)
            root.addSubview(scroll)
            scroll.layoutIfNeeded()
            v.becomeFirstResponder()
            v.select((v.text as NSString).range(of: "中英文混排"))
            try? await Task.sleep(nanoseconds: 500_000_000)
            SelfTest.save(UIGraphicsImageRenderer(size: CGSize(width: 390, height: 700)).image { _ in root.drawHierarchy(in: root.bounds, afterScreenUpdates: true) }, "editor.png")
            v.resignFirstResponder()
            scroll.removeFromSuperview()
        }
    }
}
