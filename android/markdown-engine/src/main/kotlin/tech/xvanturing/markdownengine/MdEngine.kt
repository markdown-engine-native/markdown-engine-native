package tech.xvanturing.markdownengine

import android.graphics.RectF
import java.nio.ByteBuffer
import java.nio.ByteOrder

/** Editing commands for [MdEngine.command] (`mdcore::edit::cmd`). Add [EXTEND] to extend the selection. */
object MdCommand {
    const val LEFT = 1
    const val RIGHT = 2
    const val UP = 3
    const val DOWN = 4
    const val WORD_LEFT = 5
    const val WORD_RIGHT = 6
    const val LINE_START = 7
    const val LINE_END = 8
    const val DOC_START = 9
    const val DOC_END = 10
    const val DELETE_BACK = 20
    const val DELETE_FORWARD = 21
    const val DELETE_WORD_BACK = 22
    const val DELETE_TO_LINE_START = 23
    const val NEWLINE = 30
    const val TAB = 31
    const val BACKTAB = 32
    const val SOFT_NEWLINE = 33
    const val SELECT_ALL = 40
    const val EXTEND = 0x100
}

/** A link under a point: a web address or a `[[note]]` target. */
data class MdLink(val wiki: Boolean, val target: String)

/**
 * What the host says about a `[[target]]`: whether the note exists (missing ones are drawn grey),
 * the text shown when no alias is written (`[[书名#page=152]]` → `p.152`; null: as written), and
 * the hover text (null: none).
 */
data class MdWikiInfo(val exists: Boolean = true, val display: String? = null, val tooltip: String? = null)

/** One paint: the engine's draw commands for some document rows (valid until the next paint). */
class MdPaintList internal constructor(buffers: Array<ByteBuffer>) {
    val cmds: ByteBuffer = buffers[0].order(ByteOrder.nativeOrder())
    val glyphIds: ByteBuffer = buffers[1].order(ByteOrder.nativeOrder())
    val glyphPos: ByteBuffer = buffers[2].order(ByteOrder.nativeOrder())
    val pathOps: ByteBuffer = buffers[3].order(ByteOrder.nativeOrder())
    val count: Int get() = cmds.capacity() / CMD_SIZE

    companion object {
        /** `MdCmd`: kind, color, font, start, count, flags (u32), x, y, w, h, size, radius (f32). */
        const val CMD_SIZE = 48
        /** `MdPathOp`: op (u32), x, y, x1, y1, x2, y2 (f32). */
        const val PATH_OP_SIZE = 28
    }
}

/**
 * The Markdown engine: parses, lays out and edits one document, and draws it as commands
 * ([paint], drawn by [MdPainter]). Coordinates are points of the document (the views use dp);
 * text positions are UTF-16 offsets, as in Java strings. Call [close] when done.
 */
class MdEngine(dark: Boolean = false, baseSize: Float = 16f) : AutoCloseable {
    internal var handle: Long = MdNative.create(dark, baseSize)
        private set

    // Freed when no longer reachable, if close() was never called (views in a list).
    private val ref = Ref(this, handle)

    private var cachedSource: String? = null
    private var cachedRevision = -1L

    private fun h(): Long {
        check(handle != 0L) { "MdEngine used after close()" }
        return handle
    }

    override fun close() {
        if (handle != 0L) {
            ref.release()
            handle = 0L
        }
    }

    /** Replaces the document (not an edit: the history is cleared). */
    fun setText(text: String) {
        MdNative.setText(h(), text.toByteArray())
        cachedSource = null
    }

    /** The document as it is now. */
    val source: String
        get() {
            val r = revision
            if (cachedSource == null || r != cachedRevision) {
                cachedSource = String(MdNative.source(h()))
                cachedRevision = r
            }
            return cachedSource!!
        }

    /** Increases with every change of the text. */
    val revision: Long get() = MdNative.revision(h())

    fun setTheme(dark: Boolean, baseSize: Float) = MdNative.setTheme(h(), dark, baseSize)

