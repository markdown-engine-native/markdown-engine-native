#if os(macOS)
import AppKit
#else
import UIKit
#endif
import CMarkdownEngineNative
import CoreGraphics
import Foundation

/// Swift owner of one Rust engine (`mdcore`). Main thread only. Text positions are UTF-16, the
/// same unit as `NSRange`.
public final class MDEngine {
    /// The C engine (crates/mdcore/include/mdcore.h), for calls this wrapper does not cover.
    public let raw: OpaquePointer

    public init(dark: Bool, baseSize: Float) {
        MDSystemFonts.install
        raw = md_engine_new(dark, baseSize)
        self.baseSize = baseSize
        self.dark = dark
    }

    /// Body text size and appearance as last set.
    public private(set) var baseSize: Float
    public private(set) var dark: Bool

    deinit {
        md_engine_free(raw)
    }

    // MARK: Document

    public func setText(_ text: String) {
        var text = text
        text.withUTF8 { md_set_text(raw, $0.baseAddress, $0.count) }
    }

    /// `n` copies of `text`, every line of each later copy made unique (for honest timings).
    public func setText(_ text: String, repeating n: Int) {
        var text = text
        text.withUTF8 { md_set_text_repeated(raw, $0.baseAddress, $0.count, UInt32(max(n, 1))) }
    }

    public var source: String {
        var len = 0
        guard let p = md_source(raw, &len), len > 0 else { return "" }
        return String(decoding: UnsafeBufferPointer(start: p, count: len), as: UTF8.self)
    }

    public var revision: UInt64 { md_revision(raw) }

    public func setTheme(dark: Bool, baseSize: Float) {
        self.dark = dark
        self.baseSize = baseSize
        md_set_theme(raw, dark, baseSize)
    }

    public func setEditable(_ editable: Bool, revealMarkers: Bool) {
        self.revealMarkers = revealMarkers
        isEditable = editable
        md_set_editable(raw, editable, revealMarkers)
    }

    /// Whether the text can be edited (false: read-only, selection and copy only).
    public private(set) var isEditable = false

    /// Lays out the document at `width`; returns its height.
    @discardableResult public func layout(width: CGFloat) -> CGFloat {
        CGFloat(md_layout(raw, Float(width)))
    }

    public var docHeight: CGFloat { CGFloat(md_doc_height(raw)) }

    /// Draw commands for the document rows `y0..<y1`. Valid until the next call on this engine.
    public func paint(y0: CGFloat, y1: CGFloat) -> MdPaintList {
        var list = MdPaintList()
        md_paint(raw, Float(y0), Float(y1), &list)
        return list
    }

    public func font(_ id: UInt32) -> MdFontInfo? {
        var info = MdFontInfo()
        return md_font(raw, id, &info) ? info : nil
    }

    public var stats: MdStats {
        var s = MdStats()
        md_stats(raw, &s)
        return s
    }

    public var background: UInt32 { md_background(raw) }

    // MARK: Editing

    private func repl(_ r: NSRange?) -> (Int64, Int64) {
        guard let r, r.location != NSNotFound else { return (-1, 0) }
        return (Int64(r.location), Int64(r.length))
    }

    public func insert(_ s: String, replacing r: NSRange? = nil) {
        var s = s
        let (a, l) = repl(r)
        s.withUTF8 { md_insert_text(raw, $0.baseAddress, $0.count, a, l) }
    }

    public func setMarked(_ s: String, selected: NSRange, replacing r: NSRange?) {
        var s = s
        let (a, l) = repl(r)
        s.withUTF8 {
            md_set_marked_text(raw, $0.baseAddress, $0.count, UInt32(selected.location), UInt32(selected.length), a, l)
        }
    }

    public func unmark() { md_unmark_text(raw) }

    public var markedRange: NSRange? {
        var s: UInt32 = 0, l: UInt32 = 0
        return md_marked_range(raw, &s, &l) ? NSRange(location: Int(s), length: Int(l)) : nil
    }

    /// Selects `range` so that it can be seen (a find going to a match): folded sections holding it
    /// open, a match in a collapsed link address shows that address as text until the selection moves.
    public func selectRevealing(_ range: NSRange) {
        md_select_revealing(raw, UInt32(max(0, range.location)), UInt32(max(0, range.length)))
    }

    public var selectedRange: NSRange {
        get {
            var s: UInt32 = 0, l: UInt32 = 0
            md_selected_range(raw, &s, &l)
            return NSRange(location: Int(s), length: Int(l))
        }
        set { md_set_selected_range(raw, UInt32(newValue.location), UInt32(newValue.length)) }
    }

    public var lengthU16: Int { Int(md_length_u16(raw)) }

    public func substring(_ r: NSRange) -> (String, NSRange) {
        var len = 0
        var a: UInt32 = 0, l: UInt32 = 0
        guard let p = md_substring(raw, UInt32(max(r.location, 0)), UInt32(max(r.length, 0)), &len, &a, &l) else {
            return ("", NSRange(location: 0, length: 0))
        }
        let s = len > 0 ? String(decoding: UnsafeBufferPointer(start: p, count: len), as: UTF8.self) : ""
        return (s, NSRange(location: Int(a), length: Int(l)))
    }

    public func firstRect(_ r: NSRange) -> CGRect? {
        var out = MdRect()
        return md_first_rect(raw, UInt32(max(r.location, 0)), UInt32(max(r.length, 0)), &out) ? out.cg : nil
    }

