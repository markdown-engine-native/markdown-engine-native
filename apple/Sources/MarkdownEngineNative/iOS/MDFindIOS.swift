#if os(iOS)
import UIKit

/// What the system's find bar is showing on an editor.
struct MDFindMarks {
    /// Every match it asked to be marked.
    var found = Set<NSRange>()
    /// The match it is at.
    var current: NSRange?
    /// The search under way: told when the text changes under it.
    var search: UITextSearchAggregator<AnyHashable?>?
    /// The panel itself is replacing (it counts again by itself).
    var replacing = false

    var isEmpty: Bool { found.isEmpty && current == nil }

    mutating func clear() {
        found = []
        current = nil
    }
}

/// The system's find bar (`UIFindInteraction`, as in Notes) for `MarkdownEditorView`: on with
/// `usesFindBar`. As on the Mac, matches are found in the Markdown as written (the same positions as
/// `replace`); going to one selects it, which opens folded sections and shows hidden markers and a
/// collapsed link address as text.
extension MarkdownEditorView: UITextSearching, UIFindInteractionDelegate {
    /// Opens the find bar (`usesFindBar`), with the field to replace when `replace` is set.
    public func showFindBar(replace: Bool = false) {
        guard let findInteraction else { return }
        // (Not over a composition: the find field takes the keyboard.)
        unmarkText()
        findInteraction.presentFindNavigator(showingReplace: replace && engine.isEditable)
    }

    var isFinding: Bool { findInteraction?.isFindNavigatorVisible == true }

    // MARK: The system's Find commands (⌘F, ⌥⌘F, ⌘G, ⇧⌘G, ⌘E, the menu bar): the bar's, or the host's

    public override func find(_ sender: Any?) {
        if usesFindBar { showFindBar() } else { onFind?(.show) }
    }

    public override func findAndReplace(_ sender: Any?) {
        if usesFindBar { showFindBar(replace: true) } else { onFind?(.show) }
    }

    public override func findNext(_ sender: Any?) {
        if usesFindBar { findInteraction?.findNext() } else { onFind?(.next) }
    }

    public override func findPrevious(_ sender: Any?) {
        if usesFindBar { findInteraction?.findPrevious() } else { onFind?(.previous) }
    }

    public override func useSelectionForFind(_ sender: Any?) {
        if usesFindBar { findInteraction?.searchText = engine.selectedText } else { onFind?(.useSelection) }
    }

    // MARK: UIFindInteractionDelegate

    public func findInteraction(_ interaction: UIFindInteraction, sessionFor view: UIView) -> UIFindSession? {
        UITextSearchingFindSession(searchableObject: self)
    }

    public func findInteraction(_ interaction: UIFindInteraction, didBegin session: UIFindSession) {
        showSelection()
    }

    public func findInteraction(_ interaction: UIFindInteraction, didEnd session: UIFindSession) {
        finds = MDFindMarks()
        setNeedsDisplay()
        // The match it was at stays selected.
        showSelection()
    }

    /// The text changed: what was found is no longer where it was. The bar searches again.
    func findTextChanged() {
        guard !finds.isEmpty || finds.search != nil else { return }
        finds.clear()
        if !finds.replacing { finds.search?.invalidate() }
    }

    // MARK: UITextSearching

    /// The matches of `q` in the Markdown as written.
    func matches(_ q: String, _ options: UITextSearchOptions) -> [NSRange] {
        matches(q, compare: options.stringCompareOptions, words: options.wordMatchMethod)
    }

    func matches(_ q: String, compare: NSString.CompareOptions, words: UITextSearchOptions.WordMatchMethod) -> [NSRange] {
        let text = sourceText
        guard !q.isEmpty else { return [] }
        var out: [NSRange] = []
        var at = 0
        while at < text.length {
            let r = text.range(of: q, options: compare.subtracting([.backwards, .anchored]), range: NSRange(location: at, length: text.length - at))
            guard r.location != NSNotFound, r.length > 0 else { break }
            at = NSMaxRange(r)
            let starts = words == .contains || !Self.inWord(text, r.location)
            let ends = words != .fullWord || !Self.inWord(text, at)
            if starts, ends { out.append(r) }
        }
        return out
    }

    /// Whether `at` is between two letters or digits.
    private static func inWord(_ s: NSString, _ at: Int) -> Bool {
        guard at > 0, at < s.length else { return false }
        func letter(_ i: Int) -> Bool {
            let c = s.substring(with: s.rangeOfComposedCharacterSequence(at: i))
            return c.unicodeScalars.first.map { CharacterSet.alphanumerics.contains($0) } ?? false
        }
        return letter(at - 1) && letter(at)
    }

    public func performTextSearch(queryString string: String, options: UITextSearchOptions, resultAggregator aggregator: UITextSearchAggregator<AnyHashable?>) {
        finds.search = aggregator
        for r in matches(string, options) { aggregator.foundRange(MDTextRange(r), searchString: string, document: nil) }
        aggregator.finishedSearching()
    }