    /**
     * Theme colour [key] as ARGB, on top of the light / dark theme (kept across [setTheme];
     * [resetTheme] drops it). Takes effect at the next [layout] (views: `relayout(force = true)`).
     */
    fun setThemeColor(key: MdThemeColor, argb: Int) = MdNative.themeSetColor(h(), key.key, (argb shl 8) or (argb ushr 24))

    /** A layout value ([MdThemeValue.LIST_INDENT]: points per list level, 0 = by marker kind). */
    fun setThemeValue(key: MdThemeValue, value: Float) = MdNative.themeSetValue(h(), key.key, value)

    /** Heading sizes for levels 1–6, × the text size (defaults 2.0 1.5 1.25 1.0 0.875 0.85). */
    fun setHeadingScales(scales: FloatArray) = scales.take(6).forEachIndexed { i, v -> MdNative.themeSetValue(h(), HEADING_SCALE_1 + i, v) }

    /** Space above headings for levels 1–6, × the text size (defaults 1.5 1.5 1.2 1.2 1.2 1.2). */
    fun setHeadingGaps(gaps: FloatArray) = gaps.take(6).forEachIndexed { i, v -> MdNative.themeSetValue(h(), HEADING_GAP_1 + i, v) }

    /** The body or code font families, CSS-style (`"Noto Serif CJK SC", serif`); empty: the built-in list. */
    fun setFontFamily(mono: Boolean, families: String) = MdNative.themeSetFamily(h(), if (mono) 2 else 1, families.toByteArray())

    /** Drops every theme override (colours, values, families). */
    fun resetTheme() = MdNative.themeReset(h())

    /** Editable: a caret, and markers shown where it is ([revealMarkers]). */
    fun setEditable(editable: Boolean, revealMarkers: Boolean = true) = MdNative.setEditable(h(), editable, revealMarkers)

    /** Page margins in points; a negative value means automatic. `maxWidth` > 0 caps the text column. */
    fun setPage(top: Float, left: Float, bottom: Float, right: Float, maxWidth: Float = 0f) =
        MdNative.setPage(h(), top, left, bottom, right, maxWidth)

    /**
     * Shows only the first [lines] lines (0: all), the last one ending in "…" when more follows:
     * every line of a wrapped paragraph, a display formula, a table row count one each. The next
     * [layout] lays out in full, then its height stops after that line; [truncated] tells whether
     * lines were left out.
     */
    fun setMaxLines(lines: Int) = MdNative.setMaxLines(h(), lines)

    /**
     * Tables too wide for the column shown as cards, one per row ("header  cell" lines), also while
     * they are edited: [CARDS_NEVER] (they scroll sideways), [CARDS_NARROW] (when the column is
     * narrow, under about 28 characters: a phone held upright), [CARDS_ALWAYS]. An editor shows
     * empty cells too, and the first card's headers are the header row's cells.
     */
    fun setTableCards(mode: Int) = MdNative.setTableCards(h(), mode)

    /** The last [layout] left lines out ([setMaxLines]). */
    val truncated: Boolean get() = MdNative.truncated(h())

    /**
     * Backgrounds under the text: source ranges (UTF-16, as in [source]) and ARGB colours, replacing
     * the previous ones; empty clears them. They do not move with edits (read-only views).
     */
    fun setHighlights(ranges: List<Pair<IntRange, Int>>) {
        val v = IntArray(ranges.size * 3)
        ranges.forEachIndexed { k, (r, argb) ->
            v[3 * k] = r.first
            v[3 * k + 1] = (r.last - r.first + 1).coerceAtLeast(0)
            v[3 * k + 2] = (argb shl 8) or (argb ushr 24)
        }
        MdNative.setHighlights(h(), v)
    }

    /** Lays out at [width] points; returns the document height. */
    fun layout(width: Float): Float = MdNative.layout(h(), width)

    val docHeight: Float get() = MdNative.docHeight(h())

    /** The draw commands for document rows [y0]..[y1], selection included. */
    fun paint(y0: Float, y1: Float): MdPaintList = MdPaintList(MdNative.paint(h(), y0, y1))