    public func index(at p: CGPoint) -> Int {
        Int(md_index_at(raw, Float(p.x), Float(p.y)))
    }

    public var caretRect: CGRect? {
        var out = MdRect()
        return md_caret_rect(raw, &out) ? out.cg : nil
    }

    public func command(_ c: Int, extend: Bool = false) {
        md_command(raw, UInt32(c) | (extend ? UInt32(MD_EXTEND) : 0))
    }

    public func mouseDown(_ p: CGPoint, clicks: Int, shift: Bool) {
        md_mouse(raw, 0, Float(p.x), Float(p.y), UInt32(max(clicks, 1)), shift)
    }

    /// Keeps what is revealed as it is while the mouse button is down (`true` before `mouseDown`,
    /// `false` at the release): the text does not move under the pointer while selecting; the
    /// release reveals the markers at the caret (Obsidian). Lay out / draw again after `false`.
    public func holdReveal(_ on: Bool) { md_hold_reveal(raw, on) }

    public func mouseDragged(_ p: CGPoint) {
        md_mouse(raw, 1, Float(p.x), Float(p.y), 0, false)
    }

    @discardableResult public func undo() -> Bool { md_undo(raw) }
    @discardableResult public func redo() -> Bool { md_redo(raw) }
    public var canUndo: Bool { md_can_undo(raw) }
    public var canRedo: Bool { md_can_redo(raw) }

    public func setAutoPair(_ on: Bool) { md_set_auto_pair(raw, on) }

    // MARK: Links

    public struct Link {
        public enum Kind { case url, wiki }
        public let kind: Kind
        /// As written: a web address, a relative path / `#heading`, or a note name (`name#heading`).
        public let target: String
        public let range: NSRange
    }

    /// The link drawn at a point in document coordinates (on its text, not just its line).
    public func link(at p: CGPoint) -> Link? {
        var kind: UInt32 = 0, start: UInt32 = 0, len: UInt32 = 0
        var ptr: UnsafePointer<UInt8>?
        var n = 0
        guard md_link_at(raw, Float(p.x), Float(p.y), &kind, &ptr, &n, &start, &len) else { return nil }
        let target = ptr.map { String(decoding: UnsafeBufferPointer(start: $0, count: n), as: UTF8.self) } ?? ""
        return Link(kind: kind == 2 ? .wiki : .url, target: target, range: NSRange(location: Int(start), length: Int(len)))
    }

    /// The footnote at a point in document coordinates: a reference `[^1]` (goes to its
    /// definition; `text` is the definition, for hover) or a definition's label (goes back to the
    /// first reference; `text` empty). `position` is UTF-16.
    public func footnote(at p: CGPoint) -> (position: Int, text: String)? {
        var jump: UInt32 = 0
        var ptr: UnsafePointer<UInt8>?
        var n = 0
        guard md_footnote_at(raw, Float(p.x), Float(p.y), &jump, &ptr, &n) else { return nil }
        let text = ptr.map { String(decoding: UnsafeBufferPointer(start: $0, count: n), as: UTF8.self) } ?? ""
        return (Int(jump), text)
    }

    /// The tag (`#tag`) at a point in document coordinates, without `#`.
    public func tag(at p: CGPoint) -> String? {
        var ptr: UnsafePointer<UInt8>?
        var n = 0
        guard md_tag_at(raw, Float(p.x), Float(p.y), &ptr, &n), let ptr else { return nil }
        return String(decoding: UnsafeBufferPointer(start: ptr, count: n), as: UTF8.self)
    }

    /// The document's tags without `#`: the `tags` property, then the `#tags` in the text, each once.
    public var tags: [String] {
        var ptr: UnsafePointer<UInt8>?
        var n = 0
        md_tags(raw, &ptr, &n)
        guard let ptr, n > 0 else { return [] }
        return String(decoding: UnsafeBufferPointer(start: ptr, count: n), as: UTF8.self).split(separator: "\n").map(String.init)
    }

    // MARK: [[…]] resolved by the host

    public func nextWikiRequest() -> (UInt32, String)? {
        var p: UnsafePointer<UInt8>?
        var n = 0
        let id = md_wiki_next_request(raw, &p, &n)
        guard id > 0 else { return nil }
        return (id - 1, p.map { String(decoding: UnsafeBufferPointer(start: $0, count: n), as: UTF8.self) } ?? "")
    }

    /// `display` nil = show the target as written; `tooltip` nil = none.
    public func setWiki(_ id: UInt32, exists: Bool, display: String?, tooltip: String?) {
        var d = display ?? "", t = tooltip ?? ""
        d.withUTF8 { dp in t.withUTF8 { tp in md_wiki_set(raw, id, exists, dp.baseAddress, dp.count, tp.baseAddress, tp.count) } }
    }

    public func wikiTooltip(_ target: String) -> String? {
        var t = target
        var p: UnsafePointer<UInt8>?
        var n = 0
        let ok = t.withUTF8 { md_wiki_tooltip(raw, $0.baseAddress, $0.count, &p, &n) }
        guard ok, let p else { return nil }
        return String(decoding: UnsafeBufferPointer(start: p, count: n), as: UTF8.self)
    }

    public func wikiReset() { md_wiki_reset(raw) }

    // MARK: Ordinary links described by the host

    /// Ask about ordinary links (`nextLinkInfoRequest`); off forgets every answer.
    public func setLinkInfoEnabled(_ on: Bool) { md_set_link_info(raw, on) }

