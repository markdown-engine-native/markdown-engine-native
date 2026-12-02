import AppKit
import CoreGraphics
import Foundation

/// Swift owner of one Rust engine (`mdcore`). Main thread only. Text positions are UTF-16, the
/// same unit as `NSRange`.
final class MdEngineRef {
    let raw: OpaquePointer

    init(dark: Bool, baseSize: Float) {
        raw = md_engine_new(dark, baseSize)
    }

    deinit {
        md_engine_free(raw)
    }

    // MARK: Document

    func setText(_ text: String) {
        var text = text
        text.withUTF8 { md_set_text(raw, $0.baseAddress, $0.count) }
    }

    /// `n` copies of `text`, every line of each later copy made unique (for honest timings).
    func setText(_ text: String, repeating n: Int) {
        var text = text
        text.withUTF8 { md_set_text_repeated(raw, $0.baseAddress, $0.count, UInt32(max(n, 1))) }
    }

    var source: String {
        var len = 0
        guard let p = md_source(raw, &len), len > 0 else { return "" }
        return String(decoding: UnsafeBufferPointer(start: p, count: len), as: UTF8.self)
    }

    var revision: UInt64 { md_revision(raw) }

    func setTheme(dark: Bool, baseSize: Float) {
        md_set_theme(raw, dark, baseSize)
    }

    func setEditable(_ editable: Bool, revealMarkers: Bool) {
        md_set_editable(raw, editable, revealMarkers)
    }

    /// Lays out the document at `width`; returns its height.
    func layout(width: CGFloat) -> CGFloat {
        CGFloat(md_layout(raw, Float(width)))
    }

    var docHeight: CGFloat { CGFloat(md_doc_height(raw)) }

    /// Draw commands for the document rows `y0..<y1`. Valid until the next call on this engine.
    func paint(y0: CGFloat, y1: CGFloat) -> MdPaintList {
        var list = MdPaintList()
        md_paint(raw, Float(y0), Float(y1), &list)
        return list
    }

    func font(_ id: UInt32) -> MdFontInfo? {
        var info = MdFontInfo()
        return md_font(raw, id, &info) ? info : nil
    }

    var stats: MdStats {
        var s = MdStats()
        md_stats(raw, &s)
        return s
    }

    var background: UInt32 { md_background(raw) }

    // MARK: Editing

    private func repl(_ r: NSRange?) -> (Int64, Int64) {
        guard let r, r.location != NSNotFound else { return (-1, 0) }
        return (Int64(r.location), Int64(r.length))
    }

    func insert(_ s: String, replacing r: NSRange? = nil) {
        var s = s
        let (a, l) = repl(r)
        s.withUTF8 { md_insert_text(raw, $0.baseAddress, $0.count, a, l) }
    }

    func setMarked(_ s: String, selected: NSRange, replacing r: NSRange?) {
        var s = s
        let (a, l) = repl(r)
        s.withUTF8 {
            md_set_marked_text(raw, $0.baseAddress, $0.count, UInt32(selected.location), UInt32(selected.length), a, l)
        }
    }

    func unmark() { md_unmark_text(raw) }

    var markedRange: NSRange? {
        var s: UInt32 = 0, l: UInt32 = 0
        return md_marked_range(raw, &s, &l) ? NSRange(location: Int(s), length: Int(l)) : nil
    }

    var selectedRange: NSRange {
        get {
            var s: UInt32 = 0, l: UInt32 = 0
            md_selected_range(raw, &s, &l)
            return NSRange(location: Int(s), length: Int(l))
        }
        set { md_set_selected_range(raw, UInt32(newValue.location), UInt32(newValue.length)) }
    }

    var lengthU16: Int { Int(md_length_u16(raw)) }

    func substring(_ r: NSRange) -> (String, NSRange) {
        var len = 0
        var a: UInt32 = 0, l: UInt32 = 0
        guard let p = md_substring(raw, UInt32(max(r.location, 0)), UInt32(max(r.length, 0)), &len, &a, &l) else {
            return ("", NSRange(location: 0, length: 0))
        }
        let s = len > 0 ? String(decoding: UnsafeBufferPointer(start: p, count: len), as: UTF8.self) : ""
        return (s, NSRange(location: Int(a), length: Int(l)))
    }

    func firstRect(_ r: NSRange) -> CGRect? {
        var out = MdRect()
        return md_first_rect(raw, UInt32(max(r.location, 0)), UInt32(max(r.length, 0)), &out) ? out.cg : nil
    }

    func index(at p: CGPoint) -> Int {
        Int(md_index_at(raw, Float(p.x), Float(p.y)))
    }

    var caretRect: CGRect? {
        var out = MdRect()
        return md_caret_rect(raw, &out) ? out.cg : nil
    }