    /** Font [id]'s file (on the engine's memory: valid while the engine lives). */
    internal fun fontData(id: Int): ByteBuffer? = MdNative.fontData(h(), id)

    internal fun fontInfo(id: Int): IntArray? = MdNative.fontInfo(h(), id)

    /** Font [id]'s PostScript name (for diagnostics). */
    fun fontName(id: Int): String? = MdNative.fontName(h(), id)?.let { String(it) }

    /** The page colour (ARGB). */
    val background: Int get() = argb(MdNative.background(h()))

    /** Types [text] over the selection (or [replace], a UTF-16 range), as typing does. */
    fun insertText(text: String, replace: IntRange? = null) =
        MdNative.insertText(h(), text.toByteArray(), replace?.first?.toLong() ?: -1, replace?.let { (it.last - it.first + 1).toLong() } ?: -1)

    /** The input method's composition: [text] is shown marked, its own selection at [selStart]/[selLen]. */
    fun setMarkedText(text: String, selStart: Int, selLen: Int = 0, replace: IntRange? = null) =
        MdNative.setMarkedText(
            h(), text.toByteArray(), selStart, selLen,
            replace?.first?.toLong() ?: -1, replace?.let { (it.last - it.first + 1).toLong() } ?: -1,
        )

    /** Ends the composition, keeping its text. */
    fun unmarkText() = MdNative.unmarkText(h())

    /** The composition as (start, length), or null. */
    val markedRange: IntArray? get() = MdNative.markedRange(h())

    /** The selection as (start, length); a caret has length 0. */
    val selection: IntArray get() = MdNative.selectedRange(h())

    fun select(start: Int, length: Int = 0) = MdNative.setSelectedRange(h(), start, length)

    fun substring(start: Int, length: Int): String = String(MdNative.substring(h(), start, length))

    val selectedText: String get() = String(MdNative.selectedText(h()))

    /** The selection as shown (markers and link addresses left out): what "use the selection for find" searches for. */
    val selectedShownText: String get() = String(MdNative.selectedShownText(h()))

    /** The caret's rectangle in document points (at the selection's moving end), or null (read-only). */
    val caretRect: RectF? get() = MdNative.caretRect(h())?.let { RectF(it[0], it[1], it[0] + it[2], it[1] + it[3]) }

    fun firstRect(start: Int, length: Int): RectF? =
        MdNative.firstRect(h(), start, length)?.let { RectF(it[0], it[1], it[0] + it[2], it[1] + it[3]) }

    /** The rectangles a UTF-16 range covers (document points). */
    fun rangeRects(start: Int, length: Int): List<RectF> {
        val v = MdNative.rangeRects(h(), start, length)
        return (v.indices step 4).map { RectF(v[it], v[it + 1], v[it] + v[it + 2], v[it + 1] + v[it + 3]) }
    }

    /** The text position nearest to document point ([x], [y]). */
    fun indexAt(x: Float, y: Float): Int = MdNative.indexAt(h(), x, y)

    /** Runs an editing command ([MdCommand]). */
    fun command(code: Int) = MdNative.command(h(), code)

    /** A press (`down`) or drag at document point ([x], [y]); `clicks` 2 selects a word, 3 a line. */
    fun pointer(down: Boolean, x: Float, y: Float, clicks: Int = 1, extend: Boolean = false) =
        MdNative.mouse(h(), if (down) 0 else 1, x, y, clicks, extend)

    /** Keeps what is revealed as it is (true) while a handle or the pointer is dragged; false reveals at the caret again (lay out after). */
    fun holdReveal(on: Boolean) = MdNative.holdReveal(h(), on)

    fun undo(): Boolean = MdNative.undo(h())
    fun redo(): Boolean = MdNative.redo(h())
    val canUndo: Boolean get() = MdNative.canUndo(h())

    /** A table operation (`mdcore::edit::table_op`) on the table holding the caret. */
    fun tableOp(op: Int): Boolean = MdNative.tableOp(h(), op)

