import AppKit
import QuartzCore
import SwiftUI

enum FindAction {
    case show, next, previous, useSelection
}

/// Records every input call when ~/Library/Logs/MdDemo-input.log exists (create it to turn the
/// log on): which path a key took is the first thing to know when editing goes wrong.
enum InputLog {
    private static let url = FileManager.default.homeDirectoryForCurrentUser
        .appendingPathComponent("Library/Logs/MdDemo-input.log")
    static let enabled = FileManager.default.fileExists(atPath: url.path)

    static func write(_ line: @autoclosure () -> String) {
        guard enabled, let h = try? FileHandle(forWritingTo: url) else { return }
        h.seekToEndOfFile()
        h.write(Data("\(Date().timeIntervalSince1970) \(line())\n".utf8))
        try? h.close()
    }
}

/// The editor view. The Rust engine owns the text, the selection, layout and every editing rule;
/// this view only forwards input (keys, input method, mouse, menu actions), draws the engine's
/// commands, blinks the caret, keeps it visible, and runs the system spell checker over the
/// prose ranges the engine reports.
final class MarkdownDocumentView: NSView, NSTextInputClient, NSMenuItemValidation, NSServicesMenuRequestor {
    var engine: MdEngineRef?
    var fontCache: FontCache?
    /// Loads the pictures the engine asks for; nil = images stay placeholders.
    var images: ImageLibrary?
    /// Measures and shows custom blocks (registered fence languages); nil = none registered.
    var customBlocks: CustomBlockHost?
    /// Says what a `[[target]]` is: exists (else drawn grey), text to show, hover text.
    var resolveWiki: ((String) -> (exists: Bool, display: String?, tooltip: String?))?
    var onLayout: (() -> Void)?
    var onDraw: ((Double) -> Void)?
    var onTextChange: (() -> Void)?
    var onFind: ((FindAction) -> Void)?
    /// A link was ⌘-clicked (or clicked in a read-only view). Web addresses are opened in the
    /// browser when this is nil or returns false.
    var onLinkClick: ((MdEngineRef.Link) -> Bool)?

    var spellCheck = true {
        didSet {
            misspelled = []
            if spellCheck { scheduleSpellCheck() }
            needsDisplay = true
        }
    }

    private var lastWidth: CGFloat = -1
    private var caretOn = true
    private var blink: Timer?
    private var lastRevision: UInt64 = 0
    private var misspelled: [NSRange] = []
    /// Set while a key event is being handled, so one key is never handled twice.
    private var handledKey = false
    private var spellWork: DispatchWorkItem?
    private let spellTag = NSSpellChecker.uniqueSpellDocumentTag()

    override var isFlipped: Bool { true }
    override var acceptsFirstResponder: Bool { true }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    // MARK: Layout

    func relayout(force: Bool = false) {
        guard let engine, let clip = enclosingScrollView?.contentView else { return }
        let width = clip.bounds.width
        guard width > 0, force || abs(width - lastWidth) > 0.5 else { return }
        lastWidth = width
        var height = engine.layout(width: width)
        if serveHosts() {
            height = engine.layout(width: width)
        }
        customBlocks?.sync(in: self)
        setFrameSize(NSSize(width: width, height: max(height, clip.bounds.height)))
        needsDisplay = true
        scheduleSpellCheck()
        onLayout?()
    }

    /// After the engine changed the text or the selection (it has already laid out again).
    func engineDidChange() {
        guard let engine, let clip = enclosingScrollView?.contentView else { return }
        // An edit may have added an image source or custom block (the engine laid out already).
        if serveHosts() {
            _ = engine.layout(width: clip.bounds.width)
        }
        customBlocks?.sync(in: self)
        setFrameSize(NSSize(width: frame.width, height: max(engine.docHeight, clip.bounds.height)))
        needsDisplay = true
        caretOn = true
        restartBlink()
        if let r = engine.caretRect {
            scrollToVisible(r.insetBy(dx: -8, dy: -24))
        }
        inputContext?.invalidateCharacterCoordinates()
        onLayout?()
        if engine.revision != lastRevision {
            lastRevision = engine.revision
            misspelled = [] // positions moved; checked again shortly
            onTextChange?()
        }
        scheduleSpellCheck()
    }

