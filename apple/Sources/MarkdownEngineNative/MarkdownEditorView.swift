import AppKit
import CMarkdownEngineNative
import QuartzCore

public enum MDFindAction {
    case show, next, previous, useSelection
}

/// What the host says about a `[[target]]`.
public struct MDWikiInfo {
    /// Missing targets are drawn grey.
    public var exists: Bool
    /// Shown instead of the target when no alias is written (`[[书名#page=152]]` → `p.152`).
    public var display: String?
    /// Hover text.
    public var tooltip: String?

    public init(exists: Bool = true, display: String? = nil, tooltip: String? = nil) {
        self.exists = exists
        self.display = display
        self.tooltip = tooltip
    }
}

/// Where a context menu was asked for (passed to `menuCustomizer`).
/// An image pasted or dropped into the editor (see `MarkdownEditorView.onPasteImage`).
public struct MDPastedImage {
    /// The picture's bytes when it came as data (a screenshot, Copy Image in a browser).
    public let data: Data?
    /// The file when an image file was copied or dropped from Finder.
    public let fileURL: URL?
    /// Extension for a file name: "png", "jpg", "gif" … (screenshots: "png").
    public let fileExtension: String
}

public struct MDMenuContext {
    /// The point in the view (= document) coordinates.
    public let point: CGPoint
    /// UTF-16 position of the text under the point; nil when the point is not on text.
    public let position: Int?
    /// The link under the point, if any.
    public let link: MDEngine.Link?
}

extension MDEngine {
    /// What a right-click at `p` is on (shared by both views).
    func menuContext(at p: CGPoint) -> MDMenuContext {
        let i = index(at: p)
        let around = [NSRange(location: i, length: 1), NSRange(location: max(i - 1, 0), length: 1)]
        let onText = around.contains { r in rangeRects(r).contains { $0.insetBy(dx: -1, dy: -1).contains(p) } }
        return MDMenuContext(point: p, position: onText ? i : nil, link: link(at: p))
    }
}

/// Records every input call when ~/Library/Logs/MarkdownEngineNative-input.log exists (create
/// it to turn the log on): which path a key took is the first thing to know when editing goes wrong.
enum InputLog {
    private static let url = FileManager.default.homeDirectoryForCurrentUser
        .appendingPathComponent("Library/Logs/MarkdownEngineNative-input.log")
    static let enabled = FileManager.default.fileExists(atPath: url.path)

    /// Engine bugs the C interface survived (`MDEngine.takePanics`): always to the system log,
    /// and to the input log when it is on.
    static func panics(_ view: String) {
        for p in MDEngine.takePanics() {
            NSLog("MarkdownEngineNative: engine panic (survived): %@", p)
            write("\(view) panic \(p)")
        }
    }

    static func write(_ line: @autoclosure () -> String) {
        guard enabled, let h = try? FileHandle(forWritingTo: url) else { return }
        h.seekToEndOfFile()
        h.write(Data("\(Date().timeIntervalSince1970) \(line())\n".utf8))
        try? h.close()
    }
}

/// The Markdown editor (live preview: markers show where the caret is). The Rust engine owns the
/// text, the selection, layout and every editing rule; this view forwards input (keys, input
/// method, mouse, menus), draws, blinks the caret, keeps it visible and runs the spell checker.
///
/// Put it in a scroll view with `makeScrollView()`. All positions are UTF-16 (`NSRange`).
public final class MarkdownEditorView: NSView, NSTextInputClient, NSMenuItemValidation, NSServicesMenuRequestor {
    public let engine: MDEngine
    public let fonts: MDFontCache

    /// Loads the pictures the engine asks for; nil = images stay placeholders.
    public var images: MDImageLoader? {
        didSet {
            images?.onChange = { [weak self] in self?.refresh() }
            images?.onFrame = { [weak self] rects in rects.forEach { self?.setNeedsDisplay($0) } }
        }
    }
    /// A picture was ⌘-clicked (clicked when read-only): return true when handled; otherwise it
    /// opens in the built-in viewer (`MDImageViewer`).
    public var onImageClick: ((MDImageClick) -> Bool)?
    /// Draws under the text, over the page colour (a paper texture, squares, dots): gets the
    /// context and the rectangle being drawn, in the view's coordinates (flipped, the document's
    /// top-left at the origin), so the pattern scrolls with the text. Code blocks, tables and
    /// quotes keep their own colours over it.
    public var onDrawBackground: ((CGContext, CGRect) -> Void)? {
        didSet { needsDisplay = true }
    }
    /// Measures and shows custom blocks (registered fence languages).
    public var customBlocks: MDCustomBlocks? {
        didSet { wireCustomBlocks() }
    }
    /// Says what a `[[target]]` is. Nil: every target looks like an ordinary link.
    public var resolveWiki: ((String) -> MDWikiInfo)?
    /// Says what an ordinary link is: asked for the address of every `[text](address)` and
    /// `<address>` as written (bare web addresses are not asked about). Return nil for an ordinary
    /// link; `MDLinkInfo` can grey it out, give a hover text and an SF Symbol before its text.
    /// Call `reloadLinks()` when the answers change.
    public var resolveLink: ((String) -> MDLinkInfo?)? {
        didSet {
            engine.setLinkInfoEnabled(resolveLink != nil)
            linkIcons.reset()
            refresh()
        }
    }
    /// While editing, a link's `(address "title")` is drawn as one link icon (the text and its
    /// brackets still show): the caret steps over it, Backspace right after it first selects it,
    /// hovering shows the whole address, clicking calls `onLinkURLClick`. Copy, cut, find and undo
    /// work on the text as written. Off by default.
    public var collapseLinkURLs: Bool {
        get { engine.collapseLinkURLs }
        set {
            guard newValue != engine.collapseLinkURLs else { return }
            engine.collapseLinkURLs = newValue
            engineDidChange(scroll: false)
        }
    }
    /// A link's address icon was clicked (`collapseLinkURLs`); the caret is already after the
    /// icon. Return true when handled (a popover to edit the address, written back with
    /// `replace(click.urlRange, with:)`); false places the caret as an ordinary click does.
    public var onLinkURLClick: ((MDLinkURLClick) -> Bool)?
    /// While editing, a formula with more than `longMathLength` characters of TeX stays drawn
    /// when the caret goes to it, instead of opening into its source (which in a table cell wraps
    /// over lines and pushes the table apart). The caret steps over it as one character; ← / →
    /// arriving at it selects it, and Backspace after it / Delete before it selects it (the next
    /// press deletes it). A click on it, or Return while it is selected, calls `onMathClick`.
    /// A find going into it shows its source until the selection moves. Off by default.
    public var collapseLongMath: Bool {
        get { engine.collapseLongMath }
        set {
            guard newValue != engine.collapseLongMath else { return }
            engine.collapseLongMath = newValue
            engineDidChange(scroll: false)
        }
    }
    /// More characters of TeX (without the `$`) than this make a formula long; 40 by default,
    /// 0 collapses every formula.
    public var longMathLength: Int {
        get { engine.longMathLength }
        set {
            guard newValue != engine.longMathLength else { return }
            engine.longMathLength = newValue
            engineDidChange(scroll: false)
        }
    }
    /// A collapsed formula was clicked, or Return pressed while it is selected
    /// (`collapseLongMath`). Return true when handled (a popover to edit the TeX, written back with
    /// `replaceMath(click, tex:)`); false: a click places the caret as an ordinary click does.
    public var onMathClick: ((MDMathClick) -> Bool)?