    /** Whether the caret's column is written not to wrap (`:==`); null outside a table and in Joplin mode. [TABLE_TOGGLE_NOWRAP] switches it. */
    val tableNowrap: Boolean? get() = when (MdNative.tableNowrap(h())) { 1 -> true; 0 -> false; else -> null }

    /** Folds (or opens) every heading's section. */
    fun foldAll(fold: Boolean) = MdNative.foldAll(h(), fold)

    /** Folds the section holding the caret, or opens the folded heading the caret is on. */
    fun foldAtCaret(fold: Boolean): Boolean = MdNative.foldAtCaret(h(), fold)

    /** The document as text to read aloud (screen readers): what is shown, without Markdown's markers. */
    val readableText: String get() = String(MdNative.readableText(h()))

    /** Every foldable heading shows its arrow in the left margin (touch screens have no hover). */
    fun setFoldArrows(on: Boolean) = MdNative.setFoldArrows(h(), on)

    /** Increases when the user folds or opens a section. */
    val foldRevision: Long get() = MdNative.foldRevision(h())

    /** The folded headings (positions of their lines; keep them to fold the same again after [setText]). */
    val folds: IntArray get() = MdNative.folds(h())

    /** Folds exactly the headings starting at these positions. */
    fun setFolds(positions: IntArray) = MdNative.setFolds(h(), positions)

    /** The properties panel (YAML front matter) shows only its header. A tap on its triangle changes it. */
    var propertiesCollapsed: Boolean
        get() = MdNative.propertiesCollapsed(h())
        set(v) = MdNative.propertiesSetCollapsed(h(), v)

    /** The properties panel header's label (the views set 属性 / Properties from the app's language). */
    fun setPropertiesLabel(label: String) = MdNative.propertiesSetLabel(h(), label.toByteArray())

    /** An empty properties bar with an add button on editable documents without front matter. */
    fun setShowsEmptyPropertiesBar(show: Boolean) = MdNative.propertiesSetBar(h(), show)

    /** Adds a property and puts the caret there (as the add button does). */
    fun addProperty(): Boolean = MdNative.propertiesAdd(h())

    /**
     * Text in an embedded note or an HTML block is selected (by a press there): [selectedText]
     * gives it, the caret is hidden. Its first rectangle (points), or null when there is none.
     */
    val asideSelection: RectF? get() = MdNative.asideSelection(h())?.let { RectF(it[0], it[1], it[0] + it[2], it[1] + it[3]) }

    /** The source of image [id] as written, or null. */
    fun imageSource(id: Int): String? = MdNative.imageUrl(h(), id)?.let { String(it) }

    /** The picture under document point ([x], [y]) (drawn, not a placeholder): its id and rectangle (points), or null. */
    fun imageAt(x: Float, y: Float): Pair<Int, RectF>? =
        MdNative.imageAt(h(), x, y)?.let { v -> v[0].toInt() to RectF(v[1], v[2], v[1] + v[3], v[2] + v[4]) }

    /** The selection starts in a code block, formula block, the properties, HTML source or a table cell: paste plain text there. */
    val caretInCode: Boolean get() = MdNative.caretInCode(h())

    /** Plain-prose ranges (start, length) in document rows [y0]..[y1], for spell checking (code, formulas, link targets left out). */
    fun proseRanges(y0: Float, y1: Float): List<Pair<Int, Int>> =
        MdNative.proseRanges(h(), y0, y1).let { v -> (v.indices step 2).map { v[it] to v[it + 1] } }

    /** The headings: (level, start position) per heading. */
    val outline: List<Pair<Int, Int>>
        get() = MdNative.outline(h()).let { v -> (v.indices step 2).map { v[it] to v[it + 1] } }

    /** The `#tag` under document point ([x], [y]): its name without `#`, or null. */
    fun tagAt(x: Float, y: Float): String? = MdNative.tagAt(h(), x, y)?.let { String(it) }

