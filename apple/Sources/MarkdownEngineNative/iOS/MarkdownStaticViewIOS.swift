#if os(iOS)
import CMarkdownEngineNative
import UIKit

/// Read-only Markdown (a chat reply, a note bubble, an exercise). Text can be selected with a long
/// press and copied; links open with a tap; nothing is edited and no markers are shown. Custom
/// blocks are drawn as snapshots. As tall as its document at its width: the list or page around it
/// scrolls, not the view. `height(forWidth:)` lays out synchronously and returns the height, so a
/// list can size each row; with Auto Layout the view has an intrinsic height for its width. Margins
/// default to 0 (`engine.setPage` changes them). Tables too wide for a narrow view show as cards
/// (`tableCards`). The same members as the macOS view, with UIKit's types.
public final class MarkdownStaticView: MDTextSurface {
    public var images: MDImageLoader? {
        didSet {
            images?.onChange = { [weak self] in self?.hostAnswered() }
            images?.onFrame = { [weak self] rects in rects.forEach { self?.setNeedsDisplay($0) } }
        }
    }
    /// A picture was tapped: return true when handled; otherwise it opens in the built-in viewer
    /// (`MDImageViewer`).
    public var onImageClick: ((MDImageClick) -> Bool)?
    /// Draws under the text (over the page colour when `drawsBackground` is on), in view
    /// coordinates; also UIKit's current context.
    public var onDrawBackground: ((CGContext, CGRect) -> Void)? {
        didSet { setNeedsDisplay() }
    }
    public var customBlocks: MDCustomBlocks?
    public var resolveWiki: ((String) -> MDWikiInfo)?
    /// Says what an ordinary link is (exists, a symbol in front of it); `reloadLinks()` asks again.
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
    /// Hidden content for studying: `||answer||` shows as a small eye, a `> [!hide] title`
    /// callout as its title line with an eye (its content folded away); tapping the eye shows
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
    /// Shows (true) or hides (false) all hidden content (`hideContent`), forgetting the eyes tapped.
    public func showAllHidden(_ shown: Bool) {
        engine.showAllHidden(shown)
        refresh()
    }
    /// A quarter-em gap between Chinese / Japanese characters and Latin letters or digits right
    /// next to them (display only; the text stays as written). Off by default.
    public var cjkLatinSpacing: Bool {
        get { engine.cjkLatinSpacing }
        set {
            guard newValue != engine.cjkLatinSpacing else { return }
            engine.setCJKLatinSpacing(newValue)
            refresh()
        }
    }
    /// Tables too wide for the view as cards, one per row (`MDEngine.setTableCards`): 0 never (they
    /// scroll sideways), 1 on narrow views (the default: a phone held upright), 2 always.
    public var tableCards = 1 {
        didSet {
            engine.setTableCards(tableCards)
            refresh()
        }
    }
    /// A link was tapped. Return true when handled; otherwise web addresses open in the browser.
    public var onLinkClick: ((MDEngine.Link) -> Bool)?
    /// Gets the edit menu the system built for the selection (Copy, Look Up …) and where it is;
    /// return the menu changed, another, or nil for the system's own.
    public var menuCustomizer: ((UIMenu, MDMenuContext) -> UIMenu?)?
    /// Off: the view takes no touches (a card around it handles taps and drags; open links
    /// yourself with `engine.link(at:)`). The name is the macOS view's.
    public var acceptsMouse = true {
        didSet { if !acceptsMouse { clearSelection() } }
    }
    /// Light / dark changed: set colours resolved for the new appearance, then `refresh()`.
    public var onAppearanceChange: ((MarkdownStaticView) -> Void)?
    /// The height changed by itself (a web image arrived, something was folded): resize the row.
    public var onHeightChange: ((CGFloat) -> Void)?
    /// A `#tag` was tapped: its name without `#`. Without it tags are not tappable.
    public var onTagClick: ((String) -> Void)?
    /// The user collapsed / expanded the properties panel.
    public var onPropertiesCollapsedChange: ((Bool) -> Void)?
    /// Fill the background with the theme's colour (off: transparent, for bubbles with their own).
    public var drawsBackground = false { didSet { setNeedsDisplay() } }
    /// The width the intrinsic height is for before the view has one of its own (as `UILabel`'s): set
    /// it when a self-sizing cell measures the view before giving it a frame. 0: the view's own.
    public var preferredMaxLayoutWidth: CGFloat = 0 {
        didSet { if preferredMaxLayoutWidth != oldValue { invalidateIntrinsicContentSize() } }
    }