    /// The next address of a `[text](address)` / `<address>` to describe, as written.
    public func nextLinkInfoRequest() -> (UInt32, String)? {
        var p: UnsafePointer<UInt8>?
        var n = 0
        let id = md_link_info_next_request(raw, &p, &n)
        guard id > 0 else { return nil }
        return (id - 1, p.map { String(decoding: UnsafeBufferPointer(start: $0, count: n), as: UTF8.self) } ?? "")
    }

    /// `icon`: the host draws an icon before the link (`MD_CMD_ICON` with this id); `tooltip` nil = none.
    public func setLinkInfo(_ id: UInt32, exists: Bool, icon: Bool, tooltip: String?) {
        var t = tooltip ?? ""
        t.withUTF8 { md_link_info_set(raw, id, exists, icon, $0.baseAddress, $0.count) }
    }

    public func linkInfoTooltip(_ target: String) -> String? {
        var t = target
        var p: UnsafePointer<UInt8>?
        var n = 0
        let ok = t.withUTF8 { md_link_info_tooltip(raw, $0.baseAddress, $0.count, &p, &n) }
        guard ok, let p else { return nil }
        return String(decoding: UnsafeBufferPointer(start: p, count: n), as: UTF8.self)
    }

    public func linkInfoReset() { md_link_info_reset(raw) }

    /// While editing, a link's `(address "title")` is drawn as one link icon the caret steps over
    /// (off by default).
    public var collapseLinkURLs = false {
        didSet {
            if collapseLinkURLs != oldValue { md_set_collapse_link_urls(raw, collapseLinkURLs) }
        }
    }

    /// A link's address drawn as an icon (`collapseLinkURLs`).
    public struct LinkURL {
        /// The whole `(address "title")`, UTF-16.
        public let range: NSRange
        /// The address alone (no angle brackets, no title), UTF-16.
        public let urlRange: NSRange
        /// The icon, in document coordinates.
        public let rect: CGRect
    }

    /// The link icon at a point in document coordinates.
    public func linkURL(at p: CGPoint) -> LinkURL? {
        var u = MdLinkUrl()
        guard md_link_url_at(raw, Float(p.x), Float(p.y), &u) else { return nil }
        return LinkURL(range: NSRange(location: Int(u.start), length: Int(u.len)),
                       urlRange: NSRange(location: Int(u.url_start), length: Int(u.url_len)),
                       rect: CGRect(x: CGFloat(u.x), y: CGFloat(u.y), width: CGFloat(u.w), height: CGFloat(u.h)))
    }

    // MARK: Hidden content for studying

    /// `||answer||` and `> [!hide] title` callouts hide their content behind a small eye until
    /// it is clicked (off by default; parses again). Off, `||…||` is text and `[!hide]` an
    /// ordinary callout.
    public var hideContent = false {
        didSet { if hideContent != oldValue { md_set_hide(raw, hideContent) } }
    }

    /// Shows (true) or hides (false) all hidden content, forgetting the eyes clicked.
    public func showAllHidden(_ shown: Bool) { md_set_hide_all(raw, shown) }

    /// What the context menu can do with hidden text at the selection (only with `hideContent`
    /// on, while editing).
    public enum SpoilerAction {
        /// Wrap the selection in `||…||` (`\|\|…\|\|` in a table cell).
        case hide
        /// Take the `||` off the hidden text holding the selection or the caret.
        case unhide
    }

    /// `.hide`, `.unhide`, or nil: nothing selected, the selection over several paragraphs or
    /// table cells, in code or a formula, cutting through a link or `**…**` markers …
    public var spoilerAction: SpoilerAction? {
        switch md_spoiler_action(raw) {
        case UInt32(MD_SPOILER_HIDE): return .hide
        case UInt32(MD_SPOILER_UNHIDE): return .unhide
        default: return nil
        }
    }

    /// Does what `spoilerAction` says as one undo step: hiding puts the caret after the hidden
    /// text, unhiding selects the text that was hidden. True when the text changed.
    @discardableResult public func toggleSpoiler() -> Bool { md_toggle_spoiler(raw) }

    /// A right-click at `p` before a context menu: as `mouseDown`, but on the eye of hidden text
    /// the caret goes after it instead of the text showing.
    public func contextPress(_ p: CGPoint) { md_context_press(raw, Float(p.x), Float(p.y)) }

    // MARK: Long formulas the host edits

    /// While editing, a formula with more than `longMathLength` characters of TeX stays drawn
    /// with the caret at it (no source); the caret steps over it (off by default).
    public var collapseLongMath = false {
        didSet { if collapseLongMath != oldValue { md_set_collapse_long_math(raw, collapseLongMath, UInt32(max(0, longMathLength))) } }
    }
    /// More characters of TeX than this make a formula long (40 by default; 0 = every formula).
    public var longMathLength = 40 {
        didSet { if longMathLength != oldValue { md_set_collapse_long_math(raw, collapseLongMath, UInt32(max(0, longMathLength))) } }
    }

    /// A collapsed long formula (`collapseLongMath`).
    public struct CollapsedMath {
        /// The whole formula (`$…$`, or the `$$` block's lines), UTF-16.
        public let range: NSRange
        /// The TeX between the delimiters as written, UTF-16.
        public let texRange: NSRange
        /// The TeX (a block's lines without their `> ` / indent).
        public let tex: String
        /// A `$$` block.
        public let isBlock: Bool
        /// The formula drawn, in document coordinates.
        public let rect: CGRect
    }