    fun linkAt(x: Float, y: Float): MdLink? = MdNative.linkAt(h(), x, y)?.let {
        MdLink(wiki = it[0].toInt() == 2, target = String(it, 1, it.size - 1))
    }

    /** Scrolls the wide table or block formula at ([x], [y]) sideways by [dx] points; false when there is none or it is at that end. */
    fun scrollTable(x: Float, y: Float, dx: Float): Boolean = MdNative.scrollTable(h(), x, y, dx)

    /** A quarter-em gap between Chinese and Latin letters or digits next to each other (display only). */
    fun setCjkLatinSpacing(on: Boolean) = MdNative.setCjkSpacing(h(), on)

    /** The document's own direction: that of lines without a strong letter (empty lines, digits only).
     *  Each paragraph, list item, quote and table still reads in the direction of its first letter. */
    fun setDefaultRightToLeft(rtl: Boolean) = MdNative.setDefaultRtl(h(), rtl)

    /** Rewrites tab-indented lists from other editors with standard indentation (one undoable change). */
    fun formatLists(): Boolean = MdNative.formatLists(h())

    fun setAutoPair(on: Boolean) = MdNative.setAutoPair(h(), on)

    /** The next image the engine wants measured: (id, source), or null. Answer with [setImageSize]. */
    fun nextImageRequest(): Pair<Int, String>? = MdNative.imageNextRequest(h())?.let {
        val id = (it[0].toInt() and 0xFF) or ((it[1].toInt() and 0xFF) shl 8) or ((it[2].toInt() and 0xFF) shl 16) or ((it[3].toInt() and 0xFF) shl 24)
        id to String(it, 4, it.size - 4)
    }

    /** The next `[[…]]` target to describe: (id, `name#heading`), or null. Answer with [setWiki]. */
    fun nextWikiRequest(): Pair<Int, String>? = MdNative.wikiNextRequest(h())?.let {
        val id = (it[0].toInt() and 0xFF) or ((it[1].toInt() and 0xFF) shl 8) or ((it[2].toInt() and 0xFF) shl 16) or ((it[3].toInt() and 0xFF) shl 24)
        id to String(it, 4, it.size - 4)
    }

    /** What `[[…]]` target [id] is; lay out again afterwards. */
    fun setWiki(id: Int, info: MdWikiInfo) =
        MdNative.wikiSet(h(), id, info.exists, info.display?.toByteArray(), info.tooltip?.toByteArray())

    /** The hover text given for `[[target]]`, or null. */
    fun wikiTooltip(target: String): String? = MdNative.wikiTooltip(h(), target.toByteArray())?.let { String(it) }

    /** Asks again about every `[[…]]` target. */
    fun wikiReset() = MdNative.wikiReset(h())

    /** Ask about ordinary links ([nextLinkInfoRequest]); off forgets every answer. */
    fun setLinkInfoEnabled(on: Boolean) = MdNative.setLinkInfo(h(), on)

    /** The next address of a `[text](address)` / `<address>` to describe: (id, address as written), or null. */
    fun nextLinkInfoRequest(): Pair<Int, String>? = MdNative.linkInfoNextRequest(h())?.let {
        val id = (it[0].toInt() and 0xFF) or ((it[1].toInt() and 0xFF) shl 8) or ((it[2].toInt() and 0xFF) shl 16) or ((it[3].toInt() and 0xFF) shl 24)
        id to String(it, 4, it.size - 4)
    }

    /** What link address [id] is: [icon] true = the host draws an icon before the link (draw command 11 with this id). */
    fun setLinkInfo(id: Int, exists: Boolean, icon: Boolean, tooltip: String?) =
        MdNative.linkInfoSet(h(), id, exists, icon, tooltip?.toByteArray())

    /** The hover text given for a link address, or null. */
    fun linkInfoTooltip(target: String): String? = MdNative.linkInfoTooltip(h(), target.toByteArray())?.let { String(it) }

    /** Asks again about every link address. */
    fun linkInfoReset() = MdNative.linkInfoReset(h())

