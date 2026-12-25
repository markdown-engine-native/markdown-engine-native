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
        await finding(root, window)
        await spelling(root)
        await dragging(root)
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

    // MARK: The system's find bar

    private static func finding(_ root: UIView, _ window: UIWindow) async {
        let text = "# 查找\n\n一个 alpha，**alp**ha，Alpha 和 alphabet。\n\n看 [链接](https://e.com/alpha) 吧\n\n## 收起\n\n里面的 alpha\n" + String(repeating: "\n一段\n", count: 60) + "\n最后的 alpha\n"
        let (scroll, v) = make(root, text)
        defer { scroll.removeFromSuperview() }
        let ns = text as NSString
        check(!v.canPerformAction(#selector(UIResponderStandardEditActions.find(_:)), withSender: nil), "no Find without a find bar or onFind")
        var host: [MDFindAction] = []
        v.onFind = { host.append($0) }
        v.find(nil)
        v.findNext(nil)
        v.findPrevious(nil)
        check(host.count == 3 && host[1] == .next && host[2] == .previous, "without the find bar ⌘F, ⌘G go to onFind")
        v.usesFindBar = true
        guard v.findInteraction != nil else { return check(false, "usesFindBar brings the find interaction") }
        v.find(nil)
        check(host.count == 3, "with it onFind hears nothing")
        v.findInteraction?.dismissFindNavigator()
        check(v.matches("alpha", compare: .caseInsensitive, words: .contains).count == 6, "matches in the Markdown as written, any case (\(v.matches("alpha", compare: .caseInsensitive, words: .contains).count))")
        check(v.matches("alpha", compare: [], words: .contains).count == 5, "exact case")
        check(v.matches("alpha", compare: .caseInsensitive, words: .fullWord).count == 5, "whole words (\(v.matches("alpha", compare: .caseInsensitive, words: .fullWord).count))")
        check(v.matches("lpha", compare: [], words: .startsWith).isEmpty && v.matches("段", compare: [], words: .contains).count == 60, "beginnings of words; Chinese")

        // The system's session, as its bar drives it.
        let session = UITextSearchingFindSession(searchableObject: v)
        let options = UITextSearchOptions()
        session.performSearch(query: "alpha", options: options)
        await SelfTest.settle()
        SelfTest.note("find: \(session.resultCount) results, at \(session.highlightedResultIndex), marked \(v.finds.found.count), selection \(v.selectedRange())")
        check(session.resultCount == v.matches("alpha", options).count && session.resultCount > 0, "the session counts them (\(session.resultCount))")
        session.highlightNextResult(in: .forward)
        await SelfTest.settle()
        check(v.finds.current != nil && v.finds.current == v.selectedRange(), "at a match: marked and selected (\(String(describing: v.finds.current)), \(v.selectedRange()))")
        let plain = SelfTest.picture(v, CGRect(x: 0, y: 0, width: 390, height: 200))
        SelfTest.save(plain, "find.png")
        // To the one in the link's hidden address: it shows.
        let inLink = NSRange(location: ns.range(of: "e.com/alpha").location + 6, length: 5)
        for _ in 0..<8 where v.finds.current != inLink { session.highlightNextResult(in: .forward) }
        check(v.finds.current == inLink && !v.engine.rangeRects(inLink).isEmpty, "a match in a hidden address shows it (\(String(describing: v.finds.current)))")
        let last = ns.range(of: "alpha", options: .backwards)
        for _ in 0..<8 where v.finds.current != last { session.highlightNextResult(in: .forward) }
        await SelfTest.settle()
        let r = v.engine.rangeRects(last).first ?? .zero
        check(v.finds.current == last && r.minY > scroll.contentOffset.y && r.maxY < scroll.contentOffset.y + 600, "and one far down is scrolled to (\(r), \(scroll.contentOffset.y))")
        // In a folded section.
        v.engine.foldAll(true)
        v.engineDidChange(scroll: false)
        let folded = NSRange(location: ns.range(of: "里面的 alpha").location + 4, length: 5)
        v.willHighlight(foundTextRange: MDTextRange(folded), document: nil)
        check(!v.engine.rangeRects(folded).isEmpty, "one in a folded section opens it")

        // The text changes while the bar is open.
        let before = session.resultCount
        v.replace(NSRange(location: 0, length: 0), with: "alpha\n\n")
        await SelfTest.settle()
        check(v.finds.found.allSatisfy { v.engine.substring($0).0.lowercased() == "alpha" }, "typing under it leaves no marks in wrong places")
        session.performSearch(query: "alpha", options: options)
        await SelfTest.settle()
        check(session.resultCount == before + 1, "and it finds the new one (\(before) → \(session.resultCount))")
        // Replacing: one, then all as one step.
        check(session.supportsReplacement, "an editor can replace")
        session.highlightNextResult(in: .forward)
        if let at = v.finds.current {
            session.performSingleReplacement(query: "alpha", replacementString: "β", options: options)
            check(v.engine.substring(NSRange(location: at.location, length: 1)).0 == "β", "Replace replaces the match it is at")
        } else { check(false, "at a match to replace") }
        let mid = v.text
        session.replaceAll(searchQuery: "alpha", replacementString: "gamma", options: options)
        check(!v.text.contains("alpha") && v.text.contains("gammabet"), "Replace All")
        v.undo(nil)
        check(v.text == mid, "is one undo step")
        session.invalidateFoundResults()
        await SelfTest.settle()
        check(v.finds.isEmpty, "nothing stays marked after it (\(v.finds.found.count))")
        v.engine.setEditable(false)
        check(!v.supportsTextReplacement, "a read-only document only finds")
        v.engine.setEditable(true)
        // Thousands of matches do not slow drawing down.
        v.setText(String(repeating: "word and word\n\n", count: 3000))
        for m in v.matches("word", compare: [], words: .contains) { v.decorate(foundTextRange: MDTextRange(m), document: nil, usingStyle: .found) }
        let t0 = CACurrentMediaTime()
        _ = SelfTest.picture(v, CGRect(x: 0, y: 20000, width: 390, height: 512))
        SelfTest.note(String(format: "a strip with %d matches marked: %.1f ms", v.finds.found.count, (CACurrentMediaTime() - t0) * 1000))
        v.clearAllDecoratedFoundText()
        v.usesFindBar = false
        check(v.findInteraction == nil, "and off again")
    }

    // MARK: Spelling

    private static func spelling(_ root: UIView) async {
        let text = "This sentense is wrnog. 中文里夹一个 mispelled 单词。\n\n`wrnog code` and [text](https://wrnog.example) $wrnog$\n"
        let (scroll, v) = make(root, text)
        defer { scroll.removeFromSuperview() }
        SelfTest.note("spelling languages: \(v.speller.languages) of \(UITextChecker.availableLanguages.count)")
        guard !v.speller.languages.isEmpty else { return check(false, "the system has a spelling checker") }
        v.select(NSRange(location: 0, length: 0))
        for _ in 0..<30 where v.speller.marks.count < 3 { await SelfTest.settle() }
        let words = v.speller.marks.map { v.engine.substring($0).0 }
        check(words == ["sentense", "wrnog", "mispelled"], "misspelled words in the prose only, also among Chinese (\(words))")
        let mark = v.engine.rangeRects((text as NSString).range(of: "wrnog")).first!.insetBy(dx: 0, dy: -2)
        func screen() -> UIImage {
            let f = UIGraphicsImageRendererFormat()
            f.scale = 2
            return UIGraphicsImageRenderer(size: CGSize(width: 390, height: 120), format: f).image { r in
                UIColor.white.setFill()
                r.fill(CGRect(x: 0, y: 0, width: 390, height: 120))
                v.drawContent(in: r.cgContext, rect: CGRect(x: 0, y: 0, width: 390, height: 120))
                v.drawMarks(in: r.cgContext, rect: CGRect(x: 0, y: 0, width: 390, height: 120))
            }
        }
        SelfTest.save(screen(), "spelling.png")
        check(SelfTest.difference(screen(), SelfTest.picture(v, CGRect(x: 0, y: 0, width: 390, height: 120))) > 0.0005 && mark.width > 0, "underlined on screen, not in a picture of the document")
        func menu(_ r: NSRange) -> [UIAction] {
            v.select(r)
            return (v.editMenu(for: MDTextRange(r), suggestedActions: [UIAction(title: "Copy") { _ in }])?.children ?? []).compactMap { $0 as? UIAction }
        }
        let bad = (text as NSString).range(of: "wrnog")
        let items = menu(bad)
        check(items.first?.title == "wrong" || items.contains { $0.title == "wrong" }, "the menu on it offers the right word (\(items.map(\.title)))")
        check(items.contains { $0.title == MDStrings.localize("Ignore Spelling") } && items.contains { $0.title == MDStrings.localize("Learn Spelling") }, "and to ignore or learn it")
        check(menu((text as NSString).range(of: "This")).allSatisfy { $0.title != MDStrings.localize("Ignore Spelling") }, "not on a right word")
        // Typing: the word at the caret is left alone, the others stay marked.
        v.select(NSRange(location: NSMaxRange(bad), length: 0))
        for _ in 0..<5 { await SelfTest.settle() }
        check(!v.speller.marks.contains(bad) && v.speller.marks.count == 2, "not the word being typed (\(v.speller.marks.count))")
        v.speller.ignore("sentense")
        v.select(NSRange(location: 0, length: 0))
        for _ in 0..<8 { await SelfTest.settle() }
        check(v.speller.marks.count == 2 && !v.speller.marks.contains((text as NSString).range(of: "sentense")), "an ignored word is right")
        v.spellCheck = false
        check(v.speller.marks.isEmpty, "spellCheck = false")
        v.spellCheck = true
        for _ in 0..<5 { await SelfTest.settle() }
        v.spellCheckingType = .no
        check(v.speller.marks.isEmpty, "spellCheckingType = .no")
        // How long the checker holds the main thread.
        let s = String(repeating: "The quick brown fox jumps over teh lazy dog and runs away from everything. ", count: 10) as NSString
        _ = v.speller.misspelled(in: s)
        let t0 = CACurrentMediaTime()
        let n = v.speller.misspelled(in: s).count
        SelfTest.note(String(format: "checking %d characters: %.1f ms, %d marked", s.length, (CACurrentMediaTime() - t0) * 1000, n))
    }

    // MARK: Drag and drop, Apple Pencil

    private static func dragging(_ root: UIView) async {
        let text = "甲乙丙丁\n\n第二段 **粗** 字\n"
        let (scroll, v) = make(root, text)
        defer { scroll.removeFromSuperview() }
        let ns = text as NSString
        func mid(_ s: String) -> CGPoint {
            let r = v.engine.rangeRects((v.text as NSString).range(of: s)).first ?? .zero
            return CGPoint(x: r.midX, y: r.midY)
        }
        func put(_ providers: [NSItemProvider], at p: CGPoint) async {
            await withCheckedContinuation { c in v.drop(providers, at: p) { c.resume() } }
        }
        let drags = v.interactions.compactMap { $0 as? UIDragInteraction }
        SelfTest.note("drag interactions: \(drags.map(\.isEnabled)), on by default: \(UIDragInteraction.isEnabledByDefault)")
        check(v.dragItems(at: mid("乙")).isEmpty, "nothing selected: nothing to drag")
        v.select(ns.range(of: "**粗**"))
        check(v.dragItems(at: mid("甲")).isEmpty, "a long press beside the selection drags nothing")
        let items = v.dragItems(at: mid("粗"))
        check(items.count == 1 && items[0].itemProvider.canLoadObject(ofClass: NSString.self) && (items[0].localObject as? MDDraggedText)?.range == ns.range(of: "**粗**"), "on it: the selection")

        // Within the document it moves, as one step.
        v.move(ns.range(of: "乙丙"), to: ns.range(of: "丁").location + 1)
        check(v.text.hasPrefix("甲丁乙丙\n") && v.selectedText == "乙丙", "text moves down the line (\(v.text.prefix(5)), \(v.selectedText))")
        v.undo(nil)
        check(v.text == text, "in one undo step")
        v.move(ns.range(of: "第二段"), to: 0)
        check(v.text.hasPrefix("第二段甲乙丙丁\n\n **粗**") && v.selectedText == "第二段", "and up (\(v.text.prefix(8)))")
        v.undo(nil)
        v.move(NSRange(location: 0, length: 4), to: 2)
        check(v.text == text, "onto itself: nothing")

        // From elsewhere.
        await put([NSItemProvider(object: "新" as NSString)], at: mid("甲"))
        check(v.text.contains("新") && v.text.count == text.count + 1, "plain text goes in where it is dropped (\(v.text.prefix(6)))")
        v.setText("")
        let html = NSItemProvider()
        html.registerDataRepresentation(forTypeIdentifier: "public.html", visibility: .all) { $0(Data("<p>一个 <b>重点</b></p>".utf8), nil); return nil }
        html.registerObject("一个 重点" as NSString, visibility: .all)
        await put([html], at: .zero)
        check(v.text == "一个 **重点**", "HTML as Markdown (\(v.text))")
        v.setText("")
        await put([items[0].itemProvider], at: .zero)
        check(v.text == "**粗**", "another editor's text as its Markdown (\(v.text))")
        v.setText("")
        await put([NSItemProvider(object: URL(string: "https://e.com/a")! as NSURL)], at: .zero)
        check(v.text == "https://e.com/a", "an address (\(v.text))")
        let picture = NSItemProvider()
        picture.registerDataRepresentation(forTypeIdentifier: "public.jpeg", visibility: .all) { $0(Data([1, 2, 3]), nil); return nil }
        check(!v.canDrop([picture]), "no picture without onPasteImage")
        var got: [MDPastedImage] = []
        v.onPasteImage = { got.append($0); return "img/\(got.count).jpg" }
        check(v.canDrop([picture]), "with it: yes")
        v.setText("")
        await put([picture, picture], at: .zero)
        check(v.text == "![](img/1.jpg)\n![](img/2.jpg)" && got.first?.fileExtension == "jpg" && got.first?.data?.count == 3, "pictures as the host stored them (\(v.text.debugDescription))")
        v.setText("```\n\n```\n")
        v.select(NSRange(location: 4, length: 0))
        await put([html], at: CGPoint(x: v.engine.caretRect!.midX, y: v.engine.caretRect!.midY))
        check(v.text.contains("一个 重点") && !v.text.contains("**"), "into code: the plain text (\(v.text.debugDescription))")

        // The caret shows where it goes, the text does not move under the finger.
        v.setText(text)
        v.select(NSRange(location: 0, length: 0))
        func width() -> CGFloat { v.engine.firstRect(NSRange(location: ns.range(of: "字").location, length: 0))!.minX }
        let still = width()
        v.dropping(true)
        v.dropCaret(at: mid("粗"))
        check(abs(width() - still) < 0.5 && NSLocationInRange(v.selectedRange().location, ns.range(of: "**粗**")), "dragging over hidden markers shows none (\(still) → \(width()), \(v.selectedRange()))")
        let display = v.interactions.compactMap { $0 as? UITextSelectionDisplayInteraction }.first
        check(!v.isFirstResponder && display?.isActivated == true, "the caret shows without the focus")
        v.dropping(false)
        check(display?.isActivated == false, "and goes")
        v.engine.setEditable(false)
        check(!v.canDrop([NSItemProvider(object: "新" as NSString)]), "nothing drops into a read-only document")
        v.engine.setEditable(true)

        // Writing with Apple Pencil hides the placeholder.
        v.setText("")
        v.placeholder = "写点什么"
        let area = CGRect(x: 0, y: 0, width: 200, height: 80)
        let shown = SelfTest.picture(v, area)
        v.writing(true)
        let written = SelfTest.picture(v, area)
        v.writing(false)
        check(SelfTest.difference(shown, written) > 0.005 && SelfTest.difference(shown, SelfTest.picture(v, area)) == 0, "no placeholder under the pencil")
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