    func command(_ c: Int, extend: Bool = false) {
        md_command(raw, UInt32(c) | (extend ? UInt32(MD_EXTEND) : 0))
    }

    func mouseDown(_ p: CGPoint, clicks: Int, shift: Bool) {
        md_mouse(raw, 0, Float(p.x), Float(p.y), UInt32(max(clicks, 1)), shift)
    }

    func mouseDragged(_ p: CGPoint) {
        md_mouse(raw, 1, Float(p.x), Float(p.y), 0, false)
    }

    @discardableResult func undo() -> Bool { md_undo(raw) }
    @discardableResult func redo() -> Bool { md_redo(raw) }
    var canUndo: Bool { md_can_undo(raw) }
    var canRedo: Bool { md_can_redo(raw) }

    func setAutoPair(_ on: Bool) { md_set_auto_pair(raw, on) }

    // MARK: Links

    struct Link {
        enum Kind { case url, wiki }
        let kind: Kind
        /// As written: a web address, a relative path / `#heading`, or a note name (`name#heading`).
        let target: String
        let range: NSRange
    }

    /// The link drawn at a point in document coordinates (on its text, not just its line).
    func link(at p: CGPoint) -> Link? {
        var kind: UInt32 = 0, start: UInt32 = 0, len: UInt32 = 0
        var ptr: UnsafePointer<UInt8>?
        var n = 0
        guard md_link_at(raw, Float(p.x), Float(p.y), &kind, &ptr, &n, &start, &len) else { return nil }
        let target = ptr.map { String(decoding: UnsafeBufferPointer(start: $0, count: n), as: UTF8.self) } ?? ""
        return Link(kind: kind == 2 ? .wiki : .url, target: target, range: NSRange(location: Int(start), length: Int(len)))
    }

    // MARK: [[…]] resolved by the host

    func nextWikiRequest() -> (UInt32, String)? {
        var p: UnsafePointer<UInt8>?
        var n = 0
        let id = md_wiki_next_request(raw, &p, &n)
        guard id > 0 else { return nil }
        return (id - 1, p.map { String(decoding: UnsafeBufferPointer(start: $0, count: n), as: UTF8.self) } ?? "")
    }

    /// `display` nil = show the target as written; `tooltip` nil = none.
    func setWiki(_ id: UInt32, exists: Bool, display: String?, tooltip: String?) {
        var d = display ?? "", t = tooltip ?? ""
        d.withUTF8 { dp in t.withUTF8 { tp in md_wiki_set(raw, id, exists, dp.baseAddress, dp.count, tp.baseAddress, tp.count) } }
    }

    func wikiTooltip(_ target: String) -> String? {
        var t = target
        var p: UnsafePointer<UInt8>?
        var n = 0
        let ok = t.withUTF8 { md_wiki_tooltip(raw, $0.baseAddress, $0.count, &p, &n) }
        guard ok, let p else { return nil }
        return String(decoding: UnsafeBufferPointer(start: p, count: n), as: UTF8.self)
    }

    func wikiReset() { md_wiki_reset(raw) }

    /// Markdown → HTML (the clipboard's second flavour: tables paste as tables in Numbers / Word).
    static func html(_ markdown: String) -> String {
        var m = markdown
        var p: UnsafePointer<UInt8>?
        var n = 0
        m.withUTF8 { md_to_html($0.baseAddress, $0.count, &p, &n) }
        return p.map { String(decoding: UnsafeBufferPointer(start: $0, count: n), as: UTF8.self) } ?? ""
    }

    // MARK: Outline

    struct Heading: Identifiable {
        let level: Int
        let text: String
        /// UTF-16 position of the heading's line.
        let position: Int
        var id: Int { position }
    }