    private var laidWidth: CGFloat = -1
    private lazy var tap = UITapGestureRecognizer(target: self, action: #selector(tapped(_:)))

    public init(dark: Bool = false, baseSize: Float = 15) {
        super.init(dark: dark, baseSize: baseSize, mode: .nonEditable)
        engine.setEditable(false, revealMarkers: false)
        engine.setPage(top: 0, left: 0, bottom: 0, right: 0, maxWidth: 0)
        engine.setPropertiesLabel(MDL("Properties"))
        engine.setTableCards(tableCards)
        // A finger does not hover: the fold arrows always show.
        md_set_fold_arrows(engine.raw, true)
        tap.delegate = self
        addGestureRecognizer(tap)
        isAccessibilityElement = true
        accessibilityTraits = .staticText
        registerForTraitChanges([UITraitUserInterfaceStyle.self, UITraitAccessibilityContrast.self]) { (view: MarkdownStaticView, _: UITraitCollection) in
            view.customBlocks?.dropSnapshots()
            view.onAppearanceChange?(view)
        }
    }

    /// The text shown.
    public var markdown: String {
        get { engine.source }
        set {
            engine.setTextWithoutLayout(newValue)
            engine.wikiReset()
            engine.linkInfoReset()
            linkIcons.reset()
            engine.embedReset()
            forgetText()
            invalidateLayout()
            selectionMoved()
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
    public func setHighlights(_ items: [(NSRange, UIColor)]) {
        engine.setHighlights(items)
        setNeedsDisplay()
    }

    public var selectedText: String { engine.selectedText }

    public func clearSelection() {
        setSelection(NSRange(location: 0, length: 0))
    }

    /// Frees the layout caches (the row scrolled off screen). Laid out again when drawn or measured.
    public func purgeCaches() {
        engine.purgeCaches()
        customBlocks?.dropSnapshots()
        laidWidth = -1
    }

    // MARK: Layout

    private func invalidateLayout() {
        laidWidth = -1
        invalidateIntrinsicContentSize()
        setNeedsLayout()
        setNeedsDisplay()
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

    /// An answer arrived later (a web image), or a tap folded something: lay out again and report
    /// the new height.
    private func hostAnswered() {
        let w = laidWidth > 0 ? laidWidth : bounds.width
        laidWidth = -1
        guard w > 0 else { return }
        let h = height(forWidth: w)
        invalidateIntrinsicContentSize()
        setNeedsDisplay()
        selectionMoved()
        onHeightChange?(h)
    }

    public override var intrinsicContentSize: CGSize {
        let w = preferredMaxLayoutWidth > 0 ? preferredMaxLayoutWidth : bounds.width > 0 ? bounds.width : laidWidth
        guard w > 0 else { return CGSize(width: UIView.noIntrinsicMetric, height: UIView.noIntrinsicMetric) }
        return CGSize(width: UIView.noIntrinsicMetric, height: height(forWidth: w))
    }

    public override func sizeThatFits(_ size: CGSize) -> CGSize {
        let w = size.width > 0 && size.width < 100_000 ? size.width : max(bounds.width, preferredMaxLayoutWidth)
        guard w > 0 else { return .zero }
        return CGSize(width: w, height: height(forWidth: w))
    }

    private var shownWidth: CGFloat = 0

    public override func layoutSubviews() {
        if abs(bounds.width - shownWidth) > 0.25 {
            shownWidth = bounds.width
            invalidateIntrinsicContentSize()
            setNeedsDisplay()
            layout(at: bounds.width)
            selectionMoved()
        }
        super.layoutSubviews()
    }

    // MARK: Drawing

    public override func drawContent(in ctx: CGContext, rect: CGRect) {
        layout(at: bounds.width > 0 ? bounds.width : laidWidth)
        if drawsBackground {
            ctx.setFillColor(MDPainter.color(engine.background))
            ctx.fill(rect)
        }
        if let onDrawBackground {
            ctx.saveGState()
            onDrawBackground(ctx, rect)
            ctx.restoreGState()
        }
        let list = engine.paint(y0: rect.minY, y1: rect.maxY)
        MDPainter.draw(list, in: ctx, fonts: fonts, images: images, icons: linkIcons)
        // Snapshots follow the engine's light / dark theme (a bubble pinned light in dark mode stays light).
        let look = UITraitCollection(userInterfaceStyle: engine.dark ? .dark : .light)
        customBlocks?.drawSnapshots(in: ctx, visible: rect, appearance: look)
    }

    // MARK: Taps

    /// What a tap at a point does.
    private enum Target {
        case footnote(Int)
        case link(MDEngine.Link)
        case tag(String)
        case image(UInt32, CGRect)
        /// Something the engine works itself (an eye, a fold arrow, the properties' triangle).
        case control(CGPoint)
    }

    private func target(at p: CGPoint) -> Target? {
        if let note = engine.footnote(at: p) { return .footnote(note.position) }
        if let link = engine.link(at: p) { return .link(link) }
        if onTagClick != nil, let tag = engine.tag(at: p) { return .tag(tag) }
        if engine.control(at: p) { return .control(p) }
        if let hit = engine.image(at: p) { return .image(hit.id, hit.rect) }
        return nil
    }

    /// What is under a finger at `p`: right there, else close by (an eye is smaller than a fingertip).
    private func target(near p: CGPoint) -> Target? {
        if let t = target(at: p) { return t }
        for d in [6.0, 12.0] {
            for (x, y) in [(0.0, -1.0), (0, 1), (-1, 0), (1, 0), (-0.7, -0.7), (0.7, -0.7), (-0.7, 0.7), (0.7, 0.7)] {
                switch target(at: CGPoint(x: p.x + x * d, y: p.y + y * d)) {
                case .image?, nil: continue
                case let t?: return t
                }
            }
        }
        return nil
    }

    /// Does what a tap at `point` (view coordinates) does: opens the link, picture or tag there, goes
    /// to the footnote, shows hidden content, folds. False: nothing there takes a tap.
    @discardableResult public func tap(at point: CGPoint) -> Bool {
        layout(at: bounds.width)
        guard let t = target(near: point) else { return false }
        switch t {
        case .footnote(let position):
            // To the definition (or back to the reference), in whatever scroll view holds this view.
            let y = engine.y(of: position)
            scrollIntoView(CGRect(x: 0, y: max(0, y - 24), width: 1, height: 96))
        case .link(let link):
            Self.open(link, handler: onLinkClick)
        case .tag(let tag):
            onTagClick?(tag)
        case .image(let id, let rect):
            MDImageViewer.clicked(id, rect: rect, engine: engine, images: images, handler: onImageClick, from: self)
        case .control(let p):
            let collapsed = engine.propertiesCollapsed
            let selection = engine.selectedRange
            engine.mouseDown(p, clicks: 1, shift: false)
            engine.selectedRange = selection
            hostAnswered()
            if engine.propertiesCollapsed != collapsed { onPropertiesCollapsedChange?(engine.propertiesCollapsed) }
        }
        return true
    }

    @objc private func tapped(_ g: UITapGestureRecognizer) {
        tap(at: g.location(in: self))
    }

    /// Taps on plain text are left to the view around this one (a card, a list row).
    public func gestureRecognizer(_ g: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
        g !== tap || target(near: touch.location(in: self)) != nil
    }

    /// The system's own gestures on the text go on beside the tap on a link.
    public func gestureRecognizer(_ g: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
        g === tap && other.view === self
    }

    /// A tap on a link is not also a tap on the card or row around it.
    public override func gestureRecognizer(_ g: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer) -> Bool {
        if g === tap, other is UITapGestureRecognizer, let v = other.view, v !== self, isDescendant(of: v) { return true }
        return super.gestureRecognizer(g, shouldBeRequiredToFailBy: other)
    }

    public override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        acceptsMouse ? super.hitTest(point, with: event) : nil
    }

    // MARK: Edit menu, keys

    public func editMenu(for textRange: UITextRange, suggestedActions: [UIMenuElement]) -> UIMenu? {
        guard let menuCustomizer else { return nil }
        let r = firstRect(for: textRange)
        return menuCustomizer(UIMenu(children: suggestedActions), engine.menuContext(at: CGPoint(x: r.midX, y: r.midY)))
    }

    public override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        switch action {
        case #selector(copy(_:)): return engine.selectedRange.length > 0
        case #selector(selectAll(_:)): return hasText && engine.selectedRange.length < sourceText.length
        case #selector(cut(_:)), #selector(paste(_:)), #selector(delete(_:)): return false
        default: return super.canPerformAction(action, withSender: sender)
        }
    }

    /// Copies the selection as Markdown, plus HTML (tables paste as tables).
    public override func copy(_ sender: Any?) {
        Self.copyToPasteboard(engine.selectedText)
    }

    public override func selectAll(_ sender: Any?) {
        setSelection(NSRange(location: 0, length: sourceText.length))
    }

    // MARK: VoiceOver

    /// What is shown, read aloud (without Markdown's markers).
    public override var accessibilityLabel: String? {
        get { super.accessibilityLabel ?? engine.readableText }
        set { super.accessibilityLabel = newValue }
    }
}
#endif