    /** While editing, a link's `(address "title")` is drawn as one link icon the caret steps over (off by default). */
    fun setCollapseLinkUrls(on: Boolean) = MdNative.setCollapseLinkUrls(h(), on)

    /** The link icon (a collapsed address) at document point ([x], [y]), or null. */
    /** Hidden content for studying (`||answer||`, `> [!hide]`), see [MarkdownView.hideContent]. Parses again. */
    fun setHide(on: Boolean) = MdNative.setHide(h(), on)

    /** Shows (true) or hides (false) all hidden content, forgetting the eyes clicked. */
    fun setHideAll(shown: Boolean) = MdNative.setHideAll(h(), shown)

    /** A tap at document point (x, y) on an eye shows / hides its content, on a foldable callout's arrow folds / opens it (lay out again) and returns true; elsewhere false. */
    fun hideTap(x: Float, y: Float): Boolean = MdNative.hideTap(h(), x, y)

    /**
     * What the selection menu can do with hidden text: [SPOILER_HIDE] (wrap the selection in
     * `||…||`), [SPOILER_UNHIDE] (take the `||` off the hidden text holding the selection or the
     * caret), or 0. Always 0 unless hidden content is on and the text is editable.
     */
    val spoilerAction: Int get() = MdNative.spoilerAction(h())

    /** Does what [spoilerAction] says as one undo step; true when the text changed. */
    fun toggleSpoiler(): Boolean = MdNative.toggleSpoiler(h())

    /** While editing, formulas with more than [len] characters of TeX stay drawn with the caret at them (see [MarkdownView.collapseLongMath]). */
    fun setCollapseLongMath(on: Boolean, len: Int) = MdNative.setCollapseLongMath(h(), on, len)

    private fun math(a: FloatArray) = MdMath(
        a[0].toInt(), a[1].toInt(), a[2].toInt(), a[3].toInt(), a[4] != 0f, String(MdNative.mathTex(h())),
        RectF(a[5], a[6], a[5] + a[7], a[6] + a[8]),
    )

    /** The collapsed long formula drawn at document point (x, y). */
    fun mathAt(x: Float, y: Float): MdMath? = MdNative.mathAt(h(), x, y)?.let(::math)

    /** The collapsed long formula the selection covers exactly (← / → arriving at it selects it). */
    fun selectedMath(): MdMath? = MdNative.selectedMath(h())?.let(::math)

    /** Replaces the TeX of the formula at UTF-16 offset [at] (one undo step; a block's lines get their `> ` / indent back). */
    fun replaceMath(at: Int, tex: String): Boolean = MdNative.replaceMath(h(), at, tex.toByteArray())

    fun linkUrlAt(x: Float, y: Float): MdLinkUrl? = MdNative.linkUrlAt(h(), x, y)?.let {
        MdLinkUrl(it[0].toInt(), it[1].toInt(), it[2].toInt(), it[3].toInt(), RectF(it[4], it[5], it[4] + it[6], it[5] + it[7]))
    }

    /** Replaces UTF-16 range [start, start + length) with [text] as one undo step; the caret goes after it. */
    fun replace(start: Int, length: Int, text: String) = MdNative.replaceRange(h(), start, length, text.toByteArray())

    /**
     * Starts (or updates) a search: every match is highlighted, the first from the caret on
     * selected. Returns the number of matches; an empty query ends it. Searches the text as shown
     * (also across formatting, not in hidden markers or link addresses); [inSource] searches the
     * Markdown source itself.
     */
    fun find(query: String, caseSensitive: Boolean = false, inSource: Boolean = false): Int =
        MdNative.find(h(), query.toByteArray(), caseSensitive, inSource)

    /** Selects the next (or previous) match, wrapping around. */
    fun findNext(backwards: Boolean = false): Boolean = MdNative.findNext(h(), backwards)

    /** The number of matches and the index of the selected one (null: none selected). */
    val findStatus: Pair<Int, Int?> get() = MdNative.findStatus(h()).let { it[0] to it[1].takeIf { c -> c >= 0 } }

