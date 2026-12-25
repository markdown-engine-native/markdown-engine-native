#if os(iOS)
import CMarkdownEngineNative
import UIKit
import UniformTypeIdentifiers

/// A place in the document's text (UTF-16, as `NSRange` and the engine count).
public final class MDTextPosition: UITextPosition {
    public let offset: Int

    public init(_ offset: Int) { self.offset = offset }

    public override func isEqual(_ object: Any?) -> Bool { (object as? MDTextPosition)?.offset == offset }
    public override var hash: Int { offset }
}

/// A range of the document's text (UTF-16).
public final class MDTextRange: UITextRange {
    public let range: NSRange

    public init(_ range: NSRange) { self.range = range }

    public override var start: UITextPosition { MDTextPosition(range.location) }
    public override var end: UITextPosition { MDTextPosition(NSMaxRange(range)) }
    public override var isEmpty: Bool { range.length == 0 }
    public override func isEqual(_ object: Any?) -> Bool { (object as? MDTextRange)?.range == range }
    public override var hash: Int { range.hashValue }
}

private final class MDSelectionRect: UITextSelectionRect {
    private let r: CGRect
    private let first: Bool, last: Bool

    init(_ r: CGRect, start: Bool = false, end: Bool = false) {
        self.r = r
        first = start
        last = end
    }

    override var rect: CGRect { r }
    override var writingDirection: NSWritingDirection { .natural }
    override var containsStart: Bool { first }
    override var containsEnd: Bool { last }
    override var isVertical: Bool { false }
}

/// One strip of the document, drawn by the view. A long reply is many times taller than the
/// largest layer the system can show (and would take hundreds of megabytes): only the strips near
/// the visible part exist.
private final class MDStripLayer: CALayer {
    weak var surface: MDTextSurface?

    override init() { super.init() }

    init(surface: MDTextSurface) {
        self.surface = surface
        super.init()
        needsDisplayOnBoundsChange = true
    }

    override init(layer: Any) {
        surface = (layer as? MDStripLayer)?.surface
        super.init(layer: layer)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    /// Changes show at once, without Core Animation's fades and moves.
    override func action(forKey event: String) -> CAAction? { nil }

    override func draw(in ctx: CGContext) {
        guard let surface else { return }
        let r = frame
        MainActor.assumeIsolated {
            ctx.translateBy(x: -r.minX, y: -r.minY)
            withPlatformContext(ctx) {
                surface.drawContent(in: ctx, rect: r)
                surface.drawMarks(in: ctx, rect: r)
            }
        }
    }
}

/// What the iOS views share: the engine's drawing in strips, the system's text selection (long
/// press, handles, magnifier, edit menu) over the engine's text, sideways swipes over wide tables
/// and formulas. View coordinates are document coordinates. Use `MarkdownStaticView`.
@MainActor
public class MDTextSurface: UIView, UITextInput, UITextInteractionDelegate, UIGestureRecognizerDelegate {
    public let engine: MDEngine
    public let fonts: MDFontCache

