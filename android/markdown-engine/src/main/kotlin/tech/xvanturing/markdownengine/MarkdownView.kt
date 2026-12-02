package tech.xvanturing.markdownengine

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.drawable.Drawable
import android.net.Uri
import android.text.InputType
import android.util.AttributeSet
import android.view.ActionMode
import android.view.GestureDetector
import android.view.KeyEvent
import android.view.Menu
import android.view.MenuItem
import android.view.MotionEvent
import android.view.View
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import android.widget.Magnifier
import android.widget.OverScroller
import kotlin.math.abs
import kotlin.math.max

/**
 * A Markdown editor (or, with [editable] off, a reader): the document laid out by the engine,
 * markers shown where the caret is. It scrolls by itself (do not put it in a ScrollView); a
 * table wider than the view scrolls sideways under a horizontal swipe.
 *
 * Text arrives from the input method through [MdInputConnection] (compositions included) and
 * from a hardware keyboard as key events; both end in the engine's editing commands, as on macOS.
 */
class MarkdownView @JvmOverloads constructor(context: Context, attrs: AttributeSet? = null) : View(context, attrs) {
    val engine = MdEngine(isNight(context), BASE_SIZE * context.resources.configuration.fontScale)
    private val painter = MdPainter(engine)
    private val density = resources.displayMetrics.density
    private val scroller = OverScroller(context)
    private val caretPaint = Paint().apply { color = 0xFF2F6FEB.toInt() }
    private var laidWidth = -1f
    private var lastRevision = engine.revision
    private var lastSelection = engine.selection.toList()
    private var caretOn = true
    private var actionMode: ActionMode? = null
    private val bitmaps = HashMap<Int, Bitmap>()
    internal var batchDepth = 0

    /** Top of the visible part, in document points. */
    var scrollTop = 0f
        private set

    /** Off: a reader (no caret, a tap opens a link, text can still be selected and copied). */
    var editable = true
        set(v) {
            field = v
            engine.setEditable(v, revealMarkers)
            relayout(force = true)
            imm()?.restartInput(this)
        }

    /** Show `**`, `#` … where the caret is (Obsidian / Typora); off: markers stay hidden. */
    var revealMarkers = true
        set(v) {
            field = v
            engine.setEditable(editable, v)
            relayout(force = true)
        }

    /** The user changed the text; gets the whole new text. [setText] does not call it. */
    var onTextChange: ((String) -> Unit)? = null
    var onSelectionChange: (() -> Unit)? = null
    /** A link was tapped. Return true when handled; otherwise web addresses open in the browser. */
    var onLinkClick: ((MdLink) -> Boolean)? = null
    /** Loads the picture for an image source (relative paths are the host's to resolve), or null. */
    var images: ((String) -> Bitmap?)? = null

    /**
     * `![[note]]` / `![[note#heading]]` alone on its line: the note's Markdown (the whole note is
     * fine; the engine shows the section), or null when there is no such note. Without it those
     * stay links. Call [reloadEmbeds] when a note changed.
     */
    var resolveEmbed: ((String) -> String?)? = null
        set(v) {
            field = v
            engine.setEmbedsEnabled(v != null)
            relayout(force = true)
        }

    /** Asks [resolveEmbed] again for every `![[note]]`. */
    fun reloadEmbeds() {
        engine.embedReset()
        relayout(force = true)
    }

    init {
        isFocusable = true
        isFocusableInTouchMode = true
        setWillNotDraw(false)
        engine.setEditable(true, true)
        painter.image = { bitmaps[it] }
    }

    /** Releases the engine. The view cannot be used afterwards. */
    fun close() {
        removeCallbacks(blink)
        painter.clear()
        engine.close()
    }

    /** Replaces the document (not an edit: the history is cleared; [onTextChange] is not called). */
    fun setText(text: String) {
        engine.setText(text)
        lastRevision = engine.revision
        lastSelection = engine.selection.toList()
        scrollTop = 0f
        bitmaps.clear()
        relayout(force = true)
        imm()?.restartInput(this)
    }