    /** Replaces the selected match (then selects the next) or every match ([all]); returns how many. */
    fun replaceFound(with: String, all: Boolean = false): Int = MdNative.replaceFound(h(), with.toByteArray(), all)

    /** Ends the search (no more highlights). */
    fun findClear() = MdNative.findClear(h())

    /** A custom block: its id, language, source (body lines without fences) and, when asked to measure, its width. */
    class CustomBlock internal constructor(val id: Int, val lang: String, val source: String, val width: Float)

    /** Where a custom block is: document points, and the UTF-16 position of its source (put the caret there to edit it). */
    data class CustomFrame(val id: Int, val sourceStart: Int, val x: Float, val y: Float, val w: Float, val h: Float)

    private fun customBlock(b: ByteArray): CustomBlock {
        val bb = ByteBuffer.wrap(b).order(ByteOrder.LITTLE_ENDIAN)
        val id = bb.getInt(0)
        val width = bb.getFloat(4)
        val ll = bb.getInt(8)
        return CustomBlock(id, String(b, 12, ll), String(b, 12 + ll, b.size - 12 - ll), width)
    }

    /** Registers a fenced block language the host draws (```anim …); [MdCustomBlocks] does this. */
    fun registerCustom(lang: String) = MdNative.customRegister(h(), lang.toByteArray())

    fun clearCustom() = MdNative.customClear(h())

    /** The next custom block to measure, or null. Answer with [setCustomHeight] and lay out again. */
    fun nextCustomRequest(): CustomBlock? = MdNative.customNextRequest(h())?.let { customBlock(it) }

    fun customInfo(id: Int): CustomBlock? = MdNative.customInfo(h(), id)?.let { customBlock(it) }

    fun setCustomHeight(id: Int, height: Float) = MdNative.customSetHeight(h(), id, height)

    /** Where every custom block is now. */
    val customFrames: List<CustomFrame>
        get() = MdNative.customFrames(h()).let { v ->
            (v.indices step 6).map { CustomFrame(v[it], v[it + 1], Float.fromBits(v[it + 2]), Float.fromBits(v[it + 3]), Float.fromBits(v[it + 4]), Float.fromBits(v[it + 5])) }
        }

    /** A block's view writes its source back (one undo step; the block gets a new id). */
    fun replaceCustomSource(id: Int, source: String): Boolean = MdNative.customReplaceSource(h(), id, source.toByteArray())

    /**
     * Every `![[…]]` is a picture, whatever its extension (off by default), for hosts whose `![[…]]`
     * always name pictures: `![[name|id|300]]` asks for `name|id` ([nextImageRequest]), `300` is the
     * size (`300x200` too), `name` shows while it loads. Parses the document again.
     */
    fun setWikiImages(on: Boolean) = MdNative.setWikiImages(h(), on)

    /** `![[note]]` alone on its line is shown as the note ([nextEmbedRequest] asks for it). Off by default. */
    fun setEmbedsEnabled(on: Boolean) = MdNative.setEmbeds(h(), on)

    /** The next note an `![[…]]` wants: (id, `note#heading`), or null. Answer with [setEmbed]. */
    fun nextEmbedRequest(): Pair<Int, String>? = MdNative.embedNextRequest(h())?.let {
        val id = (it[0].toInt() and 0xFF) or ((it[1].toInt() and 0xFF) shl 8) or ((it[2].toInt() and 0xFF) shl 16) or ((it[3].toInt() and 0xFF) shl 24)
        id to String(it, 4, it.size - 4)
    }

    /** The note's Markdown for embed [id] (the whole note is fine), or null when there is no such note. */
    fun setEmbed(id: Int, markdown: String?) = MdNative.embedSet(h(), id, markdown?.toByteArray())

    /** Asks again for every embedded note (one changed). */
    fun embedReset() = MdNative.embedReset(h())

    /** The natural size of image [id] (0 × 0: it cannot be loaded); lay out again afterwards. */
    fun setImageSize(id: Int, width: Float, height: Float) = MdNative.imageSetSize(h(), id, width, height)

