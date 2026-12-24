#if os(macOS)
import AppKit
import CMarkdownEngineNative

/// Read-only Markdown (a chat reply, a note bubble, an exercise). Text can be selected and
/// copied; links open with a plain click; nothing is edited and no markers are shown. Custom
/// blocks are drawn as snapshots. `height(forWidth:)` lays out synchronously and returns the
/// height, so a list can size each row. Margins default to 0 (`engine.setPage` changes them).
public final class MarkdownStaticView: NSView, NSMenuItemValidation {
    public let engine: MDEngine
    public let fonts: MDFontCache

    public var images: MDImageLoader? {
        didSet {
            images?.onChange = { [weak self] in self?.hostAnswered() }
            images?.onFrame = { [weak self] rects in rects.forEach { self?.setNeedsDisplay($0) } }
        }
    }
    /// A picture was clicked: return true when handled; otherwise it opens in the built-in viewer
    /// (`MDImageViewer`).
    public var onImageClick: ((MDImageClick) -> Bool)?
    /// Draws under the text (over the page colour when `drawsBackground` is on): as
    /// `MarkdownEditorView.onDrawBackground`.
    public var onDrawBackground: ((CGContext, CGRect) -> Void)? {
        didSet { needsDisplay = true }
    }
    public var customBlocks: MDCustomBlocks?
    public var resolveWiki: ((String) -> MDWikiInfo)?
    /// Says what an ordinary link is (as `MarkdownEditorView.resolveLink`); `reloadLinks()` asks again.
    public var resolveLink: ((String) -> MDLinkInfo?)? {
        didSet {
            engine.setLinkInfoEnabled(resolveLink != nil)
            linkIcons.reset()
            invalidateLayout()
        }
    }
    private let linkIcons = MDLinkIcons()
    /// `![[note]]` alone on its line: the note's Markdown, or nil when there is no such note.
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
    /// A link was clicked. Return true when handled; otherwise web addresses open in the browser.
    public var onLinkClick: ((MDEngine.Link) -> Bool)?
    /// Gets the context menu the view built (Copy, Select All) and where the click was; return the
    /// menu changed, another, or nil.
    public var menuCustomizer: ((NSMenu, MDMenuContext) -> NSMenu?)?
    /// Off: the view takes no mouse events and sets no pointer (a card around it handles clicks
    /// and drags; open links yourself with `engine.link(at:)`).
    public var acceptsMouse = true {
        didSet { updateTrackingAreas() }
    }
    /// Light / dark changed: set colours resolved for the new appearance, then `refresh()`.
    public var onAppearanceChange: ((MarkdownStaticView) -> Void)?
    /// The height changed by itself (a web image arrived, the properties panel was collapsed): resize the row.
    public var onHeightChange: ((CGFloat) -> Void)?
    /// The user collapsed / expanded the properties panel.
    /// A `#tag` was clicked: its name without `#`. Without it tags are not clickable.
    public var onTagClick: ((String) -> Void)?
    public var onPropertiesCollapsedChange: ((Bool) -> Void)?
    /// Fill the background with the theme's colour (off: transparent, for bubbles with their own).
    public var drawsBackground = false { didSet { needsDisplay = true } }

    private var laidWidth: CGFloat = -1

    public override var isFlipped: Bool { true }
    public override var acceptsFirstResponder: Bool { true }