    private func collapsedMath(_ m: MdMath) -> CollapsedMath {
        let tex = m.tex.map { String(decoding: UnsafeBufferPointer(start: $0, count: m.tex_bytes), as: UTF8.self) } ?? ""
        return CollapsedMath(range: NSRange(location: Int(m.start), length: Int(m.len)),
                             texRange: NSRange(location: Int(m.tex_start), length: Int(m.tex_len)),
                             tex: tex, isBlock: m.block,
                             rect: CGRect(x: CGFloat(m.x), y: CGFloat(m.y), width: CGFloat(m.w), height: CGFloat(m.h)))
    }

    /// The collapsed formula drawn at a point in document coordinates.
    public func collapsedMath(at p: CGPoint) -> CollapsedMath? {
        var m = MdMath()
        guard md_math_at(raw, Float(p.x), Float(p.y), &m) else { return nil }
        return collapsedMath(m)
    }

    /// The collapsed formula the selection covers exactly (← / → arriving at it selects it).
    public var selectedMath: CollapsedMath? {
        var m = MdMath()
        guard md_selected_math(raw, &m) else { return nil }
        return collapsedMath(m)
    }

    /// Replaces the TeX of the formula at UTF-16 offset `location` (one undo step, the caret after
    /// the formula; a block's lines get their `> ` / indent back). False when there is none.
    @discardableResult
    public func replaceMath(at location: Int, tex: String) -> Bool {
        var t = tex
        return t.withUTF8 { md_replace_math(raw, UInt32(max(0, location)), $0.baseAddress, $0.count) }
    }

    // MARK: ![[note]] embeds

    public func nextEmbedRequest() -> (UInt32, String)? {
        var p: UnsafePointer<UInt8>?
        var n = 0
        let id = md_embed_next_request(raw, &p, &n)
        guard id > 0 else { return nil }
        return (id - 1, p.map { String(decoding: UnsafeBufferPointer(start: $0, count: n), as: UTF8.self) } ?? "")
    }

    /// The note's Markdown for embed `id`, or nil when there is no such note.
    public func setEmbed(_ id: UInt32, markdown: String?) {
        var m = markdown ?? ""
        m.withUTF8 { md_embed_set(raw, id, markdown != nil, $0.baseAddress, $0.count) }
    }

    public func embedReset() { md_embed_reset(raw) }

    /// Rewrites lists whose first item is indented with tabs (from another editor; Markdown shows
    /// them as plain `- item` lines) with standard indentation, as one undoable change. False when
    /// there is none. The editor view does it on `setText` with `formatsListIndentation`.
    @discardableResult public func formatLists() -> Bool { md_format_lists(raw) }

    /// Scrolls the table or block formula wider than the text column under `point` sideways by `dx` points
    /// (positive shows more of its right side). False when there is none there or it is already
    /// at that end. The views call it for horizontal wheel / trackpad movement.
    @discardableResult public func scrollTable(at point: CGPoint, by dx: CGFloat) -> Bool {
        md_scroll_table(raw, Float(point.x), Float(point.y), Float(dx))
    }

    #if os(macOS)
    /// Horizontal wheel / trackpad movement of `event` over a wide table or block formula in `view`:
    /// scrolls it. False when the movement is mostly vertical or nothing scrolled (pass it on).
    public func scrollTable(with event: NSEvent, in view: NSView) -> Bool {
        let (dx, dy) = (event.scrollingDeltaX, event.scrollingDeltaY)
        guard dx != 0, abs(dx) > abs(dy) else { return false }
        // A mouse wheel (shift held) reports lines, a trackpad points.
        let step = event.hasPreciseScrollingDeltas ? dx : dx * 12
        return scrollTable(at: view.convert(event.locationInWindow, from: nil), by: -step)
    }
    #endif

    /// Whether `![[note]]` alone on its line is shown as the note (the views turn it on with `resolveEmbed`).
    public func setEmbedsEnabled(_ on: Bool) { md_set_embeds(raw, on) }

    /// A quarter-em gap between Chinese / Japanese characters and Latin letters or digits right
    /// next to them, as Word adds (off by default). Only the display changes: the text, copying and
    /// the caret stops stay as written. The views' `cjkLatinSpacing` sets it and lays out again.
    public func setCJKLatinSpacing(_ on: Bool) {
        cjkLatinSpacing = on
        md_set_cjk_spacing(raw, on)
    }

    public private(set) var cjkLatinSpacing = false

    /// The document's own direction (off: left to right). Each paragraph, heading, list item,
    /// quote and table still reads in the direction of its first strong letter (Arabic, Hebrew,
    /// Persian, Urdu: right to left, markers and first table column on the right); this is the
    /// direction of lines without one (empty lines, digits only) and of source-mode lines.
    public func setDefaultRightToLeft(_ rtl: Bool) {
        defaultRightToLeft = rtl
        md_set_default_rtl(raw, rtl)
    }

    public private(set) var defaultRightToLeft = false

    /// Markdown → HTML (the clipboard's second flavour: tables paste as tables in Numbers / Word).
    public static func html(_ markdown: String) -> String {
        var m = markdown
        var p: UnsafePointer<UInt8>?
        var n = 0
        m.withUTF8 { md_to_html($0.baseAddress, $0.count, &p, &n) }
        return p.map { String(decoding: UnsafeBufferPointer(start: $0, count: n), as: UTF8.self) } ?? ""
    }

    /// The selection starts in a code block, formula block, the properties, HTML source or a table
    /// cell: paste plain text there.
    public var caretInCode: Bool { md_caret_in_code(raw) }