    /** Forgets every image source: each is asked for again at the next [layout] (ids handed out before are no longer valid). */
    fun resetImages() = MdNative.imageReset(h())

    /** Asks for image source [source] again at the next [layout] ([nextImageRequest]): its id, or null when the document has none such. */
    fun reloadImage(source: String): Int? = MdNative.imageReload(h(), source.toByteArray()).takeIf { it >= 0 }

    /** The document y of text position [pos]. */
    fun yOf(pos: Int): Float = MdNative.yOf(h(), pos)

    /** Where the text column starts (points from the left). */
    val contentX: Float get() = MdNative.contentX(h())

    companion object {
        private const val HEADING_SCALE_1 = 101
        private const val HEADING_GAP_1 = 111
        const val CARDS_NEVER = 0
        const val CARDS_NARROW = 1
        const val CARDS_ALWAYS = 2
        /** [spoilerAction]: hide the selection / unhide the hidden text at it. */
        const val SPOILER_HIDE = 1
        const val SPOILER_UNHIDE = 2
        /** [tableOp]: the caret's column does not wrap / wraps again (`:--` ↔ `:==`). */
        const val TABLE_TOGGLE_NOWRAP = 18

        /** The engine's colours are RGBA; Android's are ARGB. */
        fun argb(rgba: Int): Int = (rgba ushr 8) or (rgba shl 24)

        /**
         * Whether RaTeX can typeset [tex] (without `$`; [display]: a block formula): null when it can,
         * otherwise RaTeX's message (what a document shows as the formula's source in red). No engine needed.
         */
        fun mathError(tex: String, display: Boolean = false): String? = MdNative.mathCheck(tex.toByteArray(), display)?.let { String(it) }

        /** Markdown → HTML (the clipboard's second flavour: a copied table pastes as a table elsewhere). */
        fun html(markdown: String): String = String(MdNative.toHtml(markdown.toByteArray()))

        /** HTML (from the clipboard: a web page, a word processor) as Markdown; null when plain text is the better paste. */
        fun markdownFromHtml(html: String): String? = MdNative.htmlToMarkdown(html.toByteArray())?.let { String(it) }

        private val queue = java.lang.ref.ReferenceQueue<MdEngine>()
        private val live: MutableSet<Ref> = java.util.Collections.synchronizedSet(HashSet())

        init {
            // Frees the native engines nobody closed once they are unreachable (java.lang.ref.Cleaner
            // is Android 13+).
            Thread({
                while (true) {
                    val r = runCatching { queue.remove() }.getOrNull() as? Ref ?: continue
                    r.release()
                }
            }, "MdEngine cleaner").apply { isDaemon = true }.start()
        }
    }

    private class Ref(e: MdEngine, private val handle: Long) : java.lang.ref.PhantomReference<MdEngine>(e, queue) {
        init {
            live += this
        }

        fun release() {
            if (live.remove(this)) MdNative.free(handle)
        }
    }
}

/** Theme colours a host can override ([MdEngine.setThemeColor]); the same keys as macOS's `MDThemeColor`. */
enum class MdThemeColor(internal val key: Int) {
    TEXT(1), MUTED(2), LINK(3), MARKER(4), CODE_BLOCK_BACKGROUND(5), CODE_BACKGROUND(6), QUOTE_BAR(7), TABLE_BORDER(8),
    TABLE_HEADER_BACKGROUND(9), BACKGROUND(10), ACCENT(11), HIGHLIGHT_BACKGROUND(12), RULE(13), ERROR(14), FIND_BACKGROUND(15),
    TABLE_STRIPE(16), CURRENT_LINE(17),
}

/** Layout values a host can override ([MdEngine.setThemeValue]; headings: [MdEngine.setHeadingScales] / [MdEngine.setHeadingGaps]). */
enum class MdThemeValue(internal val key: Int) {
    /** Indent of each list level in points (0 = by marker kind). */
    LIST_INDENT(120),
}
