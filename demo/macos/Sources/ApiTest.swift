import AppKit
import CMarkdownEngineNative
import ImageIO
import MarkdownEngineNative
import QuartzCore
import UniformTypeIdentifiers

/// Checks the MarkdownEngineNative package's host interface (what an app like UniReader calls)
/// with real views in an offscreen window.
///
///     MdDemo --api-test
///
/// Prints one line per check; exit status 1 if any fails.
@MainActor
enum ApiTest {
    private static var failures = 0

    private static func check(_ ok: Bool, _ what: String) {
        print("\(ok ? "✓" : "✗") \(what)")
        if !ok { failures += 1 }
    }

    static func run() -> Int32 {
        _ = NSApplication.shared
        editor()
        staticView()
        footnotesAndHTML()
        pasting()
        customBlocks()
        wideTables()
        tabIndentedLists()
        pictures()
        backgroundPattern()
        contentInsets()
        vaultAndSVG()
        wikiImages()
        linkIcons()
        longMath()
        hiddenContent()
        hideMenu()
        tableNowrapMenu()
        spelling()
        revealOnRelease()
        findBar()
        findIndicatorText()
        print("package interface: \(failures == 0 ? "all passed" : "\(failures) failed")")
        return failures == 0 ? 0 : 1
    }

    private static func window(_ content: NSView) -> NSWindow {
        let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 640, height: 480), styleMask: [.titled], backing: .buffered, defer: false)
        w.contentView = content
        return w
    }

    private static func key(_ view: NSView, _ window: NSWindow, _ chars: String, _ code: UInt16) {
        guard let ev = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber,
                                        context: nil, characters: chars, charactersIgnoringModifiers: chars, isARepeat: false, keyCode: code)
        else { return }
        view.keyDown(with: ev)
    }

    private static func editor() {
        let engine = MDEngine(dark: false, baseSize: 15)
        let view = MarkdownEditorView(engine: engine)
        let scroll = view.makeScrollView()
        scroll.frame = NSRect(x: 0, y: 0, width: 640, height: 480)
        let win = window(scroll)
        var changes: [String] = []
        view.onTextChange = { changes.append($0) }

        view.setText("# 标题\n\nsee [[No")
        check(changes.isEmpty && view.text == "# 标题\n\nsee [[No", "setText: no onTextChange")
        check(view.frame.height > 0, "setText lays out in the scroll view")

        let r = NSRange(location: (view.text as NSString).range(of: "[[No").location, length: 4)
        view.replace(r, with: "[[Note]]")
        check(view.text.hasSuffix("see [[Note]]") && changes.last == view.text && changes.count == 1, "replace: one onTextChange with the new text")
        _ = engine.undo()
        view.engineDidChange()
        check(view.text.hasSuffix("see [[No"), "replace is one undo step")

        view.select(NSRange(location: 0, length: 4))
        check(view.selectedRange() == NSRange(location: 0, length: 4) && view.selectedText == "# 标题", "select / selectedText")
        view.select(NSRange(location: 0, length: 4))
        check(view.engine.selectedShownText == "标题", "selectedShownText leaves the heading marker out")
        check(!view.rects(for: NSRange(location: 6, length: 3)).isEmpty, "rects(for:)")

        win.makeFirstResponder(view)
        view.select(NSRange(location: (view.text as NSString).length, length: 0))
        var seen = 0
        view.keyInterceptor = { _ in seen += 1; return true }
        let before = view.text
        key(view, win, "x", 7)
        check(seen == 1 && view.text == before, "keyInterceptor keeps the key from the editor")
        view.keyInterceptor = nil
        key(view, win, "x", 7)
        check(view.text == before + "x", "keys reach the editor without the interceptor")

        var customized = false
        var clickedAt: MDMenuContext?
        view.menuCustomizer = { menu, ctx in
            customized = true
            clickedAt = ctx
            menu.addItem(NSMenuItem(title: "Host item", action: nil, keyEquivalent: ""))
            return menu
        }
        if let ev = NSEvent.mouseEvent(with: .rightMouseDown, location: NSPoint(x: 60, y: 440), modifierFlags: [], timestamp: 0,
                                       windowNumber: win.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1) {
            let menu = view.menu(for: ev)
            check(customized && menu?.items.last?.title == "Host item", "menuCustomizer gets the built menu")
            check(clickedAt != nil, "menuCustomizer gets where the click was (position \(String(describing: clickedAt?.position)))")
        }

        var asked: [String] = []
        view.resolveWiki = { t in asked.append(t); return MDWikiInfo(exists: false, tooltip: "missing") }
        view.setText("see [[No]] and [[No|again]]")
        check(asked == ["No"], "resolveWiki asked once per target (got \(asked))")
        check(engine.wikiTooltip("No") == "missing", "wiki hover text kept")
        view.reloadWiki()
        check(asked == ["No", "No"], "reloadWiki asks again (got \(asked))")

        // Read-only editor: no caret, no editing items, a plain click opens a link.
        engine.setEditable(false)
        view.setText("see [link](https://example.com) here")
        if let ev = NSEvent.mouseEvent(with: .rightMouseDown, location: NSPoint(x: 60, y: 440), modifierFlags: [], timestamp: 0,
                                       windowNumber: win.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1) {
            let titles = view.menu(for: ev)?.items.map(\.title) ?? []
            check(!titles.contains(MDStrings.localize("Paste")) && !titles.contains(MDStrings.localize("Cut")), "read-only editor menu has no Cut / Paste (\(titles))")
        }
        check(view.inputContext == nil, "read-only editor: no input method")
        var opened: String?
        view.onLinkClick = { opened = $0.target; return true }
        let at = (view.text as NSString).range(of: "link")
        if let r = engine.rangeRects(at).first,
           let ev = NSEvent.mouseEvent(with: .leftMouseDown, location: view.convert(NSPoint(x: r.midX, y: r.midY), to: nil), modifierFlags: [],
                                       timestamp: 0, windowNumber: win.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1) {
            view.mouseDown(with: ev)
        }
        check(opened == "https://example.com", "read-only editor: a plain click opens a link")
        engine.setEditable(true)

        // Properties panel: collapsed state, the empty bar's add, typing a value in place.
        view.showsEmptyPropertiesBar = true
        view.setText("# 笔记\n")
        let barHeight = view.frame.height
        check(engine.addProperty() && view.text.hasPrefix("---\n\n---\n"), "addProperty makes a front matter block (\(view.text.debugDescription))")
        view.engineDidChange()
        view.insertText("title: a", replacementRange: NSRange(location: NSNotFound, length: 0))
        check(view.text.hasPrefix("---\ntitle: a\n---"), "typing the new property")
        view.propertiesCollapsed = true
        check(engine.propertiesCollapsed, "propertiesCollapsed")
        view.propertiesCollapsed = false
        view.showsEmptyPropertiesBar = false
        _ = barHeight

        // Folding: a user fold is reported; the host's own setting is not; going to a heading inside opens it.
        var folded: [[Int]] = []
        view.onFoldChange = { folded.append($0) }
        view.setText("# A\n\none\n\n## B\n\ntwo\n\n# C\n\nthree\n")
        view.select(NSRange(location: 6, length: 0))
        if let ev = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [.command, .option], timestamp: 0, windowNumber: win.windowNumber,
                                     context: nil, characters: "[", charactersIgnoringModifiers: "[", isARepeat: false, keyCode: 33) {
            _ = view.performKeyEquivalent(with: ev)
        }
        check(folded == [[0]] && engine.folds == [0], "⌘⌥[ folds the section and onFoldChange reports it (\(folded))")
        let b = (view.text as NSString).range(of: "## B").location
        view.scrollTo(position: b)
        check(engine.folds.isEmpty && folded.last == [], "scrollTo(position:) into a folded section opens it")
        engine.folds = [0]
        view.engineDidChange()
        check(folded.count == 2 && engine.folds == [0], "setting folds is not reported back")
        view.onFoldChange = nil

        engine.setPage(top: 24, left: 24, bottom: 24, right: 24, maxWidth: 300)
        view.refresh()
        check(abs(engine.contentX - (24 + (640 - 48 - 300) / 2)) < 1, "page margins and centred column (x \(engine.contentX))")
    }

    private static func staticView() {
        let view = MarkdownStaticView()
        view.markdown = "**粗体** 和 [链接](https://example.com)\n\n- a\n- b\n"
        let h = view.height(forWidth: 400)
        check(h > 40, "height(forWidth:) \(h)")
        view.engine.setPage(top: 10, left: 0, bottom: 10, right: 0, maxWidth: 0)
        view.refresh()
        let h2 = view.height(forWidth: 400)
        check(abs(h2 - (h + 20)) < 0.5, "height = top + content + bottom (\(h) → \(h2))")
        view.frame = NSRect(x: 0, y: 0, width: 400, height: h2)
        _ = window(view)
        view.selectAll(nil)
        check(view.selectedText == view.markdown, "select all / selectedText in a read-only view")
        view.engine.insert("x")
        check(view.markdown.hasPrefix("**粗体**"), "read-only: typing does not change the text")
        var clicked: MDEngine.Link?
        view.onLinkClick = { clicked = $0; return true }
        let at = (view.markdown as NSString).range(of: "链接")
        if let r = view.engine.rangeRects(at).first,
           let ev = NSEvent.mouseEvent(with: .leftMouseDown, location: view.convert(NSPoint(x: r.midX, y: r.midY), to: nil),
                                       modifierFlags: [], timestamp: 0, windowNumber: view.window?.windowNumber ?? 0, context: nil,
                                       eventNumber: 0, clickCount: 1, pressure: 1) {
            view.mouseDown(with: ev)
        }
        check(clicked?.target == "https://example.com", "plain click on a link in a read-only view")
        view.acceptsMouse = false
        check(view.hitTest(NSPoint(x: 10, y: 10)) == nil && view.trackingAreas.isEmpty, "acceptsMouse = false: no hits, no tracking")
        view.acceptsMouse = true
        view.setHighlights([(NSRange(location: 0, length: 6), .systemYellow)])
        view.purgeCaches()
        check(abs(view.height(forWidth: 400) - h2) < 0.5, "purgeCaches, then the same height")
    }

    private static func footnotesAndHTML() {
        let view = MarkdownStaticView()
        view.markdown = "正文[^1]，还有[文档][d]。\n\n[^1]: 脚注内容\n\n[d]: https://e.com/doc\n"
        let h = view.height(forWidth: 400)
        view.frame = NSRect(x: 0, y: 0, width: 400, height: h)
        _ = window(view)
        let src = view.markdown as NSString
        // The reference is drawn as a raised "1": its definition's text and where it starts.
        if let r = view.engine.rangeRects(NSRange(location: src.range(of: "1]").location, length: 1)).first {
            let note = view.engine.footnote(at: CGPoint(x: r.midX, y: r.midY))
            check(note?.text == "脚注内容" && note?.position == src.range(of: "脚注内容").location,
                  "footnote(at:): the definition's text and position (\(String(describing: note)))")
        } else {
            check(false, "footnote reference drawn")
        }
        if let r = view.engine.rangeRects(src.range(of: "文档")).first {
            check(view.engine.link(at: CGPoint(x: r.midX, y: r.midY))?.target == "https://e.com/doc", "a reference link opens its definition's address")
        }
        check(MDEngine.markdown(fromHTML: "<p>a <b>b</b> <a href=\"https://e.com\">c</a></p>") == "a **b** [c](https://e.com)", "markdown(fromHTML:)")
        // Tags: listed (property first), and a click goes to onTagClick.
        let tagged = MarkdownStaticView()
        tagged.markdown = "---\ntags: [读书]\n---\n\n看完了 #小说 #读书\n"
        let th = tagged.height(forWidth: 400)
        tagged.frame = NSRect(x: 0, y: 0, width: 400, height: th)
        _ = window(tagged)
        check(tagged.engine.tags == ["读书", "小说"], "engine.tags (\(tagged.engine.tags))")
        var clickedTag: String?
        tagged.onTagClick = { clickedTag = $0 }
        if let r = tagged.engine.rangeRects((tagged.markdown as NSString).range(of: "#小说")).first,
           let ev = NSEvent.mouseEvent(with: .leftMouseDown, location: tagged.convert(NSPoint(x: r.midX, y: r.midY), to: nil), modifierFlags: [],
                                       timestamp: 0, windowNumber: tagged.window?.windowNumber ?? 0, context: nil, eventNumber: 0, clickCount: 1, pressure: 1) {
            tagged.mouseDown(with: ev)
        }
        check(clickedTag == "小说", "a click on a tag calls onTagClick (\(String(describing: clickedTag)))")
        // ![[note]]: the view asks resolveEmbed and lays the note out; a click on the box opens it.
        let embedding = MarkdownStaticView()
        embedding.markdown = "前\n\n![[读书#第二章]]\n"
        let bare = embedding.height(forWidth: 400)
        var asked: [String] = []
        embedding.resolveEmbed = { asked.append($0); return "# 读书\n\n## 第一章\n\none\n\n## 第二章\n\n第二章的内容很长，" + String(repeating: "很长", count: 40) }
        embedding.reloadEmbeds()
        let full = embedding.height(forWidth: 400)
        check(asked == ["读书#第二章"] && full > bare + 30, "resolveEmbed is asked once and the section is laid out (\(bare) → \(full), \(asked))")
        embedding.frame = NSRect(x: 0, y: 0, width: 400, height: full)
        _ = window(embedding)
        var opened: MDEngine.Link?
        embedding.onLinkClick = { opened = $0; return true }
        func press(_ view: NSView, _ x: CGFloat, _ y: CGFloat, clicks: Int = 1, drag: Bool = false) {
            if let ev = NSEvent.mouseEvent(with: drag ? .leftMouseDragged : .leftMouseDown, location: view.convert(NSPoint(x: x, y: y), to: nil), modifierFlags: [],
                                           timestamp: 0, windowNumber: view.window?.windowNumber ?? 0, context: nil, eventNumber: 0, clickCount: clicks, pressure: 1) {
                if drag { view.mouseDragged(with: ev) } else { view.mouseDown(with: ev) }
            }
        }
        // The box's title opens the note (its text is for selecting).
        for y in stride(from: 0.0, to: full, by: 3) where opened == nil {
            press(embedding, 40, y)
        }
        check(opened?.kind == .wiki && opened?.target == "读书#第二章", "a click on an embed's title opens its note (\(String(describing: opened)))")
        // Its text can be selected: a double click selects a word, a drag extends it; Copy is on.
        opened = nil
        press(embedding, 60, full - 60, clicks: 2)
        let word = embedding.selectedText
        check(!word.isEmpty && "第二章的内容很长，很长很长".contains(word.prefix(2)) && opened == nil, "a double click in an embedded note selects a word there (\"\(word)\")")
        press(embedding, 60, full - 85, clicks: 1)
        press(embedding, 300, full - 60, drag: true)
        let dragged = embedding.selectedText
        check(dragged.count > 4 && dragged.allSatisfy { "很长，".contains($0) }, "a drag selects its text (\"\(dragged.prefix(12))…\")")
        check(embedding.engine.hasSelection && embedding.validateMenuItem(NSMenuItem(title: "", action: #selector(NSText.copy(_:)), keyEquivalent: "")), "Copy is on for it")
        check(MDEngine.markdown(fromHTML: "<div style=\"white-space: pre\">let a = 1</div>") == nil, "a code editor's copy pastes as plain text")
        // cjkLatinSpacing: the display gets wider (more lines at the same width); the text stays as written.
        let spaced = MarkdownStaticView()
        let mixed = String(repeating: "中文abc", count: 40)
        spaced.markdown = mixed
        let narrow = spaced.height(forWidth: 300)
        spaced.cjkLatinSpacing = true
        let wide = spaced.height(forWidth: 300)
        check(wide > narrow && spaced.markdown == mixed && spaced.engine.cjkLatinSpacing,
              "cjkLatinSpacing widens only the display (\(narrow) → \(wide))")
    }

    /// Lists indented with tabs from another editor: `setText` formats them when asked, and the
    /// host hears the change.
    private static func tabIndentedLists() {
        let note = "### 权利\n\t- 政治权力\n          - 选举权\n    - 表达权\n\t- 人身权利\n"
        let engine = MDEngine(dark: false, baseSize: 15)
        let view = MarkdownEditorView(engine: engine)
        let scroll = view.makeScrollView()
        scroll.frame = NSRect(x: 0, y: 0, width: 640, height: 480)
        _ = window(scroll)
        var heard: String?
        view.onTextChange = { heard = $0 }
        view.setText(note)
        check(engine.source == note && heard == nil, "without formatsListIndentation the text stays as written")
        view.formatsListIndentation = true
        view.setText(note)
        let want = "### 权利\n- 政治权力\n  - 选举权\n  - 表达权\n- 人身权利\n"
        check(engine.source == want && heard == want, "formatsListIndentation rewrites tab-indented lists and reports it (\(engine.source.debugDescription))")
        check(engine.undo() && engine.source == note, "the formatting is undone in one step")
    }

    /// A table wider than the view scrolls sideways with a horizontal trackpad swipe over it.
    private static func wideTables() {
        let cells = (1...8).map { "这一格写了比较长的说明文字\($0)" }
        let md = "| " + (1...8).map { "第\($0)列" }.joined(separator: " | ") + " |\n|" + String(repeating: "---|", count: 8)
            + "\n| " + cells.joined(separator: " | ") + " |\n"
        let view = MarkdownStaticView()
        view.markdown = md
        let h = view.height(forWidth: 500)
        view.frame = NSRect(x: 0, y: 0, width: 500, height: h)
        let win = window(view)
        let last = (md as NSString).range(of: cells[7])
        let hidden = view.engine.rangeRects(last).isEmpty
        // A swipe to the left (content moves left): AppKit's scrollingDeltaX is negative.
        let at = win.convertPoint(toScreen: view.convert(NSPoint(x: 200, y: h / 2), to: nil))
        let screenH = NSScreen.screens.first?.frame.height ?? 0
        var moved = false
        var landed = CGPoint.zero
        if let cg = CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 2, wheel1: 0, wheel2: -3000, wheel3: 0) {
            cg.location = CGPoint(x: at.x, y: screenH - at.y)
            if let ev = NSEvent(cgEvent: cg) {
                // Where AppKit puts the synthetic event depends on the displays (several screens,
                // which one is main): check it lands on the table before judging the view.
                landed = view.convert(ev.locationInWindow, from: nil)
                view.scrollWheel(with: ev)
                moved = !view.engine.rangeRects(last).isEmpty
            }
        }
        if abs(landed.x - 200) > 2 || abs(landed.y - h / 2) > 2 {
            print("- skipped: the synthetic swipe landed at \(landed), not on the table (display setup)")
        } else {
            check(hidden && moved, "a horizontal swipe scrolls a wide table to its last column (hidden before: \(hidden), shown after: \(moved))")
        }
        // A vertical scroll is not taken (it scrolls whatever holds the view).
        let vertical = CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 2, wheel1: -40, wheel2: 0, wheel3: 0).flatMap { NSEvent(cgEvent: $0) }
        check(vertical.map { !view.engine.scrollTable(with: $0, in: view) } ?? false, "vertical scrolling over a wide table is passed on")
    }

    private static func pasting() {
        let engine = MDEngine(dark: false, baseSize: 15)
        let view = MarkdownEditorView(engine: engine)
        let scroll = view.makeScrollView()
        scroll.frame = NSRect(x: 0, y: 0, width: 640, height: 480)
        _ = window(scroll)
        let pb = NSPasteboard(name: NSPasteboard.Name("tech.xvanturing.mdtest.\(UUID().uuidString)"))
        defer { pb.releaseGlobally() }
        func put(_ items: [(NSPasteboard.PasteboardType, Any)]) {
            pb.clearContents()
            for (t, v) in items {
                if let s = v as? String { pb.setString(s, forType: t) } else if let d = v as? Data { pb.setData(d, forType: t) }
            }
        }
        view.setText("")
        put([(.html, "<p>a <b>b</b></p>"), (.string, "a b")])
        view.paste(from: pb)
        check(view.text == "a **b**", "pasting from a web page: the HTML becomes Markdown (\(view.text.debugDescription))")
        view.paste(from: pb, plain: true)
        check(view.text == "a **b**a b", "Paste and Match Style: the plain text (\(view.text.debugDescription))")
        // What these views copied pastes back as its Markdown, not as converted HTML.
        view.setText("")
        put([(.string, "x *y*"), (.html, "<p>x <em>y</em></p>"), (MarkdownEditorView.markdownType, "x *y*")])
        view.paste(from: pb)
        check(view.text == "x *y*", "the editor's own copy pastes as its Markdown")
        // In a code block: plain text.
        view.setText("```\n\n```")
        view.select(NSRange(location: 4, length: 0))
        put([(.html, "<b>b</b>"), (.string, "b")])
        view.paste(from: pb)
        check(view.text == "```\nb\n```", "in a code block: plain text (\(view.text.debugDescription))")
        // A screenshot: the host stores it and says where.
        var stored: [MDPastedImage] = []
        view.onPasteImage = { stored.append($0); return "assets/shot 1.png" }
        view.setText("")
        if let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 2, pixelsHigh: 2, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true,
                                      isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0),
           let tiff = rep.tiffRepresentation {
            put([(.tiff, tiff)])
            view.paste(from: pb)
        }
        check(view.text == "![](<assets/shot 1.png>)" && stored.first?.fileExtension == "png" && stored.first?.data != nil,
              "a pasted screenshot: onPasteImage stores it as PNG (\(view.text.debugDescription))")
        // onPasteImageMarkdown: inserted as written, and preferred when both are set.
        view.onPasteImageMarkdown = { _ in "![[shot-1a2b.png]]" }
        view.setText("")
        view.paste(from: pb)
        check(view.text == "![[shot-1a2b.png]]", "onPasteImageMarkdown is inserted as written (\(view.text.debugDescription))")
    }

    private static func customBlocks() {
        let engine = MDEngine(dark: false, baseSize: 15)
        let view = MarkdownEditorView(engine: engine)
        let scroll = view.makeScrollView()
        scroll.frame = NSRect(x: 0, y: 0, width: 640, height: 480)
        _ = window(scroll)
        let provider = WriteBackProvider()
        let blocks = MDCustomBlocks(engine: engine)
        blocks.register("plot", provider)
        view.customBlocks = blocks
        view.setText("```plot\ny = x\n```\n")
        check(provider.views == 1 && view.subviews.count == 1, "custom block gets a view over its rectangle")
        provider.context?.replaceSource("y = x^2")
        check(view.text == "```plot\ny = x^2\n```\n", "the view writes its source back")
        check(provider.views == 2, "a new source gets a new view")
        provider.context?.editSource()
        check(view.selectedRange().location == 8, "editSource puts the caret in the source")
        // Folding: the view asks to be measured again; it keeps its view, the text below moves.
        view.window?.makeFirstResponder(nil)
        view.setText("```plot\ny = x\n```\n\nbelow")
        let kept = view.subviews.first
        let made = provider.views
        let tallDoc = engine.docHeight
        provider.height = 20
        provider.context?.remeasure()
        check(provider.views == made && view.subviews.first === kept && kept?.frame.height == 20,
              "remeasure keeps the view and gives it the new height (\(String(describing: kept?.frame.height)))")
        check(abs(tallDoc - engine.docHeight - 60) < 1, "remeasure moves the text below (\(tallDoc) → \(engine.docHeight))")
        provider.height = 80
        let stat = MarkdownStaticView()
        let statBlocks = MDCustomBlocks(engine: stat.engine)
        statBlocks.register("plot", provider)
        stat.customBlocks = statBlocks
        stat.markdown = "```plot\ny = x\n```\n"
        check(stat.height(forWidth: 400) >= 80, "a custom block takes its height in a read-only view")
        // MD_API_SHOT=path: a picture of a read-only view (highlights, a custom block snapshot).
        if let out = ProcessInfo.processInfo.environment["MD_API_SHOT"] {
            let v = MarkdownStaticView()
            v.drawsBackground = true
            let b = MDCustomBlocks(engine: v.engine)
            b.register("swatch", SwatchProvider())
            v.customBlocks = b
            v.engine.setPage(top: 16, left: 16, bottom: 16, right: 16, maxWidth: 0)
            v.markdown = "## 只读视图\n\n这一段有**底色高亮**，还有 [链接](https://example.com) 和公式 $a^2+b^2=c^2$。\n\n```swatch\n#E8590C 橙\n#1971C2 蓝\n```\n"
            v.setHighlights([(NSRange(location: 12, length: 8), NSColor.systemYellow.withAlphaComponent(0.45))])
            let h = v.height(forWidth: 520)
            v.frame = NSRect(x: 0, y: 0, width: 520, height: h)
            if let rep = v.bitmapImageRepForCachingDisplay(in: v.bounds) {
                v.cacheDisplay(in: v.bounds, to: rep)
                try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: out))
            }
        }
    }

    /// Hosts whose `![[…]]` always name pictures by an id (Perch: `![[name|uuid]]`, `![[name|uuid|300]]`).
    /// Ordinary links described by the host (status icons) and addresses drawn as icons while
    /// editing (UniReader's exercise links).
    private static func linkIcons() {
        let engine = MDEngine(dark: false, baseSize: 15)
        let view = MarkdownEditorView(engine: engine)
        let scroll = view.makeScrollView()
        scroll.frame = NSRect(x: 0, y: 0, width: 640, height: 480)
        let win = window(scroll)
        win.makeFirstResponder(view)
        var asked: [String] = []
        view.resolveLink = { t in
            asked.append(t)
            return t.hasPrefix("unireader:") ? MDLinkInfo(tooltip: "做对了", symbolName: "checkmark.circle.fill", symbolColor: .systemGreen) : nil
        }
        view.collapseLinkURLs = true
        let ex = "unireader://open?ws=%2FUsers%2Fx%2F%E7%AC%94%E8%AE%B0&ex=09C0A673"
        view.setText("做题 [2024 #21](\(ex)) 和 [网页](https://e.com/a)\n\n| 题 | 链接 |\n|---|---|\n| 1 | [2024 #21](\(ex)) |\n")
        check(asked == [ex, "https://e.com/a"], "resolveLink asked once per address (\(asked))")
        check(engine.linkInfoTooltip(ex) == "做对了", "link hover text kept")
        let icons = { () -> Int in
            let list = engine.paint(y0: 0, y1: 100_000)
            guard let cmds = list.cmds else { return 0 }
            return (0..<list.cmd_count).filter { cmds[$0].kind == 11 }.count
        }
        check(icons() == 2, "an icon before each exercise link, the table's too (\(icons()))")

        // Into the link: the address is one icon.
        let text = view.text as NSString
        let inLink = text.range(of: "2024").location + 2
        view.select(NSRange(location: inLink, length: 0))
        let paren = text.range(of: "(\(ex))")
        let iconRects = engine.rangeRects(paren)
        check(iconRects.count == 1 && iconRects[0].width < 30, "the address is drawn as one small icon (\(iconRects))")
        var clicked: MDLinkURLClick?
        view.onLinkURLClick = { clicked = $0; return true }
        if let r = iconRects.first,
           let ev = NSEvent.mouseEvent(with: .leftMouseDown, location: view.convert(NSPoint(x: r.midX, y: r.midY), to: nil), modifierFlags: [],
                                       timestamp: 0, windowNumber: win.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1) {
            view.mouseDown(with: ev)
        }
        let urlRange = NSRange(location: paren.location + 1, length: paren.length - 2)
        check(clicked?.url == ex && clicked?.urlRange == urlRange && clicked?.range == paren && (clicked?.rect.width ?? 0) > 0,
              "onLinkURLClick: the address, its range and the icon's rect (\(String(describing: clicked)))")
        check(view.selectedRange() == NSRange(location: NSMaxRange(paren), length: 0), "a click on the icon puts the caret after it")
        // The host writes a new address back: the caret stays in the link, after the icon.
        let ex2 = "unireader://open?ex=NEW"
        view.replace(urlRange, with: ex2)
        let paren2 = (view.text as NSString).range(of: "(\(ex2))")
        check(paren2.location != NSNotFound && view.selectedRange() == NSRange(location: NSMaxRange(paren2), length: 0),
              "replace of the address keeps the caret after the icon (\(view.selectedRange()))")
        check(engine.rangeRects(paren2).first.map { $0.width < 30 } == true, "the new address is an icon too")
        // ← steps over the icon as one character.
        let left = String(Character(UnicodeScalar(NSLeftArrowFunctionKey)!))
        key(view, win, left, 123)
        check(view.selectedRange() == NSRange(location: paren2.location, length: 0), "← steps over the icon (\(view.selectedRange()))")
        // Asked again on reloadLinks (an exercise was done).
        asked = []
        view.reloadLinks()
        check(asked.contains(ex2) && asked.contains(ex), "reloadLinks asks again (\(asked))")
        // Off: the address is text again.
        view.collapseLinkURLs = false
        check(engine.rangeRects(paren2).first.map { $0.width > 60 } == true, "collapseLinkURLs off: the address is text")

        // The read-only view draws the status icons too.
        let sv = MarkdownStaticView()
        sv.resolveLink = { $0.hasPrefix("unireader:") ? MDLinkInfo(exists: false, symbolName: "circle") : nil }
        sv.markdown = "[2024 #21](\(ex)) and <https://e.com/b>"
        _ = sv.height(forWidth: 400)
        let list = sv.engine.paint(y0: 0, y1: 10_000)
        var n = 0
        if let c = list.cmds { n = (0..<list.cmd_count).filter { c[$0].kind == 11 }.count }
        check(n == 1, "MarkdownStaticView: the host's icon before the link (\(n))")

        // Pictures to look at (next to the app): the editor with the caret in an exercise link,
        // and a read-only view with the three states.
        view.collapseLinkURLs = true
        view.resolveLink = { t in
            switch t {
            case let s where s.hasSuffix("ok"): return MDLinkInfo(tooltip: "做对了", symbolName: "checkmark.circle.fill", symbolColor: .systemGreen)
            case let s where s.hasSuffix("bad"): return MDLinkInfo(tooltip: "做错了", symbolName: "xmark.circle.fill", symbolColor: .systemRed)
            case let s where s.hasPrefix("unireader:"): return MDLinkInfo(tooltip: "没做过", symbolName: "circle", symbolColor: .systemGray)
            default: return nil
            }
        }
        let sample = "做对的 [2024 #21](unireader://open?ex=ok)，做错的 [2023 #5](unireader://open?ex=bad)，没做过的 [2022 #1](unireader://open?ex=new)。\n\n| 年份 | 题 |\n|---|---|\n| 2024 | [第 21 题](unireader://open?ex=ok) |\n\n# 标题里的 [链接](unireader://open?ex=bad)\n"
        view.setText(sample)
        view.select(NSRange(location: (sample as NSString).range(of: "2023").location + 2, length: 0))
        let dir = Bundle.main.bundleURL.deletingLastPathComponent()
        func save(_ v: NSView, _ name: String) {
            guard let rep = v.bitmapImageRepForCachingDisplay(in: v.bounds) else { return }
            v.cacheDisplay(in: v.bounds, to: rep)
            try? rep.representation(using: .png, properties: [:])?.write(to: dir.appendingPathComponent(name))
        }
        view.display()
        save(view, "link-icons-editor.png")
        let sv2 = MarkdownStaticView()
        sv2.resolveLink = view.resolveLink
        sv2.drawsBackground = true
        sv2.markdown = sample
        sv2.frame = NSRect(x: 0, y: 0, width: 560, height: sv2.height(forWidth: 560))
        save(sv2, "link-icons-static.png")
    }

    /// Long formulas the host edits (`collapseLongMath`): a table keeps its shape with the caret at
    /// one; a click or Return on a selected one calls `onMathClick`; `replaceMath` writes back.
    private static func longMath() {
        let engine = MDEngine(dark: false, baseSize: 15)
        let view = MarkdownEditorView(engine: engine)
        let scroll = view.makeScrollView()
        scroll.frame = NSRect(x: 0, y: 0, width: 640, height: 480)
        let win = window(scroll)
        win.makeFirstResponder(view)
        let tex = "1+x+\\dfrac{x^2}{2!}+\\cdots=\\sum\\limits_{n=0}^{\\infty}\\dfrac{x^n}{n!}"
        let sample = "开头\n\n| 式子 | 说明 |\n|---|---|\n| $\(tex)$ | 指数函数 |\n| $y$ | 短的照旧 |\n\n$$\n\\int_0^1 x^2 \\, dx = \\frac{1}{3} \\quad \\text{积分的一个例子}\n$$\n"
        view.collapseLongMath = true
        view.setText(sample)
        let ns = sample as NSString
        let formula = ns.range(of: "$\(tex)$")
        let height = { engine.layout(width: view.bounds.width) }
        let h0 = height()
        let r0 = engine.rangeRects(formula)
        view.select(NSRange(location: NSMaxRange(formula), length: 0))
        check(height() == h0 && engine.rangeRects(formula) == r0, "the caret after a long formula in a cell: table unchanged (\(h0) → \(height()))")
        view.select(NSRange(location: formula.location, length: 0))
        check(height() == h0, "the caret before it: unchanged")
        // → arriving selects it; Return then calls onMathClick.
        var clicked: MDMathClick?
        view.onMathClick = { clicked = $0; return true }
        let right = String(Character(UnicodeScalar(NSRightArrowFunctionKey)!))
        key(view, win, right, 124)
        check(view.selectedRange() == formula, "→ selects the formula (\(view.selectedRange()))")
        key(view, win, "\r", 36)
        check(clicked?.tex == tex && clicked?.range == formula && clicked?.texRange == NSRange(location: formula.location + 1, length: formula.length - 2) && clicked?.isBlock == false,
              "Return on it: onMathClick with its TeX and ranges (\(String(describing: clicked)))")
        check(view.text == sample, "Return did not change the text")
        // A click on it.
        clicked = nil
        if let r = r0.first,
           let ev = NSEvent.mouseEvent(with: .leftMouseDown, location: view.convert(NSPoint(x: r.midX, y: r.midY), to: nil), modifierFlags: [],
                                       timestamp: 0, windowNumber: win.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1) {
            view.mouseDown(with: ev)
        }
        check(clicked?.range == formula && (clicked?.rect.width ?? 0) > 50, "a click calls onMathClick (\(String(describing: clicked)))")
        // The block formula.
        let block = ns.range(of: "$$\n\\int")
        view.select(NSRange(location: block.location, length: 0))
        key(view, win, right, 124)
        check(engine.selectedMath?.isBlock == true, "→ selects the block formula (\(view.selectedRange()))")
        // Writing back.
        if let c = clicked {
            check(view.replaceMath(c, tex: "e^x"), "replaceMath")
            check(view.text.contains("| $e^x$ | 指数函数 |"), "the new TeX is in the cell")
        }
        _ = MDMathClick(tex: "x", range: NSRange(location: 0, length: 3), texRange: NSRange(location: 1, length: 1), isBlock: false, rect: .zero)
        // Off: the caret opens the source again.
        view.setText(sample)
        view.collapseLongMath = false
        view.select(NSRange(location: NSMaxRange(formula) - 1, length: 0))
        check(height() != h0, "collapseLongMath off: the source opens")
        // A picture to look at: the caret right after the long formula in the cell.
        view.collapseLongMath = true
        view.select(NSRange(location: NSMaxRange(formula), length: 0))
        view.display()
        if let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) {
            view.cacheDisplay(in: view.bounds, to: rep)
            try? rep.representation(using: .png, properties: [:])?.write(to: Bundle.main.bundleURL.deletingLastPathComponent().appendingPathComponent("long-math.png"))
        }
    }

    /// Hidden content for studying (`hideContent`): eyes in a reader, show all / hide all, pictures.
    private static func hiddenContent() {
        let sample = "# 复习\n\n牛顿第二定律：||F = ma||，单位是 ||牛顿||。\n\n| 物理量 | 符号 | 单位 |\n|---|:-:|---|\n| 力 | \\|\\|F\\|\\| | \\|\\|牛顿（N）\\|\\| |\n| 加速度 | \\|\\|a\\|\\| | \\|\\|米每二次方秒\\|\\| |\n\n> [!hide] 答案\n> 物体的加速度跟作用力成正比，跟物体的质量成反比。\n> $$a = \\frac{F}{m}$$\n\n> [!hide]\n> 没写标题的也可以。\n\n下一题。\n"
        let dir = Bundle.main.bundleURL.deletingLastPathComponent()
        for dark in [false, true] {
            let sv = MarkdownStaticView()
            sv.engine.setTheme(dark: dark, baseSize: 15)
            sv.drawsBackground = true
            sv.hideContent = true
            sv.markdown = sample
            let h0 = sv.height(forWidth: 520)
            sv.frame = NSRect(x: 0, y: 0, width: 520, height: h0)
            func save(_ name: String) {
                sv.frame.size.height = sv.height(forWidth: 520)
                guard let rep = sv.bitmapImageRepForCachingDisplay(in: sv.bounds) else { return }
                sv.cacheDisplay(in: sv.bounds, to: rep)
                try? rep.representation(using: .png, properties: [:])?.write(to: dir.appendingPathComponent(name))
            }
            save(dark ? "hide-dark.png" : "hide-hidden.png")
            if dark { continue }
            sv.showAllHidden(true)
            let h1 = sv.height(forWidth: 520)
            check(h1 > h0 + 40, "showAllHidden(true): the callouts open (\(h0) → \(h1))")
            save("hide-shown.png")
            sv.showAllHidden(false)
            check(abs(sv.height(forWidth: 520) - h0) < 0.5, "showAllHidden(false): folded again")
            sv.hideContent = false
            check(sv.height(forWidth: 520) > h0 + 40, "hideContent off: ordinary callouts")
        }
    }

    /// The editor's context menu hides the selection (`||…||`) and unhides hidden text; a
    /// right-click on an eye does not show the text.
    private static func hideMenu() {
        let engine = MDEngine(dark: false, baseSize: 15)
        let view = MarkdownEditorView(engine: engine)
        let scroll = view.makeScrollView()
        scroll.frame = NSRect(x: 0, y: 0, width: 640, height: 480)
        let win = window(scroll)
        win.makeFirstResponder(view)
        let text = "单位是 牛顿 吧\n"
        view.setText(text)
        var changed = 0
        view.onTextChange = { _ in changed += 1 }
        let ns = text as NSString
        func rightClick(_ r: CGRect) -> NSMenu? {
            guard let ev = NSEvent.mouseEvent(with: .rightMouseDown, location: view.convert(NSPoint(x: r.midX, y: r.midY), to: nil), modifierFlags: [], timestamp: 0,
                                              windowNumber: win.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1) else { return nil }
            return view.menu(for: ev)
        }
        func item(_ m: NSMenu?, _ key: String) -> NSMenuItem? { m?.items.first { $0.title == MDStrings.localize(key) } }
        let word = ns.range(of: "牛顿")
        view.select(word)
        check(item(rightClick(engine.rangeRects(word).first ?? .zero), "Hide") == nil, "hideContent off: no Hide")
        view.hideContent = true
        view.select(word)
        let menu = rightClick(engine.rangeRects(word).first ?? .zero)
        check(item(menu, "Unhide") == nil, "a selection of plain text: no Unhide")
        if let hide = item(menu, "Hide") {
            _ = hide.target?.perform(hide.action, with: hide)
        } else {
            check(false, "a selection: the menu has Hide (\(menu?.items.map(\.title) ?? []))")
        }
        check(view.text == "单位是 ||牛顿|| 吧\n" && changed == 1, "Hide wraps the selection, one change (\(view.text.debugDescription))")
        // Away from it, it is an eye; a right-click there offers Unhide and leaves it hidden.
        view.select(NSRange(location: 0, length: 0))
        let start = (view.text as NSString).range(of: "||").location
        let eye = engine.rangeRects(NSRange(location: start, length: (view.text as NSString).length - start - 3)).first ?? .zero
        let menu2 = rightClick(eye)
        check(!engine.selectedRange.contains(start) || engine.selectedRange.length == 0, "the right-click put the caret next to it")
        if let unhide = item(menu2, "Unhide") {
            _ = unhide.target?.perform(unhide.action, with: unhide)
        } else {
            check(false, "on the eye: the menu has Unhide (\(menu2?.items.map(\.title) ?? []))")
        }
        check(view.text == text && changed == 2, "Unhide takes the bars off (\(view.text.debugDescription))")
        engine.undo()
        check(view.text == "单位是 ||牛顿|| 吧\n", "one undo brings the bars back")
    }

    /// Spelling is checked in the background: a misspelled word gets the spelling items in the
    /// context menu, Chinese is not flagged, Ignore Spelling takes the underline away, and a
    /// fold or a scroll does not hold the main thread up.
    private static func spelling() {
        let engine = MDEngine(dark: false, baseSize: 15)
        let view = MarkdownEditorView(engine: engine)
        let scroll = view.makeScrollView()
        scroll.frame = NSRect(x: 0, y: 0, width: 640, height: 480)
        let win = window(scroll)
        win.makeFirstResponder(view)
        var text = "# 第一节\n\nThis sentence has a wrnog word 和中文。\n\n"
        for k in 0..<300 { text += "## 小节 \(k)\n\n第 \(k) 段中文没有字母，Some Englsh txt \(k) here.\n\n" }
        view.setText(text)
        view.select(NSRange(location: 0, length: 0))
        let ns = text as NSString
        func menu(at word: NSRange) -> NSMenu? {
            let r = engine.rangeRects(word).first ?? .zero
            guard let ev = NSEvent.mouseEvent(with: .rightMouseDown, location: view.convert(NSPoint(x: r.midX, y: r.midY), to: nil), modifierFlags: [], timestamp: 0,
                                              windowNumber: win.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1) else { return nil }
            return view.menu(for: ev)
        }
        func ignoreItem(_ word: NSRange) -> NSMenuItem? { menu(at: word)?.items.first { $0.title == MDStrings.localize("Ignore Spelling") } }
        func ignoreItem(_ word: String) -> NSMenuItem? { ignoreItem(ns.range(of: word)) }
        // A right-click puts the caret in the word, and the word the caret is in is not
        // underlined: wait with the caret elsewhere, then look once.
        func settle() {
            view.select(NSRange(location: 0, length: 0))
            RunLoop.main.run(until: Date().addingTimeInterval(1.2))
        }
        settle()
        check(ignoreItem("wrnog") != nil, "a misspelled word gets Ignore Spelling in its menu")
        settle()
        check(ignoreItem("中文") == nil && ignoreItem("sentence") == nil && ignoreItem("word") == nil, "Chinese and right words are not flagged")
        settle()
        if let item = ignoreItem("wrnog") {
            _ = item.target?.perform(item.action, with: item)
            settle()
            check(ignoreItem("wrnog") == nil, "Ignore Spelling takes the word's underline away")
        }
        // Folding everything brings 300 sections' worth into view; the work after it stays off
        // the main thread (the checker used to run there, once per piece of prose).
        engine.foldAll(true)
        view.engineDidChange(scroll: false)
        var longest: CFTimeInterval = 0
        let end = Date().addingTimeInterval(1.5)
        while Date() < end {
            let t0 = CACurrentMediaTime()
            RunLoop.main.run(until: Date().addingTimeInterval(0.01))
            longest = max(longest, CACurrentMediaTime() - t0)
        }
        check(longest < 0.1, "after Fold All the main thread is never busy long (longest \(Int(longest * 1000)) ms)")
        engine.foldAll(false)
        view.engineDidChange(scroll: false)
        let later = ns.range(of: "Englsh txt 150 ")
        view.scroll(NSPoint(x: 0, y: (engine.rangeRects(later).first?.minY ?? 0) - 100))
        RunLoop.main.run(until: Date().addingTimeInterval(1.2))
        check(ignoreItem(NSRange(location: later.location, length: 6)) != nil, "after scrolling the words now in view are checked")
    }

    /// The table menu's "Don't Wrap Column": checked as the delimiter row says, switches `-` / `=`.
    private static func tableNowrapMenu() {
        let engine = MDEngine(dark: false, baseSize: 15)
        let view = MarkdownEditorView(engine: engine)
        let scroll = view.makeScrollView()
        scroll.frame = NSRect(x: 0, y: 0, width: 640, height: 480)
        let win = window(scroll)
        win.makeFirstResponder(view)
        let text = "| 名称 | 说明 |\n|:--|---|\n| 牛顿 | 力的单位 |\n"
        view.setText(text)
        func menuItem() -> NSMenuItem? {
            let r = engine.rangeRects(NSRange(location: (view.text as NSString).range(of: "牛顿").location, length: 1)).first ?? .zero
            guard let ev = NSEvent.mouseEvent(with: .rightMouseDown, location: view.convert(NSPoint(x: r.midX, y: r.midY), to: nil), modifierFlags: [], timestamp: 0,
                                              windowNumber: win.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1) else { return nil }
            return view.menu(for: ev)?.items.first { $0.title == MDStrings.localize("Don't Wrap Column") }
        }
        guard let item = menuItem() else { check(false, "a table cell's menu has Don't Wrap Column"); return }
        check(item.state == .off, "Don't Wrap Column: unchecked for `:--`")
        _ = item.target?.perform(item.action, with: item)
        check(view.text == "| 名称 | 说明 |\n|:==|---|\n| 牛顿 | 力的单位 |\n", "Don't Wrap Column writes `:==` (\(view.text.debugDescription))")
        check(menuItem()?.state == .on, "and is checked then")
        engine.undo()
        check(view.text == text, "one undo")
    }

    /// Selecting with the mouse: markers are revealed at the release, not while the button is down
    /// (the text does not move under the pointer; Obsidian).
    private static func revealOnRelease() {
        let engine = MDEngine(dark: false, baseSize: 15)
        let view = MarkdownEditorView(engine: engine)
        let scroll = view.makeScrollView()
        scroll.frame = NSRect(x: 0, y: 0, width: 640, height: 480)
        let win = window(scroll)
        win.makeFirstResponder(view)
        let text = "start\n\nsee **bold** and [link](https://e.com/x) end\n"
        view.setText(text)
        view.select(NSRange(location: 0, length: 0))
        let ns = text as NSString
        func rect(_ s: String) -> CGRect { engine.rangeRects(NSRange(location: ns.range(of: s).location, length: 1)).first ?? .zero }
        func mouse(_ type: NSEvent.EventType, _ r: CGRect) -> NSEvent? {
            NSEvent.mouseEvent(with: type, location: view.convert(NSPoint(x: r.minX + 1, y: r.midY), to: nil), modifierFlags: [], timestamp: 0,
                               windowNumber: win.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)
        }
        let end0 = rect(" end").minX
        let (b, l) = (rect("old"), rect("ink"))
        if let down = mouse(.leftMouseDown, b) { view.mouseDown(with: down) }
        check(rect(" end").minX == end0, "mouse down: no markers revealed yet")
        if let drag = mouse(.leftMouseDragged, l) { view.mouseDragged(with: drag) }
        check(rect(" end").minX == end0, "dragging into a link: still nothing moves")
        let sel = view.selectedRange()
        check(sel.location == ns.range(of: "old").location && sel.length > 5, "the drag selects (\(sel))")
        if let up = mouse(.leftMouseUp, l) { view.mouseUp(with: up) }
        check(rect(" end").minX > end0 + 20, "mouse up: the link's markers are revealed (\(end0) → \(rect(" end").minX))")
        check(view.selectedRange() == sel, "the selection stays at the release")
    }

    /// The system find bar (NSTextFinder) on the editor: shown above the text, matches in the
    /// Markdown as written, going to one opens a fold / a collapsed address, replace is undoable.
    private static func findBar() {
        let engine = MDEngine(dark: false, baseSize: 15)
        let view = MarkdownEditorView(engine: engine)
        let scroll = view.makeScrollView()
        scroll.frame = NSRect(x: 0, y: 0, width: 640, height: 480)
        let win = window(scroll)
        win.makeFirstResponder(view)
        view.usesFindBar = true
        view.collapseLinkURLs = true
        let text = "# A\n\nalpha needle\n\nsee [docs](https://e.com/needle)\n\n# B\n\nfolded needle\n"
        view.setText(text)
        let ns = text as NSString
        engine.folds = [ns.range(of: "# B").location]
        view.refresh()
        view.performTextFinderAction(tag: NSTextFinder.Action.showFindInterface.rawValue)
        check(scroll.isFindBarVisible && scroll.findBarView != nil, "the find bar shows above the text")
        check(view.string == text, "the finder searches the Markdown as written")
        check(view.contentView(at: 0, effectiveCharacterRange: UnsafeMutablePointer<NSRange>.allocate(capacity: 1)) === view, "the editor is the content view")
        let alpha = ns.range(of: "alpha")
        check(view.rects(forCharacterRange: alpha)?.isEmpty == false, "rects for a match")
        check(view.visibleCharacterRanges.first.map { NSLocationInRange(alpha.location, $0.rangeValue) } == true, "visible range")

        // Going to a match in a collapsed link address shows it as text.
        let inURL = ns.range(of: "needle", range: NSRange(location: ns.range(of: "https").location, length: 30))
        view.selectedRanges = [NSValue(range: inURL)]
        check(view.selectedRange() == inURL, "the selection is the match in the address (\(view.selectedRange()))")
        check((engine.rangeRects(inURL).first?.width ?? 0) > 25, "the address shows as text")
        // ... and in a folded section opens it.
        let folded = ns.range(of: "needle", options: .backwards)
        view.selectedRanges = [NSValue(range: folded)]
        check(engine.folds.isEmpty && !engine.rangeRects(folded).isEmpty, "a match in a folded section opens it")

        // Typing in the bar's search field, then Next (as a user does).
        let findBoard = NSPasteboard(name: .find)
        let saved = findBoard.string(forType: .string)
        func fields(_ v: NSView) -> [NSSearchField] { (v as? NSSearchField).map { [$0] } ?? v.subviews.flatMap(fields) }
        let field = scroll.findBarView.flatMap { fields($0).first }
        view.select(ns.range(of: "needle"))
        field?.stringValue = "needle"
        if let field { _ = field.target.map { NSApp.sendAction(field.action!, to: $0, from: field) } }
        RunLoop.current.run(until: Date().addingTimeInterval(0.5))
        view.performTextFinderAction(tag: NSTextFinder.Action.nextMatch.rawValue)
        RunLoop.current.run(until: Date().addingTimeInterval(0.3))
        check(field != nil, "the find bar has a search field")
        check(view.selectedRange() == inURL, "Next goes to the next match (\(view.selectedRange()), wanted \(inURL))")
        let item = NSMenuItem(title: "Next", action: #selector(MarkdownEditorView.performFindPanelAction(_:)), keyEquivalent: "")
        item.tag = NSTextFinder.Action.nextMatch.rawValue
        check(view.validateMenuItem(item), "Find Next is enabled")

        // Replace: one match, then all at once as one undo step.
        var changes = 0
        view.onTextChange = { _ in changes += 1 }
        view.replaceCharacters(in: ns.range(of: "alpha"), with: "beta")
        check(view.text.hasPrefix("# A\n\nbeta needle") && changes == 1, "replace one match")
        let now = view.text as NSString
        var all: [NSValue] = []
        var r = NSRange(location: 0, length: now.length)
        while true {
            let f = now.range(of: "needle", range: r)
            if f.location == NSNotFound { break }
            all.append(NSValue(range: f))
            r = NSRange(location: NSMaxRange(f), length: now.length - NSMaxRange(f))
        }
        let replacedHere = !view.shouldReplaceCharacters(inRanges: all, with: Array(repeating: "pin", count: all.count))
        check(replacedHere && !view.text.contains("needle") && view.text.contains("https://e.com/pin") && changes == 2,
              "Replace All: \(all.count) matches in one change (\(changes) changes)")
        _ = engine.undo()
        view.engineDidChange()
        check(view.text == now as String, "Replace All is one undo step")
        view.performTextFinderAction(tag: NSTextFinder.Action.hideFindInterface.rawValue)
        check(!scroll.isFindBarVisible, "Done hides the find bar")
        if let saved { findBoard.clearContents(); findBoard.setString(saved, forType: .string) }
    }

    /// The text inside the system's find indicator: dark on its light yellow, also in dark mode.
    private static func findIndicatorText() {
        for dark in [true, false] {
            let engine = MDEngine(dark: dark, baseSize: 15)
            let view = MarkdownEditorView(engine: engine)
            let scroll = view.makeScrollView()
            scroll.frame = NSRect(x: 0, y: 0, width: 640, height: 300)
            _ = window(scroll)
            view.usesFindBar = true
            let text = "# 一、数据冒险\n\n正文里也有 **数据** 和 [数据](https://e.com/x)\n"
            view.setText(text)
            let ns = text as NSString
            for (k, needle) in [ns.range(of: "数据"), ns.range(of: "数据", options: .backwards)].enumerated() {
                let r = engine.rangeRects(needle).first ?? .zero
                let (w, h) = (640, 300)
                guard let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: w, pixelsHigh: h, bitsPerSample: 8, samplesPerPixel: 4,
                                                 hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0),
                      let g = NSGraphicsContext(bitmapImageRep: rep) else { continue }
                let cg = g.cgContext
                cg.setFillColor(CGColor(red: 1, green: 1, blue: 0.85, alpha: 1))
                cg.fill(CGRect(x: 0, y: 0, width: w, height: h))
                cg.translateBy(x: 0, y: CGFloat(h))
                cg.scaleBy(x: 1, y: -1)
                NSGraphicsContext.saveGraphicsState()
                NSGraphicsContext.current = NSGraphicsContext(cgContext: cg, flipped: true)
                view.drawCharacters(in: needle, forContentView: view)
                NSGraphicsContext.restoreGraphicsState()
                var inside = 0, outside = 0
                for y in 0..<h {
                    for x in 0..<w {
                        guard let c = rep.colorAt(x: x, y: y), c.brightnessComponent < 0.4 else { continue }
                        if r.insetBy(dx: -1, dy: -1).contains(CGPoint(x: x, y: y)) { inside += 1 } else { outside += 1 }
                    }
                }
                check(inside > 20 && outside == 0, "find indicator text \(dark ? "dark" : "light") mode, match \(k + 1): dark glyphs in the match (\(inside)), nothing else (\(outside))")
                if dark && k == 0 {
                    try? rep.representation(using: .png, properties: [:])?.write(to: Bundle.main.bundleURL.deletingLastPathComponent().appendingPathComponent("find-indicator.png"))
                }
            }
        }
    }

    private static func wikiImages() {
        let fm = FileManager.default
        let dir = fm.temporaryDirectory.appendingPathComponent("md-api-wiki-\(ProcessInfo.processInfo.processIdentifier)", isDirectory: true)
        try? fm.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: dir) }
        func png(_ name: String, _ w: Int, _ h: Int) {
            let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
            ctx.setFillColor(CGColor(red: 0.8, green: 0.3, blue: 0.2, alpha: 1))
            ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))
            if let dest = CGImageDestinationCreateWithURL(dir.appendingPathComponent(name) as CFURL, UTType.png.identifier as CFString, 1, nil) {
                CGImageDestinationAddImage(dest, ctx.makeImage()!, nil)
                CGImageDestinationFinalize(dest)
            }
        }
        png("A1.png", 30, 20)
        png("B2.png", 200, 40)
        let view = MarkdownStaticView()
        view.engine.wikiEmbedsAreImages = true
        let loader = MDImageLoader(engine: view.engine)
        var asked: [String] = []
        loader.resolve = { source, _ in
            asked.append(source)
            let id = source.split(separator: "|").last.map(String.init) ?? ""
            return dir.appendingPathComponent("\(id).png")
        }
        view.images = loader
        view.markdown = "![[image.png|A1]]\n\n![[image.png|B2|100]]\n\n![[Demo image|C3]]\n"
        func sizes() -> [String: CGSize] {
            let h = view.height(forWidth: 400)
            var out: [String: CGSize] = [:]
            for y in stride(from: 0.0, to: h, by: 2) {
                if let hit = view.engine.image(at: CGPoint(x: 5, y: y)), let src = view.engine.imageSource(hit.id) {
                    out[src] = hit.rect.size
                }
            }
            return out
        }
        var got = sizes()
        check(asked == ["image.png|A1", "image.png|B2", "Demo image|C3"], "wikiEmbedsAreImages: resolve gets name|id, one per id (\(asked))")
        check(got["image.png|A1"] == CGSize(width: 30, height: 20) && got["image.png|B2"] == CGSize(width: 100, height: 20),
              "two pictures with one name are two images; a last |100 is the width (\(got))")
        check(got["Demo image|C3"] == nil, "a picture not there yet is a placeholder")
        // It arrives later (synced): only that one is asked again.
        png("C3.png", 60, 30)
        asked = []
        loader.reload(["Demo image|C3"])
        view.refresh()
        got = sizes()
        check(asked == ["Demo image|C3"] && got["Demo image|C3"] == CGSize(width: 60, height: 30), "MDImageLoader.reload asks again for that picture alone (\(asked), \(got))")
    }

    /// Pictures found anywhere in the notes folder by name; SVG drawn.
    private static func vaultAndSVG() {
        let fm = FileManager.default
        let vault = fm.temporaryDirectory.appendingPathComponent("md-api-vault-\(ProcessInfo.processInfo.processIdentifier)", isDirectory: true)
        defer { try? fm.removeItem(at: vault) }
        func png(_ path: String, _ w: Int, _ h: Int) {
            let url = vault.appendingPathComponent(path)
            try? fm.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
            ctx.setFillColor(CGColor(red: 0.2, green: 0.6, blue: 0.2, alpha: 1))
            ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))
            if let dest = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil) {
                CGImageDestinationAddImage(dest, ctx.makeImage()!, nil)
                CGImageDestinationFinalize(dest)
            }
        }
        png("notes/doc-folder-marker.png", 1, 1)
        png("attachments/cat.png", 30, 20)
        png("other/img/dog.png", 40, 10)
        png("notes/dup.png", 11, 11)
        png("x/dup.png", 22, 22)
        png(".obsidian/hidden.png", 5, 5)
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"120\" height=\"60\"><rect width=\"120\" height=\"60\" fill=\"#1971C2\"/></svg>"
        try? fm.createDirectory(at: vault.appendingPathComponent("art"), withIntermediateDirectories: true)
        try? svg.write(to: vault.appendingPathComponent("art/logo.svg"), atomically: true, encoding: .utf8)
        let notes = vault.appendingPathComponent("notes", isDirectory: true)
        let v = MDVault(root: vault)
        let rel = { (u: URL?) in u.map { String($0.path.dropFirst(vault.standardizedFileURL.path.count)) } ?? "nil" }
        check(rel(v.find("cat.png", near: notes)) == "/attachments/cat.png", "MDVault finds a picture by name (\(rel(v.find("cat.png", near: notes))))")
        check(rel(v.find("img/dog.png")) == "/other/img/dog.png" && v.find("zz/dog.png") == nil, "a path written in part matches the end of the file's path")
        check(rel(v.find("dup.png", near: notes)) == "/notes/dup.png", "of two with one name, the one in the document's folder")
        check(v.find("hidden.png") == nil && v.find("missing.png") == nil && v.find("../cat.png") == nil, "hidden folders, missing files and .. are not found")
        // The loader looks there when the picture is not next to the document; SVG is drawn.
        let view = MarkdownStaticView()
        let loader = MDImageLoader(engine: view.engine)
        loader.reset(baseURL: notes)
        loader.vault = v
        view.images = loader
        view.markdown = "![[cat.png]]\n\n![[logo.svg]]\n"
        let h = view.height(forWidth: 400)
        view.frame = NSRect(x: 0, y: 0, width: 400, height: h)
        let w = window(view)
        defer { w.contentView = nil }
        var sizes: [CGSize] = []
        var svgRect: CGRect?
        for y in stride(from: 0.0, to: h, by: 2) {
            if let hit = view.engine.image(at: CGPoint(x: 5, y: y)), !sizes.contains(hit.rect.size) {
                sizes.append(hit.rect.size)
                if view.engine.imageSource(hit.id) == "logo.svg" { svgRect = hit.rect }
            }
        }
        check(sizes.contains(CGSize(width: 30, height: 20)), "a picture not next to the document is found in the vault (\(sizes))")
        check(sizes.contains(CGSize(width: 120, height: 60)), "an SVG has its own size")
        if let r = svgRect, let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) {
            view.cacheDisplay(in: view.bounds, to: rep)
            let scale = CGFloat(rep.pixelsWide) / view.bounds.width
            let c = rep.colorAt(x: Int((r.midX) * scale), y: Int((r.midY) * scale))
            check((c?.blueComponent ?? 0) > 0.6 && (c?.redComponent ?? 1) < 0.3, "the SVG is drawn (\(String(describing: c)))")
        }
    }

    /// A scroll view with a top inset (the text scrolls under a toolbar): nothing ends up under it.
    private static func contentInsets() {
        let top: CGFloat = 52
        let sv = NSScrollView(frame: NSRect(x: 0, y: 0, width: 500, height: 400))
        sv.automaticallyAdjustsContentInsets = false
        sv.contentInsets = NSEdgeInsets(top: top, left: 0, bottom: 0, right: 0)
        let view = MarkdownEditorView(engine: MDEngine(dark: false, baseSize: 15))
        sv.documentView = view
        let w = window(sv)
        defer { w.contentView = nil }
        let paras = (1...40).map { "## 第 \($0) 节\n\n" + String(repeating: "正文内容，", count: 30) }.joined(separator: "\n\n")
        view.setText(paras)
        let clip = sv.contentView
        let seenTop = { clip.bounds.minY + top }
        let seenBottom = { clip.bounds.maxY }
        check(abs(clip.bounds.minY + top) < 0.5, "opened at the top: the first line below the toolbar (clip y \(clip.bounds.minY))")
        // To a heading: just below the toolbar.
        let ns = paras as NSString
        let h30 = ns.range(of: "## 第 30 节").location
        view.scrollTo(position: h30)
        let y30 = view.engine.y(of: h30)
        check(y30 >= seenTop() - 0.5 && y30 <= seenTop() + 40, "scrollTo(position:) puts the heading below the toolbar (heading \(y30), seen from \(seenTop()))")
        // The caret followed into view: not under the toolbar.
        let h5 = ns.range(of: "## 第 5 节").location
        view.select(NSRange(location: h5 + 3, length: 0))
        if let r = view.engine.caretRect {
            check(r.minY >= seenTop() - 0.5 && r.maxY <= seenBottom() + 0.5, "a selection scrolled to is below the toolbar (caret \(r.minY)…\(r.maxY), seen \(seenTop())…\(seenBottom()))")
        }
        // A page: what is seen, the toolbar excluded.
        let before = clip.bounds.minY
        view.doCommand(by: #selector(NSResponder.scrollPageDown(_:)))
        let moved = clip.bounds.minY - before
        let seen = clip.bounds.height - top
        check(abs(moved - seen * 0.9) < 1, "a page down moves 90% of what is seen (\(moved) of \(seen))")
        // A short note fits: it does not scroll.
        view.setText("短的一段")
        check(abs(view.frame.height - (clip.bounds.height - top)) < 0.5 && abs(clip.bounds.minY + top) < 0.5, "a short note does not scroll under the toolbar (height \(view.frame.height) in \(clip.bounds.height), clip y \(clip.bounds.minY))")
        // From further down, to the very top: the first line below the toolbar, not under it.
        view.setText(paras)
        view.scrollTo(position: ns.range(of: "## 第 20 节").location)
        view.scrollTo(position: 0)
        check(abs(clip.bounds.minY + top) < 0.5, "scrollTo(position: 0) goes back to the top (clip y \(clip.bounds.minY))")
    }

    /// onDrawBackground: called with the rectangle drawn, under the text.
    private static func backgroundPattern() {
        for kind in 0..<2 {
            let v: NSView
            var calls: [CGRect] = []
            let fill: (CGContext, CGRect) -> Void = { ctx, r in
                calls.append(r)
                ctx.setFillColor(CGColor(red: 0, green: 1, blue: 0, alpha: 1))
                ctx.fill(r)
            }
            if kind == 0 {
                let e = MarkdownEditorView(engine: MDEngine(dark: false, baseSize: 15))
                e.setText("# 标题\n\n正文")
                e.onDrawBackground = fill
                v = e
            } else {
                let s = MarkdownStaticView()
                s.markdown = "# 标题\n\n正文"
                s.onDrawBackground = fill
                v = s
            }
            v.frame = NSRect(x: 0, y: 0, width: 300, height: 200)
            // The editor lays out in a scroll view (its width is the clip view's).
            let host: NSView
            if let e = v as? MarkdownEditorView {
                let sv = NSScrollView(frame: NSRect(x: 0, y: 0, width: 300, height: 200))
                sv.documentView = e
                host = sv
            } else {
                host = v
            }
            let w = window(host)
            (v as? MarkdownEditorView)?.refresh()
            defer { w.contentView = nil }
            guard let rep = v.bitmapImageRepForCachingDisplay(in: v.bounds) else { continue }
            v.cacheDisplay(in: v.bounds, to: rep)
            // A corner far from the text shows the pattern; the text is drawn over it.
            let corner = rep.colorAt(x: rep.pixelsWide - 4, y: rep.pixelsHigh - 4)
            var dark = 0
            for x in stride(from: 0, to: rep.pixelsWide, by: 2) {
                for y in stride(from: 0, to: rep.pixelsHigh / 3, by: 2) where (rep.colorAt(x: x, y: y)?.greenComponent ?? 1) < 0.5 { dark += 1 }
            }
            let name = kind == 0 ? "MarkdownEditorView" : "MarkdownStaticView"
            check(!calls.isEmpty && (corner?.greenComponent ?? 0) > 0.8 && (corner?.redComponent ?? 1) < 0.6 && (corner?.blueComponent ?? 1) < 0.6 && dark > 20,
                  "\(name).onDrawBackground draws under the text (\(calls.count) calls, corner \(String(describing: corner)), \(dark) text pixels)")
        }
    }

    /// Pictures: a click goes to onImageClick or the built-in viewer; an animated picture on
    /// screen shows its next frame.
    private static func pictures() {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("md-api-pictures-\(ProcessInfo.processInfo.processIdentifier)", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        // A two-frame GIF: red, then blue, 60 ms each.
        let gif = dir.appendingPathComponent("anim.gif")
        if let dest = CGImageDestinationCreateWithURL(gif as CFURL, UTType.gif.identifier as CFString, 2, nil) {
            for c in [CGColor(red: 1, green: 0, blue: 0, alpha: 1), CGColor(red: 0, green: 0, blue: 1, alpha: 1)] {
                let ctx = CGContext(data: nil, width: 40, height: 40, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
                ctx.setFillColor(c)
                ctx.fill(CGRect(x: 0, y: 0, width: 40, height: 40))
                CGImageDestinationAddImage(dest, ctx.makeImage()!, [kCGImagePropertyGIFDictionary: [kCGImagePropertyGIFDelayTime: 0.06]] as CFDictionary)
            }
            CGImageDestinationFinalize(dest)
        }
        let v = MarkdownStaticView()
        let loader = MDImageLoader(engine: v.engine)
        loader.reset(baseURL: dir)
        loader.animates = true
        v.images = loader
        v.markdown = "前\n\n![动图](anim.gif)\n\n后\n"
        let h = v.height(forWidth: 400)
        v.frame = NSRect(x: 0, y: 0, width: 400, height: h)
        let w = window(v)
        var hit: (id: UInt32, rect: CGRect)?
        for y in stride(from: 0.0, to: h, by: 2) where hit == nil {
            hit = v.engine.image(at: CGPoint(x: 20, y: y))
        }
        check(hit.map { abs($0.rect.width - 40) < 0.5 } == true, "engine.image(at:) finds the picture (\(String(describing: hit?.rect)))")
        guard let hit else { return }
        // Frames by time; drawing it schedules the next one.
        let first = loader.picture(hit.id)
        RunLoop.main.run(until: Date().addingTimeInterval(0.08))
        let second = loader.picture(hit.id)
        check(first != nil && second != nil && first !== second, "an animated picture shows its next frame after its delay")
        var framed: [CGRect] = []
        let viewHandler = loader.onFrame
        loader.onFrame = { framed += $0; viewHandler?($0) }
        if let rep = v.bitmapImageRepForCachingDisplay(in: v.bounds) {
            v.cacheDisplay(in: v.bounds, to: rep)
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.2))
        check(framed.contains { $0.intersects(hit.rect) }, "drawn on screen, it is drawn again at its next frame (\(framed))")
        loader.animates = false
        check(loader.picture(hit.id) === loader.picture(hit.id), "with animation off: its first frame")
        loader.animates = true
        // A click: onImageClick, else the viewer.
        func click() {
            if let ev = NSEvent.mouseEvent(with: .leftMouseDown, location: v.convert(NSPoint(x: hit.rect.midX, y: hit.rect.midY), to: nil), modifierFlags: [],
                                           timestamp: 0, windowNumber: w.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1) {
                v.mouseDown(with: ev)
            }
        }
        var clicked: MDImageClick?
        v.onImageClick = { clicked = $0; return true }
        click()
        check(clicked?.source == "anim.gif" && clicked?.id == hit.id, "a click on a picture calls onImageClick (\(String(describing: clicked?.source)))")
        v.onImageClick = nil
        MDImageViewer.showsWindows = false
        let before = MDImageViewer.windows.count
        click()
        let viewer = MDImageViewer.windows.last
        check(MDImageViewer.windows.count == before + 1 && viewer?.title == "anim.gif", "without it the picture opens in the viewer (\(String(describing: viewer?.title)))")
        viewer?.cancelOperation(nil)
        check(MDImageViewer.windows.count == before, "Esc closes the viewer")
    }

    final class WriteBackProvider: MDCustomBlockProvider {
        var views = 0
        var context: MDCustomBlockContext?
        var height: CGFloat = 80
        func height(source: String, width: CGFloat) -> CGFloat { height }
        func makeView(source: String, width: CGFloat, context: MDCustomBlockContext) -> NSView {
            views += 1
            self.context = context
            return NSView()
        }
    }
}