    /// HTML (from the clipboard) as Markdown; nil when plain text is the better paste (nothing
    /// left, or a code editor's copy).
    public static func markdown(fromHTML html: String) -> String? {
        var h = html
        var p: UnsafePointer<UInt8>?
        var n = 0
        let ok = h.withUTF8 { md_html_to_markdown($0.baseAddress, $0.count, &p, &n) }
        guard ok, let p else { return nil }
        return String(decoding: UnsafeBufferPointer(start: p, count: n), as: UTF8.self)
    }

    // MARK: Folding headings

    /// The pointer moved (nil: it left the view). True when the fold arrow shown changed (draw again).
    public func setHover(_ p: CGPoint?) -> Bool {
        md_set_hover(raw, Float(p?.x ?? -1), Float(p?.y ?? -1))
    }

    /// Folds the innermost section holding the caret (`true`), or opens the folded heading the caret is on.
    @discardableResult public func foldAtCaret(_ fold: Bool) -> Bool { md_fold_at_caret(raw, fold) }

    /// Folds every foldable heading and callout (`> [!x]-` / `> [!x]+`), or opens them all.
    public func foldAll(_ fold: Bool) { md_fold_all(raw, fold) }

    /// Whether a heading or a foldable callout is folded (what `foldAll(false)` would open).
    public var anyFolded: Bool { md_any_folded(raw) }

    /// Increases with every fold change the user makes (not when `folds` is set).
    public var foldRevision: UInt64 { md_fold_revision(raw) }

    /// Folded headings, as UTF-16 positions of their lines. Setting it is not a user change.
    public var folds: [Int] {
        get {
            let n = md_folds(raw, nil, 0)
            guard n > 0 else { return [] }
            var buf = [UInt32](repeating: 0, count: n)
            let m = buf.withUnsafeMutableBufferPointer { md_folds(raw, $0.baseAddress, n) }
            return buf.prefix(min(m, n)).map { Int($0) }
        }
        set {
            let v = newValue.map { UInt32(max(0, $0)) }
            v.withUnsafeBufferPointer { md_set_folds(raw, $0.baseAddress, v.count) }
        }
    }

    /// Opens the sections hiding a UTF-16 position (before going to a heading inside one).
    @discardableResult public func unfold(at position: Int) -> Bool { md_unfold_at(raw, UInt32(max(0, position))) }

    // MARK: Outline

    public struct Heading: Identifiable {
        public let level: Int
        public let text: String
        /// UTF-16 position of the heading's line.
        public let position: Int
        public var id: Int { position }
    }

    public func outline() -> [Heading] {
        let n = md_outline(raw)
        var out: [Heading] = []
        out.reserveCapacity(Int(n))
        for i in 0..<n {
            var level: UInt32 = 0, start: UInt32 = 0
            var p: UnsafePointer<UInt8>?
            var len = 0
            guard md_outline_item(raw, i, &level, &p, &len, &start) else { continue }
            let text = p.map { String(decoding: UnsafeBufferPointer(start: $0, count: len), as: UTF8.self) } ?? ""
            out.append(Heading(level: Int(level), text: text, position: Int(start)))
        }
        return out
    }

    /// UTF-16 position of the heading a `#fragment` points to (heading text or GitHub anchor).
    public func findHeading(_ fragment: String) -> Int? {
        var start: UInt32 = 0
        var f = fragment
        let ok = f.withUTF8 { md_find_heading(raw, $0.baseAddress, $0.count, &start) }
        return ok ? Int(start) : nil
    }

    /// Top of a UTF-16 position in document coordinates.
    public func y(of position: Int) -> CGFloat { CGFloat(md_y_of(raw, UInt32(max(0, position)))) }

    // MARK: Custom blocks (see CustomBlocks.swift)

    public struct CustomRequest {
        public let id: UInt32
        public let lang: String
        public let source: String
        public let width: CGFloat
    }

    public struct CustomFrame {
        public let id: UInt32
        /// UTF-16 position of the block's first source line.
        public let sourceStart: Int
        public let rect: CGRect
    }

    private static func string(_ p: UnsafePointer<UInt8>?, _ n: Int) -> String {
        p.map { String(decoding: UnsafeBufferPointer(start: $0, count: n), as: UTF8.self) } ?? ""
    }

    public func registerCustom(_ lang: String) {
        var l = lang
        l.withUTF8 { md_custom_register(raw, $0.baseAddress, $0.count) }
    }

    public func nextCustomRequest() -> CustomRequest? {
        var id: UInt32 = 0, width: Float = 0
        var lp: UnsafePointer<UInt8>?, sp: UnsafePointer<UInt8>?
        var ln = 0, sn = 0
        guard md_custom_next_request(raw, &id, &lp, &ln, &sp, &sn, &width) else { return nil }
        return CustomRequest(id: id, lang: Self.string(lp, ln), source: Self.string(sp, sn), width: CGFloat(width))
    }

    public func customInfo(_ id: UInt32) -> (lang: String, source: String)? {
        var lp: UnsafePointer<UInt8>?, sp: UnsafePointer<UInt8>?
        var ln = 0, sn = 0
        guard md_custom_info(raw, id, &lp, &ln, &sp, &sn) else { return nil }
        return (Self.string(lp, ln), Self.string(sp, sn))
    }

    public func setCustomHeight(_ id: UInt32, _ height: CGFloat) {
        md_custom_set_height(raw, id, Float(height))
    }