    /// Answers the engine's image and custom block requests; true when it must lay out again.
    private func serveHosts() -> Bool {
        let a = images?.serve() ?? false
        let b = customBlocks?.serve() ?? false
        var c = false
        if let engine, let resolve = resolveWiki {
            while let (id, target) = engine.nextWikiRequest() {
                let r = resolve(target)
                engine.setWiki(id, exists: r.exists, display: r.display, tooltip: r.tooltip)
                c = true
            }
        }
        return a || b || c
    }

    func documentReplaced() {
        lastRevision = engine?.revision ?? 0
        misspelled = []
        relayout(force: true)
        scroll(.zero)
    }

    /// Scrolls so that a UTF-16 position (a heading) is near the top of the view.
    func scrollTo(position: Int) {
        guard let engine, let clip = enclosingScrollView?.contentView else { return }
        let y = max(0, min(engine.y(of: position) - 16, frame.height - clip.bounds.height))
        clip.scroll(to: NSPoint(x: 0, y: y))
        enclosingScrollView?.reflectScrolledClipView(clip)
    }

    func visibleAreaChanged() {
        scheduleSpellCheck()
    }

    // MARK: Drawing

    override func draw(_ dirtyRect: NSRect) {
        guard let engine, let fonts = fontCache, let ctx = NSGraphicsContext.current?.cgContext else { return }
        let t0 = CACurrentMediaTime()
        ctx.setFillColor(PaintRenderer.color(engine.background))
        ctx.fill(dirtyRect)
        let list = engine.paint(y0: dirtyRect.minY, y1: dirtyRect.maxY)
        PaintRenderer.draw(list, in: ctx, fonts: fonts, images: images)
        drawMisspellings(in: ctx, dirty: dirtyRect)
        if isFocused, caretOn, engine.selectedRange.length == 0, let r = engine.caretRect {
            ctx.setFillColor(NSColor.controlAccentColor.cgColor)
            ctx.fill(CGRect(x: r.minX, y: r.minY, width: 2, height: r.height))
        }
        onDraw?((CACurrentMediaTime() - t0) * 1000)
    }

    private func drawMisspellings(in ctx: CGContext, dirty: NSRect) {
        guard spellCheck, let engine, !misspelled.isEmpty else { return }
        ctx.saveGState()
        ctx.setStrokeColor(NSColor.systemRed.cgColor)
        ctx.setLineWidth(1.5)
        ctx.setLineDash(phase: 0, lengths: [2, 2])
        for range in misspelled {
            for r in engine.rangeRects(range) where r.intersects(dirty.insetBy(dx: 0, dy: -4)) {
                let y = r.minY + r.height * 0.84
                ctx.move(to: CGPoint(x: r.minX, y: y))
                ctx.addLine(to: CGPoint(x: r.maxX, y: y))
            }
        }
        ctx.strokePath()
        ctx.restoreGState()
    }

    private var isFocused: Bool {
        window?.isKeyWindow == true && window?.firstResponder === self
    }

    override func resetCursorRects() {
        addCursorRect(visibleRect, cursor: .iBeam)
    }

    // MARK: Spelling