    /// Writes new TeX into the formula `click` came from (one undo step; the caret goes after the
    /// formula, which stays collapsed while it is long). For a `$$` block in a quote or a list the
    /// lines get their `> ` / indent back. False when the formula is no longer there.
    @discardableResult
    public func replaceMath(_ click: MDMathClick, tex: String) -> Bool {
        guard engine.replaceMath(at: click.range.location, tex: tex) else { return false }
        engineDidChange()
        return true
    }

    private func mathClick(_ m: MDEngine.CollapsedMath) -> MDMathClick {
        MDMathClick(tex: m.tex, range: m.range, texRange: m.texRange, isBlock: m.isBlock, rect: m.rect)
    }
    let linkIcons = MDLinkIcons()
    /// `![[note]]` / `![[note#heading]]` alone on its line: the note's Markdown (the whole note is
    /// fine; the engine shows the section), or nil when there is no such note. Without it embeds
    /// show only the note's name. Call `reloadEmbeds()` when a note changed.
    public var resolveEmbed: ((String) -> String?)? {
        didSet { engine.setEmbedsEnabled(resolveEmbed != nil) }
    }
    /// A quarter-em gap between Chinese / Japanese characters and Latin letters or digits right
    /// next to them (display only; the text stays as written). Off by default.
    /// Hidden content for studying: `||answer||` shows as a small eye, a `> [!hide] title`
    /// callout as its title line with an eye (its content folded away); clicking the eye shows
    /// it, the eye of shown content hides it again. Only the view changes, not the text: a note
    /// opens with everything hidden. Off by default; off, `||…||` is text and `[!hide]` an
    /// ordinary callout.
    public var hideContent: Bool {
        get { engine.hideContent }
        set {
            guard newValue != engine.hideContent else { return }
            engine.hideContent = newValue
            refresh()
        }
    }
    /// Shows (true) or hides (false) all hidden content (`hideContent`), forgetting the eyes clicked.
    public func showAllHidden(_ shown: Bool) {
        engine.showAllHidden(shown)
        refresh()
    }
    public var cjkLatinSpacing: Bool {
        get { engine.cjkLatinSpacing }
        set {
            guard newValue != engine.cjkLatinSpacing else { return }
            engine.setCJKLatinSpacing(newValue)
            refresh()
        }
    }

    /// The user (or `replace`) changed the text; gets the whole new text. `setText` does not call it.
    public var onTextChange: ((String) -> Void)?
    public var onSelectionChange: (() -> Void)?
    public var onLayout: (() -> Void)?
    /// Milliseconds spent in each `draw`.
    public var onDraw: ((Double) -> Void)?
    public var onFind: ((MDFindAction) -> Void)?
    /// ⌘F and Edit ▸ Find use the system find bar (`NSTextFinder`, as TextEdit and Notes: search
    /// field, match count, previous / next, Done, Replace) above the text in `makeScrollView()`'s
    /// scroll view, instead of `onFind`. Matches are found in the Markdown as written; going to one
    /// opens folded sections and shows a collapsed link address. Off by default.
    public var usesFindBar = false
    var textFinderStore: NSTextFinder?
    var finderString: (UInt64, String)?
    /// A link was ⌘-clicked. Return true when handled; otherwise web addresses open in the browser.
    public var onLinkClick: ((MDEngine.Link) -> Bool)?
    /// Sees every key first; return true to keep it from the editor (a completion list open).
    public var keyInterceptor: ((NSEvent) -> Bool)?
    /// Gets the context menu the view built and where the click was; return the menu changed,
    /// another menu, or nil for none.
    public var menuCustomizer: ((NSMenu, MDMenuContext) -> NSMenu?)?
    /// Light / dark changed: set colours resolved for the new appearance, then `refresh()`.
    public var onAppearanceChange: ((MarkdownEditorView) -> Void)?
    /// The user collapsed / expanded the properties panel (keep it; set `propertiesCollapsed` on other documents).
    public var onPropertiesCollapsedChange: ((Bool) -> Void)?
    /// The user folded or opened a heading's section (an arrow, ⌘⌥[ / ⌘⌥], the menu, or the selection
    /// moving into a folded section): the folded headings as UTF-16 positions, to keep and set back
    /// through `engine.folds` after `setText`.
    public var onFoldChange: (([Int]) -> Void)?
    /// An image was pasted or dropped (a screenshot, an image copied in a browser, an image file
    /// from Finder): store it where the document can reach it and return the path or address to
    /// write (`![](…)`), or nil to leave it out. Without it images are not pasted.
    public var onPasteImage: ((MDPastedImage) -> String?)?
    /// Like `onPasteImage`, but what it returns is inserted as written (`![[name.png]]`, a sized
    /// image …), not wrapped in `![](…)`. Used instead of `onPasteImage` when both are set.
    public var onPasteImageMarkdown: ((MDPastedImage) -> String?)?
    /// A `#tag` was ⌘-clicked (a plain click when read-only): its name without `#` (search for it).
    /// Without it tags are not clickable.
    public var onTagClick: ((String) -> Void)?

    /// The properties panel shows only its header.
    public var propertiesCollapsed: Bool {
        get { engine.propertiesCollapsed }
        set {
            engine.propertiesCollapsed = newValue
            refresh()
        }
    }

    /// On documents without front matter: an empty properties bar with an add button.
    public var showsEmptyPropertiesBar = false {
        didSet {
            engine.setShowsEmptyPropertiesBar(showsEmptyPropertiesBar)
            refresh()
        }
    }

    /// Drawn while the document is empty.
    public var placeholder: String? { didSet { needsDisplay = true } }
    public var placeholderColor: NSColor = .placeholderTextColor { didSet { needsDisplay = true } }

    public var spellCheck = true {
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
    private var lastFoldRevision: UInt64 = 0
    private var lastSelection = NSRange(location: 0, length: 0)
    private var misspelled: [NSRange] = []
    /// Set while a key event is being handled, so one key is never handled twice.
    private var handledKey = false
    private var spellWork: DispatchWorkItem?
    private let spellTag = NSSpellChecker.uniqueSpellDocumentTag()
    /// Misspelled words of the prose pieces checked so far (UTF-16 ranges in each), by text.
    private var spellCache: [String: [NSRange]] = [:]
    /// When the background check running started (nil: none), and the last one's number.
    private var spellRunningSince: CFTimeInterval?
    private var spellRequest = 0
    /// Answers to requests before this one are dropped (see `forgetSpelling`).
    private var spellValidFrom = 0
    private var observers: [NSObjectProtocol] = []

    public override var isFlipped: Bool { true }
    public override var acceptsFirstResponder: Bool { true }

    /// No input method while read-only (`engine.setEditable(false)`).
    public override var inputContext: NSTextInputContext? {
        engine.isEditable ? super.inputContext : nil
    }

    public init(engine: MDEngine) {
        self.engine = engine
        fonts = MDFontCache(engine: engine)
        super.init(frame: .zero)
        wantsLayer = true
        layerContentsRedrawPolicy = .onSetNeedsDisplay
        engine.setEditable(true)
        engine.setPropertiesLabel(MDL("Properties"))
        registerForDraggedTypes([.fileURL, .png, .tiff, .string, .html, Self.markdownType])
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    deinit {
        observers.forEach(NotificationCenter.default.removeObserver)
    }

    /// A scroll view with this view as its document: lays out again when its width changes and
    /// spell-checks what scrolls into view.
    public func makeScrollView() -> NSScrollView {
        let scroll = NSScrollView()
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.drawsBackground = false
        scroll.documentView = self
        scroll.contentView.postsFrameChangedNotifications = true
        scroll.contentView.postsBoundsChangedNotifications = true
        observers.append(NotificationCenter.default.addObserver(
            forName: NSView.frameDidChangeNotification, object: scroll.contentView, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.relayout() }
        })
        observers.append(NotificationCenter.default.addObserver(
            forName: NSView.boundsDidChangeNotification, object: scroll.contentView, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.scheduleSpellCheck() }
        })
        return scroll
    }