    public func compare(_ foundRange: UITextRange, toRange: UITextRange, document: AnyHashable??) -> ComparisonResult {
        let (a, b) = (Self.nsRange(foundRange), Self.nsRange(toRange))
        return a.location == b.location ? .orderedSame : a.location < b.location ? .orderedAscending : .orderedDescending
    }

    public func decorate(foundTextRange range: UITextRange, document: AnyHashable??, usingStyle style: UITextSearchFoundTextStyle) {
        let r = Self.nsRange(range)
        switch style {
        case .found:
            finds.found.insert(r)
            if finds.current == r { finds.current = nil }
        case .highlighted:
            finds.found.insert(r)
            finds.current = r
        default:
            finds.found.remove(r)
            if finds.current == r { finds.current = nil }
        }
        setNeedsDisplay()
    }

    public func clearAllDecoratedFoundText() {
        finds.clear()
        setNeedsDisplay()
    }

    /// It goes to a match: selected, since markers show only around the caret (a match in a hidden link
    /// address, a collapsed one or a folded section is seen only that way).
    public func willHighlight(foundTextRange range: UITextRange, document: AnyHashable??) {
        let r = clamp(Self.nsRange(range))
        guard r != engine.selectedRange else { return }
        engine.selectRevealing(r)
        engineDidChange(scroll: false)
    }

    public func scrollRangeToVisible(_ range: UITextRange, inDocument: AnyHashable??) {
        let rects = engine.rangeRects(clamp(Self.nsRange(range)))
        guard let first = rects.first else { return }
        revealRect(rects.dropFirst().reduce(first) { $0.union($1) }.insetBy(dx: -8, dy: -40))
    }

    public var supportsTextReplacement: Bool { engine.isEditable }

    public func shouldReplace(foundTextRange: UITextRange, document: AnyHashable??, withText replacementText: String) -> Bool {
        engine.isEditable
    }

    public func replace(foundTextRange: UITextRange, document: AnyHashable??, withText replacementText: String) {
        guard engine.isEditable else { return }
        replace(clamp(Self.nsRange(foundTextRange)), with: replacementText)
    }

    /// Every match as one change (one undo step).
    public func replaceAll(queryString: String, options: UITextSearchOptions, withText replacementText: String) {
        replaceAll(matches(queryString, options), with: replacementText)
    }

    func replaceAll(_ ranges: [NSRange], with s: String) {
        guard engine.isEditable, let lo = ranges.first?.location, let hi = ranges.last.map({ NSMaxRange($0) }) else { return }
        let source = sourceText
        var out = ""
        var at = lo
        for r in ranges {
            out += source.substring(with: NSRange(location: at, length: r.location - at)) + s
            at = NSMaxRange(r)
        }
        replace(NSRange(location: lo, length: hi - lo), with: out)
    }

    // MARK: Drawing the matches

    /// The marked matches in `rect`, by their lines.
    private func shownMatches(in rect: CGRect) -> [CGRect] {
        guard !finds.found.isEmpty else { return [] }
        // (Only those near the text of this strip: there may be thousands.)
        let a = engine.index(at: CGPoint(x: 0, y: rect.minY)), b = engine.index(at: CGPoint(x: bounds.width, y: rect.maxY))
        let near = max(0, min(a, b) - 2000)...(max(a, b) + 2000)
        return finds.found.lazy.filter { $0 != self.finds.current && near.contains($0.location) }
            .flatMap { self.engine.rangeRects($0) }.filter { $0.intersects(rect) }
    }

    /// Under the text.
    func drawMatches(in ctx: CGContext, rect: CGRect) {
        let rects = shownMatches(in: rect)
        guard !rects.isEmpty else { return }
        ctx.setFillColor(UIColor.systemYellow.withAlphaComponent(engine.dark ? 0.35 : 0.4).cgColor)
        for r in rects {
            ctx.addPath(CGPath(roundedRect: r, cornerWidth: 3, cornerHeight: 3, transform: nil))
            ctx.fillPath()
        }
    }

    /// Over the text: the match it is at, dark on yellow in light and dark mode alike, as the system's.
    func drawCurrentMatch(in ctx: CGContext, rect: CGRect) {
        guard let current = finds.current else { return }
        let rects = engine.rangeRects(current)
        guard let first = rects.first, rects.contains(where: { $0.insetBy(dx: -3, dy: -3).intersects(rect) }) else { return }
        ctx.saveGState()
        ctx.setFillColor(UIColor.systemYellow.resolvedColor(with: UITraitCollection(userInterfaceStyle: .light)).cgColor)
        for r in rects {
            ctx.addPath(CGPath(roundedRect: r.insetBy(dx: -2, dy: -1), cornerWidth: 4, cornerHeight: 4, transform: nil))
            ctx.fillPath()
        }
        ctx.clip(to: rects)
        let all = rects.dropFirst().reduce(first) { $0.union($1) }
        MDPainter.draw(engine.paint(y0: all.minY, y1: all.maxY), in: ctx, fonts: fonts, images: images, icons: linkIcons, ink: 0x1A1A1AFF)
        ctx.restoreGState()
    }
}
#endif
