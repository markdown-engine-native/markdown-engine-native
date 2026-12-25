#if os(iOS)
import CMarkdownEngineNative
import QuartzCore
import UIKit
import UniformTypeIdentifiers

/// A key on a hardware keyboard (or Return / Tab typed on the screen's), for `keyInterceptor`.
public struct MDKeyPress {
    /// `UIKeyCommand.inputUpArrow` …, `UIKeyCommand.inputEscape`, "\r" for Return, "\t" for Tab.
    public let input: String
    public let modifiers: UIKeyModifierFlags

    public init(input: String, modifiers: UIKeyModifierFlags = []) {
        self.input = input
        self.modifiers = modifiers
    }
}

/// The Markdown editor (live preview: markers show where the caret is) for iOS and iPadOS. The Rust
/// engine owns the text, the selection, layout and every editing rule; the system draws the caret,
/// the selection's handles, the magnifier and the menu, and brings the keyboard and its input
/// methods (`UITextInput`); this view passes one to the other.
///
/// Put it in a scroll view with `makeScrollView()`. All positions are UTF-16 (`NSRange`). The same
/// members as the macOS view, with UIKit's types; tables too wide for a narrow view are cards, also
/// while they are edited (`tableCards`).
public final class MarkdownEditorView: MDTextSurface {
    /// While editing, a link's `(address "title")` is drawn as one link icon (the text and its
    /// brackets still show): the caret steps over it, Backspace right after it first selects it,
    /// tapping calls `onLinkURLClick`. Copy, cut, find and undo work on the text as written. Off by
    /// default.
    public var collapseLinkURLs: Bool {
        get { engine.collapseLinkURLs }
        set {
            guard newValue != engine.collapseLinkURLs else { return }
            engine.collapseLinkURLs = newValue
            engineDidChange(scroll: false)
        }
    }
    /// A link's address icon was tapped (`collapseLinkURLs`); the caret is already after the
    /// icon. Return true when handled (a popover to edit the address, written back with
    /// `replace(click.urlRange, with:)`); false places the caret as an ordinary tap does.
    public var onLinkURLClick: ((MDLinkURLClick) -> Bool)?
    /// While editing, a formula with more than `longMathLength` characters of TeX stays drawn
    /// when the caret goes to it, instead of opening into its source. The caret steps over it as one
    /// character; Backspace after it selects it (the next press deletes it). A tap on it, or Return
    /// while it is selected, calls `onMathClick`. Off by default.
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
    /// A collapsed formula was tapped, or Return pressed while it is selected (`collapseLongMath`).
    /// Return true when handled (a popover to edit the TeX, written back with
    /// `replaceMath(click, tex:)`); false: a tap places the caret as an ordinary tap does.
    public var onMathClick: ((MDMathClick) -> Bool)?

    /// Writes new TeX into the formula `click` came from (one undo step; the caret goes after the
    /// formula). False when the formula is no longer there.
    @discardableResult
    public func replaceMath(_ click: MDMathClick, tex: String) -> Bool {
        guard engine.replaceMath(at: click.range.location, tex: tex) else { return false }
        engineDidChange()
        return true
    }

    private func mathClick(_ m: MDEngine.CollapsedMath) -> MDMathClick {
        MDMathClick(tex: m.tex, range: m.range, texRange: m.texRange, isBlock: m.isBlock, rect: m.rect)
    }

    /// The user (or `replace`) changed the text; gets the whole new text. `setText` does not call it.
    public var onTextChange: ((String) -> Void)?
    public var onSelectionChange: (() -> Void)?
    public var onLayout: (() -> Void)?
    /// ⌘F / ⌘G / ⌘E on a hardware keyboard, when the find interface is the host's (see `usesFindBar`).
    public var onFind: ((MDFindAction) -> Void)?
    /// The system's find bar (above the keyboard; on iPad with a hardware keyboard at the bottom):
    /// `showFindBar()` opens it, ⌘F, ⌥⌘F, ⌘G, ⇧⌘G and ⌘E work it. Off by default: `onFind` gets those keys.
    public var usesFindBar = false {
        didSet {
            guard usesFindBar != oldValue else { return }
            if usesFindBar {
                let f = UIFindInteraction(sessionDelegate: self)
                addInteraction(f)
                findInteraction = f
            } else if let f = findInteraction {
                f.dismissFindNavigator()
                removeInteraction(f)
                findInteraction = nil
            }
        }
    }
    /// The find bar's interaction while `usesFindBar` is on.
    public private(set) var findInteraction: UIFindInteraction?
    var finds = MDFindMarks()
    /// Underlines misspelled words in the prose on screen (not in code, formulas or link addresses);
    /// the edit menu on one offers corrections. On by default; `spellCheckingType = .no` turns it
    /// off too.
    public var spellCheck = true { didSet { speller.changed() } }
    private(set) lazy var speller = MDSpeller(self)
    var checksSpelling: Bool { spellCheck && spellCheckingType != .no && engine.isEditable }
    /// Sees arrows, Return, Tab and Esc first; return true to keep one from the editor (a completion
    /// list open).
    public var keyInterceptor: ((MDKeyPress) -> Bool)?
    /// Light / dark changed: set colours resolved for the new appearance, then `refresh()`.
    public var onAppearanceChange: ((MarkdownEditorView) -> Void)?
    /// The user folded or opened a heading's section: the folded headings as UTF-16 positions, to
    /// keep and set back through `engine.folds` after `setText`.
    public var onFoldChange: (([Int]) -> Void)?
    /// An image was pasted: store it where the document can reach it and return the path or address
    /// to write (`![](…)`), or nil to leave it out. Without it images are not pasted.
    public var onPasteImage: ((MDPastedImage) -> String?)?
    /// Like `onPasteImage`, but what it returns is inserted as written (`![[name.png]]`, a sized
    /// image …), not wrapped in `![](…)`. Used instead of `onPasteImage` when both are set.
    public var onPasteImageMarkdown: ((MDPastedImage) -> String?)?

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
    public var placeholder: String? { didSet { setNeedsDisplay() } }
    public var placeholderColor: UIColor = .placeholderText { didSet { setNeedsDisplay() } }

