import XCTest

/// The iOS views under real touches and the system's keyboard, on a device or a simulator
/// (scripts/test-ios.sh --touch). The app shows its text and selection in a label for these tests
/// (`MDDEMO_UITEST`: `UITestPage` in the app), so they check what the document became, not pictures;
/// a picture of every step is attached to the result.
final class TouchTests: XCTestCase {
    private var app: XCUIApplication!

    override func setUp() {
        continueAfterFailure = true
    }

    /// Opens the test page: `kind` "editor" or "reader", showing `text`.
    private func open(_ kind: String, _ text: String, cards: Bool = false, spelling: Bool = false) {
        app = XCUIApplication()
        app.launchEnvironment = ["MDDEMO_UITEST": kind, "MDDEMO_TEXT": text, "MDDEMO_CARDS": cards ? "1" : "0", "MDDEMO_SPELLING": spelling ? "1" : "0"]
        app.launch()
        XCTAssertTrue(state.waitForExistence(timeout: 10))
    }

    /// "selection start,length|scroll|table offset|focus|last event|text"
    private var state: XCUIElement { app.staticTexts["state"] }
    private struct State { var start = 0, length = 0, scroll = 0.0, x = 0.0, focused = false, event = "", text = "" }

    private func now(_ wait: TimeInterval = 0.6) -> State {
        RunLoop.current.run(until: Date().addingTimeInterval(wait))
        let p = state.label.split(separator: "|", maxSplits: 6, omittingEmptySubsequences: false).map(String.init)
        guard p.count == 7 else { return State() }
        return State(start: Int(p[0]) ?? 0, length: Int(p[1]) ?? 0, scroll: Double(p[2]) ?? 0, x: Double(p[3]) ?? 0, focused: p[4] == "1", event: p[5], text: p[6].replacingOccurrences(of: "⏎", with: "\n"))
    }