    /// The system's selection (long press, handles, menu).
    private(set) var interaction: UITextInteraction
    private lazy var tap = UITapGestureRecognizer(target: self, action: #selector(tapped(_:)))
    private lazy var swipe = UIPanGestureRecognizer(target: self, action: #selector(swiped(_:)))

    init(engine: MDEngine, mode: UITextInteractionMode) {
        self.engine = engine
        fonts = MDFontCache(engine: engine)
        interaction = UITextInteraction(for: mode)
        super.init(frame: .zero)
        engine.setHostDrawsSelection(true)
        isOpaque = false
        backgroundColor = .clear
        connect(interaction)
        swipe.delegate = self
        swipe.maximumNumberOfTouches = 1
        swipe.allowedScrollTypesMask = .all
        addGestureRecognizer(swipe)
        tap.delegate = self
        addGestureRecognizer(tap)
        engine.setTableCards(tableCards)
        // A finger does not hover: the fold arrows always show.
        md_set_fold_arrows(engine.raw, true)
    }

    private func connect(_ i: UITextInteraction) {
        i.textInput = self
        i.delegate = self
        addInteraction(i)
    }

    /// Selecting only, or a caret and a keyboard (the system's interaction is made for one of them).
    func setMode(_ mode: UITextInteractionMode) {
        guard interaction.textInteractionMode != mode else { return }
        removeInteraction(interaction)
        interaction = UITextInteraction(for: mode)
        connect(interaction)
        if isFirstResponder { reloadInputViews() }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    // MARK: What the host sets and answers (both views)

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
    /// Measures and shows custom blocks (registered fence languages).
    public var customBlocks: MDCustomBlocks? { didSet { customBlocksChanged() } }
    func customBlocksChanged() {}
    public var resolveWiki: ((String) -> MDWikiInfo)?
    /// Says what an ordinary link is (exists, a symbol in front of it); `reloadLinks()` asks again.
    public var resolveLink: ((String) -> MDLinkInfo?)? {
        didSet {
            engine.setLinkInfoEnabled(resolveLink != nil)
            linkIcons.reset()
            refresh()
        }
    }
    let linkIcons = MDLinkIcons()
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
    /// A `#tag` was tapped: its name without `#`. Without it tags are not tappable.
    public var onTagClick: ((String) -> Void)?
    /// The user collapsed / expanded the properties panel.
    public var onPropertiesCollapsedChange: ((Bool) -> Void)?
    /// Lays out again (after changing the page, the theme or anything the host answered).
    public func refresh() {}
    /// An answer arrived later (a web image), or a tap folded something.
    func hostAnswered() {}
    /// Lays out at the view's width if it is not.
    func layoutNow() {}

    /// Asks `resolveEmbed` again for every `![[note]]`.
    public func reloadEmbeds() {
        engine.embedReset()
        refresh()
    }

    /// Asks `resolveWiki` again for every `[[…]]`.
    public func reloadWiki() {
        engine.wikiReset()
        refresh()
    }

    /// Asks `resolveLink` again for every link (the host's state changed).
    public func reloadLinks() {
        engine.linkInfoReset()
        linkIcons.reset()
        refresh()
    }

    /// Another document: every link, embed and note is asked about again.
    func forgetAnswers() {
        engine.wikiReset()
        engine.linkInfoReset()
        linkIcons.reset()
        engine.embedReset()
    }

    /// Answers the engine's image, custom block and link requests; true when it must lay out again.
    func serveHosts() -> Bool {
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

    // MARK: Taps

    /// What a tap at a point does.
    enum Target {
        case footnote(Int)
        case link(MDEngine.Link)
        case tag(String)
        case image(UInt32, CGRect)
        /// Something the engine works itself (an eye, a fold arrow, the properties' triangle).
        case control(CGPoint)
    }

    func target(at p: CGPoint) -> Target? {
        if let note = engine.footnote(at: p) { return .footnote(note.position) }
        if let link = engine.link(at: p) { return .link(link) }
        if onTagClick != nil, let tag = engine.tag(at: p) { return .tag(tag) }
        if engine.control(at: p) { return .control(p) }
        if let hit = engine.image(at: p) { return .image(hit.id, hit.rect) }
        return nil
    }

    /// What is under a finger at `p`: right there, else close by (an eye is smaller than a fingertip).
    func target(near p: CGPoint) -> Target? {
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
        layoutNow()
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
            pressControl(p)
            if engine.propertiesCollapsed != collapsed { onPropertiesCollapsedChange?(engine.propertiesCollapsed) }
        }
        return true
    }

    /// Works what the engine drew at `p` (an eye, a fold arrow …); a reader's selection stays.
    func pressControl(_ p: CGPoint) {
        let selection = engine.selectedRange
        engine.mouseDown(p, clicks: 1, shift: false)
        engine.selectedRange = selection
        hostAnswered()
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

    // MARK: Edit menu

    /// What the view adds to the system's edit menu: in front of it and after it.
    func menuItems() -> (first: [UIMenuElement], last: [UIMenuElement]) { ([], []) }

    public func editMenu(for textRange: UITextRange, suggestedActions: [UIMenuElement]) -> UIMenu? {
        let own = menuItems()
        guard menuCustomizer != nil || !own.first.isEmpty || !own.last.isEmpty else { return nil }
        let menu = UIMenu(children: own.first + suggestedActions + own.last)
        guard let menuCustomizer else { return menu }
        let r = firstRect(for: textRange)
        return menuCustomizer(menu, engine.menuContext(at: CGPoint(x: r.midX, y: r.midY)))
    }

    // MARK: Drawing in strips

    private static let stripHeight: CGFloat = 512
    private var strips: [Int: MDStripLayer] = [:]
    private var scrollers: [(view: UIScrollView, watch: [NSKeyValueObservation])] = []

    /// Draws the document's rows in `rect` (view coordinates; `ctx` with y pointing down): the page
    /// colour, the text, the custom blocks' pictures. Also for a picture of the document (an export).
    public func drawContent(in ctx: CGContext, rect: CGRect) {}

    /// Over the text on screen only (underlined misspellings, the find bar's match).
    func drawMarks(in ctx: CGContext, rect: CGRect) {}

    /// How tall the strips' document is.
    var contentHeight: CGFloat { bounds.height }

    public override func setNeedsDisplay() {
        super.setNeedsDisplay()
        strips.values.forEach { $0.setNeedsDisplay() }
    }

    public override func setNeedsDisplay(_ rect: CGRect) {
        super.setNeedsDisplay(rect)
        for s in strips.values where s.frame.intersects(rect) {
            s.setNeedsDisplay(rect.offsetBy(dx: -s.frame.minX, dy: -s.frame.minY))
        }
    }

    public override func layoutSubviews() {
        super.layoutSubviews()
        watchScrolling()
        updateStrips()
    }

    public override func didMoveToWindow() {
        super.didMoveToWindow()
        watchScrolling()
        updateStrips()
        setNeedsLayout()
    }

    public override var contentScaleFactor: CGFloat {
        didSet {
            for s in strips.values where s.contentsScale != contentScaleFactor {
                s.contentsScale = contentScaleFactor
                s.setNeedsDisplay()
            }
        }
    }

    /// The part of the view on screen: inside every clipping view above it.
    var visiblePart: CGRect {
        guard let window else { return .null }
        var r = bounds
        var up: UIView? = superview
        while let v = up {
            if v.clipsToBounds || v is UIScrollView { r = r.intersection(convert(v.bounds, from: v)) }
            up = v.superview
        }
        return r.intersection(convert(window.bounds, from: window))
    }

    /// A short view is drawn whole; a tall one follows the scroll views it is in.
    private var isTall: Bool { bounds.height > 3 * Self.stripHeight }

    private func watchScrolling() {
        var above: [UIScrollView] = []
        if window != nil, isTall {
            var up: UIView? = superview
            while let v = up {
                if let s = v as? UIScrollView { above.append(s) }
                up = v.superview
            }
        }
        guard above.map(ObjectIdentifier.init) != scrollers.map({ ObjectIdentifier($0.view) }) else { return }
        scrollers = above.map { s in
            let changed: () -> Void = { [weak self] in MainActor.assumeIsolated { self?.updateStrips() } }
            return (s, [s.observe(\.contentOffset) { _, _ in changed() }, s.observe(\.zoomScale) { _, _ in changed() }])
        }
    }

    private func updateStrips() {
        let size = bounds.size
        guard window != nil, size.width > 0, size.height > 0 else {
            strips.values.forEach { $0.removeFromSuperlayer() }
            strips = [:]
            return
        }
        let h = Self.stripHeight
        let count = Int((size.height / h).rounded(.up))
        var want = 0..<count
        if isTall {
            let seen = visiblePart
            guard !seen.isNull, seen.height > 0 else {
                // Scrolled away: keep what there is near by, make nothing.
                return
            }
            // One strip more on each side, so scrolling meets finished drawing.
            let lo = max(0, Int(seen.minY / h) - 1)
            want = lo..<max(lo, min(count, Int(seen.maxY / h) + 2))
        }
        for (i, s) in strips where i >= count || i < want.lowerBound - 2 || i >= want.upperBound + 2 {
            s.removeFromSuperlayer()
            strips[i] = nil
        }
        for i in want {
            let frame = CGRect(x: 0, y: CGFloat(i) * h, width: size.width, height: min(h, size.height - CGFloat(i) * h))
            let s: MDStripLayer
            if let old = strips[i] {
                s = old
            } else {
                s = MDStripLayer(surface: self)
                s.contentsScale = window?.screen.scale ?? contentScaleFactor
                strips[i] = s
                // Under the system's selection views and the custom blocks' views.
                layer.insertSublayer(s, at: 0)
                s.setNeedsDisplay()
            }
            if s.frame != frame { s.frame = frame }
        }
    }

    /// Strips there are now (tests).
    var stripCount: Int { strips.count }

    // MARK: Sideways swipes over a wide table or formula

    private var swipeFrom = CGPoint.zero
    private var swipeDone: CGFloat = 0
    private var glide: CADisplayLink?
    private var glideSpeed: CGFloat = 0
    private var glideTime: CFTimeInterval = 0

    /// Whether the table or formula at `p` can move for a finger going `dx` (to the left: negative).
    private func canSwipe(at p: CGPoint, dx: CGFloat) -> Bool {
        guard dx != 0, engine.scrollTable(at: p, by: dx < 0 ? 1 : -1) else { return false }
        engine.scrollTable(at: p, by: dx < 0 ? -1 : 1)
        return true
    }

    @objc private func swiped(_ g: UIPanGestureRecognizer) {
        let t = g.translation(in: self).x
        switch g.state {
        case .began, .changed:
            if engine.scrollTable(at: swipeFrom, by: swipeDone - t) { contentMoved() }
            swipeDone = t
        case .ended:
            glideSpeed = -g.velocity(in: self).x
            guard abs(glideSpeed) > 80 else { return }
            glideTime = CACurrentMediaTime()
            let link = CADisplayLink(target: self, selector: #selector(glideOn(_:)))
            link.add(to: .main, forMode: .common)
            glide = link
        default:
            break
        }
    }

    /// The table goes on after the finger left, slowing down as the system's scroll views do.
    @objc private func glideOn(_ link: CADisplayLink) {
        let now = CACurrentMediaTime()
        let dt = min(0.05, now - glideTime)
        glideTime = now
        let moved = engine.scrollTable(at: swipeFrom, by: glideSpeed * dt)
        glideSpeed *= pow(UIScrollView.DecelerationRate.normal.rawValue, dt * 1000)
        if moved { contentMoved() }
        if !moved || abs(glideSpeed) < 15 || window == nil { stopGlide() }
    }

    private func stopGlide() {
        glide?.invalidate()
        glide = nil
    }

    /// The drawing changed without the text changing (a table moved sideways).
    func contentMoved() {
        setNeedsDisplay()
        selectionMoved()
    }

    public override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        stopGlide()
        super.touchesBegan(touches, with: event)
    }

    public override func gestureRecognizerShouldBegin(_ g: UIGestureRecognizer) -> Bool {
        guard g === swipe else { return super.gestureRecognizerShouldBegin(g) }
        stopGlide()
        let v = swipe.velocity(in: self), t = swipe.translation(in: self)
        let (dx, dy) = t == .zero ? (v.x, v.y) : (t.x, t.y)
        guard abs(dx) > abs(dy) else { return false }
        // Where the finger came down, not where it is by now.
        let at = swipe.location(in: self)
        swipeFrom = CGPoint(x: at.x - t.x, y: at.y - t.y)
        swipeDone = 0
        return canSwipe(at: swipeFrom, dx: dx)
    }

    /// A list or page around this view waits for the sideways swipe to say no (it does at once when
    /// the finger goes up or down, or there is nothing to move under it); a tap on a link is not
    /// also a tap on the card or row around it.
    public func gestureRecognizer(_ g: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer) -> Bool {
        guard let v = other.view else { return false }
        if g === swipe { return v is UIScrollView && other is UIPanGestureRecognizer && isDescendant(of: v) }
        // (The system's own tap on the text is no `UITapGestureRecognizer`.)
        if g === tap, v === self { return tapComesFirst && other !== swipe && !(other is UILongPressGestureRecognizer) && !(other is UIPanGestureRecognizer) }
        if g === tap { return other is UITapGestureRecognizer && isDescendant(of: v) }
        return false
    }

    /// Whether the system's own taps on the text wait for a tap on a link (an editor: a tap that opens
    /// a link does not also put the caret there).
    var tapComesFirst: Bool { false }

    // MARK: Text input: the text

    private var textCache: (revision: UInt64, text: NSString)?

    /// The source as `NSString`, copied from the engine only when it changed.
    var sourceText: NSString {
        let rev = engine.revision
        if let c = textCache, c.revision == rev { return c.text }
        let s = engine.source as NSString
        textCache = (rev, s)
        return s
    }

    func forgetText() { textCache = nil }

    func clamp(_ r: NSRange) -> NSRange {
        let n = sourceText.length
        let a = max(0, min(r.location, n))
        return NSRange(location: a, length: max(0, min(NSMaxRange(r), n) - a))
    }

    static func offset(_ p: UITextPosition?) -> Int { (p as? MDTextPosition)?.offset ?? 0 }
    static func nsRange(_ r: UITextRange?) -> NSRange { (r as? MDTextRange)?.range ?? NSRange(location: 0, length: 0) }

    public func text(in range: UITextRange) -> String? {
        sourceText.substring(with: clamp(Self.nsRange(range)))
    }

    public var hasText: Bool { sourceText.length > 0 }

    // Changing the text: the editor's part; a reader has nothing to change.
    public func replace(_ range: UITextRange, withText text: String) {}
    public func insertText(_ text: String) {}
    public func deleteBackward() {}
    public func setMarkedText(_ markedText: String?, selectedRange: NSRange) {}
    public func unmarkText() {}
    public var markedTextRange: UITextRange? { nil }
    public var markedTextStyle: [NSAttributedString.Key: Any]?

    @available(iOS 18.0, *)
    public var isEditable: Bool { engine.isEditable }

    /// No keyboard for a view that only selects (iOS 17 asks nothing else; `isEditable` from iOS 18).
    private lazy var noKeyboard = UIView(frame: .zero)
    public override var inputView: UIView? { engine.isEditable ? nil : noKeyboard }

    // MARK: Text input: the selection

    public weak var inputDelegate: UITextInputDelegate?
    public lazy var tokenizer: UITextInputTokenizer = UITextInputStringTokenizer(textInput: self)
    public var textInputView: UIView { self }

    public override var canBecomeFirstResponder: Bool { true }

    public var selectedTextRange: UITextRange? {
        get { MDTextRange(engine.selectedRange) }
        set { systemSelects(clamp(Self.nsRange(newValue))) }
    }

    /// The system set the selection (a finger, the keyboard).
    func systemSelects(_ r: NSRange) {
        guard r != engine.selectedRange else { return }
        engine.selectedRange = r
        selectionChanged()
    }

    /// The selection changed (by the system or the host).
    func selectionChanged() {}

    /// Selects `r` from the program: the system hears of it (its handles and menu follow).
    func setSelection(_ r: NSRange) {
        inputDelegate?.selectionWillChange(self)
        engine.selectedRange = clamp(r)
        inputDelegate?.selectionDidChange(self)
        showSelection()
        selectionChanged()
    }

    /// The system's highlight and handles (part of its text interaction). It shows them by itself for
    /// a selection made with a finger; for one made by the program, or text that moved, it is told.
    func showSelection() {
        let some = window != nil && !hidesSelection && (engine.selectedRange.length > 0 || (engine.isEditable && (isFirstResponder || showsDropCaret)))
        for case let display as UITextSelectionDisplayInteraction in interactions {
            if display.isActivated != some { display.isActivated = some }
            if some { display.setNeedsSelectionUpdate() }
        }
    }

    /// The find bar marks its match itself.
    var hidesSelection: Bool { false }
    /// Something is dragged over the view: the caret shows where it goes, also without the focus.
    var showsDropCaret: Bool { false }

    /// The selected text moved on screen (laid out again, a table scrolled): its highlight and handles
    /// follow.
    func selectionMoved() {
        // (Not while the input method composes: it would give the composition up.)
        guard engine.markedRange == nil, engine.selectedRange.length > 0 || isFirstResponder else { return showSelection() }
        inputDelegate?.selectionWillChange(self)
        inputDelegate?.selectionDidChange(self)
        showSelection()
    }

    public var beginningOfDocument: UITextPosition { MDTextPosition(0) }
    public var endOfDocument: UITextPosition { MDTextPosition(sourceText.length) }

    public func textRange(from a: UITextPosition, to b: UITextPosition) -> UITextRange? {
        let (x, y) = (Self.offset(a), Self.offset(b))
        return MDTextRange(NSRange(location: min(x, y), length: abs(y - x)))
    }

    public func position(from p: UITextPosition, offset: Int) -> UITextPosition? {
        let text = sourceText
        let q = Self.offset(p) + offset
        guard q >= 0, q <= text.length else { return nil }
        guard q < text.length else { return MDTextPosition(q) }
        // Never inside a character (an emoji is several units).
        let c = text.rangeOfComposedCharacterSequence(at: q)
        return MDTextPosition(c.location == q ? q : offset > 0 ? NSMaxRange(c) : c.location)
    }

    public func position(from p: UITextPosition, in direction: UITextLayoutDirection, offset: Int) -> UITextPosition? {
        switch direction {
        case .left, .right:
            return position(from: p, offset: direction == .right ? offset : -offset)
        case .up, .down:
            var q = Self.offset(p)
            for _ in 0..<max(0, offset) {
                guard let r = engine.firstRect(NSRange(location: q, length: 0)) else { break }
                let y = direction == .up ? r.minY - r.height * 0.6 : r.maxY + r.height * 0.6
                guard y > 0, y < engine.docHeight else {
                    q = direction == .up ? 0 : sourceText.length
                    break
                }
                q = engine.index(at: CGPoint(x: r.minX, y: y))
            }
            return MDTextPosition(q)
        @unknown default:
            return p
        }
    }

    public func compare(_ a: UITextPosition, to b: UITextPosition) -> ComparisonResult {
        let (x, y) = (Self.offset(a), Self.offset(b))
        return x == y ? .orderedSame : x < y ? .orderedAscending : .orderedDescending
    }

    public func offset(from a: UITextPosition, to b: UITextPosition) -> Int { Self.offset(b) - Self.offset(a) }

    public func position(within range: UITextRange, farthestIn direction: UITextLayoutDirection) -> UITextPosition? {
        direction == .left || direction == .up ? range.start : range.end
    }

    public func characterRange(byExtending p: UITextPosition, in direction: UITextLayoutDirection) -> UITextRange? {
        let q = Self.offset(p)
        guard let other = position(from: p, in: direction, offset: 1) else { return MDTextRange(NSRange(location: q, length: 0)) }
        return textRange(from: p, to: other)
    }

    public func baseWritingDirection(for position: UITextPosition, in direction: UITextStorageDirection) -> NSWritingDirection { .natural }
    public func setBaseWritingDirection(_ writingDirection: NSWritingDirection, for range: UITextRange) {}

    // MARK: Text input: geometry

    public func firstRect(for range: UITextRange) -> CGRect {
        let r = Self.nsRange(range)
        return engine.rangeRects(r).first ?? engine.firstRect(r) ?? .zero
    }

    public func caretRect(for position: UITextPosition) -> CGRect {
        let at = Self.offset(position)
        // (The caret itself knows which end of a wrapped line it is at.)
        let caret = engine.selectedRange == NSRange(location: at, length: 0) ? engine.caretRect : nil
        guard var r = caret ?? place(of: at) else { return .zero }
        r.size.width = 2
        return r
    }

    /// Where a caret at `offset` stands. Among hidden markers (the bars at a table's end, after Select
    /// All): at the nearest text that is shown.
    private func place(of offset: Int) -> CGRect? {
        if let r = engine.firstRect(NSRange(location: offset, length: 0)) { return r }
        let n = sourceText.length
        for d in 1...max(1, min(n, 400)) {
            if offset - d >= 0, let r = engine.firstRect(NSRange(location: offset - d, length: 0)) { return r }
            if offset + d <= n, let r = engine.firstRect(NSRange(location: offset + d, length: 0)) { return r }
        }
        return nil
    }

    public func selectionRects(for range: UITextRange) -> [UITextSelectionRect] {
        let r = clamp(Self.nsRange(range))
        guard r.length > 0 else { return [] }
        var out: [UITextSelectionRect] = engine.rangeRects(r).map { MDSelectionRect($0) }
        // Where the handles go: at the ends of the text, whatever order the pieces come in.
        func end(_ at: Int) -> CGRect? {
            place(of: at).map { CGRect(x: $0.minX, y: $0.minY, width: 0, height: $0.height) }
        }
        if let a = end(r.location) { out.insert(MDSelectionRect(a, start: true), at: 0) }
        if let b = end(NSMaxRange(r)) { out.append(MDSelectionRect(b, end: true)) }
        return out
    }

    public func closestPosition(to point: CGPoint) -> UITextPosition? {
        MDTextPosition(engine.index(at: point))
    }

    public func closestPosition(to point: CGPoint, within range: UITextRange) -> UITextPosition? {
        let r = Self.nsRange(range)
        return MDTextPosition(max(r.location, min(NSMaxRange(r), engine.index(at: point))))
    }

    public func characterRange(at point: CGPoint) -> UITextRange? {
        let i = engine.index(at: point)
        let text = sourceText
        guard i < text.length else { return nil }
        return MDTextRange(text.rangeOfComposedCharacterSequence(at: i))
    }

    // MARK: Links, pictures and the pasteboard (both views)

    /// Opens `link`: the host's `handler` first, then web and mail addresses in the system.
    static func open(_ link: MDEngine.Link, handler: ((MDEngine.Link) -> Bool)?) {
        if handler?(link) == true { return }
        guard link.kind == .url, let url = URL(string: link.target), let scheme = url.scheme?.lowercased(),
              ["http", "https", "mailto"].contains(scheme)
        else { return }
        UIApplication.shared.open(url)
    }

    /// Marks what these views copied: pasting it back uses the Markdown, not the HTML next to it.
    public static let markdownType = "tech.xvanturing.markdown-engine.markdown"

    /// Where Copy goes (tests use one of their own).
    static var pasteboard = UIPasteboard.general

    static func copyToPasteboard(_ s: String) {
        guard !s.isEmpty else { return }
        pasteboard.setItems([[
            UTType.utf8PlainText.identifier: s,
            UTType.html.identifier: MDEngine.html(s),
            markdownType: s,
        ]])
    }

    /// Scrolls whatever scroll view holds this view so that `rect` shows.
    func scrollIntoView(_ rect: CGRect) {
        var up: UIView? = superview
        while let v = up {
            if let s = v as? UIScrollView {
                s.scrollRectToVisible(convert(rect, to: s), animated: true)
                return
            }
            up = v.superview
        }
    }
}
#endif