    public init(dark: Bool = false, baseSize: Float = 15) {
        engine = MDEngine(dark: dark, baseSize: baseSize)
        fonts = MDFontCache(engine: engine)
        super.init(frame: .zero)
        engine.setEditable(false, revealMarkers: false)
        engine.setPage(top: 0, left: 0, bottom: 0, right: 0, maxWidth: 0)
        engine.setPropertiesLabel(MDL("Properties"))
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    /// The text shown.
    public var markdown: String {
        get { engine.source }
        set {
            engine.setTextWithoutLayout(newValue)
            engine.wikiReset()
            engine.linkInfoReset()
            linkIcons.reset()
            engine.embedReset()
            invalidateLayout()
        }
    }

    /// Lays out at `width` (synchronously, including the host's answers for images, links and
    /// custom blocks) and returns the height: top margin + content + bottom margin.
    public func height(forWidth width: CGFloat) -> CGFloat {
        layout(at: width)
        return engine.docHeight
    }

    /// Lays out again (after changing the page, the theme or anything the host answered).
    public func refresh() {
        invalidateLayout()
    }

    /// Asks `resolveEmbed` again for every `![[note]]`.
    public func reloadEmbeds() {
        engine.embedReset()
        invalidateLayout()
    }

    /// Asks `resolveWiki` again for every `[[…]]`.
    public func reloadWiki() {
        engine.wikiReset()
        invalidateLayout()
    }

    /// Asks `resolveLink` again for every link (the host's state changed).
    public func reloadLinks() {
        engine.linkInfoReset()
        linkIcons.reset()
        invalidateLayout()
    }

    /// Highlights under the text (UTF-16 ranges); an empty list clears them.
    public func setHighlights(_ items: [(NSRange, NSColor)]) {
        engine.setHighlights(items)
        needsDisplay = true
    }

    public var selectedText: String { engine.selectedText }

    public func clearSelection() {
        engine.selectedRange = NSRange(location: 0, length: 0)
        needsDisplay = true
    }

    /// Frees the layout caches (the row scrolled off screen). Laid out again when drawn or measured.
    public func purgeCaches() {
        engine.purgeCaches()
        customBlocks?.dropSnapshots()
        laidWidth = -1
    }

    private func invalidateLayout() {
        laidWidth = -1
        invalidateIntrinsicContentSize()
        needsDisplay = true
    }

    private func layout(at width: CGFloat) {
        guard width > 0, abs(width - laidWidth) > 0.25 else { return }
        laidWidth = width
        engine.layout(width: width)
        if serveHosts() {
            engine.layout(width: width)
        }
    }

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

    /// An answer arrived later (a web image): lay out again and report the new height.
    private func hostAnswered() {
        let w = laidWidth > 0 ? laidWidth : bounds.width
        laidWidth = -1
        guard w > 0 else { return }
        let h = height(forWidth: w)
        invalidateIntrinsicContentSize()
        needsDisplay = true
        onHeightChange?(h)
    }

    public override var intrinsicContentSize: NSSize {
        let w = laidWidth > 0 ? laidWidth : bounds.width
        guard w > 0 else { return NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }
        return NSSize(width: NSView.noIntrinsicMetric, height: height(forWidth: w))
    }

    public override func setFrameSize(_ newSize: NSSize) {
        let widthChanged = abs(newSize.width - frame.width) > 0.25
        super.setFrameSize(newSize)
        if widthChanged {
            invalidateIntrinsicContentSize()
            needsDisplay = true
        }
    }

    public override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        customBlocks?.dropSnapshots()
        onAppearanceChange?(self)
    }

    // MARK: Drawing