    /// The middle of `word` on screen (the app works it out from the engine's layout).
    private func point(_ word: String) -> XCUICoordinate {
        let all = app.staticTexts["places"].label.split(separator: ";").map(String.init)
        for p in all {
            let f = p.split(separator: "=").map(String.init)
            if f.count == 2, f[0] == word {
                let xy = f[1].split(separator: ",").compactMap { Double($0) }
                return app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: xy[0], dy: xy[1]))
            }
        }
        XCTFail("no place for \(word) in \(all)")
        return app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
    }

    private func shot(_ name: String) {
        let a = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        a.name = name
        a.lifetime = .keepAlways
        add(a)
    }

    // MARK: Editor

    func testTapPutsTheCaretAndBringsTheKeyboard() {
        open("editor", "第一段文字 hello world\n\n第二段 **重点** 内容\n")
        point("world").tap()
        let s = now(1.2)
        XCTAssertTrue(s.focused, "the editor has the focus")
        XCTAssertEqual(s.length, 0)
        let at = ("第一段文字 hello world" as NSString).range(of: "world")
        XCTAssertTrue(s.start >= at.location && s.start <= NSMaxRange(at), "the caret is in the word tapped (\(s.start), \(at))")
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5), "the keyboard is there")
        shot("caret and keyboard")
    }

    func testTypingWithTheSystemKeyboard() {
        open("editor", "- one\n")
        // (Beside the word: a tap in a word puts the caret at one of its ends.)
        point("one").withOffset(CGVector(dx: 60, dy: 0)).tap()
        XCTAssertEqual(now(1.2).start, 5, "a tap right of a line's text puts the caret at the line's end")
        app.typeText("\n")
        app.typeText("two (x")
        let s = now()
        shot("typed")
        XCTAssertTrue(s.text.contains("- ") && s.text.contains("two (x)"), "typed text, a closed bracket: \(s.text.debugDescription)")
        XCTAssertEqual(s.text.components(separatedBy: "\n- ").count, 2, "the list went on: \(s.text.debugDescription)")
        app.typeText(XCUIKeyboardKey.delete.rawValue)
        let d = now()
        XCTAssertTrue(d.text.contains("two ()"), "Delete: \(d.text.debugDescription)")
    }

    func testLongPressSelectsAWordAndHandlesExtendIt() {
        open("editor", "第一段文字 hello world again\n\n第二段内容\n")
        point("hello").tap()
        _ = now(1.0)
        point("hello").press(forDuration: 1.0)
        _ = now()
        // (A long press in an editor moves the caret; a double tap selects the word.)
        point("hello").doubleTap()
        let s = now(1.0)
        shot("word selected")
        XCTAssertEqual((s.text as NSString).substring(with: NSRange(location: s.start, length: s.length)), "hello")
        // The end handle to the end of the next word.
        let end = point("hello>"), to = point("world>")
        end.press(forDuration: 0.3, thenDragTo: to)
        let e = now(1.0)
        shot("selection extended")
        let got = (e.text as NSString).substring(with: NSRange(location: e.start, length: e.length))
        XCTAssertTrue(got.hasPrefix("hello wo"), "dragging the end handle extends the selection: \(got)")
    }

    func testTheEditMenuCopiesAndPastes() {
        open("editor", "hello world\n")
        point("hello").tap()
        _ = now(1.0)
        point("hello").doubleTap()
        _ = now(1.0)
        let copy = app.menuItems.element(boundBy: 0)
        XCTAssertTrue(copy.waitForExistence(timeout: 5), "the system's menu appears")
        shot("menu")
        let titles = app.menuItems.allElementsBoundByIndex.map(\.label)
        XCTAssertTrue(titles.contains { ["Cut", "剪切"].contains($0) }, "with Cut: \(titles)")
        let cut = app.menuItems.matching(NSPredicate(format: "label IN %@", ["Cut", "剪切"])).firstMatch
        cut.tap()
        let s = now()
        XCTAssertEqual(s.text.trimmingCharacters(in: .whitespacesAndNewlines), "world")
    }

    func testTapsOnACheckboxAndALink() {
        open("editor", "- [ ] 待办\n\n看 [这个链接](https://example.com/a) 吧\n")
        point("checkbox").tap()
        let s = now()
        XCTAssertTrue(s.text.hasPrefix("- [x]"), "the box is ticked: \(s.text.debugDescription)")
        XCTAssertFalse(s.focused, "without the keyboard")
        point("这个链接").tap()
        let l = now()
        XCTAssertEqual(l.event, "link https://example.com/a")
        XCTAssertFalse(l.focused)
    }

    func testEditingATableShownAsCards() {
        open("editor", "| 概念 | 提出者 | 年代 | 主要内容 |\n|---|---|---|---|\n| 剩余价值 | 马克思 | 1867 | 工人在剩余劳动时间里创造的价值 |\n| 边际效用 | 杰文斯 |  | 消费者每增加一单位商品所得到的增量 |\n", cards: true)
        point("杰文斯").withOffset(CGVector(dx: 60, dy: 0)).tap()
        _ = now(1.2)
        app.typeText("ab")
        let s = now()
        shot("cards")
        XCTAssertTrue(s.text.contains("| 杰文斯ab |"), "typed into the cell tapped: \(s.text.debugDescription)")
        // The empty cell under it.
        point("杰文斯").withOffset(CGVector(dx: 10, dy: 30)).tap()
        _ = now()
        app.typeText("cd")
        let e = now()
        XCTAssertTrue(e.text.contains("| 杰文斯ab | cd"), "and into the empty one: \(e.text.debugDescription)")
        // Still cards: a row's cells are under each other.
        app.swipeDown()
        let a = point("边际效用").screenPoint, b = point("杰文斯").screenPoint
        XCTAssertGreaterThan(b.y, a.y + 10, "still cards while it is edited")
    }

    func testTheCaretStaysAboveTheKeyboard() {
        open("editor", (1...60).map { "第 \($0) 行" }.joined(separator: "\n\n"))
        // Near the bottom of the screen, where the keyboard comes up.
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.85)).tap()
        let s = now(1.5)
        XCTAssertTrue(s.focused)
        shot("caret above the keyboard")
        let caret = app.staticTexts["caret"].label.split(separator: ",").compactMap { Double($0) }
        let keys = app.keyboards.firstMatch.frame
        XCTAssertEqual(caret.count, 2)
        if caret.count == 2 { XCTAssertLessThanOrEqual(caret[1], keys.minY + 1, "the caret's bottom \(caret[1]) is above the keyboard \(keys.minY)") }
        // Drag up and down: the page scrolls, the caret stays where it is in the text.
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.4)).press(forDuration: 0.01, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.2)))
        let after = now(1.0)
        XCTAssertGreaterThan(after.scroll, s.scroll + 20, "a drag scrolls")
        XCTAssertEqual(after.start, s.start)
    }

    func testPinyin() throws {
        open("editor", "# 标题\n\n正文\n")
        point("正文").tap()
        _ = now(1.2)
        try switchToPinyin()
        for k in ["n", "i", "h", "a", "o"] { app.keyboards.keys[k].tap() }
        let mid = now()
        shot("composing")
        XCTAssertTrue(mid.text.contains("ni"), "the composition is in the text: \(mid.text.debugDescription)")
        let candidate = app.cells["你好"]
        XCTAssertTrue(candidate.waitForExistence(timeout: 3), "the keyboard offers 你好")
        candidate.tap()
        let s = now()
        shot("composed")
        XCTAssertTrue(s.text.contains("你好") && !s.text.contains("ni"), "the candidate took its place: \(s.text.debugDescription)")
        XCTAssertTrue(s.text.hasPrefix("# 标题"), "nothing else changed: \(s.text.debugDescription)")
        // Again, deleting inside the composition, then all of it.
        for k in ["s", "h", "i"] { app.keyboards.keys[k].tap() }
        XCTAssertTrue(now().text.contains("shi"))
        let delete = app.keyboards.keys.matching(NSPredicate(format: "identifier == 'delete' OR label IN {'删除', 'delete', 'Delete'}")).firstMatch
        delete.tap()
        XCTAssertTrue(now().text.contains("sh") && !now().text.contains("shi"), "Delete shortens the composition: \(now().text.debugDescription)")
        delete.tap()
        delete.tap()
        XCTAssertEqual(now().text, s.text, "deleted, the text is as it was")
    }

    /// The Pinyin QWERTY keyboard, if the device has it.
    private func switchToPinyin() throws {
        let board = app.keyboards.firstMatch
        XCTAssertTrue(board.waitForExistence(timeout: 5))
        for _ in 0..<6 {
            if board.keys["n"].exists, board.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS '拼音' OR label CONTAINS 'Pinyin'")).firstMatch.exists { return }
            let next = board.buttons.matching(NSPredicate(format: "identifier == 'Next keyboard' OR label CONTAINS 'Next' OR label CONTAINS '下一个键盘'")).firstMatch
            guard next.exists else { break }
            next.tap()
            _ = now(0.6)
        }
        shot("keyboards")
        if !board.keys["n"].exists { throw XCTSkip("no Pinyin QWERTY keyboard on this device") }
    }

    func testTheFindBar() {
        let text = "开头 hello\n\n" + (1...60).map { "第 \($0) 行" }.joined(separator: "\n\n") + "\n\n看 [链接](https://e.com/hello) 吧\n"
        open("editor", text)
        app.buttons["find"].tap()
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5), "the find bar brings the keyboard")
        _ = now(1.0)
        app.typeText("hello")
        let a = now(1.5)
        shot("find bar")
        let ns = text as NSString
        XCTAssertEqual(NSRange(location: a.start, length: a.length), ns.range(of: "hello"), "at the first match")
        let next = app.buttons.matching(NSPredicate(format: "identifier CONTAINS[c] 'next' OR label IN {'下一个', '下一处', '查找下一个', '向下', 'Next', 'Find Next', '后一个'}")).firstMatch
        guard next.waitForExistence(timeout: 2) else { return XCTFail("no next button: \(app.buttons.allElementsBoundByIndex.map { "\($0.identifier)/\($0.label)" })") }
        XCTAssertTrue(next.isEnabled, "the next button works")
        next.tap()
        let b = now(1.5)
        shot("find bar, next match")
        XCTAssertEqual(NSRange(location: b.start, length: b.length), ns.range(of: "hello", options: .backwards), "on to the next one, in a link's hidden address")
        XCTAssertGreaterThan(b.scroll, 500, "scrolled to it")
        XCTAssertEqual(b.text, text, "nothing was typed into the document")
        let keys = app.keyboards.firstMatch.frame
        let caret = app.staticTexts["caret"].label.split(separator: ",").compactMap { Double($0) }
        if caret.count == 2 { XCTAssertLessThan(caret[1], keys.minY, "above the bar and the keyboard") }
    }

    func testAMisspelledWordIsCorrected() {
        open("editor", "This is wrnog here\n", spelling: true)
        point("wrnog").tap()
        _ = now(1.5)
        // Away from the word: it is underlined.
        app.typeText(" ")
        app.typeText(XCUIKeyboardKey.delete.rawValue)
        point("wrnog").doubleTap()
        _ = now(1.2)
        shot("misspelled word's menu")
        let right = app.menuItems["wrong"]
        XCTAssertTrue(right.waitForExistence(timeout: 3), "the menu offers the right word: \(app.menuItems.allElementsBoundByIndex.map(\.label))")
        right.tap()
        XCTAssertEqual(now().text, "This is wrong here\n")
    }

    /// `word` selected by a double tap (and a handle dragged to the end of `to`), then held and dragged
    /// behind 末尾.
    private func drag(_ text: String, _ word: String, to end: String? = nil) -> State {
        open("editor", text)
        point(word).tap()
        _ = now(1.0)
        point(word).doubleTap()
        _ = now(1.0)
        if let end {
            point(word + ">").press(forDuration: 0.3, thenDragTo: point(end + ">"))
            _ = now(1.0)
        }
        shot("to drag")
        point(end == nil ? word : "middle").press(forDuration: 1.0, thenDragTo: point("末尾").withOffset(CGVector(dx: 60, dy: 0)), withVelocity: .slow, thenHoldForDuration: 0.5)
        let e = now(1.5)
        shot("dragged")
        return e
    }

    func testDraggingTheSelectionMovesIt() {
        let e = drag("hello middle world\n\n中间\n\n末尾\n", "hello", to: "world")
        XCTAssertEqual(e.text, "\n\n中间\n\n末尾hello middle world\n", "the text went where it was dropped")
        XCTAssertEqual((e.text as NSString).substring(with: NSRange(location: e.start, length: e.length)), "hello middle world", "and is selected there")
    }

    /// Two characters are all within reach of the handles: a drag moves one of them, as in the
    /// system's own text views.
    func testDraggingAShortSelectionMovesAHandle() {
        let text = "搬走 这一段\n\n中间\n\n末尾\n"
        let e = drag(text, "搬走")
        XCTAssertEqual(e.text, text, "the text stays")
        XCTAssertGreaterThan(e.length, 2, "the selection grew")
    }

    // MARK: Reader

    func testAReaderSelectsWithALongPress() {
        open("reader", "第一段文字 hello world\n\n一\n\n二\n\n三\n\n四\n\n五\n\n第二段内容\n")
        point("hello").press(forDuration: 1.0)
        let s = now(1.0)
        shot("reader selection")
        XCTAssertEqual((s.text as NSString).substring(with: NSRange(location: s.start, length: s.length)), "hello")
        XCTAssertFalse(app.keyboards.firstMatch.exists, "no keyboard")
        point("hello>").press(forDuration: 0.3, thenDragTo: point("world>"))
        let e = now(1.0)
        XCTAssertGreaterThan(e.length, 5, "the handle extends it")
        shot("reader selection extended")
        point("第二段").tap()
        XCTAssertEqual(now().length, 0, "a tap elsewhere ends it")
    }

    func testAWideTableSwipesSidewaysAndThePageScrolls() {
        let cells = (1...8).map { "这一格写了比较长的说明文字\($0)" }
        let table = "| " + (1...8).map { "第\($0)列" }.joined(separator: " | ") + " |\n|" + String(repeating: "---|", count: 8) + "\n| " + cells.joined(separator: " | ") + " |\n"
        open("reader", "开头\n\n" + table + "\n" + (1...50).map { "第 \($0) 行" }.joined(separator: "\n\n"))
        let at = point("第1列")
        let before = now()
        at.press(forDuration: 0.01, thenDragTo: at.withOffset(CGVector(dx: -30, dy: 0)))
        at.withOffset(CGVector(dx: 200, dy: 0)).press(forDuration: 0.01, thenDragTo: at.withOffset(CGVector(dx: 0, dy: 4)))
        let s = now(1.5)
        shot("table swiped")
        XCTAssertGreaterThan(s.x, before.x + 60, "a sideways swipe moves the table (\(before.x) → \(s.x))")
        XCTAssertEqual(s.scroll, before.scroll, accuracy: 2, "and not the page")
        at.withOffset(CGVector(dx: 100, dy: 0)).press(forDuration: 0.01, thenDragTo: at.withOffset(CGVector(dx: 104, dy: -120)))
        let v = now(1.5)
        XCTAssertGreaterThan(v.scroll, s.scroll + 40, "a swipe up on the table scrolls the page (\(s.scroll) → \(v.scroll))")
        XCTAssertEqual(v.x, s.x, accuracy: 2, "and not the table")
    }

    func testAReaderOpensLinks() {
        open("reader", "看 [这个链接](https://example.com/a) 和 #读书 吧\n")
        point("这个链接").tap()
        XCTAssertEqual(now().event, "link https://example.com/a")
        point("#读书").tap()
        XCTAssertEqual(now().event, "tag 读书")
    }
}