    // MARK: Host operations

    /// The document as Markdown.
    public var text: String { engine.source }

    /// Replaces the document (opening a file): not an edit, so `onTextChange` is not called and
    /// the undo history starts over. Scrolls to the top.
    public func setText(_ text: String) {
        log("setText length=\(text.utf16.count) marked=\(hasMarkedText())")
        engine.setTextWithoutLayout(text)
        documentReplaced()
        if formatsListIndentation {
            formatListIndentation()
        }
    }

    /// Lists whose first item is indented with tabs (written in another editor) are not lists in
    /// Markdown. On: `setText` rewrites their indentation the standard way, as an undoable change
    /// that `onTextChange` reports (so the host saves it). Off by default.
    public var formatsListIndentation = false

    /// Rewrites such lists now (see `formatsListIndentation`). False when there is none.
    @discardableResult public func formatListIndentation() -> Bool {
        guard engine.formatLists() else { return false }
        engineDidChange(scroll: false)
        return true
    }

    /// After the host replaced the document through the engine directly (`engine.setText`):
    /// same as `setText` without touching the engine. `[[…]]` targets are asked again.
    public func documentReplaced() {
        finderTextChanged()
        engine.wikiReset()
        engine.linkInfoReset()
        linkIcons.reset()
        engine.embedReset()
        customBlocks?.removeViews()
        lastRevision = engine.revision
        lastFoldRevision = engine.foldRevision
        lastSelection = engine.selectedRange
        misspelled = []
        relayout(force: true)
        scrollClip(toY: -insets.top)
    }

    /// The selection: `selectedRange()` (an `NSTextInputClient` method) and its text.
    public var selectedText: String { engine.selectedText }

    /// Selects `range` (a caret when empty) and scrolls it into view.
    public func select(_ range: NSRange, scrollToVisible: Bool = true) {
        engine.selectedRange = range
        engineDidChange(scroll: scrollToVisible)
        if scrollToVisible, let r = engine.firstRect(range) {
            reveal(r.insetBy(dx: -8, dy: -40))
        }
    }

    /// Replaces `range` with `text` as one undo step (a completion written back); calls `onTextChange`.
    public func replace(_ range: NSRange, with text: String) {
        engine.replace(range, with: text)
        engineDidChange()
    }

    /// Rectangles of a range in this view's coordinates (one per line).
    public func rects(for range: NSRange) -> [CGRect] {
        range.length == 0 ? engine.firstRect(range).map { [$0] } ?? [] : engine.rangeRects(range)
    }

    /// The first line's rectangle of a range in screen coordinates (to place a popup).
    public func screenRect(for range: NSRange) -> NSRect {
        guard let window, let r = engine.firstRect(range) else { return .zero }
        return window.convertToScreen(convert(r, to: nil))
    }

    /// Scrolls so that a UTF-16 position (a heading) is near the top.
    public func scrollTo(position: Int) {
        // A heading inside a folded section: open it first.
        if engine.unfold(at: position) {
            engineDidChange(scroll: false)
        }
        // Under the scroll view's top inset (a toolbar the text scrolls under) it would be hidden;
        // the first line goes all the way to the top.
        let y = engine.y(of: position) - 16
        scrollClip(toY: y <= engine.y(of: 0) ? -insets.top : y - insets.top)
    }

    // MARK: Scrolling (with the scroll view's content insets)

    /// The scroll view's content insets: a toolbar or title bar the text scrolls under.
    private var insets: NSEdgeInsets { enclosingScrollView?.contentInsets ?? NSEdgeInsetsZero }

    /// The height the text is seen in: the clip view less the insets.
    private func shownHeight(_ clip: NSClipView) -> CGFloat { max(0, clip.bounds.height - insets.top - insets.bottom) }

    /// Scrolls so that document y is the clip view's top (under the top inset), kept in range.
    private func scrollClip(toY y: CGFloat) {
        guard let sv = enclosingScrollView else { return }
        let clip = sv.contentView
        let i = insets
        let top = max(-i.top, min(y, frame.height - clip.bounds.height + i.bottom))
        clip.scroll(to: NSPoint(x: clip.bounds.minX, y: top))
        sv.reflectScrolledClipView(clip)
    }

    /// Scrolls just enough that `r` is in the part not under the insets (as `scrollToVisible`).
    func reveal(_ r: NSRect) {
        guard let clip = enclosingScrollView?.contentView else { return }
        let (i, b) = (insets, clip.bounds)
        if r.minY < b.minY + i.top {
            scrollClip(toY: r.minY - i.top)
        } else if r.maxY > b.maxY - i.bottom {
            scrollClip(toY: min(r.minY - i.top, r.maxY - b.height + i.bottom))
        }
    }

    /// Asks `resolveEmbed` again for every `![[note]]` (a note was edited, created or deleted).
    public func reloadEmbeds() {
        engine.embedReset()
        refresh()
    }

    /// Asks `resolveWiki` again for every `[[…]]` (notes were created, renamed or deleted).
    public func reloadWiki() {
        engine.wikiReset()
        refresh()
    }

    /// Asks `resolveLink` again for every link (the host's state changed: an exercise was done).
    public func reloadLinks() {
        engine.linkInfoReset()
        linkIcons.reset()
        refresh()
    }

    /// Lays out again (after changing the page, the theme or anything the host answered).
    public func refresh() {
        relayout(force: true)
    }

    // MARK: Layout

    func relayout(force: Bool = false) {
        guard let clip = enclosingScrollView?.contentView else { return }
        let width = clip.bounds.width
        guard width > 0, force || abs(width - lastWidth) > 0.5 else { return }
        lastWidth = width
        var height = engine.layout(width: width)
        if serveHosts() {
            height = engine.layout(width: width)
        }
        customBlocks?.sync(in: self)
        // At least as tall as what is seen (insets excluded: a short note does not scroll).
        setFrameSize(NSSize(width: width, height: max(height, shownHeight(clip))))
        needsDisplay = true
        scheduleSpellCheck()
        textFinderStore?.findIndicatorNeedsUpdate = true
        onLayout?()
    }

    /// After the engine changed the text or the selection (it has already laid out again). Hosts
    /// that call the engine directly call this afterwards.
    public func engineDidChange(scroll: Bool = true) {
        InputLog.panics(logId)
        guard let clip = enclosingScrollView?.contentView else { return }
        // An edit may have added an image, a custom block or a link target.
        if serveHosts() {
            _ = engine.layout(width: clip.bounds.width)
        }
        customBlocks?.sync(in: self)
        setFrameSize(NSSize(width: frame.width, height: max(engine.docHeight, shownHeight(clip))))
        needsDisplay = true
        caretOn = true
        restartBlink()
        if scroll, let r = engine.caretRect {
            reveal(r.insetBy(dx: -8, dy: -24))
        }
        inputContext?.invalidateCharacterCoordinates()
        onLayout?()
        if engine.revision != lastRevision {
            finderTextChanged()
            lastRevision = engine.revision
            misspelled = [] // positions moved; checked again shortly
            onTextChange?(engine.source)
        }
        let sel = engine.selectedRange
        if sel != lastSelection {
            lastSelection = sel
            onSelectionChange?()
        }
        if engine.foldRevision != lastFoldRevision {
            lastFoldRevision = engine.foldRevision
            onFoldChange?(engine.folds)
        }
        scheduleSpellCheck()
    }

