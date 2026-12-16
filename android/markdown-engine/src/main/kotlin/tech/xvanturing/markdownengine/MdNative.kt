package tech.xvanturing.markdownengine

import java.nio.ByteBuffer

/**
 * The Rust core's JNI entry points (crates/mdcore/src/jni.rs). Text crosses as UTF-8 byte arrays;
 * positions are UTF-16 offsets, as in Java strings. Use [MdEngine] instead of calling these.
 */
internal object MdNative {
    init {
        System.loadLibrary("mdcore")
    }

    @JvmStatic external fun create(dark: Boolean, size: Float): Long
    @JvmStatic external fun free(h: Long)
    @JvmStatic external fun setText(h: Long, utf8: ByteArray)
    @JvmStatic external fun source(h: Long): ByteArray
    @JvmStatic external fun setTheme(h: Long, dark: Boolean, size: Float)
    @JvmStatic external fun setEditable(h: Long, editable: Boolean, reveal: Boolean)
    @JvmStatic external fun setPage(h: Long, top: Float, left: Float, bottom: Float, right: Float, maxWidth: Float)
    @JvmStatic external fun layout(h: Long, width: Float): Float
    @JvmStatic external fun docHeight(h: Long): Float
    @JvmStatic external fun paint(h: Long, y0: Float, y1: Float): Array<ByteBuffer>
    @JvmStatic external fun fontData(h: Long, id: Int): ByteBuffer?
    @JvmStatic external fun fontInfo(h: Long, id: Int): IntArray?
    @JvmStatic external fun background(h: Long): Int
    @JvmStatic external fun revision(h: Long): Long
    @JvmStatic external fun insertText(h: Long, utf8: ByteArray, replStart: Long, replLen: Long)
    @JvmStatic external fun setMarkedText(h: Long, utf8: ByteArray, selStart: Int, selLen: Int, replStart: Long, replLen: Long)
    @JvmStatic external fun unmarkText(h: Long)
    @JvmStatic external fun markedRange(h: Long): IntArray?
    @JvmStatic external fun selectedRange(h: Long): IntArray
    @JvmStatic external fun setSelectedRange(h: Long, start: Int, len: Int)
    @JvmStatic external fun substring(h: Long, start: Int, len: Int): ByteArray
    @JvmStatic external fun caretRect(h: Long): FloatArray?
    @JvmStatic external fun firstRect(h: Long, start: Int, len: Int): FloatArray?
    @JvmStatic external fun rangeRects(h: Long, start: Int, len: Int): FloatArray
    @JvmStatic external fun indexAt(h: Long, x: Float, y: Float): Int
    @JvmStatic external fun command(h: Long, code: Int)
    @JvmStatic external fun mouse(h: Long, phase: Int, x: Float, y: Float, clicks: Int, shift: Boolean)
    @JvmStatic external fun undo(h: Long): Boolean
    @JvmStatic external fun redo(h: Long): Boolean
    @JvmStatic external fun selectedText(h: Long): ByteArray
    @JvmStatic external fun selectedShownText(h: Long): ByteArray
    @JvmStatic external fun linkAt(h: Long, x: Float, y: Float): ByteArray?
    @JvmStatic external fun scrollTable(h: Long, x: Float, y: Float, dx: Float): Boolean
    @JvmStatic external fun setCjkSpacing(h: Long, on: Boolean)
    @JvmStatic external fun setDefaultRtl(h: Long, rtl: Boolean)
    @JvmStatic external fun formatLists(h: Long): Boolean
    @JvmStatic external fun setAutoPair(h: Long, on: Boolean)
    @JvmStatic external fun imageNextRequest(h: Long): ByteArray?
    @JvmStatic external fun imageSetSize(h: Long, id: Int, w: Float, h2: Float)
    @JvmStatic external fun imageReload(h: Long, url: ByteArray): Int
    @JvmStatic external fun imageReset(h: Long)
    @JvmStatic external fun yOf(h: Long, pos: Int): Float
    @JvmStatic external fun contentX(h: Long): Float
    @JvmStatic external fun canUndo(h: Long): Boolean
    @JvmStatic external fun tableOp(h: Long, op: Int): Boolean
    @JvmStatic external fun tableNowrap(h: Long): Int
    @JvmStatic external fun foldAll(h: Long, fold: Boolean)
    @JvmStatic external fun foldAtCaret(h: Long, fold: Boolean): Boolean
    @JvmStatic external fun setFolds(h: Long, positions: IntArray)
    @JvmStatic external fun outline(h: Long): IntArray
    @JvmStatic external fun setEmbeds(h: Long, on: Boolean)
    @JvmStatic external fun setWikiImages(h: Long, on: Boolean)
    @JvmStatic external fun embedNextRequest(h: Long): ByteArray?
    @JvmStatic external fun embedSet(h: Long, id: Int, utf8: ByteArray?)
    @JvmStatic external fun embedReset(h: Long)
    @JvmStatic external fun fontName(h: Long, id: Int): ByteArray?
    @JvmStatic external fun tagAt(h: Long, x: Float, y: Float): ByteArray?
    @JvmStatic external fun wikiNextRequest(h: Long): ByteArray?
    @JvmStatic external fun wikiSet(h: Long, id: Int, exists: Boolean, display: ByteArray?, tooltip: ByteArray?)
    @JvmStatic external fun wikiTooltip(h: Long, target: ByteArray): ByteArray?
    @JvmStatic external fun wikiReset(h: Long)
    @JvmStatic external fun setLinkInfo(h: Long, on: Boolean)
    @JvmStatic external fun linkInfoNextRequest(h: Long): ByteArray?
    @JvmStatic external fun linkInfoSet(h: Long, id: Int, exists: Boolean, icon: Boolean, tooltip: ByteArray?)
    @JvmStatic external fun linkInfoTooltip(h: Long, target: ByteArray): ByteArray?
    @JvmStatic external fun linkInfoReset(h: Long)
    @JvmStatic external fun setCollapseLinkUrls(h: Long, on: Boolean)
    @JvmStatic external fun linkUrlAt(h: Long, x: Float, y: Float): FloatArray?
    @JvmStatic external fun setCollapseLongMath(h: Long, on: Boolean, len: Int)
    @JvmStatic external fun setHide(h: Long, on: Boolean)
    @JvmStatic external fun setHideAll(h: Long, shown: Boolean)
    @JvmStatic external fun hideTap(h: Long, x: Float, y: Float): Boolean
    @JvmStatic external fun spoilerAction(h: Long): Int
    @JvmStatic external fun toggleSpoiler(h: Long): Boolean
    @JvmStatic external fun mathAt(h: Long, x: Float, y: Float): FloatArray?
    @JvmStatic external fun selectedMath(h: Long): FloatArray?
    @JvmStatic external fun mathTex(h: Long): ByteArray
    @JvmStatic external fun replaceMath(h: Long, at: Int, utf8: ByteArray): Boolean
    @JvmStatic external fun replaceRange(h: Long, start: Int, len: Int, utf8: ByteArray)
    @JvmStatic external fun holdReveal(h: Long, on: Boolean)
    @JvmStatic external fun customRegister(h: Long, lang: ByteArray)
    @JvmStatic external fun customClear(h: Long)
    @JvmStatic external fun customNextRequest(h: Long): ByteArray?
    @JvmStatic external fun customInfo(h: Long, id: Int): ByteArray?
    @JvmStatic external fun customSetHeight(h: Long, id: Int, height: Float)
    @JvmStatic external fun customFrames(h: Long): IntArray
    @JvmStatic external fun customReplaceSource(h: Long, id: Int, utf8: ByteArray): Boolean
    @JvmStatic external fun find(h: Long, utf8: ByteArray, caseSensitive: Boolean, inSource: Boolean): Int
    @JvmStatic external fun findNext(h: Long, backwards: Boolean): Boolean
    @JvmStatic external fun findStatus(h: Long): IntArray
    @JvmStatic external fun replaceFound(h: Long, utf8: ByteArray, all: Boolean): Int
    @JvmStatic external fun findClear(h: Long)
    @JvmStatic external fun setFoldArrows(h: Long, on: Boolean)
    @JvmStatic external fun setMaxLines(h: Long, lines: Int)
    @JvmStatic external fun truncated(h: Long): Boolean
    @JvmStatic external fun setTableCards(h: Long, mode: Int)
    @JvmStatic external fun themeSetColor(h: Long, key: Int, rgba: Int)
    @JvmStatic external fun themeSetValue(h: Long, key: Int, value: Float)
    @JvmStatic external fun themeReset(h: Long)
    @JvmStatic external fun themeSetFamily(h: Long, key: Int, families: ByteArray)
    @JvmStatic external fun setHighlights(h: Long, triples: IntArray)
    @JvmStatic external fun foldRevision(h: Long): Long
    @JvmStatic external fun folds(h: Long): IntArray
    @JvmStatic external fun readableText(h: Long): ByteArray
    @JvmStatic external fun propertiesSetCollapsed(h: Long, collapsed: Boolean)
    @JvmStatic external fun propertiesCollapsed(h: Long): Boolean
    @JvmStatic external fun propertiesSetLabel(h: Long, utf8: ByteArray)
    @JvmStatic external fun propertiesSetBar(h: Long, show: Boolean)
    @JvmStatic external fun propertiesAdd(h: Long): Boolean
    @JvmStatic external fun toHtml(utf8: ByteArray): ByteArray
    @JvmStatic external fun mathCheck(tex: ByteArray, display: Boolean): ByteArray?
    @JvmStatic external fun htmlToMarkdown(utf8: ByteArray): ByteArray?
    @JvmStatic external fun proseRanges(h: Long, y0: Float, y1: Float): IntArray
    @JvmStatic external fun caretInCode(h: Long): Boolean
    @JvmStatic external fun imageAt(h: Long, x: Float, y: Float): FloatArray?
    @JvmStatic external fun imageUrl(h: Long, id: Int): ByteArray?
    @JvmStatic external fun asideSelection(h: Long): FloatArray?
}