    func outline() -> [Heading] {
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
    func findHeading(_ fragment: String) -> Int? {
        var start: UInt32 = 0
        var f = fragment
        let ok = f.withUTF8 { md_find_heading(raw, $0.baseAddress, $0.count, &start) }
        return ok ? Int(start) : nil
    }

    /// Top of a UTF-16 position in document coordinates.
    func y(of position: Int) -> CGFloat { CGFloat(md_y_of(raw, UInt32(max(0, position)))) }

    // MARK: Custom blocks (see CustomBlocks.swift)

    struct CustomRequest {
        let id: UInt32
        let lang: String
        let source: String
        let width: CGFloat
    }

    struct CustomFrame {
        let id: UInt32
        /// UTF-16 position of the block's first source line.
        let sourceStart: Int
        let rect: CGRect
    }

    private static func string(_ p: UnsafePointer<UInt8>?, _ n: Int) -> String {
        p.map { String(decoding: UnsafeBufferPointer(start: $0, count: n), as: UTF8.self) } ?? ""
    }

    func registerCustom(_ lang: String) {
        var l = lang
        l.withUTF8 { md_custom_register(raw, $0.baseAddress, $0.count) }
    }

    func nextCustomRequest() -> CustomRequest? {
        var id: UInt32 = 0, width: Float = 0
        var lp: UnsafePointer<UInt8>?, sp: UnsafePointer<UInt8>?
        var ln = 0, sn = 0
        guard md_custom_next_request(raw, &id, &lp, &ln, &sp, &sn, &width) else { return nil }
        return CustomRequest(id: id, lang: Self.string(lp, ln), source: Self.string(sp, sn), width: CGFloat(width))
    }

    func customInfo(_ id: UInt32) -> (lang: String, source: String)? {
        var lp: UnsafePointer<UInt8>?, sp: UnsafePointer<UInt8>?
        var ln = 0, sn = 0
        guard md_custom_info(raw, id, &lp, &ln, &sp, &sn) else { return nil }
        return (Self.string(lp, ln), Self.string(sp, sn))
    }

    func setCustomHeight(_ id: UInt32, _ height: CGFloat) {
        md_custom_set_height(raw, id, Float(height))
    }

    func customFrames() -> [CustomFrame] {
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
    func nextImageRequest() -> (UInt32, String)? {
        var p: UnsafePointer<UInt8>?
        var len = 0
        let id = md_image_next_request(raw, &p, &len)
        guard id > 0 else { return nil }
        let s = p.map { String(decoding: UnsafeBufferPointer(start: $0, count: len), as: UTF8.self) } ?? ""
        return (id - 1, s)
    }

    /// Natural size in pixels; `.zero` = cannot be loaded. Takes effect at the next layout.
    func setImageSize(_ id: UInt32, _ size: CGSize) {
        md_image_set_size(raw, id, Float(size.width), Float(size.height))
    }

    func imageReset() { md_image_reset(raw) }

    // MARK: Tables

    struct TableState {
        let row: Int, col: Int, rows: Int, cols: Int
    }

    var tableState: TableState? {
        var r: UInt32 = 0, c: UInt32 = 0, nr: UInt32 = 0, nc: UInt32 = 0
        guard md_table_state(raw, &r, &c, &nr, &nc) else { return nil }
        return TableState(row: Int(r), col: Int(c), rows: Int(nr), cols: Int(nc))
    }

    @discardableResult func tableOp(_ op: Int) -> Bool { md_table_op(raw, UInt32(op)) }

    /// The caret column's alignment as an MD_TABLE_ALIGN_* code; 0 outside a table.
    var tableAlign: Int { Int(md_table_align(raw)) }

    // MARK: Find

    @discardableResult func find(_ q: String, caseSensitive: Bool) -> Int {
        var q = q
        return q.withUTF8 { Int(md_find(raw, $0.baseAddress, $0.count, caseSensitive)) }
    }

    @discardableResult func findNext(backwards: Bool) -> Bool { md_find_next(raw, backwards) }

    var findStatus: (count: Int, current: Int?) {
        var n: UInt32 = 0
        var c: Int32 = -1
        md_find_status(raw, &n, &c)
        return (Int(n), c >= 0 ? Int(c) : nil)
    }

    @discardableResult func replace(with s: String, all: Bool) -> Int {
        var s = s
        return s.withUTF8 { Int(md_replace(raw, $0.baseAddress, $0.count, all)) }
    }

    func findClear() { md_find_clear(raw) }

    // MARK: Spelling support

    func proseRanges(y0: CGFloat, y1: CGFloat) -> [NSRange] {
        let cap = 4096
        var buf = [UInt32](repeating: 0, count: 2 * cap)
        let n = md_prose_ranges(raw, Float(y0), Float(y1), &buf, cap)
        return (0..<min(n, cap)).map { NSRange(location: Int(buf[2 * $0]), length: Int(buf[2 * $0 + 1])) }
    }

    func rangeRects(_ r: NSRange) -> [CGRect] {
        var buf = [MdRect](repeating: MdRect(), count: 64)
        let n = md_range_rects(raw, UInt32(r.location), UInt32(r.length), &buf, 64)
        return buf.prefix(n).map(\.cg)
    }

    var selectedText: String {
        var len = 0
        guard let p = md_selected_text(raw, &len), len > 0 else { return "" }
        return String(decoding: UnsafeBufferPointer(start: p, count: len), as: UTF8.self)
    }
}

extension MdRect {
    var cg: CGRect { CGRect(x: CGFloat(x), y: CGFloat(y), width: CGFloat(w), height: CGFloat(h)) }
}