    // The keyboard. Curly quotes and long dashes would change Markdown (`---`, `"title"`): off.
    public var autocapitalizationType: UITextAutocapitalizationType = .sentences
    public var autocorrectionType: UITextAutocorrectionType = .default
    public var spellCheckingType: UITextSpellCheckingType = .default { didSet { speller.changed() } }
    public var smartQuotesType: UITextSmartQuotesType = .no
    public var smartDashesType: UITextSmartDashesType = .no
    public var smartInsertDeleteType: UITextSmartInsertDeleteType = .no
    public var keyboardType: UIKeyboardType = .default
    public var keyboardAppearance: UIKeyboardAppearance = .default
    public var returnKeyType: UIReturnKeyType = .default

    /// Shown above the keyboard (a toolbar of the host's).
    public override var inputAccessoryView: UIView? {
        get { accessory }
        set {
            accessory = newValue
            if isFirstResponder { reloadInputViews() }
        }
    }
    private var accessory: UIView?

    private var lastWidth: CGFloat = -1
    private var lastRevision: UInt64 = 0
    private var lastFoldRevision: UInt64 = 0
    private var lastSelection = NSRange(location: 0, length: 0)
    private lazy var undoBridge = MDUndoBridge(self)
    private lazy var focusTap = UITapGestureRecognizer(target: self, action: #selector(tappedText(_:)))

    public init(engine: MDEngine) {
        super.init(engine: engine, mode: .editable)
        engine.setEditable(true)
        engine.setPropertiesLabel(MDL("Properties"))
        addGestureRecognizer(MDFingerWatch { [weak self] down in self?.fingers(down: down) })
        focusTap.delegate = self
        addGestureRecognizer(focusTap)
        addInteraction(UIDragInteraction(delegate: self))
        addInteraction(UIDropInteraction(delegate: self))
        addInteraction(UIScribbleInteraction(delegate: self))
        registerForTraitChanges([UITraitUserInterfaceStyle.self, UITraitAccessibilityContrast.self]) { (view: MarkdownEditorView, _: UITraitCollection) in
            view.onAppearanceChange?(view)
        }
    }

    /// A scroll view with this view as its document: lays out again when its width changes, and keeps
    /// the text clear of the keyboard.
    public func makeScrollView() -> UIScrollView {
        MDEditorScrollView(self)
    }

    private var scrollView: MDEditorScrollView? { superview as? MDEditorScrollView }

    // MARK: Host operations

    /// The document as Markdown.
    public var text: String { engine.source }

    /// Replaces the document (opening a file): not an edit, so `onTextChange` is not called and
    /// the undo history starts over. Scrolls to the top.
    public func setText(_ text: String) {
        inputDelegate?.textWillChange(self)
        engine.setTextWithoutLayout(text)
        documentReplaced()
        inputDelegate?.textDidChange(self)
        if formatsListIndentation { formatListIndentation() }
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
        forgetAnswers()
        forgetText()
        customBlocks?.removeViews()
        lastRevision = engine.revision
        lastFoldRevision = engine.foldRevision
        lastSelection = engine.selectedRange
        relayout(force: true)
        scrollView?.scroll(toY: 0)
        showSelection()
        findTextChanged()
    }

    /// The selected Markdown.
    public var selectedText: String { engine.selectedText }

    /// The selection, UTF-16 (the macOS view's `NSTextInputClient` method).
    public func selectedRange() -> NSRange { engine.selectedRange }

    /// Selects `range` (a caret when empty) and scrolls it into view.
    public func select(_ range: NSRange, scrollToVisible: Bool = true) {
        engine.selectedRange = clamp(range)
        engineDidChange(scroll: scrollToVisible)
    }

    /// Replaces `range` with `text` as one undo step (a completion written back); calls `onTextChange`.
    public func replace(_ range: NSRange, with text: String) {
        engine.replace(range, with: text)
        engineDidChange()
    }

    /// Rectangles of a range in this view's coordinates (one per line), e.g. to place a popup.
    public func rects(for range: NSRange) -> [CGRect] {
        range.length == 0 ? engine.firstRect(range).map { [$0] } ?? [] : engine.rangeRects(range)
    }

    /// Scrolls so that a UTF-16 position (a heading) is near the top.
    public func scrollTo(position: Int) {
        // A heading inside a folded section: open it first.
        if engine.unfold(at: position) { engineDidChange(scroll: false) }
        let y = engine.y(of: position) - 16
        scrollView?.scroll(toY: y <= engine.y(of: 0) ? 0 : y)
    }

    /// Lays out again (after changing the page, the theme, `engine.setEditable`, or anything the host
    /// answered).
    public override func refresh() {
        relayout(force: true)
    }

    override func hostAnswered() { refresh() }

    // MARK: Layout

    override func layoutNow() { relayout() }

    func relayout(force: Bool = false) {
        guard let scrollView else { return }
        let width = scrollView.textWidth
        guard width > 0, force || abs(width - lastWidth) > 0.5 else { return }
        lastWidth = width
        setMode(engine.isEditable ? .editable : .nonEditable)
        engine.layout(width: width)
        if serveHosts() { engine.layout(width: width) }
        placed()
        setNeedsDisplay()
        selectionMoved()
        speller.changed()
        onLayout?()
    }

    /// The view and the scroll view's content take the document's size, the custom blocks their places.
    private func placed() {
        guard let scrollView else { return }
        customBlocks?.sync(in: self)
        // At least as tall as what is seen: a tap below the text goes to its end.
        let size = CGSize(width: lastWidth, height: max(engine.docHeight, scrollView.shownHeight))
        if frame.size != size { frame = CGRect(origin: .zero, size: size) }
        if scrollView.contentSize != size { scrollView.contentSize = size }
    }

    /// After the engine changed the text or the selection (it has already laid out again). Hosts
    /// that call the engine directly call this afterwards.
    public func engineDidChange(scroll: Bool = true) {
        changed(scroll: scroll, tell: .text)
    }

    /// What the system (its keyboard, the caret it draws) hears of a change.
    private enum Tell {
        /// Nothing: it set the selection itself.
        case nothing
        /// The caret moved: it draws it there. Typing and compositions as the keyboard expects them
        /// (hearing that the text changed, it would give a composition up).
        case selection
        /// The same, once the keyboard is done: the Korean keyboard deletes a syllable and types it
        /// again longer, and hearing anything between the two it would start a new one.
        case selectionLater
        /// The text is not what the keyboard expects (undo, a paste, a bracket that closed itself): it
        /// reads it again.
        case text
    }

    private var tellLater = false

    private func tell(_ what: Tell) {
        switch what {
        case .nothing: return
        case .selectionLater:
            guard !tellLater else { return }
            tellLater = true
            DispatchQueue.main.async { [weak self] in
                guard let self, self.tellLater else { return }
                self.tellLater = false
                self.tell(.selection)
            }
        case .text:
            // (Both after the change: the system only drops what it remembers.)
            if engine.revision != lastRevision {
                inputDelegate?.textWillChange(self)
                inputDelegate?.textDidChange(self)
            }
            tell(.selection)
        case .selection:
            tellLater = false
            inputDelegate?.selectionWillChange(self)
            inputDelegate?.selectionDidChange(self)
        }
    }

    private func changed(scroll: Bool = true, tell what: Tell) {
        for p in MDEngine.takePanics() { NSLog("MarkdownEngineNative: engine panic (survived): %@", p) }
        if lastWidth > 0, serveHosts() { engine.layout(width: lastWidth) }
        let textChanged = engine.revision != lastRevision
        tell(what)
        placed()
        setNeedsDisplay()
        showSelection()
        if textChanged { findTextChanged() }
        speller.changed()
        if scroll { revealCaret() }
        onLayout?()
        if textChanged {
            lastRevision = engine.revision
            undoBridge.changed()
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
    }

    /// Scrolls just enough that the caret is seen.
    func revealCaret(animated: Bool = false) {
        let s = engine.selectedRange
        guard let r = engine.caretRect ?? engine.firstRect(NSRange(location: NSMaxRange(s), length: 0)) else { return }
        revealRect(r.insetBy(dx: 0, dy: -12), animated: animated)
    }

    /// Scrolls just enough that `r` is seen.
    func revealRect(_ r: CGRect, animated: Bool = false) {
        scrollView?.reveal(r, animated: animated)
    }

    override var hidesSelection: Bool { isFinding && !isFirstResponder }
    override var showsDropCaret: Bool { isDropTarget }
    private var isDropTarget = false

    /// Something is dragged over the view: the text does not move under the finger, as when selecting.
    func dropping(_ on: Bool) {
        guard isDropTarget != on else { return }
        isDropTarget = on
        engine.holdReveal(on)
        if !on { changed(scroll: false, tell: .selection) }
    }

    override func customBlocksChanged() {
        customBlocks?.replaceSource = { [weak self] id, source in
            guard let self, self.engine.replaceCustomSource(id, source) else { return }
            self.engineDidChange()
        }
        customBlocks?.editSource = { [weak self] id in
            guard let self, let f = self.engine.customFrames().first(where: { $0.id == id }) else { return }
            self.becomeFirstResponder()
            self.select(NSRange(location: f.sourceStart, length: 0))
        }
        customBlocks?.remeasure = { [weak self] id in
            guard let self, self.engine.remeasureCustom(id) else { return }
            self.refresh()
        }
    }

    // MARK: Drawing

    public override func drawContent(in ctx: CGContext, rect: CGRect) {
        ctx.setFillColor(MDPainter.color(engine.background))
        ctx.fill(rect)
        if let onDrawBackground {
            ctx.saveGState()
            onDrawBackground(ctx, rect)
            ctx.restoreGState()
        }
        drawMatches(in: ctx, rect: rect)
        MDPainter.draw(engine.paint(y0: rect.minY, y1: rect.maxY), in: ctx, fonts: fonts, images: images, icons: linkIcons)
        if let placeholder, !placeholder.isEmpty, engine.lengthU16 == 0, !isWriting {
            let origin = engine.caretRect.map { CGPoint(x: $0.minX, y: $0.minY) } ?? CGPoint(x: engine.contentX, y: 16)
            let color = placeholderColor.resolvedColor(with: traitCollection)
            (placeholder as NSString).draw(at: origin, withAttributes: [.font: UIFont.systemFont(ofSize: CGFloat(engine.baseSize)), .foregroundColor: color])
        }
    }

    override func drawMarks(in ctx: CGContext, rect: CGRect) {
        speller.draw(in: ctx, rect: rect)
        drawCurrentMatch(in: ctx, rect: rect)
    }

    /// Something is being written with Apple Pencil: no placeholder under it.
    private(set) var isWriting = false {
        didSet { if isWriting != oldValue { setNeedsDisplay() } }
    }

    func writing(_ on: Bool) { isWriting = on }

    // MARK: Typing (what the keyboard and its input methods call)

    /// Runs an edit the keyboard asked for. When it came out as the keyboard expects (`text` in place
    /// of `range`, the caret after it) nothing is said; when the engine did more (a list went on, a
    /// bracket closed itself), the keyboard reads the text again.
    private func typed(_ text: String, over range: NSRange, _ edit: () -> Void) {
        let before = engine.lengthU16
        edit()
        let n = (text as NSString).length
        let plain = engine.lengthU16 == before - range.length + n && engine.selectedRange == NSRange(location: range.location + n, length: 0)
        // (After a deletion in the same go: the Korean keyboard, see `Tell`.)
        changed(tell: !plain ? .text : text.isEmpty || tellLater ? .selectionLater : .selection)
    }

    /// What typing replaces: the composition, or the selection.
    private var typingRange: NSRange { engine.markedRange ?? engine.selectedRange }

    public override func insertText(_ text: String) {
        guard engine.isEditable else { return }
        if engine.markedRange == nil {
            if text == "\n" { return newline() }
            if text == "\t" { return command(MD_TAB, key: MDKeyPress(input: "\t")) }
        }
        typed(text, over: typingRange) { engine.insert(text) }
    }

    /// Return: the editor's new line (a list goes on …); on a selected collapsed formula the host's.
    private func newline() {
        if keyInterceptor?(MDKeyPress(input: "\r")) == true { return }
        if let onMathClick, let m = engine.selectedMath, onMathClick(mathClick(m)) { return }
        typed("\n", over: engine.selectedRange) { engine.command(Int(MD_NEWLINE)) }
    }

    public override func deleteBackward() {
        guard engine.isEditable else { return }
        // A keyboard that deletes inside its composition this way (most set a shorter one).
        if let m = engine.markedRange {
            let s = sourceText.substring(with: m) as NSString
            let end = engine.selectedRange.location - m.location
            guard end > 0 else { return }
            let c = s.rangeOfComposedCharacterSequence(at: end - 1)
            return setMarkedText(s.replacingCharacters(in: c, with: ""), selectedRange: NSRange(location: c.location, length: 0))
        }
        let sel = engine.selectedRange
        let gone = sel.length > 0 || sel.location == 0 ? sel : sourceText.rangeOfComposedCharacterSequence(at: sel.location - 1)
        typed("", over: gone) { engine.command(Int(MD_DELETE_BACK)) }
    }

    /// Autocorrection, a suggestion tapped, dictation, an input method converting typed text again.
    public override func replace(_ range: UITextRange, withText text: String) {
        guard engine.isEditable else { return }
        let r = clamp(Self.nsRange(range))
        typed(text, over: r) { engine.insert(text, replacing: r) }
    }

    /// The input method's composition (pinyin being typed).
    public override func setMarkedText(_ markedText: String?, selectedRange: NSRange) {
        guard engine.isEditable else { return }
        let s = markedText ?? ""
        if s.isEmpty {
            // Given up: its text goes.
            if let m = engine.markedRange { engine.insert("", replacing: m) }
            engine.unmark()
        } else {
            engine.setMarked(s, selected: selectedRange, replacing: nil)
        }
        changed(tell: .selection)
    }

    public override func unmarkText() {
        guard engine.markedRange != nil else { return }
        engine.unmark()
        changed(tell: .selection)
    }

    public override var markedTextRange: UITextRange? { engine.markedRange.map { MDTextRange($0) } }

    // MARK: Selecting with a finger

    private var fingerDown = false
    /// What is revealed is held as it was when the finger came down.
    private var holding = false
    /// Where the system last asked what is under a point: the caret it sets next goes there.
    private var asked: (offset: Int, point: CGPoint, time: CFTimeInterval)?

    public override func closestPosition(to point: CGPoint) -> UITextPosition? {
        let p = super.closestPosition(to: point)
        asked = (Self.offset(p), point, CACurrentMediaTime())
        return p
    }

    /// Where a tap puts the caret when the system asks for `offset`: it goes on from the place tapped to
    /// the nearest end of a word, and right of a line's text that end is past the line break, on the
    /// next line, or among a table's hidden bars, in the next cell. The caret stays on the line tapped.
    private func onTappedLine(_ offset: Int, _ a: (offset: Int, point: CGPoint, time: CFTimeInterval)) -> Int {
        guard offset != a.offset, let tapped = engine.firstRect(NSRange(location: a.offset, length: 0)) else { return offset }
        guard let there = engine.firstRect(NSRange(location: offset, length: 0)) else { return a.offset }
        func off(_ r: CGRect) -> CGFloat { max(r.minY - a.point.y, a.point.y - r.maxY, 0) }
        return off(there) > off(tapped) + 1 ? a.offset : offset
    }

    override func systemSelects(_ r: NSRange) {
        guard r != engine.selectedRange || asked != nil else { return }
        // While a finger drags a handle or the caret, what is revealed stays (the text does not move
        // under the finger); the markers at the caret show when it is lifted.
        if fingerDown {
            engine.holdReveal(true)
            holding = true
        }
        let a = asked.flatMap { CACurrentMediaTime() - $0.time < 1.5 ? $0 : nil }
        if r.length == 0, engine.isEditable, let a, onTappedLine(r.location, a) == a.offset, !engine.control(at: a.point) {
            // As a click there: at the end of a wrapped line the caret stays on that line.
            engine.mouseDown(a.point, clicks: 1, shift: false)
        } else {
            engine.selectedRange = r
        }
        asked = nil
        // (The system scrolls with the finger by itself.)
        changed(scroll: !fingerDown, tell: .nothing)
    }

    func fingers(down: Bool) {
        fingerDown = down
        guard !down else { return }
        // After the system's own handling of this touch.
        DispatchQueue.main.async { [weak self] in
            guard let self, !self.fingerDown, self.holding else { return }
            self.holding = false
            @MainActor func ends() -> [CGRect?] {
                let r = self.engine.selectedRange
                return [r.location, NSMaxRange(r)].map { self.engine.firstRect(NSRange(location: $0, length: 0)) }
            }
            let before = ends()
            self.engine.holdReveal(false)
            // (Told for nothing, the system would close the menu it just opened.)
            self.changed(scroll: false, tell: ends() == before ? .nothing : .selection)
        }
    }

    /// A tap on the text takes the focus (the system's interaction places the caret; for a view that is
    /// not its own text view it may leave the focus to us).
    @objc private func tappedText(_ g: UITapGestureRecognizer) {
        guard engine.isEditable, !isFirstResponder else { return }
        let p = g.location(in: self)
        guard becomeFirstResponder() else { return }
        let at = engine.index(at: p)
        asked = (at, p, CACurrentMediaTime())
        systemSelects(NSRange(location: at, length: 0))
    }

    public override func gestureRecognizer(_ g: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
        g === focusTap ? engine.isEditable && target(near: touch.location(in: self)) == nil : super.gestureRecognizer(g, shouldReceive: touch)
    }

    public override func gestureRecognizer(_ g: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
        g === focusTap || g is MDFingerWatch || super.gestureRecognizer(g, shouldRecognizeSimultaneouslyWith: other)
    }

    override var tapComesFirst: Bool { engine.isEditable }

    /// In an editor a tap opens a drawn link or tag and works what is drawn (checkboxes, eyes, fold
    /// arrows); on a link the caret is in, on pictures and footnotes it places the caret.
    override func target(at p: CGPoint) -> Target? {
        guard engine.isEditable else { return super.target(at: p) }
        if onLinkURLClick != nil, engine.linkURL(at: p) != nil { return .control(p) }
        if onMathClick != nil, engine.collapsedMath(at: p) != nil { return .control(p) }
        switch super.target(at: p) {
        case .link(let link)?:
            let caret = engine.selectedRange
            let inside = isFirstResponder && caret.location >= link.range.location && NSMaxRange(caret) <= NSMaxRange(link.range)
            return inside ? nil : .link(link)
        case .footnote?, .image?: return engine.control(at: p) ? .control(p) : nil
        case let other: return other
        }
    }

    override func pressControl(_ p: CGPoint) {
        guard engine.isEditable else {
            engine.mouseDown(p, clicks: 1, shift: false)
            return changed(scroll: false, tell: .text)
        }
        // A link's address icon, a collapsed formula: the host edits it (the caret goes after it, so
        // it stays drawn where it was).
        if let onLinkURLClick, let hit = engine.linkURL(at: p) {
            engine.selectedRange = NSRange(location: NSMaxRange(hit.range), length: 0)
            changed(scroll: false, tell: .text)
            let now = engine.linkURL(at: p) ?? hit
            let click = MDLinkURLClick(range: now.range, urlRange: now.urlRange, url: sourceText.substring(with: clamp(now.urlRange)), rect: now.rect)
            if !onLinkURLClick(click) { becomeFirstResponder() }
            return
        }
        if let onMathClick, let hit = engine.collapsedMath(at: p) {
            engine.selectedRange = NSRange(location: NSMaxRange(hit.range), length: 0)
            changed(scroll: false, tell: .text)
            if !onMathClick(mathClick(engine.collapsedMath(at: p) ?? hit)) { becomeFirstResponder() }
            return
        }
        let before = engine.selectedRange
        engine.mouseDown(p, clicks: 1, shift: false)
        // The properties' add button puts the caret in the new property.
        let moved = engine.selectedRange != before
        changed(scroll: moved, tell: .text)
        if moved { becomeFirstResponder() }
    }

    // MARK: Focus

    @discardableResult public override func becomeFirstResponder() -> Bool {
        let ok = super.becomeFirstResponder()
        if ok { showSelection() }
        return ok
    }

    public override func resignFirstResponder() -> Bool {
        unmarkText()
        let ok = super.resignFirstResponder()
        if ok { showSelection() }
        return ok
    }

    // MARK: Hardware keyboard

    private struct Key {
        let input: String
        let modifiers: UIKeyModifierFlags
        let command: Int32
        var extend = false
    }

    private static let keys: [Key] = {
        let (l, r, u, d) = (UIKeyCommand.inputLeftArrow, UIKeyCommand.inputRightArrow, UIKeyCommand.inputUpArrow, UIKeyCommand.inputDownArrow)
        let moves: [(String, UIKeyModifierFlags, Int32)] = [
            (l, [], Int32(MD_LEFT)), (r, [], Int32(MD_RIGHT)), (u, [], Int32(MD_UP)), (d, [], Int32(MD_DOWN)),
            (l, .alternate, Int32(MD_WORD_LEFT)), (r, .alternate, Int32(MD_WORD_RIGHT)),
            (l, .command, Int32(MD_LINE_LEFT)), (r, .command, Int32(MD_LINE_RIGHT)),
            (u, .command, Int32(MD_DOC_START)), (d, .command, Int32(MD_DOC_END)),
            (UIKeyCommand.inputHome, [], Int32(MD_LINE_START)), (UIKeyCommand.inputEnd, [], Int32(MD_LINE_END)),
            (UIKeyCommand.inputHome, .command, Int32(MD_DOC_START)), (UIKeyCommand.inputEnd, .command, Int32(MD_DOC_END)),
        ]
        return moves.map { Key(input: $0.0, modifiers: $0.1, command: $0.2) }
            + moves.map { Key(input: $0.0, modifiers: $0.1.union(.shift), command: $0.2, extend: true) }
            + [Key(input: "\r", modifiers: .shift, command: Int32(MD_SOFT_NEWLINE)), Key(input: "\t", modifiers: [], command: Int32(MD_TAB)), Key(input: "\t", modifiers: .shift, command: Int32(MD_BACKTAB))]
    }()

    public override var keyCommands: [UIKeyCommand]? {
        // The input method's own while it composes (arrows go through its candidates).
        guard engine.markedRange == nil else { return nil }
        func make(_ input: String, _ m: UIKeyModifierFlags, _ action: Selector) -> UIKeyCommand {
            let c = UIKeyCommand(input: input, modifierFlags: m, action: action)
            c.wantsPriorityOverSystemBehavior = true
            return c
        }
        var out: [UIKeyCommand] = []
        if engine.isEditable {
            out += Self.keys.map { make($0.input, $0.modifiers, #selector(pressed(_:))) }
            out += [make("z", .command, #selector(undo(_:))), make("z", [.command, .shift], #selector(redo(_:)))]
            if keyInterceptor != nil { out.append(make(UIKeyCommand.inputEscape, [], #selector(pressed(_:)))) }
        }
        out += [make("[", [.command, .alternate], #selector(foldHere(_:))), make("]", [.command, .alternate], #selector(unfoldHere(_:)))]
        if usesFindBar || onFind != nil {
            out += [
                make("f", .command, #selector(find(_:))), make("f", [.command, .alternate], #selector(findAndReplace(_:))),
                make("g", .command, #selector(findNext(_:))), make("g", [.command, .shift], #selector(findPrevious(_:))),
                make("e", .command, #selector(useSelectionForFind(_:))),
            ]
        }
        return out
    }

    @objc private func pressed(_ c: UIKeyCommand) {
        press(c.input ?? "", c.modifierFlags)
    }

    /// A key of the table above (also the tests' way in). False: not one.
    @discardableResult func press(_ input: String, _ modifiers: UIKeyModifierFlags) -> Bool {
        let key = MDKeyPress(input: input, modifiers: modifiers)
        guard let k = Self.keys.first(where: { $0.input == input && $0.modifiers == modifiers }) else {
            return keyInterceptor?(key) == true
        }
        command(k.command, extend: k.extend, key: key)
        return true
    }

    private func command(_ c: some BinaryInteger, extend: Bool = false, key: MDKeyPress? = nil) {
        if let key, keyInterceptor?(key) == true { return }
        engine.command(Int(c), extend: extend)
        changed(tell: .text)
    }

    public override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if let key = presses.first?.key, deletes(key.keyCode, key.modifierFlags) { return }
        super.pressesBegan(presses, with: event)
    }

    /// Deleting forward, by words and to the line's start (Delete alone is `deleteBackward`).
    func deletes(_ key: UIKeyboardHIDUsage, _ modifiers: UIKeyModifierFlags) -> Bool {
        guard engine.isEditable, engine.markedRange == nil else { return false }
        switch key {
        case .keyboardDeleteForward: command(MD_DELETE_FORWARD)
        case .keyboardDeleteOrBackspace where modifiers.contains(.alternate): command(MD_DELETE_WORD_BACK)
        case .keyboardDeleteOrBackspace where modifiers.contains(.command): command(MD_DELETE_TO_LINE_START)
        default: return false
        }
        return true
    }

    @objc func foldHere(_ sender: Any?) { if engine.foldAtCaret(true) { engineDidChange() } }
    @objc func unfoldHere(_ sender: Any?) { if engine.foldAtCaret(false) { engineDidChange() } }

    // MARK: Undo

    /// The engine's own history, for the system's ways to undo (three fingers, shaking, the iPad
    /// keyboard's buttons).
    public override var undoManager: UndoManager? { undoBridge }

    @objc public func undo(_ sender: Any?) {
        unmarkText()
        if engine.undo() { engineDidChange() }
    }

    @objc public func redo(_ sender: Any?) {
        if engine.redo() { engineDidChange() }
    }

    // MARK: Edit menu

    public override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        let editable = engine.isEditable, some = engine.selectedRange.length > 0
        switch action {
        case #selector(copy(_:)): return some
        case #selector(cut(_:)), #selector(delete(_:)): return editable && some
        case #selector(paste(_:)), #selector(pasteAndMatchStyle(_:)):
            let pb = Self.pasteboard
            return editable && (pb.hasStrings || (pb.hasImages && (onPasteImage != nil || onPasteImageMarkdown != nil)))
        case #selector(selectAll(_:)): return hasText && engine.selectedRange.length < sourceText.length
        case #selector(undo(_:)): return editable && engine.canUndo
        case #selector(redo(_:)): return editable && engine.canRedo
        case #selector(find(_:)), #selector(findNext(_:)), #selector(findPrevious(_:)): return usesFindBar || onFind != nil
        case #selector(findAndReplace(_:)): return editable && (usesFindBar || onFind != nil)
        case #selector(useSelectionForFind(_:)): return some && (usesFindBar || onFind != nil)
        default: return super.canPerformAction(action, withSender: sender)
        }
    }

    /// Copies the selection as Markdown, plus HTML (tables paste as tables).
    public override func copy(_ sender: Any?) {
        Self.copyToPasteboard(engine.selectedText)
    }

    public override func cut(_ sender: Any?) {
        guard engine.isEditable, engine.selectedRange.length > 0 else { return }
        copy(sender)
        engine.command(Int(MD_DELETE_BACK))
        engineDidChange()
    }

    public override func delete(_ sender: Any?) {
        guard engine.isEditable, engine.selectedRange.length > 0 else { return }
        engine.command(Int(MD_DELETE_BACK))
        engineDidChange()
    }

    public override func paste(_ sender: Any?) {
        paste(from: Self.pasteboard)
    }

    /// Always the plain text.
    public override func pasteAndMatchStyle(_ sender: Any?) {
        paste(from: Self.pasteboard, plain: true)
    }

    public override func selectAll(_ sender: Any?) {
        engine.command(Int(MD_SELECT_ALL))
        changed(scroll: false, tell: .text)
    }

    /// Inserts a pasteboard at the selection: what these views copied as its Markdown; images
    /// through `onPasteImage`; HTML from other apps converted to Markdown; otherwise the plain text.
    /// In a code block, formula, the properties or a table cell, and with `plain`, always the plain
    /// text.
    @discardableResult public func paste(from pb: UIPasteboard, plain: Bool = false) -> Bool {
        guard engine.isEditable else { return false }
        var insert = pb.string
        if !plain, !engine.caretInCode, !pb.contains(pasteboardTypes: [Self.markdownType]) {
            if let images = pastedImages(pb) {
                insert = images
            } else if let html = Self.html(pb), let md = MDEngine.markdown(fromHTML: html) {
                insert = md
            }
        }
        guard let s = insert, !s.isEmpty else { return false }
        unmarkText()
        engine.insert(s)
        engineDidChange()
        return true
    }

    private static func html(_ pb: UIPasteboard) -> String? {
        switch pb.value(forPasteboardType: UTType.html.identifier) {
        case let s as String: return s
        case let d as Data: return String(data: d, encoding: .utf8)
        default: return nil
        }
    }

    /// `![](…)` for a picture on the pasteboard, as the host stored it; nil when there is none (or
    /// no `onPasteImage`). A picture next to text (Word, Pages): the text wins.
    private func pastedImages(_ pb: UIPasteboard) -> String? {
        guard onPasteImage != nil || onPasteImageMarkdown != nil, !pb.hasStrings, !pb.contains(pasteboardTypes: [UTType.html.identifier]) else { return nil }
        var parts: [String] = []
        for k in 0..<pb.numberOfItems {
            let item = IndexSet(integer: k)
            for (type, ext) in Self.imageKinds {
                guard let data = pb.data(forPasteboardType: type.identifier, inItemSet: item)?.first, !data.isEmpty else { continue }
                if let s = stored(MDPastedImage(data: data, fileURL: nil, fileExtension: ext)) { parts.append(s) }
                break
            }
        }
        if parts.isEmpty, let png = pb.image?.pngData(), let s = stored(MDPastedImage(data: png, fileURL: nil, fileExtension: "png")) { parts = [s] }
        return parts.isEmpty ? nil : parts.joined(separator: "\n")
    }

    static let imageKinds: [(UTType, String)] = [(.png, "png"), (.jpeg, "jpg"), (.gif, "gif"), (.heic, "heic"), (.webP, "webp")]

    /// The Markdown for a picture as the host stored it (`onPasteImageMarkdown`, `onPasteImage`).
    func stored(_ image: MDPastedImage) -> String? {
        if let onPasteImageMarkdown { return onPasteImageMarkdown(image) }
        return onPasteImage?(image).map { path in "![](\(path.contains(where: { " ()".contains($0) }) ? "<\(path)>" : path))" }
    }

    /// Hides the selection (`||…||`) or unhides the hidden text at it (the menu's Hide / Unhide;
    /// `engine.spoilerAction` says which).
    @objc public func toggleSpoiler(_ sender: Any?) {
        if engine.toggleSpoiler() { engineDidChange() }
    }

    @objc public func foldAllHeadings(_ sender: Any?) {
        engine.foldAll(true)
        engineDidChange(scroll: false)
    }

    @objc public func unfoldAllHeadings(_ sender: Any?) {
        engine.foldAll(false)
        engineDidChange(scroll: false)
    }

    /// In front: corrections for a misspelled word. After the system's: Learn / Ignore Spelling, Hide /
    /// Unhide, and the table's rows and columns when the caret is in one.
    override func menuItems() -> (first: [UIMenuElement], last: [UIMenuElement]) {
        guard engine.isEditable else { return ([], []) }
        var first: [UIMenuElement] = []
        var out: [UIMenuElement] = []
        if let bad = speller.word(at: engine.selectedRange) {
            first = bad.guesses.prefix(4).map { g in
                UIAction(title: g) { [weak self] _ in
                    guard let self, self.sourceText.substring(with: self.clamp(bad.range)) == bad.word else { return }
                    self.replace(bad.range, with: g)
                }
            }
            if first.isEmpty { first = [UIAction(title: MDL("No Guesses Found"), attributes: .disabled) { _ in }] }
            out.append(UIAction(title: MDL("Learn Spelling")) { [weak self] _ in self?.speller.learn(bad.word) })
            out.append(UIAction(title: MDL("Ignore Spelling")) { [weak self] _ in self?.speller.ignore(bad.word) })
        }
        if let a = engine.spoilerAction {
            out.append(UIAction(title: MDL(a == .hide ? "Hide" : "Unhide")) { [weak self] _ in self?.toggleSpoiler(nil) })
        }
        if let table = tableMenu() { out.append(table) }
        return (first, out)
    }

    private func tableMenu() -> UIMenu? {
        guard let t = engine.tableState else { return nil }
        let span = engine.tableSpan ?? (1, 1)
        func item(_ title: String, _ op: some BinaryInteger, _ enabled: Bool = true, on: Bool = false) -> UIAction {
            UIAction(title: MDL(title), attributes: enabled ? [] : .disabled, state: on ? .on : .off) { [weak self] _ in
                guard let self, self.engine.tableOp(Int(op)) else { return }
                self.engineDidChange()
            }
        }
        let align = engine.tableAlign
        var columns = [
            UIMenu(title: MDL("Align Column"), children: [
                item("Align Left", MD_TABLE_ALIGN_LEFT, on: align == Int(MD_TABLE_ALIGN_LEFT)), item("Align Center", MD_TABLE_ALIGN_CENTER, on: align == Int(MD_TABLE_ALIGN_CENTER)),
                item("Align Right", MD_TABLE_ALIGN_RIGHT, on: align == Int(MD_TABLE_ALIGN_RIGHT)), item("No Alignment", MD_TABLE_ALIGN_NONE, on: align == Int(MD_TABLE_ALIGN_NONE)),
            ]) as UIMenuElement,
        ]
        if let nowrap = engine.tableNowrap { columns.append(item("Don't Wrap Column", MD_TABLE_TOGGLE_NOWRAP, on: nowrap)) }
        let groups: [[UIMenuElement]] = [
            [item("Insert Row Above", MD_TABLE_ROW_ABOVE, t.row > 0), item("Insert Row Below", MD_TABLE_ROW_BELOW),
             item("Insert Column Left", MD_TABLE_COL_LEFT), item("Insert Column Right", MD_TABLE_COL_RIGHT)],
            [item("Move Row Up", MD_TABLE_MOVE_ROW_UP, t.row > 1), item("Move Row Down", MD_TABLE_MOVE_ROW_DOWN, t.row > 0 && t.row + 1 < t.rows),
             item("Move Column Left", MD_TABLE_MOVE_COL_LEFT, t.col > 0), item("Move Column Right", MD_TABLE_MOVE_COL_RIGHT, t.col + 1 < t.cols)],
            [item("Merge Right", MD_TABLE_MERGE_RIGHT, t.col + span.cols < t.cols), item("Merge Down", MD_TABLE_MERGE_DOWN, t.row > 0 && t.row + span.rows < t.rows),
             item("Unmerge Cells", MD_TABLE_UNMERGE, span.cols > 1 || span.rows > 1)],
            columns,
            [item("Delete Row", MD_TABLE_DELETE_ROW, t.row > 0 && t.rows > 1), item("Delete Column", MD_TABLE_DELETE_COL, t.cols > 1)],
        ]
        return UIMenu(title: MDL("Table"), children: groups.map { UIMenu(options: .displayInline, children: $0) })
    }
}

/// Apple Pencil: the system writes into every editable text view by itself (`UITextInput`); the
/// placeholder makes way for it.
extension MarkdownEditorView: UIScribbleInteractionDelegate {
    public func scribbleInteractionWillBeginWriting(_ interaction: UIScribbleInteraction) { writing(true) }
    public func scribbleInteractionDidFinishWriting(_ interaction: UIScribbleInteraction) { writing(false) }
}

/// The scroll view around an editor (`MarkdownEditorView.makeScrollView()`).
final class MDEditorScrollView: UIScrollView {
    private let editor: MarkdownEditorView
    /// The keyboard on screen (screen coordinates); nil: none.
    private var keyboard: CGRect?
    /// What the keyboard added to the bottom inset (the rest is the host's).
    private var keyboardInset: CGFloat = 0
    private var laidFor = CGSize.zero

    init(_ editor: MarkdownEditorView) {
        self.editor = editor
        super.init(frame: .zero)
        alwaysBounceVertical = true
        keyboardDismissMode = .interactive
        addSubview(editor)
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(keyboardMoved(_:)), name: UIResponder.keyboardWillChangeFrameNotification, object: nil)
        center.addObserver(self, selector: #selector(keyboardMoved(_:)), name: UIResponder.keyboardWillHideNotification, object: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    /// The width text is laid out at (beside a notch: less).
    var textWidth: CGFloat { bounds.width - adjustedContentInset.left - adjustedContentInset.right }

    /// The height the text is seen in: less the bars and the keyboard.
    var shownHeight: CGFloat { max(0, bounds.height - adjustedContentInset.top - adjustedContentInset.bottom) }

    /// Scrolled (tests see it too): what came into view is checked for spelling.
    private var checkedAt: CGFloat = 0

    override func layoutSubviews() {
        super.layoutSubviews()
        if abs(contentOffset.y - checkedAt) > 100 {
            checkedAt = contentOffset.y
            editor.speller.changed()
        }
        let size = CGSize(width: textWidth, height: shownHeight)
        guard size != laidFor, size.width > 0 else { return }
        let resized = laidFor != .zero
        laidFor = size
        makeRoom()
        editor.relayout(force: true)
        if resized, editor.isFirstResponder { editor.revealCaret() }
    }

    override func adjustedContentInsetDidChange() {
        super.adjustedContentInsetDidChange()
        setNeedsLayout()
    }

    @objc private func keyboardMoved(_ note: Notification) {
        let frame = note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect
        keyboard = note.name == UIResponder.keyboardWillHideNotification ? nil : frame
        let time = note.userInfo?[UIResponder.keyboardAnimationDurationUserInfoKey] as? Double ?? 0.25
        UIView.animate(withDuration: time) {
            self.makeRoom()
            if self.editor.isFirstResponder { self.editor.revealCaret() }
        }
    }

    /// The bottom inset covers what the keyboard covers of this view (nothing when the host already
    /// keeps the view above it).
    private func makeRoom() {
        var covered: CGFloat = 0
        if let keyboard, let window {
            let k = convert(window.screen.coordinateSpace.convert(keyboard, to: window), from: window)
            covered = k.height > 0 && k.intersects(bounds) ? max(0, bounds.maxY - k.minY - safeAreaInsets.bottom) : 0
        }
        guard abs(covered - keyboardInset) > 0.5 else { return }
        contentInset.bottom += covered - keyboardInset
        verticalScrollIndicatorInsets.bottom += covered - keyboardInset
        keyboardInset = covered
    }

    /// Scrolls so that document y is at the top of what is seen, kept in range.
    func scroll(toY y: CGFloat, animated: Bool = false) {
        let i = adjustedContentInset
        let most = max(-i.top, contentSize.height - bounds.height + i.bottom)
        setContentOffset(CGPoint(x: -i.left, y: max(-i.top, min(y - i.top, most))), animated: animated)
    }

    /// Scrolls just enough that `r` is seen.
    func reveal(_ r: CGRect, animated: Bool) {
        let top = contentOffset.y + adjustedContentInset.top
        if r.minY < top {
            scroll(toY: r.minY, animated: animated)
        } else if r.maxY > top + shownHeight {
            scroll(toY: min(r.minY, r.maxY - shownHeight), animated: animated)
        }
    }
}

/// The engine's undo history as an `UndoManager` (what the system asks to undo).
private final class MDUndoBridge: UndoManager {
    private weak var editor: MarkdownEditorView?

    init(_ editor: MarkdownEditorView) {
        self.editor = editor
        super.init()
    }

    override var canUndo: Bool { MainActor.assumeIsolated { editor?.engine.isEditable == true && editor?.engine.canUndo == true } }
    override var canRedo: Bool { MainActor.assumeIsolated { editor?.engine.isEditable == true && editor?.engine.canRedo == true } }
    override func undo() { MainActor.assumeIsolated { editor?.undo(nil) } }
    override func redo() { MainActor.assumeIsolated { editor?.redo(nil) } }

    /// The system's undo buttons look again.
    func changed() {
        NotificationCenter.default.post(name: .NSUndoManagerCheckpoint, object: self)
    }
}

/// Says when fingers go down on the view and when the last one is lifted; takes no touch from anyone.
private final class MDFingerWatch: UIGestureRecognizer, UIGestureRecognizerDelegate {
    private let report: (Bool) -> Void
    private var count = 0

    init(_ report: @escaping (Bool) -> Void) {
        self.report = report
        super.init(target: nil, action: nil)
        cancelsTouchesInView = false
        delaysTouchesEnded = false
        delegate = self
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
        if count == 0 { report(true) }
        count += touches.count
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent) { lifted(touches.count) }
    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent) { lifted(touches.count) }

    private func lifted(_ n: Int) {
        count = max(0, count - n)
        if count == 0 {
            report(false)
            state = .failed
        }
    }

    override func reset() {
        super.reset()
        if count > 0 {
            count = 0
            report(false)
        }
    }

    override func canPrevent(_ other: UIGestureRecognizer) -> Bool { false }
    override func canBePrevented(by other: UIGestureRecognizer) -> Bool { false }
    func gestureRecognizer(_ g: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { true }
}
#endif