    /// Answers the engine's image, custom block and link requests; true when it must lay out again.
    private func serveHosts() -> Bool {
        let a = images?.serve() ?? false
        let b = customBlocks?.serve() ?? false
        var c = false
        if let resolve = resolveWiki {
            while let (id, target) = engine.nextWikiRequest() {
                let r = resolve(target)
                engine.setWiki(id, exists: r.exists, display: r.display, tooltip: r.tooltip)
                c = true
            }
        }
        if let resolve = resolveEmbed {
            while let (id, target) = engine.nextEmbedRequest() {
                engine.setEmbed(id, markdown: resolve(target))
                c = true
            }
        }
        let d = linkIcons.serve(engine, resolveLink)
        return a || b || c || d
    }

    private func wireCustomBlocks() {
        customBlocks?.replaceSource = { [weak self] id, source in
            guard let self, self.engine.replaceCustomSource(id, source) else { return }
            self.engineDidChange()
        }
        customBlocks?.editSource = { [weak self] id in
            guard let self, let f = self.engine.customFrames().first(where: { $0.id == id }) else { return }
            self.window?.makeFirstResponder(self)
            self.select(NSRange(location: f.sourceStart, length: 0))
        }
        customBlocks?.remeasure = { [weak self] id in
            guard let self, self.engine.remeasureCustom(id) else { return }
            self.refresh()
        }
    }