    /// Measure custom block `id` again with the same source and width (its view changed size, e.g.
    /// folded): it comes back from `nextCustomRequest` under the same id, keeping its old height
    /// until answered. False for an unknown id.
    @discardableResult public func remeasureCustom(_ id: UInt32) -> Bool {
        md_custom_remeasure(raw, id)
    }

    public func customFrames() -> [CustomFrame] {
        let n = md_custom_frames(raw, nil, 0)
        guard n > 0 else { return [] }
        var buf = [MdCustomFrame](repeating: MdCustomFrame(), count: n)
        let got = md_custom_frames(raw, &buf, n)
        return buf.prefix(min(got, n)).map {
            CustomFrame(id: $0.id, sourceStart: Int($0.source_start),
                        rect: CGRect(x: CGFloat($0.x), y: CGFloat($0.y), width: CGFloat($0.w), height: CGFloat($0.h)))
        }
    }

    // MARK: Images (see ImageLibrary)

    /// The next image source the engine met that has not been handed out yet.
    public func nextImageRequest() -> (UInt32, String)? {
        var p: UnsafePointer<UInt8>?
        var len = 0
        let id = md_image_next_request(raw, &p, &len)
        guard id > 0 else { return nil }
        let s = p.map { String(decoding: UnsafeBufferPointer(start: $0, count: len), as: UTF8.self) } ?? ""
        return (id - 1, s)
    }

    /// Natural size in pixels; `.zero` = cannot be loaded. Takes effect at the next layout.
    public func setImageSize(_ id: UInt32, _ size: CGSize) {
        md_image_set_size(raw, id, Float(size.width), Float(size.height))
    }

    public func imageReset() { md_image_reset(raw) }

    /// Asks again for image `source` (its picture changed or arrived late): `nextImageRequest`
    /// hands it out again under the same id. Returns that id, nil when no image shows `source`.
    /// Lay out again afterwards (`MDImageLoader.reload` does both halves).
    @discardableResult public func imageReload(_ source: String) -> UInt32? {
        var s = source
        let id = s.withUTF8 { md_image_reload(raw, $0.baseAddress, $0.count) }
        return id > 0 ? id - 1 : nil
    }

    /// Every `![[…]]` is a picture, whatever its extension (off by default), for hosts whose
    /// `![[…]]` always name pictures and carry more than the name: `![[name|id|300]]` asks for
    /// `name|id` (`nextImageRequest`, `MDImageLoader.resolve`), a last part that is a size (`300`,
    /// `300x200`) is the size, `name` shows while it loads. Two pictures with the same name and
    /// different ids are two images. Set it before the text (it parses the document again).
    public var wikiEmbedsAreImages = false {
        didSet {
            if wikiEmbedsAreImages != oldValue { md_set_wiki_images(raw, wikiEmbedsAreImages) }
        }
    }

    // MARK: Tables

    public struct TableState {
        public let row: Int, col: Int, rows: Int, cols: Int
    }

    public var tableState: TableState? {
        var r: UInt32 = 0, c: UInt32 = 0, nr: UInt32 = 0, nc: UInt32 = 0
        guard md_table_state(raw, &r, &c, &nr, &nc) else { return nil }
        return TableState(row: Int(r), col: Int(c), rows: Int(nr), cols: Int(nc))
    }

    /// Columns and rows the (merged) cell holding the caret covers; nil outside a table.
    public var tableSpan: (cols: Int, rows: Int)? {
        var c: UInt32 = 0, r: UInt32 = 0
        guard md_table_span(raw, &c, &r) else { return nil }
        return (Int(c), Int(r))
    }

    @discardableResult public func tableOp(_ op: Int) -> Bool { md_table_op(raw, UInt32(op)) }

    /// The caret column's alignment as an MD_TABLE_ALIGN_* code; 0 outside a table.
    public var tableAlign: Int { Int(md_table_align(raw)) }

    /// Whether the caret's column is written not to wrap (`:==`); nil outside a table and in
    /// Joplin mode. `tableOp(MD_TABLE_TOGGLE_NOWRAP)` switches it.
    public var tableNowrap: Bool? {
        var v = false
        return md_table_nowrap(raw, &v) ? v : nil
    }

    // MARK: Find

    /// Highlights every match of `q` and selects the first from the selection on; returns how
    /// many. Searches the text as shown (also across formatting, not in hidden markers or link
    /// addresses); `inSource` searches the Markdown source itself.
    @discardableResult public func find(_ q: String, caseSensitive: Bool, inSource: Bool = false) -> Int {
        var q = q
        return q.withUTF8 { Int(md_find_in(raw, $0.baseAddress, $0.count, caseSensitive, inSource)) }
    }

    @discardableResult public func findNext(backwards: Bool) -> Bool { md_find_next(raw, backwards) }

    public var findStatus: (count: Int, current: Int?) {
        var n: UInt32 = 0
        var c: Int32 = -1
        md_find_status(raw, &n, &c)
        return (Int(n), c >= 0 ? Int(c) : nil)
    }

    @discardableResult public func replace(with s: String, all: Bool) -> Int {
        var s = s
        return s.withUTF8 { Int(md_replace(raw, $0.baseAddress, $0.count, all)) }
    }

    public func findClear() { md_find_clear(raw) }

    // MARK: Spelling support