    private func scheduleSpellCheck() {
        guard spellCheck else { return }
        spellWork?.cancel()
        let work = DispatchWorkItem { [weak self] in self?.runSpellCheck() }
        spellWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.35, execute: work)
    }

    /// Checks the prose visible on screen (code, formulas and link targets are skipped by the
    /// engine). The word the caret is in is left alone while typing.
    private func runSpellCheck() {
        guard spellCheck, let engine else { return }
        let vis = visibleRect.insetBy(dx: 0, dy: -300)
        let sel = engine.selectedRange
        var found: [NSRange] = []
        for r in engine.proseRanges(y0: vis.minY, y1: vis.maxY) {
            let (s, _) = engine.substring(r)
            let results = NSSpellChecker.shared.check(
                s, range: NSRange(location: 0, length: (s as NSString).length),
                types: NSTextCheckingResult.CheckingType.spelling.rawValue,
                options: nil, inSpellDocumentWithTag: spellTag, orthography: nil, wordCount: nil)
            for res in results {
                // The checker can split mixed Chinese / Latin text into "words" (`排版：parley`) and
                // flag them; Chinese is never flagged.
                let word = (s as NSString).substring(with: res.range)
                if word.unicodeScalars.contains(where: { Self.isCJK($0) }) { continue }
                let dr = NSRange(location: r.location + res.range.location, length: res.range.length)
                if sel.length == 0, sel.location >= dr.location, sel.location <= NSMaxRange(dr) { continue }
                found.append(dr)
            }
        }
        if found != misspelled {
            misspelled = found
            needsDisplay = true
        }
    }

    private static func isCJK(_ u: Unicode.Scalar) -> Bool {
        switch u.value {
        case 0x2E80...0x9FFF, 0xAC00...0xD7AF, 0xF900...0xFAFF, 0xFE30...0xFE4F, 0xFF00...0xFFEF, 0x20000...0x2FA1F: return true
        default: return false
        }
    }

    @objc private func replaceMisspelled(_ sender: NSMenuItem) {
        guard let info = sender.representedObject as? [Any], info.count == 3,
              let loc = info[0] as? Int, let len = info[1] as? Int, let word = info[2] as? String else { return }
        engine?.insert(word, replacing: NSRange(location: loc, length: len))
        engineDidChange()
    }

    @objc private func ignoreSpelling(_ sender: NSMenuItem) {
        guard let w = sender.representedObject as? String else { return }
        NSSpellChecker.shared.ignoreWord(w, inSpellDocumentWithTag: spellTag)
        runSpellCheck()
    }

    @objc private func learnSpelling(_ sender: NSMenuItem) {
        guard let w = sender.representedObject as? String else { return }
        NSSpellChecker.shared.learnWord(w)
        runSpellCheck()
    }

    // MARK: Caret blink

    override func becomeFirstResponder() -> Bool {
        restartBlink()
        needsDisplay = true
        return true
    }

    override func resignFirstResponder() -> Bool {
        blink?.invalidate()
        blink = nil
        needsDisplay = true
        return true
    }

    private func restartBlink() {
        blink?.invalidate()
        caretOn = true
        blink = Timer.scheduledTimer(withTimeInterval: 0.53, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, let r = self.engine?.caretRect else { return }
                self.caretOn.toggle()
                self.setNeedsDisplay(r.insetBy(dx: -3, dy: -1))
            }
        }
    }

    // MARK: Keyboard

    override func keyDown(with event: NSEvent) {
        InputLog.write("keyDown code=\(event.keyCode) chars=\(event.characters?.debugDescription ?? "nil") flags=\(event.modifierFlags.rawValue) marked=\(hasMarkedText())")
        // Shift+Return (not while the input method composes): new line inside the same item.
        let flags = event.modifierFlags.intersection([.shift, .command, .option, .control])
        if (event.keyCode == 36 || event.keyCode == 76), flags == .shift, !hasMarkedText() {
            engine?.command(Int(MD_SOFT_NEWLINE))
            engineDidChange()
            return
        }
        handledKey = false
        if inputContext?.handleEvent(event) == true { return }
        if !handledKey { interpretKeyEvents([event]) }
    }

    /// Cmd shortcuts work even when the app's menus do not route them here.
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        guard window?.firstResponder === self, event.modifierFlags.contains(.command) else {
            return super.performKeyEquivalent(with: event)
        }
        let shift = event.modifierFlags.contains(.shift)
        switch event.charactersIgnoringModifiers?.lowercased() {
        case "z": shift ? redo(nil) : undo(nil); return true
        case "c": copy(nil); return true
        case "x": cut(nil); return true
        case "v": paste(nil); return true
        case "a": selectAll(nil); return true
        case "f": onFind?(.show); return true
        case "g": onFind?(shift ? .previous : .next); return true
        case "e": onFind?(.useSelection); return true
        default: return super.performKeyEquivalent(with: event)
        }
    }

    /// Edit ▸ Find menu items.
    @objc func performFindPanelAction(_ sender: Any?) {
        switch (sender as? NSMenuItem)?.tag ?? 1 {
        case 2: onFind?(.next)
        case 3: onFind?(.previous)
        case 7: onFind?(.useSelection)
        default: onFind?(.show)
        }
    }

    private static let commands: [String: (Int, Bool)] = [
        "moveLeft:": (Int(MD_LEFT), false), "moveRight:": (Int(MD_RIGHT), false),
        "moveBackward:": (Int(MD_LEFT), false), "moveForward:": (Int(MD_RIGHT), false),
        "moveUp:": (Int(MD_UP), false), "moveDown:": (Int(MD_DOWN), false),
        "moveLeftAndModifySelection:": (Int(MD_LEFT), true), "moveRightAndModifySelection:": (Int(MD_RIGHT), true),
        "moveBackwardAndModifySelection:": (Int(MD_LEFT), true), "moveForwardAndModifySelection:": (Int(MD_RIGHT), true),
        "moveUpAndModifySelection:": (Int(MD_UP), true), "moveDownAndModifySelection:": (Int(MD_DOWN), true),
        "moveWordLeft:": (Int(MD_WORD_LEFT), false), "moveWordRight:": (Int(MD_WORD_RIGHT), false),
        "moveWordBackward:": (Int(MD_WORD_LEFT), false), "moveWordForward:": (Int(MD_WORD_RIGHT), false),
        "moveWordLeftAndModifySelection:": (Int(MD_WORD_LEFT), true), "moveWordRightAndModifySelection:": (Int(MD_WORD_RIGHT), true),
        "moveWordBackwardAndModifySelection:": (Int(MD_WORD_LEFT), true), "moveWordForwardAndModifySelection:": (Int(MD_WORD_RIGHT), true),
        "moveToBeginningOfLine:": (Int(MD_LINE_START), false), "moveToLeftEndOfLine:": (Int(MD_LINE_START), false),
        "moveToEndOfLine:": (Int(MD_LINE_END), false), "moveToRightEndOfLine:": (Int(MD_LINE_END), false),
        "moveToBeginningOfParagraph:": (Int(MD_LINE_START), false), "moveToEndOfParagraph:": (Int(MD_LINE_END), false),
        "moveToBeginningOfLineAndModifySelection:": (Int(MD_LINE_START), true),
        "moveToLeftEndOfLineAndModifySelection:": (Int(MD_LINE_START), true),
        "moveToEndOfLineAndModifySelection:": (Int(MD_LINE_END), true),
        "moveToRightEndOfLineAndModifySelection:": (Int(MD_LINE_END), true),
        "moveToBeginningOfDocument:": (Int(MD_DOC_START), false), "moveToEndOfDocument:": (Int(MD_DOC_END), false),
        "moveToBeginningOfDocumentAndModifySelection:": (Int(MD_DOC_START), true),
        "moveToEndOfDocumentAndModifySelection:": (Int(MD_DOC_END), true),
        "deleteBackward:": (Int(MD_DELETE_BACK), false), "deleteBackwardByDecomposingPreviousCharacter:": (Int(MD_DELETE_BACK), false),
        "deleteForward:": (Int(MD_DELETE_FORWARD), false), "deleteWordBackward:": (Int(MD_DELETE_WORD_BACK), false),
        "deleteToBeginningOfLine:": (Int(MD_DELETE_TO_LINE_START), false),
        "insertNewline:": (Int(MD_NEWLINE), false), "insertLineBreak:": (Int(MD_NEWLINE), false),
        "insertNewlineIgnoringFieldEditor:": (Int(MD_NEWLINE), false),
        "insertTab:": (Int(MD_TAB), false), "insertBacktab:": (Int(MD_BACKTAB), false),
        "selectAll:": (Int(MD_SELECT_ALL), false),
    ]

    override func doCommand(by selector: Selector) {
        let name = NSStringFromSelector(selector)
        InputLog.write("doCommand \(name)")
        handledKey = true
        if let (c, extend) = Self.commands[name] {
            engine?.command(c, extend: extend)
            engineDidChange()
            return
        }
        switch name {
        case "scrollPageUp:", "pageUp:": scroll(by: -visibleRect.height * 0.9)
        case "scrollPageDown:", "pageDown:": scroll(by: visibleRect.height * 0.9)
        case "cancelOperation:", "noop:": break
        default: super.doCommand(by: selector)
        }
    }

    private func scroll(by dy: CGFloat) {
        var r = visibleRect
        r.origin.y += dy
        scrollToVisible(r)
    }

    // MARK: NSTextInputClient

    func insertText(_ string: Any, replacementRange: NSRange) {
        let s = (string as? NSAttributedString)?.string ?? (string as? String) ?? ""
        InputLog.write("insertText \(s.debugDescription) replacement=\(replacementRange)")
        handledKey = true
        engine?.insert(s, replacing: replacementRange)
        engineDidChange()
    }

    func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        let s = (string as? NSAttributedString)?.string ?? (string as? String) ?? ""
        InputLog.write("setMarkedText \(s.debugDescription) selected=\(selectedRange) replacement=\(replacementRange)")
        handledKey = true
        engine?.setMarked(s, selected: selectedRange, replacing: replacementRange)
        engineDidChange()
    }

    func unmarkText() {
        InputLog.write("unmarkText")
        engine?.unmark()
        engineDidChange()
    }

    func selectedRange() -> NSRange {
        engine?.selectedRange ?? NSRange(location: 0, length: 0)
    }

    func markedRange() -> NSRange {
        engine?.markedRange ?? NSRange(location: NSNotFound, length: 0)
    }

    func hasMarkedText() -> Bool {
        engine?.markedRange != nil
    }

    func attributedSubstring(forProposedRange range: NSRange, actualRange: NSRangePointer?) -> NSAttributedString? {
        guard let engine else { return nil }
        let (s, actual) = engine.substring(range)
        actualRange?.pointee = actual
        return NSAttributedString(string: s)
    }

    func validAttributesForMarkedText() -> [NSAttributedString.Key] { [] }

    func firstRect(forCharacterRange range: NSRange, actualRange: NSRangePointer?) -> NSRect {
        guard let engine, let window, let r = engine.firstRect(range) else { return .zero }
        actualRange?.pointee = range
        return window.convertToScreen(convert(r, to: nil))
    }

    func characterIndex(for point: NSPoint) -> Int {
        guard let engine, let window else { return NSNotFound }
        let p = convert(window.convertPoint(fromScreen: point), from: nil)
        return engine.index(at: p)
    }

    // MARK: Services (also the Writing Tools panel)

    override func validRequestor(forSendType sendType: NSPasteboard.PasteboardType?, returnType: NSPasteboard.PasteboardType?) -> Any? {
        let hasSelection = (engine?.selectedRange.length ?? 0) > 0
        let sendOK = sendType == nil || (sendType == .string && hasSelection)
        let returnOK = returnType == nil || returnType == .string
        if sendOK, returnOK, sendType != nil || returnType != nil {
            return self
        }
        return super.validRequestor(forSendType: sendType, returnType: returnType)
    }

    func writeSelection(to pboard: NSPasteboard, types: [NSPasteboard.PasteboardType]) -> Bool {
        guard let s = engine?.selectedText, !s.isEmpty else { return false }
        pboard.clearContents()
        return pboard.setString(s, forType: .string)
    }

    func readSelection(from pboard: NSPasteboard) -> Bool {
        guard let s = pboard.string(forType: .string) else { return false }
        engine?.insert(s)
        engineDidChange()
        return true
    }

    // MARK: Mouse

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        let p = convert(event.locationInWindow, from: nil)
        // Typora: ⌘-click opens a link; a plain click puts the caret in it to edit.
        if event.modifierFlags.contains(.command), event.clickCount == 1, let link = engine?.link(at: p) {
            open(link)
            return
        }
        engine?.mouseDown(p, clicks: event.clickCount, shift: event.modifierFlags.contains(.shift))
        engineDidChange()
    }

    private func open(_ link: MdEngineRef.Link) {
        if onLinkClick?(link) == true { return }
        guard link.kind == .url, let url = URL(string: link.target), let scheme = url.scheme?.lowercased(),
              ["http", "https", "mailto"].contains(scheme)
        else { NSSound.beep(); return }
        NSWorkspace.shared.open(url)
    }

    // MARK: Pointer shape over links (⌘ held)

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseMoved, .activeInKeyWindow, .inVisibleRect, .cursorUpdate],
                                       owner: self, userInfo: nil))
    }

    override func mouseMoved(with event: NSEvent) {
        updatePointer(at: convert(event.locationInWindow, from: nil), flags: event.modifierFlags)
    }

    override func flagsChanged(with event: NSEvent) {
        super.flagsChanged(with: event)
        guard let window else { return }
        updatePointer(at: convert(window.mouseLocationOutsideOfEventStream, from: nil), flags: event.modifierFlags)
    }

    override func cursorUpdate(with event: NSEvent) {
        updatePointer(at: convert(event.locationInWindow, from: nil), flags: event.modifierFlags)
    }

    private func updatePointer(at p: CGPoint, flags: NSEvent.ModifierFlags) {
        guard bounds.contains(p) else { return }
        let link = engine?.link(at: p)
        if flags.contains(.command), link != nil {
            NSCursor.pointingHand.set()
        } else {
            NSCursor.iBeam.set()
        }
        // Hover text the host gave for a [[…]] target.
        let tip = link.flatMap { $0.kind == .wiki ? engine?.wikiTooltip($0.target) : nil }
        if toolTip != tip { toolTip = tip }
    }

    override func mouseDragged(with event: NSEvent) {
        autoscroll(with: event)
        let p = convert(event.locationInWindow, from: nil)
        engine?.mouseDragged(p)
        engineDidChange()
    }

    /// Right-click: spelling suggestions, editing, and table operations when in a table.
    override func menu(for event: NSEvent) -> NSMenu? {
        guard let engine else { return nil }
        window?.makeFirstResponder(self)
        let p = convert(event.locationInWindow, from: nil)
        let index = engine.index(at: p)
        let sel = engine.selectedRange
        if !(sel.length > 0 && index >= sel.location && index <= NSMaxRange(sel)) {
            engine.mouseDown(p, clicks: 1, shift: false)
            engineDidChange()
        }
        let menu = NSMenu()
        menu.autoenablesItems = false
        func add(_ title: String, _ action: Selector?, enabled: Bool = true, tag: Int = 0, object: Any? = nil, to m: NSMenu? = nil) {
            let item = NSMenuItem(title: title, action: action, keyEquivalent: "")
            item.target = self
            item.isEnabled = enabled
            item.tag = tag
            item.representedObject = object
            (m ?? menu).addItem(item)
        }
        if spellCheck, let bad = misspelled.first(where: { index >= $0.location && index <= NSMaxRange($0) }) {
            let (word, _) = engine.substring(bad)
            let guesses = NSSpellChecker.shared.guesses(
                forWordRange: NSRange(location: 0, length: (word as NSString).length), in: word,
                language: nil, inSpellDocumentWithTag: spellTag) ?? []
            if guesses.isEmpty { add(L("No Guesses Found"), nil, enabled: false) }
            for g in guesses.prefix(6) {
                add(g, #selector(replaceMisspelled(_:)), object: [bad.location, bad.length, g] as [Any])
            }
            menu.addItem(.separator())
            add(L("Ignore Spelling"), #selector(ignoreSpelling(_:)), object: word)
            add(L("Learn Spelling"), #selector(learnSpelling(_:)), object: word)
            menu.addItem(.separator())
        }
        let hasSel = engine.selectedRange.length > 0
        add(L("Cut"), #selector(cut(_:)), enabled: hasSel)
        add(L("Copy"), #selector(copy(_:)), enabled: hasSel)
        add(L("Paste"), #selector(paste(_:)), enabled: NSPasteboard.general.string(forType: .string) != nil)
        if let t = engine.tableState {
            menu.addItem(.separator())
            add(L("Insert Row Above"), #selector(tableAction(_:)), enabled: t.row > 0, tag: Int(MD_TABLE_ROW_ABOVE))
            add(L("Insert Row Below"), #selector(tableAction(_:)), tag: Int(MD_TABLE_ROW_BELOW))
            add(L("Insert Column Left"), #selector(tableAction(_:)), tag: Int(MD_TABLE_COL_LEFT))
            add(L("Insert Column Right"), #selector(tableAction(_:)), tag: Int(MD_TABLE_COL_RIGHT))
            add(L("Delete Row"), #selector(tableAction(_:)), enabled: t.row > 0 && t.rows > 1, tag: Int(MD_TABLE_DELETE_ROW))
            add(L("Delete Column"), #selector(tableAction(_:)), enabled: t.cols > 1, tag: Int(MD_TABLE_DELETE_COL))
            menu.addItem(.separator())
            add(L("Move Row Up"), #selector(tableAction(_:)), enabled: t.row > 1, tag: Int(MD_TABLE_MOVE_ROW_UP))
            add(L("Move Row Down"), #selector(tableAction(_:)), enabled: t.row > 0 && t.row + 1 < t.rows, tag: Int(MD_TABLE_MOVE_ROW_DOWN))
            add(L("Move Column Left"), #selector(tableAction(_:)), enabled: t.col > 0, tag: Int(MD_TABLE_MOVE_COL_LEFT))
            add(L("Move Column Right"), #selector(tableAction(_:)), enabled: t.col + 1 < t.cols, tag: Int(MD_TABLE_MOVE_COL_RIGHT))
            let alignItem = NSMenuItem(title: L("Align Column"), action: nil, keyEquivalent: "")
            let sub = NSMenu()
            sub.autoenablesItems = false
            add(L("Align Left"), #selector(tableAction(_:)), tag: Int(MD_TABLE_ALIGN_LEFT), to: sub)
            add(L("Align Center"), #selector(tableAction(_:)), tag: Int(MD_TABLE_ALIGN_CENTER), to: sub)
            add(L("Align Right"), #selector(tableAction(_:)), tag: Int(MD_TABLE_ALIGN_RIGHT), to: sub)
            add(L("No Alignment"), #selector(tableAction(_:)), tag: Int(MD_TABLE_ALIGN_NONE), to: sub)
            let current = engine.tableAlign
            for item in sub.items { item.state = item.tag == current ? .on : .off }
            alignItem.submenu = sub
            menu.addItem(alignItem)
        }
        return menu
    }

    @objc private func tableAction(_ sender: NSMenuItem) {
        if engine?.tableOp(sender.tag) == true { engineDidChange() }
    }

    // MARK: Menu actions

    @objc func copy(_ sender: Any?) {
        guard let s = engine?.selectedText, !s.isEmpty else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(s, forType: .string)
        // HTML too, so a copied table pastes as a table in Numbers / Excel / Word.
        NSPasteboard.general.setString(MdEngineRef.html(s), forType: .html)
    }

    @objc func cut(_ sender: Any?) {
        guard let engine, engine.selectedRange.length > 0 else { return }
        copy(sender)
        engine.command(Int(MD_DELETE_BACK))
        engineDidChange()
    }

    @objc func paste(_ sender: Any?) {
        guard let s = NSPasteboard.general.string(forType: .string) else { return }
        engine?.insert(s)
        engineDidChange()
    }

    @objc override func selectAll(_ sender: Any?) {
        engine?.command(Int(MD_SELECT_ALL))
        engineDidChange()
    }

    @objc func undo(_ sender: Any?) {
        if engine?.undo() == true { engineDidChange() }
    }

    @objc func redo(_ sender: Any?) {
        if engine?.redo() == true { engineDidChange() }
    }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        switch item.action {
        case #selector(undo(_:)): return engine?.canUndo ?? false
        case #selector(redo(_:)): return engine?.canRedo ?? false
        case #selector(copy(_:)), #selector(cut(_:)): return (engine?.selectedRange.length ?? 0) > 0
        case #selector(paste(_:)): return NSPasteboard.general.string(forType: .string) != nil
        default: return true
        }
    }
}

struct MarkdownCanvas: NSViewRepresentable {
    @ObservedObject var model: DemoModel

    func makeNSView(context: Context) -> NSScrollView {
        let scroll = NSScrollView()
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.drawsBackground = false
        let doc = MarkdownDocumentView(frame: .zero)
        doc.engine = model.engine
        doc.fontCache = model.fontCache
        doc.images = model.images
        doc.customBlocks = model.customBlocks
        doc.resolveWiki = { [weak model] target in model?.resolveWiki(target) ?? (true, nil, nil) }
        doc.onLinkClick = { [weak model] link in model?.openLink(link) ?? false }
        model.images.onChange = { [weak doc] in doc?.relayout(force: true) }
        doc.onLayout = { [weak model] in model?.refreshStats() }
        doc.onDraw = { [weak model] ms in model?.reportDraw(ms) }
        doc.onTextChange = { [weak model] in model?.textChanged() }
        doc.onFind = { [weak model] action in model?.handleFind(action) }
        scroll.documentView = doc
        scroll.contentView.postsFrameChangedNotifications = true
        scroll.contentView.postsBoundsChangedNotifications = true
        NotificationCenter.default.addObserver(
            forName: NSView.frameDidChangeNotification, object: scroll.contentView, queue: .main
        ) { [weak doc] _ in
            MainActor.assumeIsolated { doc?.relayout() }
        }
        NotificationCenter.default.addObserver(
            forName: NSView.boundsDidChangeNotification, object: scroll.contentView, queue: .main
        ) { [weak doc] _ in
            MainActor.assumeIsolated { doc?.visibleAreaChanged() }
        }
        model.documentView = doc
        DispatchQueue.main.async {
            doc.relayout(force: true)
            doc.window?.makeFirstResponder(doc)
        }
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        (scroll.documentView as? MarkdownDocumentView)?.relayout()
    }
}
