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
    /// Off: the view takes no touches (a card around it handles taps and drags; open links
    /// yourself with `engine.link(at:)`). The name is the macOS view's.
    public var acceptsMouse = true {
        didSet { if !acceptsMouse { clearSelection() } }
    }
    /// Light / dark changed: set colours resolved for the new appearance, then `refresh()`.
    public var onAppearanceChange: ((MarkdownStaticView) -> Void)?
    /// The height changed by itself (a web image arrived, something was folded): resize the row.
    public var onHeightChange: ((CGFloat) -> Void)?
    /// Fill the background with the theme's colour (off: transparent, for bubbles with their own).
    public var drawsBackground = false { didSet { setNeedsDisplay() } }
    /// The width the intrinsic height is for before the view has one of its own (as `UILabel`'s): set
    /// it when a self-sizing cell measures the view before giving it a frame. 0: the view's own.
    public var preferredMaxLayoutWidth: CGFloat = 0 {
        didSet { if preferredMaxLayoutWidth != oldValue { invalidateIntrinsicContentSize() } }
    }

    private var laidWidth: CGFloat = -1

    public init(dark: Bool = false, baseSize: Float = 15) {
        super.init(engine: MDEngine(dark: dark, baseSize: baseSize), mode: .nonEditable)
        engine.setEditable(false, revealMarkers: false)
        engine.setPage(top: 0, left: 0, bottom: 0, right: 0, maxWidth: 0)
        engine.setPropertiesLabel(MDL("Properties"))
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
            forgetAnswers()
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
    public override func refresh() {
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

    override func layoutNow() { layout(at: bounds.width) }

    private func layout(at width: CGFloat) {
        guard width > 0, abs(width - laidWidth) > 0.25 else { return }
        laidWidth = width
        engine.layout(width: width)
        if serveHosts() {
            engine.layout(width: width)
        }
    }

    /// An answer arrived later (a web image), or a tap folded something: lay out again and report
    /// the new height.
    override func hostAnswered() {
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

    public override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
        acceptsMouse ? super.hitTest(point, with: event) : nil
    }

    // MARK: Edit menu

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