    public func proseRanges(y0: CGFloat, y1: CGFloat) -> [NSRange] {
        let cap = 4096
        var buf = [UInt32](repeating: 0, count: 2 * cap)
        let n = md_prose_ranges(raw, Float(y0), Float(y1), &buf, cap)
        return (0..<min(n, cap)).map { NSRange(location: Int(buf[2 * $0]), length: Int(buf[2 * $0 + 1])) }
    }

    public func rangeRects(_ r: NSRange) -> [CGRect] {
        var cap = 64
        while true {
            var buf = [MdRect](repeating: MdRect(), count: cap)
            let n = md_range_rects(raw, UInt32(max(r.location, 0)), UInt32(max(r.length, 0)), &buf, cap)
            // Full: maybe there are more (a selection of many lines).
            if n < cap || cap >= 1 << 16 { return buf.prefix(n).map(\.cg) }
            cap *= 8
        }
    }

    public var selectedText: String {
        var len = 0
        guard let p = md_selected_text(raw, &len), len > 0 else { return "" }
        return String(decoding: UnsafeBufferPointer(start: p, count: len), as: UTF8.self)
    }

    /// The selection as shown (markers and link addresses left out): what "use the selection for
    /// find" searches for, since find matches the text as shown.
    public var selectedShownText: String {
        var len = 0
        guard let p = md_selected_shown_text(raw, &len), len > 0 else { return "" }
        return String(decoding: UnsafeBufferPointer(start: p, count: len), as: UTF8.self)
    }
    // MARK: Engine bugs

    /// Panics the C interface caught (engine bugs the call survived, an edit's document parsed
    /// again), oldest first, each taken once: where it happened and its message. For the host's
    /// logs; `MarkdownEditorView` writes them to the system log and its input log by itself.
    public static func takePanics() -> [String] {
        var out: [String] = []
        var buf = [UInt8](repeating: 0, count: 1024)
        while true {
            let n = buf.withUnsafeMutableBufferPointer { md_take_panic($0.baseAddress, $0.count) }
            if n == 0 { break }
            out.append(String(decoding: buf[..<min(n, buf.count)], as: UTF8.self))
        }
        return out
    }

    // MARK: Text and width without layout

    /// Replaces the document without laying it out (lay out with the right width next).
    public func setTextWithoutLayout(_ text: String) {
        var text = text
        text.withUTF8 { md_set_text_no_layout(raw, $0.baseAddress, $0.count) }
    }

    /// The width edits and `setText` lay out at, without laying out now.
    public func setWidth(_ width: CGFloat) { md_set_width(raw, Float(width)) }

    /// Replaces a UTF-16 range with `text` as one undo step (the caret goes after it).
    public func replace(_ range: NSRange, with text: String) {
        var t = text
        t.withUTF8 { md_replace_range(raw, UInt32(max(range.location, 0)), UInt32(max(range.length, 0)), $0.baseAddress, $0.count) }
    }

    // MARK: Page, theme, read-only helpers

    /// Margins and widest text column in points; negative = automatic, `maxWidth` 0 = no limit.
    public func setPage(top: CGFloat = -1, left: CGFloat = -1, bottom: CGFloat = -1, right: CGFloat = -1, maxWidth: CGFloat = 0) {
        md_set_page(raw, Float(top), Float(left), Float(bottom), Float(right), Float(maxWidth))
    }

    /// Left edge of the text column after the last layout.
    public var contentX: CGFloat { CGFloat(md_content_x(raw)) }

    public func setThemeColor(_ key: MDThemeColor, _ color: MDColor) {
        md_theme_set_color(raw, key.rawValue, MDEngine.rgba(color))
    }

    public func setThemeColor(_ key: MDThemeColor, rgba: UInt32) {
        md_theme_set_color(raw, key.rawValue, rgba)
    }

    public func setThemeValue(_ key: MDThemeValue, _ value: CGFloat) {
        md_theme_set_value(raw, key.rawValue, Float(value))
    }

    /// Heading sizes (× text size) for levels 1–6.
    public func setHeadingScales(_ scales: [CGFloat]) {
        for (i, v) in scales.prefix(6).enumerated() { md_theme_set_value(raw, UInt32(MD_THEME_HEADING_SCALE_1) + UInt32(i), Float(v)) }
    }

    /// Space above headings (× text size) for levels 1–6.
    public func setHeadingGaps(_ gaps: [CGFloat]) {
        for (i, v) in gaps.prefix(6).enumerated() { md_theme_set_value(raw, UInt32(MD_THEME_HEADING_GAP_1) + UInt32(i), Float(v)) }
    }

    public func resetTheme() { md_theme_reset(raw) }

    /// 0xRRGGBBAA of a colour in sRGB (resolve dynamic colours under the right appearance first).
    public static func rgba(_ color: MDColor) -> UInt32 {
        let f = { (v: CGFloat) in UInt32(max(0, min(255, (v * 255).rounded()))) }
        #if os(macOS)
        let c = color.usingColorSpace(.sRGB) ?? color
        return f(c.redComponent) << 24 | f(c.greenComponent) << 16 | f(c.blueComponent) << 8 | f(c.alphaComponent)
        #else
        var (r, g, b, a): (CGFloat, CGFloat, CGFloat, CGFloat) = (0, 0, 0, 1)
        color.getRed(&r, green: &g, blue: &b, alpha: &a)
        return f(r) << 24 | f(g) << 16 | f(b) << 8 | f(a)
        #endif
    }