    public override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        onAppearanceChange?(self)
    }

    // MARK: Drawing

    public override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        let t0 = CACurrentMediaTime()
        ctx.setFillColor(MDPainter.color(engine.background))
        ctx.fill(dirtyRect)
        if let onDrawBackground {
            ctx.saveGState()
            onDrawBackground(ctx, dirtyRect)
            ctx.restoreGState()
        }
        let list = engine.paint(y0: dirtyRect.minY, y1: dirtyRect.maxY)
        MDPainter.draw(list, in: ctx, fonts: fonts, images: images, icons: linkIcons)
        drawMisspellings(in: ctx, dirty: dirtyRect)
        if let placeholder, !placeholder.isEmpty, engine.lengthU16 == 0, !hasMarkedText() {
            let font = NSFont.systemFont(ofSize: CGFloat(engine.baseSize))
            let origin = engine.caretRect.map { CGPoint(x: $0.minX, y: $0.minY) } ?? CGPoint(x: engine.contentX, y: 16)
            (placeholder as NSString).draw(at: origin, withAttributes: [.font: font, .foregroundColor: placeholderColor])
        }
        if engine.isEditable, isFocused, caretOn, engine.selectedRange.length == 0, let r = engine.caretRect {
            ctx.setFillColor(NSColor.controlAccentColor.cgColor)
            ctx.fill(CGRect(x: r.minX, y: r.minY, width: 2, height: r.height))
        }
        onDraw?((CACurrentMediaTime() - t0) * 1000)
    }

    private func drawMisspellings(in ctx: CGContext, dirty: NSRect) {
        guard spellCheck, !misspelled.isEmpty else { return }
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

    public override func resetCursorRects() {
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

    /// Checks the prose seen on screen (±300 pt; code, formulas, link targets and folded content
    /// are left out by the engine). The system checker runs in the background, all new pieces in
    /// one call, and its answers are kept by text: scrolling back, folding and typing elsewhere
    /// check nothing again, and pieces without non-CJK letters are never sent (Chinese is not
    /// flagged). Each call has a large fixed cost in an app (a new word tokenizer, a round trip to
    /// the spelling service), so calls are few and never on the main thread.
    private func runSpellCheck() {
        guard spellCheck else { return }
        let pieces = visibleProse()
        var todo: [String] = []
        var seen = Set<String>()
        for p in pieces where spellCache[p.text] == nil && seen.insert(p.text).inserted {
            if Self.needsSpelling(p.text) { todo.append(p.text) } else { spellCache[p.text] = [] }
        }
        showMisspellings(pieces)
        // One check at a time: the one running checks again when it returns.
        if let since = spellRunningSince, CACurrentMediaTime() - since < 5 { return }
        guard !todo.isEmpty else { return }
        if spellCache.count > 5000 {
            let shown = Set(pieces.map(\.text))
            spellCache = spellCache.filter { shown.contains($0.key) }
        }
        // Pieces apart by a newline: no word runs from one into the next.
        let sent = todo
        let joined = sent.joined(separator: "\n")
        spellRequest += 1
        let request = spellRequest
        spellRunningSince = CACurrentMediaTime()
        NSSpellChecker.shared.requestChecking(
            of: joined, range: NSRange(location: 0, length: (joined as NSString).length),
            types: NSTextCheckingResult.CheckingType.spelling.rawValue,
            options: nil, inSpellDocumentWithTag: spellTag
        ) { [weak self] _, results, _, _ in
            // Called on some other thread.
            let found = results.map(\.range)
            DispatchQueue.main.async {
                MainActor.assumeIsolated { self?.spellChecked(sent, joined: joined, found: found, request: request) }
            }
        }
    }

    /// The prose pieces in and near the visible part: UTF-16 location in the document and text.
    private func visibleProse() -> [(location: Int, text: String)] {
        let vis = visibleRect.insetBy(dx: 0, dy: -300)
        let ranges = engine.proseRanges(y0: vis.minY, y1: vis.maxY)
        guard let lo = ranges.map(\.location).min(), let hi = ranges.map({ NSMaxRange($0) }).max() else { return [] }
        // One substring for all of them (each call finds its position from the document's start).
        let (s, got) = engine.substring(NSRange(location: lo, length: hi - lo))
        let span = s as NSString
        return ranges.compactMap { r in
            let a = r.location - got.location
            guard a >= 0, a + r.length <= span.length else { return nil }
            return (r.location, span.substring(with: NSRange(location: a, length: r.length)))
        }
    }

    /// The checker's answer for `pieces` (joined by newlines into `joined`).
    private func spellChecked(_ pieces: [String], joined: String, found: [NSRange], request: Int) {
        if request == spellRequest { spellRunningSince = nil }
        // Asked before a word was ignored or learned: may flag it still.
        guard request >= spellValidFrom else { return }
        let all = joined as NSString
        var starts: [Int] = []
        var at = 0
        for p in pieces {
            starts.append(at)
            at += (p as NSString).length + 1
        }
        var bad = [[NSRange]](repeating: [], count: pieces.count)
        for r in found where r.location >= 0 && NSMaxRange(r) <= all.length {
            guard let k = starts.lastIndex(where: { $0 <= r.location }) else { continue }
            let rel = NSRange(location: r.location - starts[k], length: r.length)
            guard NSMaxRange(rel) <= (pieces[k] as NSString).length else { continue }
            // The checker can split mixed Chinese / Latin text into "words" (`排版：parley`) and
            // flag them; Chinese is never flagged.
            if all.substring(with: r).unicodeScalars.contains(where: { Self.isCJK($0) }) { continue }
            bad[k].append(rel)
        }
        for (k, p) in pieces.enumerated() { spellCache[p] = bad[k] }
        // Shows them, and checks what came into view or changed meanwhile.
        runSpellCheck()
    }

    /// Underlines the known misspellings of `pieces`. The word the caret is in is left alone
    /// while typing.
    private func showMisspellings(_ pieces: [(location: Int, text: String)]) {
        let sel = engine.selectedRange
        var found: [NSRange] = []
        for p in pieces {
            for r in spellCache[p.text] ?? [] {
                let dr = NSRange(location: p.location + r.location, length: r.length)
                if sel.length == 0, sel.location >= dr.location, sel.location <= NSMaxRange(dr) { continue }
                found.append(dr)
            }
        }
        if found != misspelled {
            misspelled = found
            needsDisplay = true
        }
    }

    /// A word was ignored or learned: every answer so far, and those still on their way, may
    /// flag it.
    private func forgetSpelling() {
        spellCache = [:]
        spellRunningSince = nil
        spellValidFrom = spellRequest + 1
    }

    /// Whether the checker could flag anything in `s`: letters other than Chinese, Japanese or
    /// Korean ones.
    private static func needsSpelling(_ s: String) -> Bool {
        s.unicodeScalars.contains { $0.properties.isAlphabetic && !isCJK($0) }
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
        engine.insert(word, replacing: NSRange(location: loc, length: len))
        engineDidChange()
    }

    @objc private func ignoreSpelling(_ sender: NSMenuItem) {
        guard let w = sender.representedObject as? String else { return }
        NSSpellChecker.shared.ignoreWord(w, inSpellDocumentWithTag: spellTag)
        forgetSpelling()
        runSpellCheck()
    }

    @objc private func learnSpelling(_ sender: NSMenuItem) {
        guard let w = sender.representedObject as? String else { return }
        NSSpellChecker.shared.learnWord(w)
        forgetSpelling()
        runSpellCheck()
    }

    // MARK: Caret blink

    public override func becomeFirstResponder() -> Bool {
        log("becomeFirstResponder")
        restartBlink()
        needsDisplay = true
        return true
    }

    public override func resignFirstResponder() -> Bool {
        log("resignFirstResponder")
        blink?.invalidate()
        blink = nil
        needsDisplay = true
        return true
    }

    private func restartBlink() {
        blink?.invalidate()
        caretOn = true
        guard engine.isEditable else { return }
        blink = Timer.scheduledTimer(withTimeInterval: 0.53, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, let r = self.engine.caretRect else { return }
                self.caretOn.toggle()
                self.setNeedsDisplay(r.insetBy(dx: -3, dy: -1))
            }
        }
    }

    // MARK: Keyboard

    /// Which editor wrote a line of the input log (an app may have several).
    private lazy var logId = "v" + String(UInt(bitPattern: ObjectIdentifier(self).hashValue), radix: 16)

    private func log(_ line: @autoclosure () -> String) {
        InputLog.write("\(logId) \(line())")
    }

    public override func keyDown(with event: NSEvent) {
        log("keyDown code=\(event.keyCode) chars=\(event.characters?.debugDescription ?? "nil") flags=\(event.modifierFlags.rawValue) marked=\(hasMarkedText())")
        if keyInterceptor?(event) == true { return }
        // Shift+Return (not while the input method composes): new line inside the same item.
        let flags = event.modifierFlags.intersection([.shift, .command, .option, .control])
        if event.keyCode == 36 || event.keyCode == 76, flags == .shift, !hasMarkedText() {
            engine.command(Int(MD_SOFT_NEWLINE))
            engineDidChange()
            return
        }
        handledKey = false
        if inputContext?.handleEvent(event) == true { return }
        if !handledKey { interpretKeyEvents([event]) }
    }

    /// Cmd shortcuts work even when the app's menus do not route them here.
    public override func performKeyEquivalent(with event: NSEvent) -> Bool {
        guard window?.firstResponder === self, event.modifierFlags.contains(.command) else {
            return super.performKeyEquivalent(with: event)
        }
        let shift = event.modifierFlags.contains(.shift)
        let editable = engine.isEditable
        switch event.charactersIgnoringModifiers?.lowercased() {
        case "z" where editable: shift ? redo(nil) : undo(nil); return true
        case "c": copy(nil); return true
        case "x" where editable: cut(nil); return true
        case "v" where editable:
            if event.modifierFlags.contains(.option) && shift { pasteAsPlainText(nil) } else { paste(nil) }
            return true
        case "a": selectAll(nil); return true
        case "f" where usesFindBar:
            performTextFinderAction(tag: (event.modifierFlags.contains(.option) ? NSTextFinder.Action.showReplaceInterface : .showFindInterface).rawValue)
            return true
        case "g" where usesFindBar: performTextFinderAction(tag: (shift ? NSTextFinder.Action.previousMatch : .nextMatch).rawValue); return true
        case "e" where usesFindBar: performTextFinderAction(tag: NSTextFinder.Action.setSearchString.rawValue); return true
        case "f" where onFind != nil: onFind?(.show); return true
        case "g" where onFind != nil: onFind?(shift ? .previous : .next); return true
        case "e" where onFind != nil: onFind?(.useSelection); return true
        case "[" where event.modifierFlags.contains(.option):
            if engine.foldAtCaret(true) { engineDidChange() }
            return true
        case "]" where event.modifierFlags.contains(.option):
            if engine.foldAtCaret(false) { engineDidChange() }
            return true
        default: return super.performKeyEquivalent(with: event)
        }
    }

    /// Edit ▸ Find menu items.
    @objc public func performFindPanelAction(_ sender: Any?) {
        if usesFindBar {
            return performTextFinderAction(tag: (sender as? NSMenuItem)?.tag ?? NSTextFinder.Action.showFindInterface.rawValue)
        }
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
        "moveToBeginningOfLine:": (Int(MD_LINE_START), false), "moveToLeftEndOfLine:": (Int(MD_LINE_LEFT), false),
        "moveToEndOfLine:": (Int(MD_LINE_END), false), "moveToRightEndOfLine:": (Int(MD_LINE_RIGHT), false),
        "moveToBeginningOfParagraph:": (Int(MD_LINE_START), false), "moveToEndOfParagraph:": (Int(MD_LINE_END), false),
        "moveToBeginningOfLineAndModifySelection:": (Int(MD_LINE_START), true),
        "moveToLeftEndOfLineAndModifySelection:": (Int(MD_LINE_LEFT), true),
        "moveToEndOfLineAndModifySelection:": (Int(MD_LINE_END), true),
        "moveToRightEndOfLineAndModifySelection:": (Int(MD_LINE_RIGHT), true),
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

    public override func doCommand(by selector: Selector) {
        let name = NSStringFromSelector(selector)
        log("doCommand \(name)")
        handledKey = true
        if let (c, extend) = Self.commands[name] {
            // Return on a selected collapsed formula: the host edits it.
            if c == Int(MD_NEWLINE), let onMathClick, let m = engine.selectedMath, onMathClick(mathClick(m)) {
                return
            }
            engine.command(c, extend: extend)
            engineDidChange()
            return
        }
        switch name {
        case "scrollPageUp:", "pageUp:": scroll(by: -pageHeight * 0.9)
        case "scrollPageDown:", "pageDown:": scroll(by: pageHeight * 0.9)
        case "cancelOperation:", "noop:": break
        default: super.doCommand(by: selector)
        }
    }

    /// What one page is: the height seen, insets excluded.
    private var pageHeight: CGFloat { enclosingScrollView.map { shownHeight($0.contentView) } ?? visibleRect.height }

    private func scroll(by dy: CGFloat) {
        guard let clip = enclosingScrollView?.contentView else { return }
        scrollClip(toY: clip.bounds.minY + dy)
    }

    // MARK: NSTextInputClient

    public func insertText(_ string: Any, replacementRange: NSRange) {
        let s = (string as? NSAttributedString)?.string ?? (string as? String) ?? ""
        log("insertText \(s.debugDescription) replacement=\(replacementRange)")
        handledKey = true
        engine.insert(s, replacing: replacementRange)
        engineDidChange()
    }

    public func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        let s = (string as? NSAttributedString)?.string ?? (string as? String) ?? ""
        log("setMarkedText \(s.debugDescription) selected=\(selectedRange) replacement=\(replacementRange)")
        handledKey = true
        engine.setMarked(s, selected: selectedRange, replacing: replacementRange)
        engineDidChange()
        if !s.isEmpty, !hasMarkedText() { log("setMarkedText left no marked text") }
    }

    public func unmarkText() {
        log("unmarkText")
        engine.unmark()
        engineDidChange()
    }

    public func selectedRange() -> NSRange {
        engine.selectedRange
    }

    public func markedRange() -> NSRange {
        engine.markedRange ?? NSRange(location: NSNotFound, length: 0)
    }

    public func hasMarkedText() -> Bool {
        engine.markedRange != nil
    }

    public func attributedSubstring(forProposedRange range: NSRange, actualRange: NSRangePointer?) -> NSAttributedString? {
        let (s, actual) = engine.substring(range)
        actualRange?.pointee = actual
        return NSAttributedString(string: s)
    }

    public func validAttributesForMarkedText() -> [NSAttributedString.Key] { [] }

    public func firstRect(forCharacterRange range: NSRange, actualRange: NSRangePointer?) -> NSRect {
        guard let window, let r = engine.firstRect(range) else { return .zero }
        actualRange?.pointee = range
        return window.convertToScreen(convert(r, to: nil))
    }

    public func characterIndex(for point: NSPoint) -> Int {
        guard let window else { return NSNotFound }
        let p = convert(window.convertPoint(fromScreen: point), from: nil)
        return engine.index(at: p)
    }

    // MARK: Services (also the Writing Tools panel)

    public override func validRequestor(forSendType sendType: NSPasteboard.PasteboardType?, returnType: NSPasteboard.PasteboardType?) -> Any? {
        let hasSelection = engine.hasSelection
        let sendOK = sendType == nil || (sendType == .string && hasSelection)
        let returnOK = returnType == nil || returnType == .string
        if sendOK, returnOK, sendType != nil || returnType != nil {
            return self
        }
        return super.validRequestor(forSendType: sendType, returnType: returnType)
    }

    public func writeSelection(to pboard: NSPasteboard, types: [NSPasteboard.PasteboardType]) -> Bool {
        let s = engine.selectedText
        guard !s.isEmpty else { return false }
        pboard.clearContents()
        return pboard.setString(s, forType: .string)
    }

    public func readSelection(from pboard: NSPasteboard) -> Bool {
        paste(from: pboard)
    }

    // MARK: Drop

    public override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
        draggingUpdated(sender)
    }

    /// The caret follows the pointer to show where the drop goes.
    public override func draggingUpdated(_ sender: NSDraggingInfo) -> NSDragOperation {
        guard engine.isEditable else { return [] }
        let p = convert(sender.draggingLocation, from: nil)
        engine.selectedRange = NSRange(location: engine.index(at: p), length: 0)
        engineDidChange(scroll: false)
        return .copy
    }

    public override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        guard engine.isEditable else { return false }
        let p = convert(sender.draggingLocation, from: nil)
        engine.selectedRange = NSRange(location: engine.index(at: p), length: 0)
        window?.makeFirstResponder(self)
        return paste(from: sender.draggingPasteboard)
    }

    // MARK: Mouse

    public override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        let p = convert(event.locationInWindow, from: nil)
        // Typora: ⌘-click opens a link; a plain click puts the caret in it to edit. Read-only: a plain click opens it.
        let opens = event.modifierFlags.contains(.command) || (!engine.isEditable && !event.modifierFlags.contains(.shift))
        if opens, event.clickCount == 1, let note = engine.footnote(at: p) {
            scrollTo(position: note.position)
            return
        }
        if opens, event.clickCount == 1, let link = engine.link(at: p) {
            MarkdownEditorView.open(link, handler: onLinkClick)
            return
        }
        if opens, event.clickCount == 1, let onTagClick, let tag = engine.tag(at: p) {
            onTagClick(tag)
            return
        }
        if opens, event.clickCount == 1, let hit = engine.image(at: p) {
            MDImageViewer.clicked(hit.id, rect: hit.rect, engine: engine, images: images, handler: onImageClick, from: self)
            return
        }
        // A link's address icon: the host edits the address (the caret goes after the icon, so
        // the link stays open and the icon where it was).
        if !opens, event.clickCount == 1, !event.modifierFlags.contains(.shift), let onLinkURLClick, let hit = engine.linkURL(at: p) {
            engine.selectedRange = NSRange(location: NSMaxRange(hit.range), length: 0)
            engineDidChange(scroll: false)
            let now = engine.linkURL(at: p) ?? hit
            let url = (engine.source as NSString).substring(with: now.urlRange)
            if onLinkURLClick(MDLinkURLClick(range: now.range, urlRange: now.urlRange, url: url, rect: now.rect)) {
                return
            }
        }
        // A collapsed long formula: the host edits it (the caret goes after it).
        if !opens, event.clickCount == 1, !event.modifierFlags.contains(.shift), let onMathClick, let hit = engine.collapsedMath(at: p) {
            engine.selectedRange = NSRange(location: NSMaxRange(hit.range), length: 0)
            engineDidChange(scroll: false)
            if onMathClick(mathClick(engine.collapsedMath(at: p) ?? hit)) {
                return
            }
        }
        let collapsed = engine.propertiesCollapsed
        let sel = engine.selectedRange
        // Markers are revealed at the release, not at the press (nothing moves while selecting).
        engine.holdReveal(true)
        holdingReveal = true
        engine.mouseDown(p, clicks: event.clickCount, shift: event.modifierFlags.contains(.shift))
        // A press on a wide table's scroll bar leaves the caret where it is (maybe off screen).
        // (Selecting in an embedded note leaves the view where it is.)
        engineDidChange(scroll: engine.selectedRange != sel && !engine.asideActive)
        if engine.propertiesCollapsed != collapsed {
            onPropertiesCollapsedChange?(engine.propertiesCollapsed)
        }
    }

    static func open(_ link: MDEngine.Link, handler: ((MDEngine.Link) -> Bool)?) {
        if handler?(link) == true { return }
        guard link.kind == .url, let url = URL(string: link.target), let scheme = url.scheme?.lowercased(),
              ["http", "https", "mailto"].contains(scheme)
        else { NSSound.beep(); return }
        NSWorkspace.shared.open(url)
    }

    // Pointer shape over links (⌘ held) and hover text of [[…]].

    public override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect, .cursorUpdate],
                                       owner: self, userInfo: nil))
    }

    public override func mouseMoved(with event: NSEvent) {
        let p = convert(event.locationInWindow, from: nil)
        updatePointer(at: p, flags: event.modifierFlags)
        // The fold arrow of the heading under the pointer.
        if engine.setHover(p) { needsDisplay = true }
    }

    public override func mouseExited(with event: NSEvent) {
        if engine.setHover(nil) { needsDisplay = true }
    }

    public override func flagsChanged(with event: NSEvent) {
        super.flagsChanged(with: event)
        guard let window else { return }
        updatePointer(at: convert(window.mouseLocationOutsideOfEventStream, from: nil), flags: event.modifierFlags)
    }

    public override func cursorUpdate(with event: NSEvent) {
        updatePointer(at: convert(event.locationInWindow, from: nil), flags: event.modifierFlags)
    }

    private func updatePointer(at p: CGPoint, flags: NSEvent.ModifierFlags) {
        guard bounds.contains(p) else { return }
        let link = engine.link(at: p)
        let note = link == nil ? engine.footnote(at: p) : nil
        let tag = link == nil && note == nil && onTagClick != nil ? engine.tag(at: p) : nil
        let icon = (onLinkURLClick != nil && engine.linkURL(at: p) != nil) || (onMathClick != nil && engine.collapsedMath(at: p) != nil)
        if flags.contains(.command) || !engine.isEditable, link != nil || note != nil || tag != nil {
            NSCursor.pointingHand.set()
        } else if icon {
            NSCursor.pointingHand.set()
        } else {
            NSCursor.iBeam.set()
        }
        // Hover text: a link icon's address, a link or [[…]] the host described, or a footnote's definition.
        let tip = engine.hoverText(at: p, link: link, note: note)
        if toolTip != tip { toolTip = tip }
    }

    private var holdingReveal = false

    public override func mouseUp(with event: NSEvent) {
        super.mouseUp(with: event)
        guard holdingReveal else { return }
        holdingReveal = false
        engine.holdReveal(false)
        engineDidChange(scroll: false)
    }

    public override func mouseDragged(with event: NSEvent) {
        autoscroll(with: event)
        let p = convert(event.locationInWindow, from: nil)
        // Dragging up into the top inset (under a toolbar) scrolls up too.
        if let clip = enclosingScrollView?.contentView, insets.top > 0, p.y < clip.bounds.minY + insets.top {
            scrollClip(toY: clip.bounds.minY - min(24, clip.bounds.minY + insets.top - p.y))
        }
        let sel = engine.selectedRange
        engine.mouseDragged(p)
        engineDidChange(scroll: engine.selectedRange != sel)
    }

    /// Sideways movement over a table or block formula wider than the column scrolls it.
    public override func scrollWheel(with event: NSEvent) {
        if engine.scrollTable(with: event, in: self) {
            needsDisplay = true
            return
        }
        super.scrollWheel(with: event)
    }

    /// Right-click: spelling suggestions, editing, and table operations in a table; then
    /// `menuCustomizer`.
    public override func menu(for event: NSEvent) -> NSMenu? {
        window?.makeFirstResponder(self)
        let p = convert(event.locationInWindow, from: nil)
        let index = engine.index(at: p)
        let sel = engine.selectedRange
        if !(sel.length > 0 && index >= sel.location && index <= NSMaxRange(sel)) {
            engine.contextPress(p)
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
        let context = engine.menuContext(at: p)
        func addFoldItems() {
            menu.addItem(.separator())
            add(MDL("Fold All"), #selector(foldAllHeadings(_:)))
            add(MDL("Unfold All"), #selector(unfoldAllHeadings(_:)), enabled: engine.anyFolded)
        }
        if !engine.isEditable {
            add(MDL("Copy"), #selector(copy(_:)), enabled: engine.hasSelection)
            add(MDL("Select All"), #selector(selectAll(_:)))
            addFoldItems()
            return menuCustomizer.map { $0(menu, context) } ?? menu
        }
        if spellCheck, let bad = misspelled.first(where: { index >= $0.location && index <= NSMaxRange($0) }) {
            let (word, _) = engine.substring(bad)
            let guesses = NSSpellChecker.shared.guesses(
                forWordRange: NSRange(location: 0, length: (word as NSString).length), in: word,
                language: nil, inSpellDocumentWithTag: spellTag) ?? []
            if guesses.isEmpty { add(MDL("No Guesses Found"), nil, enabled: false) }
            for g in guesses.prefix(6) {
                add(g, #selector(replaceMisspelled(_:)), object: [bad.location, bad.length, g] as [Any])
            }
            menu.addItem(.separator())
            add(MDL("Ignore Spelling"), #selector(ignoreSpelling(_:)), object: word)
            add(MDL("Learn Spelling"), #selector(learnSpelling(_:)), object: word)
            menu.addItem(.separator())
        }
        let hasSel = engine.selectedRange.length > 0
        add(MDL("Cut"), #selector(cut(_:)), enabled: hasSel)
        add(MDL("Copy"), #selector(copy(_:)), enabled: hasSel)
        add(MDL("Paste"), #selector(paste(_:)), enabled: NSPasteboard.general.string(forType: .string) != nil)
        // Hidden text (hideContent on): hide the selection, or unhide the hidden text at it.
        switch engine.spoilerAction {
        case .hide?:
            menu.addItem(.separator())
            add(MDL("Hide"), #selector(toggleSpoiler(_:)))
        case .unhide?:
            menu.addItem(.separator())
            add(MDL("Unhide"), #selector(toggleSpoiler(_:)))
        case nil:
            break
        }
        if let t = engine.tableState {
            menu.addItem(.separator())
            add(MDL("Insert Row Above"), #selector(tableAction(_:)), enabled: t.row > 0, tag: Int(MD_TABLE_ROW_ABOVE))
            add(MDL("Insert Row Below"), #selector(tableAction(_:)), tag: Int(MD_TABLE_ROW_BELOW))
            add(MDL("Insert Column Left"), #selector(tableAction(_:)), tag: Int(MD_TABLE_COL_LEFT))
            add(MDL("Insert Column Right"), #selector(tableAction(_:)), tag: Int(MD_TABLE_COL_RIGHT))
            add(MDL("Delete Row"), #selector(tableAction(_:)), enabled: t.row > 0 && t.rows > 1, tag: Int(MD_TABLE_DELETE_ROW))
            add(MDL("Delete Column"), #selector(tableAction(_:)), enabled: t.cols > 1, tag: Int(MD_TABLE_DELETE_COL))
            menu.addItem(.separator())
            add(MDL("Move Row Up"), #selector(tableAction(_:)), enabled: t.row > 1, tag: Int(MD_TABLE_MOVE_ROW_UP))
            add(MDL("Move Row Down"), #selector(tableAction(_:)), enabled: t.row > 0 && t.row + 1 < t.rows, tag: Int(MD_TABLE_MOVE_ROW_DOWN))
            add(MDL("Move Column Left"), #selector(tableAction(_:)), enabled: t.col > 0, tag: Int(MD_TABLE_MOVE_COL_LEFT))
            add(MDL("Move Column Right"), #selector(tableAction(_:)), enabled: t.col + 1 < t.cols, tag: Int(MD_TABLE_MOVE_COL_RIGHT))
            let span = engine.tableSpan ?? (1, 1)
            menu.addItem(.separator())
            add(MDL("Merge Right"), #selector(tableAction(_:)), enabled: t.col + span.cols < t.cols, tag: Int(MD_TABLE_MERGE_RIGHT))
            add(MDL("Merge Down"), #selector(tableAction(_:)), enabled: t.row > 0 && t.row + span.rows < t.rows, tag: Int(MD_TABLE_MERGE_DOWN))
            add(MDL("Unmerge Cells"), #selector(tableAction(_:)), enabled: span.cols > 1 || span.rows > 1, tag: Int(MD_TABLE_UNMERGE))
            let alignItem = NSMenuItem(title: MDL("Align Column"), action: nil, keyEquivalent: "")
            let sub = NSMenu()
            sub.autoenablesItems = false
            add(MDL("Align Left"), #selector(tableAction(_:)), tag: Int(MD_TABLE_ALIGN_LEFT), to: sub)
            add(MDL("Align Center"), #selector(tableAction(_:)), tag: Int(MD_TABLE_ALIGN_CENTER), to: sub)
            add(MDL("Align Right"), #selector(tableAction(_:)), tag: Int(MD_TABLE_ALIGN_RIGHT), to: sub)
            add(MDL("No Alignment"), #selector(tableAction(_:)), tag: Int(MD_TABLE_ALIGN_NONE), to: sub)
            let current = engine.tableAlign
            for item in sub.items { item.state = item.tag == current ? .on : .off }
            alignItem.submenu = sub
            menu.addItem(alignItem)
            // `:==`: the column keeps each cell on one line (the table scrolls sideways).
            if let nowrap = engine.tableNowrap {
                add(MDL("Don't Wrap Column"), #selector(tableAction(_:)), tag: Int(MD_TABLE_TOGGLE_NOWRAP))
                menu.items.last?.state = nowrap ? .on : .off
            }
        }
        addFoldItems()
        guard let customize = menuCustomizer else { return menu }
        return customize(menu, context)
    }

    /// Hides the selection (`||…||`) or unhides the hidden text at it (the context menu's
    /// Hide / Unhide; `engine.spoilerAction` says which).
    @objc public func toggleSpoiler(_ sender: Any?) {
        if engine.toggleSpoiler() { engineDidChange() }
    }

    @objc private func tableAction(_ sender: NSMenuItem) {
        if engine.tableOp(sender.tag) { engineDidChange() }
    }

    @objc public func foldAllHeadings(_ sender: Any?) {
        engine.foldAll(true)
        engineDidChange(scroll: false)
    }

    @objc public func unfoldAllHeadings(_ sender: Any?) {
        engine.foldAll(false)
        engineDidChange(scroll: false)
    }

    // MARK: Menu actions

    /// Copies the selection as Markdown, plus HTML (tables paste as tables in Numbers / Word).
    @objc public func copy(_ sender: Any?) {
        MarkdownEditorView.copyToPasteboard(engine.selectedText)
    }

    static func copyToPasteboard(_ s: String) {
        guard !s.isEmpty else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(s, forType: .string)
        NSPasteboard.general.setString(MDEngine.html(s), forType: .html)
        NSPasteboard.general.setString(s, forType: markdownType)
    }

    /// Marks what these views copied: pasting it back uses the Markdown, not the HTML next to it.
    public static let markdownType = NSPasteboard.PasteboardType("tech.xvanturing.markdown-engine.markdown")

    static let imageExtensions: Set<String> = ["png", "jpg", "jpeg", "gif", "webp", "heic", "heif", "tif", "tiff", "bmp", "svg", "avif"]

    @objc public func cut(_ sender: Any?) {
        guard engine.selectedRange.length > 0 else { return }
        copy(sender)
        engine.command(Int(MD_DELETE_BACK))
        engineDidChange()
    }

    @objc public func paste(_ sender: Any?) {
        paste(from: .general)
    }

    /// Edit ▸ Paste and Match Style (⌥⇧⌘V): always the plain text.
    @objc public func pasteAsPlainText(_ sender: Any?) {
        paste(from: .general, plain: true)
    }

    /// Inserts a pasteboard at the selection (paste and drop): what these views copied as its
    /// Markdown; images through `onPasteImage`; HTML from other apps (web pages, Word, Pages,
    /// Google Docs) converted to Markdown; otherwise the plain text. In a code block, formula,
    /// the properties or a table cell, and with `plain`, always the plain text.
    @discardableResult public func paste(from pb: NSPasteboard, plain: Bool = false) -> Bool {
        guard engine.isEditable else { return false }
        var insert = pb.string(forType: .string)
        if !plain, !engine.caretInCode, pb.string(forType: Self.markdownType) == nil {
            if let images = pastedImages(pb) {
                insert = images
            } else if let html = pb.string(forType: .html), let md = MDEngine.markdown(fromHTML: html) {
                insert = md
            }
        }
        guard let s = insert, !s.isEmpty else { return false }
        engine.insert(s)
        engineDidChange()
        return true
    }

    /// `![](…)` for the images on a pasteboard, as the host stored them; nil when there are none
    /// (or no `onPasteImage`).
    private func pastedImages(_ pb: NSPasteboard) -> String? {
        let wrapped = onPasteImage.map { handler in
            { (image: MDPastedImage) -> String? in
                handler(image).map { path in "![](\(path.contains(where: { " ()".contains($0) }) ? "<\(path)>" : path))" }
            }
        }
        guard let store = onPasteImageMarkdown ?? wrapped else { return nil }
        let markdown = { (s: String) in s }
        // Image files (copied or dragged from Finder).
        if let urls = pb.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL], !urls.isEmpty {
            let images = urls.filter { Self.imageExtensions.contains($0.pathExtension.lowercased()) }
            guard !images.isEmpty else { return nil }
            let parts = images.compactMap { url in store(MDPastedImage(data: nil, fileURL: url, fileExtension: url.pathExtension.lowercased())).map(markdown) }
            return parts.isEmpty ? nil : parts.joined(separator: "\n")
        }
        // A picture alone (a screenshot, Copy Image in a browser). Word and Pages put a picture of
        // the copied text next to the text: then the text wins.
        guard pb.string(forType: .string) == nil, pb.string(forType: .html) == nil else { return nil }
        let kinds: [(NSPasteboard.PasteboardType, String)] = [(.png, "png"), (.init("public.jpeg"), "jpg"), (.init("com.compuserve.gif"), "gif"), (.tiff, "png")]
        for (type, ext) in kinds {
            guard var data = pb.data(forType: type) else { continue }
            // Screenshots arrive as TIFF: stored as PNG (smaller, opens everywhere).
            if type == .tiff {
                guard let png = NSBitmapImageRep(data: data)?.representation(using: .png, properties: [:]) else { return nil }
                data = png
            }
            return store(MDPastedImage(data: data, fileURL: nil, fileExtension: ext)).map(markdown)
        }
        return nil
    }

    @objc public override func selectAll(_ sender: Any?) {
        engine.command(Int(MD_SELECT_ALL))
        engineDidChange()
    }

    @objc public func undo(_ sender: Any?) {
        if engine.undo() { engineDidChange() }
    }

    @objc public func redo(_ sender: Any?) {
        if engine.redo() { engineDidChange() }
    }

    /// Edit ▸ Find items of newer menus (same tags as `performFindPanelAction`).
    @objc public override func performTextFinderAction(_ sender: Any?) {
        performFindPanelAction(sender)
    }

    public func validateMenuItem(_ item: NSMenuItem) -> Bool {
        if usesFindBar, item.action == #selector(performFindPanelAction(_:)) || item.action == #selector(performTextFinderAction(_:)),
           let action = NSTextFinder.Action(rawValue: item.tag) {
            return finder.validateAction(action)
        }
        switch item.action {
        case #selector(undo(_:)): return engine.isEditable && engine.canUndo
        case #selector(redo(_:)): return engine.isEditable && engine.canRedo
        case #selector(copy(_:)): return engine.hasSelection
        case #selector(cut(_:)): return engine.isEditable && engine.selectedRange.length > 0
        case #selector(paste(_:)): return engine.isEditable && NSPasteboard.general.string(forType: .string) != nil
        default: return true
        }
    }
}