    /** The document as it is now. */
    val text: String get() = engine.source

    // ---------------------------------------------------------------------------------------
    // Layout and drawing
    // ---------------------------------------------------------------------------------------

    private val viewHeight: Float get() = height / density

    private fun maxScroll(): Float = max(0f, engine.docHeight - viewHeight)

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        relayout()
        // The keyboard came up: keep the caret in view.
        if (h < oldh && hasFocus()) scrollToCaret()
    }

    /** Lays out again (after changing the theme, the page or anything the host answered). */
    fun relayout(force: Boolean = false) {
        if (width == 0) return
        val w = width / density
        if (!force && abs(w - laidWidth) < 0.5f) return
        laidWidth = w
        engine.layout(w)
        if (serveImages()) engine.layout(w)
        scrollTop = scrollTop.coerceIn(0f, maxScroll())
        invalidate()
    }

    /** Answers the engine's image and embed requests; true when one was answered (lay out again). */
    private fun serveImages(): Boolean {
        var any = false
        while (true) {
            val (id, target) = engine.nextEmbedRequest() ?: break
            engine.setEmbed(id, resolveEmbed?.invoke(target))
            any = true
        }
        while (true) {
            val (id, src) = engine.nextImageRequest() ?: break
            val bmp = images?.invoke(src)
            if (bmp != null) bitmaps[id] = bmp
            engine.setImageSize(id, bmp?.width?.toFloat() ?: 0f, bmp?.height?.toFloat() ?: 0f)
            any = true
        }
        return any
    }

    override fun onDraw(canvas: Canvas) {
        canvas.drawColor(engine.background)
        canvas.save()
        canvas.scale(density, density)
        canvas.translate(0f, -scrollTop)
        painter.draw(engine.paint(scrollTop, scrollTop + viewHeight), canvas)
        // The caret blinks; a selection has none (its handles show its ends).
        if (editable && hasFocus() && caretOn && engine.selection[1] == 0) {
            engine.caretRect?.let { canvas.drawRect(it, caretPaint) }
        }
        canvas.restore()
        drawHandles(canvas)
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        engine.setTheme(isNight(context), BASE_SIZE * newConfig.fontScale)
        relayout(force = true)
    }

    // ---------------------------------------------------------------------------------------
    // Scrolling and touch
    // ---------------------------------------------------------------------------------------

    /** Scrolls so that document y is at the top (clamped). */
    fun scrollToY(y: Float) {
        scrollTop = y.coerceIn(0f, maxScroll())
        invalidate()
    }

    private fun scrollToCaret() {
        val r = engine.caretRect ?: engine.selection.let { engine.firstRect(it[0] + it[1], 0) } ?: return
        val margin = 24f
        if (r.top < scrollTop + margin) scrollToY(r.top - margin)
        else if (r.bottom > scrollTop + viewHeight - margin) scrollToY(r.bottom - viewHeight + margin)
    }

    override fun computeScroll() {
        if (scroller.computeScrollOffset()) {
            scrollTop = (scroller.currY / density).coerceIn(0f, maxScroll())
            postInvalidateOnAnimation()
        }
    }

    /** One gesture moves either the page or a wide table under it. */
    private var swipeTable: Boolean? = null

    private val gestures = GestureDetector(context, object : GestureDetector.SimpleOnGestureListener() {
        override fun onDown(e: MotionEvent): Boolean {
            if (!scroller.isFinished) scroller.forceFinished(true)
            swipeTable = null
            return true
        }

        override fun onScroll(e1: MotionEvent?, e2: MotionEvent, dx: Float, dy: Float): Boolean {
            val start = e1 ?: e2
            // A mostly sideways swipe moves the wide table under its start (if any), never the page.
            if (swipeTable == null) swipeTable = abs(dx) > abs(dy)
            if (swipeTable == true) {
                if (engine.scrollTable(docX(start.x), docY(start.y), dx / density)) invalidate()
                return true
            }
            scrollToY(scrollTop + dy / density)
            return true
        }

        override fun onFling(e1: MotionEvent?, e2: MotionEvent, vx: Float, vy: Float): Boolean {
            if (swipeTable == true) return true
            scroller.fling(0, (scrollTop * density).toInt(), 0, -vy.toInt(), 0, 0, 0, (maxScroll() * density).toInt())
            postInvalidateOnAnimation()
            return true
        }

        override fun onSingleTapUp(e: MotionEvent): Boolean {
            tap(docX(e.x), docY(e.y))
            return true
        }

        override fun onDoubleTap(e: MotionEvent): Boolean {
            selectWord(docX(e.x), docY(e.y))
            return true
        }

        override fun onLongPress(e: MotionEvent) {
            selectWord(docX(e.x), docY(e.y))
        }
    })

    private fun docX(px: Float) = px / density
    private fun docY(py: Float) = py / density + scrollTop

    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) parent?.requestDisallowInterceptTouchEvent(true)
        if (handleTouch(event)) return true
        return gestures.onTouchEvent(event) || super.onTouchEvent(event)
    }

    // ---------------------------------------------------------------------------------------
    // Selection handles (as in Android's text fields)
    // ---------------------------------------------------------------------------------------

    /** Which handles are shown: none, the caret's (after a tap), or the selection's two ends. */
    enum class Handles { NONE, CARET, SELECTION }

    /** The handles shown now. */
    var handles = Handles.NONE
        private set

    private val handleDrawables: Triple<Drawable?, Drawable?, Drawable?> by lazy {
        val a = context.obtainStyledAttributes(
            intArrayOf(android.R.attr.textSelectHandleLeft, android.R.attr.textSelectHandleRight, android.R.attr.textSelectHandle),
        )
        val d = Triple(a.getDrawable(0), a.getDrawable(1), a.getDrawable(2))
        a.recycle()
        d
    }

    /** 0: the selection's start, 1: its end, 2: the caret. */
    private var dragging = -1
    private var grabDx = 0f
    private var grabDy = 0f
    private val magnifier by lazy { Magnifier.Builder(this).build() }
    private val hideCaretHandle = Runnable {
        if (handles == Handles.CARET) {
            handles = Handles.NONE
            invalidate()
        }
    }

    private fun showHandles(h: Handles) {
        handles = h
        removeCallbacks(hideCaretHandle)
        if (h == Handles.CARET) postDelayed(hideCaretHandle, 4000)
        invalidate()
    }

    /** Where handle `which` points, in view pixels: (x, the line's bottom, the line's top). */
    private fun handleAnchor(which: Int): Triple<Float, Float, Float>? {
        val s = engine.selection
        val pos = if (which == 1) s[0] + s[1] else s[0]
        val r = engine.firstRect(pos, 0) ?: return null
        return Triple(r.left * density, (r.bottom - scrollTop) * density, (r.top - scrollTop) * density)
    }

    /** Handle `which`'s drawable and its bounds in view pixels. */
    private fun handleBounds(which: Int): Pair<Drawable, Rect>? {
        val d = when (which) {
            0 -> handleDrawables.first
            1 -> handleDrawables.second
            else -> handleDrawables.third
        } ?: return null
        val (x, bottom, _) = handleAnchor(which) ?: return null
        val w = d.intrinsicWidth
        // The tip of a left handle is at its top right, of a right handle at its top left.
        val hot = when (which) {
            0 -> w * 3 / 4
            1 -> w / 4
            else -> w / 2
        }
        val left = (x - hot).toInt()
        return d to Rect(left, bottom.toInt(), left + w, bottom.toInt() + d.intrinsicHeight)
    }

    private fun visibleHandles(): List<Int> = when (handles) {
        Handles.NONE -> emptyList()
        Handles.CARET -> if (editable && engine.selection[1] == 0) listOf(2) else emptyList()
        Handles.SELECTION -> if (engine.selection[1] > 0) listOf(0, 1) else emptyList()
    }

    private fun drawHandles(canvas: Canvas) {
        for (k in visibleHandles()) {
            val (d, b) = handleBounds(k) ?: continue
            d.bounds = b
            d.draw(canvas)
        }
    }

    /** A touch on a handle drags it (the selection's end, or the caret); true when taken. */
    private fun handleTouch(e: MotionEvent): Boolean {
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                val slop = 12 * density
                val k = visibleHandles().firstOrNull { k ->
                    handleBounds(k)?.second?.let { r -> e.x >= r.left - slop && e.x <= r.right + slop && e.y >= r.top - slop && e.y <= r.bottom + slop } == true
                } ?: return false
                val (x, bottom, top) = handleAnchor(k) ?: return false
                dragging = k
                // Aim at the middle of the line above the handle, wherever the finger took it.
                grabDx = e.x - x
                grabDy = e.y - (top + bottom) / 2f
                removeCallbacks(hideCaretHandle)
                actionMode?.finish()
                return true
            }
            MotionEvent.ACTION_MOVE -> {
                if (dragging < 0) return false
                val px = e.x - grabDx
                val py = e.y - grabDy
                // Near the top or bottom edge: the page follows.
                val edge = 32 * density
                if (py < edge) scrollToY(scrollTop - 8f) else if (py > height - edge) scrollToY(scrollTop + 8f)
                val at = engine.indexAt(px / density, py / density + scrollTop)
                val s = engine.selection
                when (dragging) {
                    2 -> engine.select(at)
                    0 -> {
                        val end = s[0] + s[1]
                        if (at < end) engine.select(at, end - at) else if (at > end) { engine.select(end, at - end); dragging = 1 }
                    }
                    1 -> {
                        val start = s[0]
                        if (at > start) engine.select(start, at - start) else if (at < start) { engine.select(at, start - at); dragging = 0 }
                    }
                }
                afterChange(scroll = false)
                magnifier.show(px.coerceIn(0f, width.toFloat()), py.coerceIn(0f, height.toFloat()))
                return true
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                if (dragging < 0) return false
                dragging = -1
                magnifier.dismiss()
                if (engine.selection[1] > 0) {
                    showHandles(Handles.SELECTION)
                    startSelectionMenu()
                } else {
                    showHandles(Handles.CARET)
                }
                return true
            }
        }
        return dragging >= 0
    }

    /** A tap at document point (x, y): opens a link, or puts the caret there. */
    fun tap(x: Float, y: Float) {
        actionMode?.finish()
        engine.linkAt(x, y)?.let { link ->
            if (onLinkClick?.invoke(link) != true && !link.wiki) openUrl(link.target)
            return
        }
        engine.pointer(true, x, y)
        if (editable) {
            requestFocus()
            imm()?.showSoftInput(this, 0)
        }
        afterChange(scroll = false)
        showHandles(if (editable) Handles.CARET else Handles.NONE)
    }

    private fun selectWord(x: Float, y: Float) {
        engine.pointer(true, x, y, clicks = 2)
        if (editable) requestFocus()
        afterChange(scroll = false)
        if (engine.selection[1] > 0) {
            showHandles(Handles.SELECTION)
            startSelectionMenu()
        }
    }

    private fun openUrl(url: String) {
        val uri = Uri.parse(url)
        if (uri.scheme?.lowercase() !in setOf("http", "https", "mailto")) return
        runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, uri).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
    }

    // ---------------------------------------------------------------------------------------
    // Selection menu and clipboard
    // ---------------------------------------------------------------------------------------

    private fun startSelectionMenu() {
        actionMode?.finish()
        actionMode = startActionMode(object : ActionMode.Callback2() {
            override fun onCreateActionMode(mode: ActionMode, menu: Menu): Boolean {
                if (editable) menu.add(0, android.R.id.cut, 0, android.R.string.cut)
                menu.add(0, android.R.id.copy, 1, android.R.string.copy)
                if (editable) menu.add(0, android.R.id.paste, 2, android.R.string.paste)
                menu.add(0, android.R.id.selectAll, 3, android.R.string.selectAll)
                return true
            }

            override fun onPrepareActionMode(mode: ActionMode, menu: Menu) = false

            override fun onActionItemClicked(mode: ActionMode, item: MenuItem): Boolean {
                contextAction(item.itemId)
                if (item.itemId != android.R.id.selectAll) mode.finish()
                return true
            }

            override fun onDestroyActionMode(mode: ActionMode) {
                actionMode = null
            }

            override fun onGetContentRect(mode: ActionMode, view: View, outRect: Rect) {
                val s = engine.selection
                val r = engine.firstRect(s[0], s[1]) ?: return
                outRect.set(
                    (r.left * density).toInt(), ((r.top - scrollTop) * density).toInt(),
                    (r.right * density).toInt(), ((r.bottom - scrollTop) * density).toInt(),
                )
            }
        }, ActionMode.TYPE_FLOATING)
    }

    /** Cut, copy, paste or select all (`android.R.id.*`). */
    fun contextAction(id: Int): Boolean {
        val clip = context.getSystemService(ClipboardManager::class.java)
        when (id) {
            android.R.id.copy -> clip?.setPrimaryClip(ClipData.newPlainText("Markdown", engine.selectedText))
            android.R.id.cut -> if (editable) {
                clip?.setPrimaryClip(ClipData.newPlainText("Markdown", engine.selectedText))
                engine.insertText("")
            }
            android.R.id.paste -> if (editable) {
                val t = clip?.primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(context)?.toString() ?: return false
                engine.insertText(t)
            }
            android.R.id.selectAll -> engine.command(MdCommand.SELECT_ALL)
            else -> return false
        }
        afterChange()
        return true
    }

    // ---------------------------------------------------------------------------------------
    // Keyboard and input method
    // ---------------------------------------------------------------------------------------

    override fun onCheckIsTextEditor(): Boolean = editable

    override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection? {
        if (!editable) return null
        outAttrs.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE
        outAttrs.imeOptions = EditorInfo.IME_FLAG_NO_FULLSCREEN or EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_ACTION_NONE
        val s = engine.selection
        outAttrs.initialSelStart = s[0]
        outAttrs.initialSelEnd = s[0] + s[1]
        return MdInputConnection(this)
    }

    /** Runs an editing command ([MdCommand]) as a key would. */
    fun runCommand(code: Int) {
        engine.command(code)
        afterChange()
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        val shift = event.isShiftPressed
        val word = event.isCtrlPressed || event.isAltPressed
        val ext = if (shift) MdCommand.EXTEND else 0
        val code = when (keyCode) {
            KeyEvent.KEYCODE_DPAD_LEFT -> (if (word) MdCommand.WORD_LEFT else MdCommand.LEFT) or ext
            KeyEvent.KEYCODE_DPAD_RIGHT -> (if (word) MdCommand.WORD_RIGHT else MdCommand.RIGHT) or ext
            KeyEvent.KEYCODE_DPAD_UP -> MdCommand.UP or ext
            KeyEvent.KEYCODE_DPAD_DOWN -> MdCommand.DOWN or ext
            KeyEvent.KEYCODE_MOVE_HOME -> (if (event.isCtrlPressed) MdCommand.DOC_START else MdCommand.LINE_START) or ext
            KeyEvent.KEYCODE_MOVE_END -> (if (event.isCtrlPressed) MdCommand.DOC_END else MdCommand.LINE_END) or ext
            else -> null
        }
        if (code != null) {
            runCommand(code)
            return true
        }
        if (!editable) {
            if (event.isCtrlPressed && keyCode == KeyEvent.KEYCODE_C) return contextAction(android.R.id.copy)
            if (event.isCtrlPressed && keyCode == KeyEvent.KEYCODE_A) return contextAction(android.R.id.selectAll)
            return super.onKeyDown(keyCode, event)
        }
        val edit = when (keyCode) {
            KeyEvent.KEYCODE_DEL -> if (word) MdCommand.DELETE_WORD_BACK else MdCommand.DELETE_BACK
            KeyEvent.KEYCODE_FORWARD_DEL -> MdCommand.DELETE_FORWARD
            KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> if (shift) MdCommand.SOFT_NEWLINE else MdCommand.NEWLINE
            KeyEvent.KEYCODE_TAB -> if (shift) MdCommand.BACKTAB else MdCommand.TAB
            else -> null
        }
        if (edit != null) {
            runCommand(edit)
            return true
        }
        if (event.isCtrlPressed) {
            when (keyCode) {
                KeyEvent.KEYCODE_A -> return contextAction(android.R.id.selectAll)
                KeyEvent.KEYCODE_C -> return contextAction(android.R.id.copy)
                KeyEvent.KEYCODE_X -> return contextAction(android.R.id.cut)
                KeyEvent.KEYCODE_V -> return contextAction(android.R.id.paste)
                KeyEvent.KEYCODE_Z -> {
                    if (shift) engine.redo() else engine.undo()
                    afterChange()
                    return true
                }
                KeyEvent.KEYCODE_Y -> {
                    engine.redo()
                    afterChange()
                    return true
                }
            }
        }
        val ch = event.unicodeChar
        if (ch != 0 && !event.isCtrlPressed) {
            engine.insertText(String(Character.toChars(ch)))
            afterChange()
            return true
        }
        return super.onKeyDown(keyCode, event)
    }

    private fun imm(): InputMethodManager? = context.getSystemService(InputMethodManager::class.java)

    /** After the engine changed the text or the selection: scroll, redraw, tell the host and the input method. */
    internal fun afterChange(scroll: Boolean = true) {
        val h = engine.docHeight
        if (scrollTop > max(0f, h - viewHeight)) scrollTop = max(0f, h - viewHeight)
        if (scroll) scrollToCaret()
        caretOn = true
        restartBlink()
        val rev = engine.revision
        if (rev != lastRevision) {
            lastRevision = rev
            // Typing hides the handles (as in Android's text fields).
            if (dragging < 0) handles = Handles.NONE
            if (serveImages()) engine.layout(laidWidth)
            onTextChange?.invoke(engine.source)
        }
        val sel = engine.selection.toList()
        if (sel != lastSelection) {
            lastSelection = sel
            onSelectionChange?.invoke()
        }
        if (batchDepth == 0) updateIme()
        invalidate()
    }

    private fun updateIme() {
        val s = engine.selection
        val m = engine.markedRange
        imm()?.updateSelection(this, s[0], s[0] + s[1], m?.get(0) ?: -1, m?.let { it[0] + it[1] } ?: -1)
    }

    // The caret blinks while the view has the focus.
    private val blink = object : Runnable {
        override fun run() {
            caretOn = !caretOn
            invalidate()
            postDelayed(this, 500)
        }
    }

    private fun restartBlink() {
        removeCallbacks(blink)
        if (editable && hasFocus()) postDelayed(blink, 500)
    }

    override fun onFocusChanged(gainFocus: Boolean, direction: Int, previouslyFocusedRect: Rect?) {
        super.onFocusChanged(gainFocus, direction, previouslyFocusedRect)
        caretOn = true
        restartBlink()
        invalidate()
    }

    override fun onDetachedFromWindow() {
        super.onDetachedFromWindow()
        removeCallbacks(blink)
    }

    companion object {
        /** Body text size in dp (scaled by the system font size). */
        const val BASE_SIZE = 16f

        fun isNight(context: Context): Boolean =
            context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES
    }
}