    /// Highlights drawn under the text (UTF-16 ranges); an empty list clears them.
    public func setHighlights(_ items: [(NSRange, MDColor)]) {
        var buf = items.map { MdHighlight(start: UInt32(max($0.0.location, 0)), len: UInt32(max($0.0.length, 0)), color: MDEngine.rgba($0.1)) }
        md_set_highlights(raw, &buf, buf.count)
    }

    /// Shows only the first lines (0: all), the last ending in "…" when more follows: every line of a
    /// wrapped paragraph, a display formula, a table row count one each. From the next layout on,
    /// whose height stops after that line.
    public func setMaxLines(_ lines: Int) { md_set_max_lines(raw, UInt32(max(lines, 0))) }

    /// Tables too wide for the column as cards, one per row, also while they are edited:
    /// 0 never (the default: they scroll sideways), 1 on narrow columns, 2 always.
    public func setTableCards(_ mode: Int) { md_set_table_cards(raw, UInt32(max(mode, 0))) }

    /// The host draws the selection itself (iOS: the system does, with its handles); off by default.
    public func setHostDrawsSelection(_ on: Bool) { md_set_host_selection(raw, on) }

    /// Whether a press at `p` works something drawn there (a fold arrow, the eye of hidden content,
    /// the arrow of a `<details>` or a foldable callout, a properties button, an editor's checkbox)
    /// rather than placing the caret; `mouseDown` there does it.
    public func control(at p: CGPoint) -> Bool { md_control_at(raw, Float(p.x), Float(p.y)) }

    /// The document as text to read aloud: what is shown, without Markdown's markers.
    public var readableText: String {
        var n = 0
        guard let p = md_readable_text(raw, &n), n > 0 else { return "" }
        return String(decoding: UnsafeBufferPointer(start: p, count: n), as: UTF8.self)
    }

    /// The last layout left lines out (`setMaxLines`).
    public var truncated: Bool { md_truncated(raw) }

    /// Frees layout caches (off screen); lay out again before drawing.
    public func purgeCaches() { md_purge_caches(raw) }

    /// A custom block's view writes its source back (one undo step).
    @discardableResult public func replaceCustomSource(_ id: UInt32, _ source: String) -> Bool {
        var s = source
        return s.withUTF8 { md_custom_replace_source(raw, id, $0.baseAddress, $0.count) }
    }

    /// Something is selected: in the document, or text in an embedded note or an HTML block (an
    /// aside selection: `selectedText` gives it, the caret is hidden meanwhile).
    public var hasSelection: Bool { selectedRange.length > 0 || md_aside_selection(raw, nil) }

    /// The last press went into an embedded note's or an HTML block's text (an aside selection is
    /// being made, maybe still empty).
    public var asideActive: Bool { md_aside_active(raw) }

    /// The picture under `point` (drawn, not a placeholder): its id and rectangle, or nil.
    public func image(at point: CGPoint) -> (id: UInt32, rect: CGRect)? {
        var r = MdRect()
        let id = md_image_at(raw, Float(point.x), Float(point.y), &r)
        return id == 0 ? nil : (id - 1, CGRect(x: CGFloat(r.x), y: CGFloat(r.y), width: CGFloat(r.w), height: CGFloat(r.h)))
    }

    /// The source of image `id` as written.
    public func imageSource(_ id: UInt32) -> String? {
        var p: UnsafePointer<UInt8>?
        var n = 0
        guard md_image_url(raw, id, &p, &n) else { return nil }
        return Self.string(p, n)
    }

    public func setEditable(_ editable: Bool) { setEditable(editable, revealMarkers: revealMarkers) }

    /// Whether markers are revealed at the caret (kept for `setEditable(_:)`).
    public private(set) var revealMarkers = true

    // MARK: Properties panel

    /// Collapsed to its header (changes when the user clicks the triangle).
    public var propertiesCollapsed: Bool {
        get { md_properties_collapsed(raw) }
        set { md_properties_set_collapsed(raw, newValue) }
    }

    /// The panel header's text.
    public func setPropertiesLabel(_ label: String) {
        var l = label
        l.withUTF8 { md_properties_set_label(raw, $0.baseAddress, $0.count) }
    }

    /// An empty bar with an add button on editable documents without front matter.
    public func setShowsEmptyPropertiesBar(_ show: Bool) { md_properties_set_bar(raw, show) }

    /// Adds a property and puts the caret there (as the add button does).
    @discardableResult public func addProperty() -> Bool { md_properties_add(raw) }

    // MARK: Engine-free tools

    /// nil when RaTeX can lay out `tex` (without `$`), else its error message.
    public static func mathError(_ tex: String, display: Bool) -> String? {
        var t = tex
        var p: UnsafePointer<UInt8>?
        var n = 0
        let ok = t.withUTF8 { md_math_check($0.baseAddress, $0.count, display, &p, &n) }
        return ok ? nil : string(p, n)
    }
}

extension MdRect {
    public var cg: CGRect { CGRect(x: CGFloat(x), y: CGFloat(y), width: CGFloat(w), height: CGFloat(h)) }
}

/// Theme colours a host can override (`MDEngine.setThemeColor`).
public enum MDThemeColor: UInt32 {
    case text = 1, muted, link, marker, codeBlockBackground, codeBackground, quoteBar, tableBorder
    case tableHeaderBackground, background, accent, highlightBackground, rule, error, findBackground, tableStripe
}

/// Layout values a host can override (`MDEngine.setThemeValue`; headings: `setHeadingScales` / `setHeadingGaps`).
public enum MDThemeValue: UInt32 {
    /// Indent of each list level in points (0 = by marker kind).
    case listIndent = 120
}