    public override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        layout(at: bounds.width)
        if drawsBackground {
            ctx.setFillColor(MDPainter.color(engine.background))
            ctx.fill(dirtyRect)
        }
        if let onDrawBackground {
            ctx.saveGState()
            onDrawBackground(ctx, dirtyRect)
            ctx.restoreGState()
        }
        let list = engine.paint(y0: dirtyRect.minY, y1: dirtyRect.maxY)
        MDPainter.draw(list, in: ctx, fonts: fonts, images: images, icons: linkIcons)
        // Snapshots follow the engine's light / dark theme (a bubble pinned light in dark mode stays light).
        let appearance = NSAppearance(named: engine.dark ? .darkAqua : .aqua) ?? effectiveAppearance
        customBlocks?.drawSnapshots(in: ctx, visible: dirtyRect, appearance: appearance)
    }

    // MARK: Mouse and keys

    public override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        let p = convert(event.locationInWindow, from: nil)
        if event.clickCount == 1, !event.modifierFlags.contains(.shift), let note = engine.footnote(at: p) {
            // To the definition (or back to the reference), in whatever scroll view holds this view.
            let y = engine.y(of: note.position)
            scrollToVisible(NSRect(x: 0, y: max(0, y - 24), width: 1, height: 96))
            return
        }
        if event.clickCount == 1, !event.modifierFlags.contains(.shift), let link = engine.link(at: p) {
            MarkdownEditorView.open(link, handler: onLinkClick)
            return
        }
        if event.clickCount == 1, !event.modifierFlags.contains(.shift), let onTagClick, let tag = engine.tag(at: p) {
            onTagClick(tag)
            return
        }
        if event.clickCount == 1, !event.modifierFlags.contains(.shift), let hit = engine.image(at: p) {
            MDImageViewer.clicked(hit.id, rect: hit.rect, engine: engine, images: images, handler: onImageClick, from: self)
            return
        }
        let collapsed = engine.propertiesCollapsed
        engine.mouseDown(p, clicks: event.clickCount, shift: event.modifierFlags.contains(.shift))
        needsDisplay = true
        if engine.propertiesCollapsed != collapsed {
            hostAnswered()
            onPropertiesCollapsedChange?(engine.propertiesCollapsed)
        }
    }

    public override func mouseDragged(with event: NSEvent) {
        autoscroll(with: event)
        engine.mouseDragged(convert(event.locationInWindow, from: nil))
        needsDisplay = true
    }

    /// Sideways movement over a table or block formula wider than the column scrolls it; the rest goes to
    /// the scroll view holding this view.
    public override func scrollWheel(with event: NSEvent) {
        if acceptsMouse, engine.scrollTable(with: event, in: self) {
            needsDisplay = true
            return
        }
        super.scrollWheel(with: event)
    }

    public override func hitTest(_ point: NSPoint) -> NSView? {
        acceptsMouse ? super.hitTest(point) : nil
    }

    public override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        guard acceptsMouse else { return }
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseMoved, .activeInActiveApp, .inVisibleRect, .cursorUpdate],
                                       owner: self, userInfo: nil))
    }

    public override func mouseMoved(with event: NSEvent) {
        updatePointer(convert(event.locationInWindow, from: nil))
    }

    public override func cursorUpdate(with event: NSEvent) {
        updatePointer(convert(event.locationInWindow, from: nil))
    }

    private func updatePointer(_ p: CGPoint) {
        guard bounds.contains(p) else { return }
        let link = engine.link(at: p)
        let note = link == nil ? engine.footnote(at: p) : nil
        let tag = link == nil && note == nil && onTagClick != nil ? engine.tag(at: p) : nil
        (link != nil || note != nil || tag != nil ? NSCursor.pointingHand : NSCursor.iBeam).set()
        let tip = engine.hoverText(at: p, link: link, note: note)
        if toolTip != tip { toolTip = tip }
    }

    public override func performKeyEquivalent(with event: NSEvent) -> Bool {
        guard window?.firstResponder === self, event.modifierFlags.contains(.command) else {
            return super.performKeyEquivalent(with: event)
        }
        switch event.charactersIgnoringModifiers?.lowercased() {
        case "c": copy(nil); return true
        case "a": selectAll(nil); return true
        default: return super.performKeyEquivalent(with: event)
        }
    }

    public override func menu(for event: NSEvent) -> NSMenu? {
        guard acceptsMouse else { return nil }
        window?.makeFirstResponder(self)
        let menu = NSMenu()
        menu.autoenablesItems = false
        let copyItem = NSMenuItem(title: MDL("Copy"), action: #selector(copy(_:)), keyEquivalent: "")
        copyItem.target = self
        copyItem.isEnabled = engine.hasSelection
        menu.addItem(copyItem)
        let all = NSMenuItem(title: MDL("Select All"), action: #selector(selectAll(_:)), keyEquivalent: "")
        all.target = self
        menu.addItem(all)
        guard let customize = menuCustomizer else { return menu }
        return customize(menu, engine.menuContext(at: convert(event.locationInWindow, from: nil)))
    }

    /// Copies the selection as Markdown, plus HTML (tables paste as tables).
    @objc public func copy(_ sender: Any?) {
        MarkdownEditorView.copyToPasteboard(engine.selectedText)
    }

    @objc public override func selectAll(_ sender: Any?) {
        engine.command(Int(MD_SELECT_ALL))
        needsDisplay = true
    }

    public func validateMenuItem(_ item: NSMenuItem) -> Bool {
        item.action == #selector(copy(_:)) ? engine.hasSelection : true
    }
}
#endif
