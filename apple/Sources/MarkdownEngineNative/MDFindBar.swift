#if os(macOS)
import AppKit
import CMarkdownEngineNative

/// The system find bar (`NSTextFinder`, as in TextEdit and Notes) for `MarkdownEditorView`:
/// on with `usesFindBar`. The editor is the finder's client; the bar sits above the text in the
/// editor's scroll view. Matches are found in the Markdown as written (the same positions as
/// `replace`); going to one opens folded sections and shows a collapsed link address as text.
extension MarkdownEditorView: NSTextFinderClient {
    /// The finder (made the first time the find bar is used).
    var finder: NSTextFinder {
        if let f = textFinderStore { return f }
        let f = NSTextFinder()
        f.client = self
        if let scroll = enclosingScrollView {
            scroll.findBarPosition = .aboveContent
            f.findBarContainer = scroll
        }
        f.isIncrementalSearchingEnabled = true
        f.incrementalSearchingShouldDimContentView = true
        textFinderStore = f
        return f
    }

    /// Runs a find bar action (`NSTextFinder.Action`: show, next, previous, replace, use selection…).
    public func performTextFinderAction(tag: Int) {
        guard let action = NSTextFinder.Action(rawValue: tag) else { return }
        if finder.findBarContainer == nil, let scroll = enclosingScrollView {
            scroll.findBarPosition = .aboveContent
            finder.findBarContainer = scroll
        }
        finder.performAction(action)
    }

    /// The text changed (or was replaced): the finder searches it again.
    func finderTextChanged() {
        guard let f = textFinderStore else { return }
        finderString = nil
        f.noteClientStringWillChange()
        f.findIndicatorNeedsUpdate = true
    }

    // MARK: NSTextFinderClient

    public var string: String {
        if let (rev, s) = finderString, rev == engine.revision { return s }
        let s = engine.source
        finderString = (engine.revision, s)
        return s
    }

    public var isSelectable: Bool { true }
    public var allowsMultipleSelection: Bool { false }
    public var isEditable: Bool { engine.isEditable }

    public var firstSelectedRange: NSRange { engine.selectedRange }

    public var selectedRanges: [NSValue] {
        get { [NSValue(range: engine.selectedRange)] }
        set {
            guard let r = newValue.first?.rangeValue else { return }
            // Folded sections open; a match in a collapsed link address shows it as text.
            engine.selectRevealing(r)
            engineDidChange(scroll: false)
            textFinderStore?.findIndicatorNeedsUpdate = true
        }
    }

    /// The finder goes to a match (also while searching as you type, when it does not select):
    /// the match is selected, since markers show only around the caret: a match in a hidden link
    /// address, a collapsed one or a folded section is seen only that way.
    public func scrollRangeToVisible(_ range: NSRange) {
        if engine.selectedRange != range {
            engine.selectRevealing(range)
            engineDidChange(scroll: false)
        }
        let rects = engine.rangeRects(range)
        guard let first = rects.first else { return }
        let all = rects.dropFirst().reduce(first) { $0.union($1) }
        reveal(all.insetBy(dx: -8, dy: -40))
    }

    public var visibleCharacterRanges: [NSValue] {
        let v = visibleRect
        guard v.height > 0 else { return [NSValue(range: NSRange(location: 0, length: (string as NSString).length))] }
        let a = engine.index(at: CGPoint(x: v.minX, y: v.minY))
        let b = engine.index(at: CGPoint(x: v.maxX, y: v.maxY))
        return [NSValue(range: NSRange(location: min(a, b), length: abs(b - a)))]
    }

    public func rects(forCharacterRange range: NSRange) -> [NSValue]? {
        engine.rangeRects(range).map { NSValue(rect: $0) }
    }

    public func contentView(at index: Int, effectiveCharacterRange outRange: NSRangePointer) -> NSView {
        outRange.pointee = NSRange(location: 0, length: (string as NSString).length)
        return self
    }

    /// Replace All hands every match at once: they are replaced as one change (one undo step).
    public func shouldReplaceCharacters(inRanges ranges: [NSValue], with strings: [String]) -> Bool {
        guard engine.isEditable else { return false }
        guard ranges.count > 1, ranges.count == strings.count else { return true }
        let pairs = zip(ranges.map(\.rangeValue), strings).sorted { $0.0.location < $1.0.location }
        guard let lo = pairs.first?.0.location, let hi = pairs.map({ NSMaxRange($0.0) }).max() else { return true }
        let source = string as NSString
        var out = ""
        var at = lo
        for (r, s) in pairs where r.location >= at {
            out += source.substring(with: NSRange(location: at, length: r.location - at)) + s
            at = NSMaxRange(r)
        }
        out += source.substring(with: NSRange(location: at, length: hi - at))
        replace(NSRange(location: lo, length: hi - lo), with: out)
        finderTextChanged()
        return false
    }

    public func replaceCharacters(in range: NSRange, with string: String) {
        guard engine.isEditable else { return }
        replace(range, with: string)
    }

    /// The text of a match inside the system's find indicator (its light yellow, in light and
    /// dark mode alike): the characters as drawn, in near-black, without backgrounds; hidden
    /// markers are not drawn (they are not drawn at all).
    public func drawCharacters(in range: NSRange, forContentView view: NSView) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        let rects = engine.rangeRects(range)
        guard let first = rects.first else { return }
        let all = rects.dropFirst().reduce(first) { $0.union($1) }
        ctx.saveGState()
        ctx.clip(to: rects)
        let list = engine.paint(y0: all.minY, y1: all.maxY)
        MDPainter.draw(list, in: ctx, fonts: fonts, images: images, icons: linkIcons, ink: 0x1A1A1AFF)
        ctx.restoreGState()
    }

    public func didReplaceCharacters() {
        finderTextChanged()
    }
}
#endif
