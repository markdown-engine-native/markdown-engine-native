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
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.os.Bundle
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityManager
import android.view.accessibility.AccessibilityNodeInfo
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import android.widget.Magnifier
import android.widget.OverScroller
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.max

/**
 * A Markdown editor (or, with [editable] off, a reader): the document laid out by the engine,
 * markers shown where the caret is. It scrolls by itself (do not put it in a ScrollView); a
 * table or block formula wider than the view scrolls sideways under a horizontal swipe.
 *
 * Text arrives from the input method through [MdInputConnection] (compositions included) and
 * from a hardware keyboard as key events; both end in the engine's editing commands, as on macOS.
 */
open class MarkdownView internal constructor(
    context: Context,
    attrs: AttributeSet?,
    /** As tall as its document, scrolled by its parent ([MarkdownStaticView]). */
    private val fits: Boolean,
) : ViewGroup(context, attrs) {
    @JvmOverloads constructor(context: Context, attrs: AttributeSet? = null) : this(context, attrs, false)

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
    var editable = !fits
        set(v) {
            field = v
            engine.setEditable(v, revealMarkers)
            relayout(force = true)
            imm()?.restartInput(this)
        }

    /** Show `**`, `#` … where the caret is (Obsidian / Typora); off: markers stay hidden. */
    var revealMarkers = !fits
        set(v) {
            field = v
            engine.setEditable(editable, v)
            relayout(force = true)
        }

    /**
     * Every foldable heading shows its arrow in the left margin; a tap on it (or on the ⋯ of a
     * folded heading) folds or opens the section. On by default (touch screens have no hover);
     * needs a left margin (the static view has none).
     */
    var foldArrows = true
        set(v) {
            field = v
            engine.setFoldArrows(v)
            invalidate()
        }

    /** The user folded or opened a section: the folded headings now ([MdEngine.folds]; to keep them, set them again with [MdEngine.setFolds] after [setText]). */
    var onFoldChange: ((IntArray) -> Unit)? = null
    private var lastFoldRevision = 0L

    /** Find commands from a hardware keyboard (Ctrl+F, Ctrl+G / Shift+Ctrl+G or F3, Ctrl+E): show a find bar ([MdFindBar.attach] wires one). */
    var onFindRequest: ((MdFindAction) -> Unit)? = null

    /** The user changed the text; gets the whole new text. [setText] does not call it. */
    var onTextChange: ((String) -> Unit)? = null
    var onSelectionChange: (() -> Unit)? = null
    /** A link was tapped. Return true when handled; otherwise web addresses open in the browser. */
    var onLinkClick: ((MdLink) -> Boolean)? = null
    /** A `#tag` was tapped: its name without `#`. Without it tags are not tappable. */
    var onTagClick: ((String) -> Unit)? = null
    /** Fill the background with the theme's colour (off: transparent, for bubbles with their own). */
    var drawsBackground = !fits
        set(v) {
            field = v
            invalidate()
        }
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

    /**
     * Says what a `[[target]]` is (whether the note exists, the text shown, the hover text). Nil:
     * every target looks like an ordinary link. Call [reloadWiki] when notes were created, renamed
     * or deleted.
     */
    var resolveWiki: ((String) -> MdWikiInfo)? = null
        set(v) {
            field = v
            engine.wikiReset()
            relayout(force = true)
        }

    /** Asks [resolveWiki] again about every `[[…]]`. */
    fun reloadWiki() {
        engine.wikiReset()
        relayout(force = true)
    }

    /**
     * Fenced block languages the host draws (```anim …): each block gets the provider's view,
     * placed over the rectangle the engine reserves and scrolling with the text.
     */
    var customBlocks: MdCustomBlocks? = null
        set(v) {
            field = v
            engine.clearCustom()
            v?.providers?.keys?.forEach { engine.registerCustom(it) }
            relayout(force = true)
        }

    /** Asks [resolveEmbed] again for every `![[note]]`. */
    fun reloadEmbeds() {
        engine.embedReset()
        relayout(force = true)
    }

    init {
        setWillNotDraw(false)
        engine.setEditable(editable, revealMarkers)
        engine.setFoldArrows(true)
        painter.image = { bitmaps[it] }
        if (fits) {
            // A reader in a list: no margins, and it does not take the focus (a chat's input
            // field keeps it, and the keyboard stays up).
            engine.setPage(0f, 0f, 0f, 0f, 0f)
        } else {
            isFocusable = true
            isFocusableInTouchMode = true
        }
    }

    /** Releases the engine. The view cannot be used afterwards. */
    fun close() {
        removeCallbacks(blink)
        removeBlockViews()
        painter.clear()
        engine.close()
    }

    /** Replaces the document (not an edit: the history is cleared; [onTextChange] is not called). */
    fun setText(text: String) {
        engine.setText(text)
        lastAnnounced = text
        readPosition = 0
        lastRevision = engine.revision
        lastSelection = engine.selection.toList()
        scrollTop = 0f
        bitmaps.clear()
        removeBlockViews()
        relayout(force = true)
        if (fits) requestLayout()
        imm()?.restartInput(this)
    }

    /** The document as it is now. */
    val text: String get() = engine.source

    // ---------------------------------------------------------------------------------------
    // Layout and drawing
    // ---------------------------------------------------------------------------------------

    // The document is laid out and drawn inside the padding.
    private val viewHeight: Float get() = (height - paddingTop - paddingBottom) / density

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
        val w = (width - paddingLeft - paddingRight) / density
        if (!force && abs(w - laidWidth) < 0.5f) return
        layoutAt(w)
        scrollTop = scrollTop.coerceIn(0f, maxScroll())
        // As tall as the document: a new height is the parent's to place.
        if (fits && pixels(engine.docHeight) + paddingTop + paddingBottom != height) requestLayout()
        syncBlockViews()
        invalidate()
    }

    private fun layoutAt(w: Float) {
        laidWidth = w
        engine.layout(w)
        if (serveImages()) engine.layout(w)
    }

    private fun pixels(points: Float): Int = ceil(points * density).toInt()

    /** The view's height in pixels at width [widthPx], padding included (lays out now, pictures and embedded notes included). */
    fun heightForWidth(widthPx: Int): Int {
        layoutAt((widthPx - paddingLeft - paddingRight).coerceAtLeast(1) / density)
        return pixels(engine.docHeight) + paddingTop + paddingBottom
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        if (!fits) {
            setMeasuredDimension(getDefaultSize(suggestedMinimumWidth, widthMeasureSpec), getDefaultSize(suggestedMinimumHeight, heightMeasureSpec))
        } else {
            val w = if (MeasureSpec.getMode(widthMeasureSpec) == MeasureSpec.UNSPECIFIED) resources.displayMetrics.widthPixels else MeasureSpec.getSize(widthMeasureSpec)
            setMeasuredDimension(w, resolveSize(heightForWidth(w), heightMeasureSpec))
        }
        // Custom blocks' views: the size the engine reserved.
        for ((id, v) in blockViews) {
            val f = engine.customFrames.firstOrNull { it.id == id } ?: continue
            v.measure(MeasureSpec.makeMeasureSpec(pixels(f.w), MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(pixels(f.h), MeasureSpec.EXACTLY))
        }
    }

    override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
        syncBlockViews()
    }

    // ---------------------------------------------------------------------------------------
    // Custom blocks' views
    // ---------------------------------------------------------------------------------------

    private val blockViews = HashMap<Int, View>()

    /** Puts a view on every custom block (where the engine has it now, scrolled), reusing the views of blocks still there. */
    private fun syncBlockViews() {
        val blocks = customBlocks
        if (blocks == null) {
            removeBlockViews()
            return
        }
        val keep = HashSet<Int>()
        for (f in engine.customFrames) {
            keep += f.id
            val v = blockViews[f.id] ?: run {
                val info = engine.customInfo(f.id) ?: return@run null
                val p = blocks.providers[info.lang.lowercase()] ?: return@run null
                val id = f.id
                val ctx = MdCustomBlockContext(
                    id,
                    { src -> if (engine.replaceCustomSource(id, src)) afterChange(scroll = false) },
                    { editBlockSource(id) },
                )
                p.createView(context, info.source, f.w, ctx).also {
                    blockViews[id] = it
                    addViewInLayout(it, -1, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT), true)
                }
            } ?: continue
            val (w, h) = pixels(f.w) to pixels(f.h)
            if (v.measuredWidth != w || v.measuredHeight != h || v.isLayoutRequested) {
                v.measure(MeasureSpec.makeMeasureSpec(w, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(h, MeasureSpec.EXACTLY))
            }
            val left = (f.x * density).toInt() + paddingLeft
            val top = ((f.y - scrollTop) * density).toInt() + paddingTop
            v.layout(left, top, left + w, top + h)
        }
        val gone = blockViews.keys.filter { it !in keep }
        for (id in gone) blockViews.remove(id)?.let { removeViewInLayout(it) }
        if (gone.isNotEmpty()) invalidate()
    }

    private fun removeBlockViews() {
        if (blockViews.isEmpty()) return
        blockViews.values.forEach { removeViewInLayout(it) }
        blockViews.clear()
        invalidate()
    }

    /** The caret in a custom block's source (its view asked for it): the source opens above the result. */
    private fun editBlockSource(id: Int) {
        val f = engine.customFrames.firstOrNull { it.id == id } ?: return
        engine.select(f.sourceStart)
        if (editable) {
            requestFocus()
            imm()?.showSoftInput(this, 0)
        }
        afterChange()
    }

    private val touchSlop = ViewConfiguration.get(context).scaledTouchSlop
    private var pressOnBlock: MotionEvent? = null

    // A vertical drag that starts on a custom block's view scrolls the editor (as a ScrollView
    // does); taps and sideways moves stay the view's.
    override fun onInterceptTouchEvent(ev: MotionEvent): Boolean {
        if (blockViews.isEmpty() || fits) return false
        when (ev.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                pressOnBlock?.recycle()
                pressOnBlock = MotionEvent.obtain(ev)
            }
            MotionEvent.ACTION_MOVE -> {
                val d = pressOnBlock ?: return false
                val (dx, dy) = (ev.x - d.x) to (ev.y - d.y)
                if (abs(dy) > touchSlop && abs(dy) > abs(dx)) {
                    gestures.onTouchEvent(d)
                    pressOnBlock = null
                    d.recycle()
                    return true
                }
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                pressOnBlock?.recycle()
                pressOnBlock = null
            }
        }
        return false
    }

    /** Answers the engine's image, link and embed requests; true when one was answered (lay out again). */
    private fun serveImages(): Boolean {
        var any = false
        customBlocks?.let { blocks ->
            while (true) {
                val r = engine.nextCustomRequest() ?: break
                engine.setCustomHeight(r.id, blocks.providers[r.lang.lowercase()]?.height(r.source, r.width) ?: 0f)
                any = true
            }
        }
        resolveWiki?.let { resolve ->
            while (true) {
                val (id, target) = engine.nextWikiRequest() ?: break
                engine.setWiki(id, resolve(target))
                any = true
            }
        }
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
        if (drawsBackground) canvas.drawColor(engine.background)
        canvas.save()
        canvas.translate(paddingLeft.toFloat(), paddingTop.toFloat())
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
        syncBlockViews()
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
            syncBlockViews()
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
                if (engine.scrollTable(docX(start.x), docY(start.y), dx / density)) {
                    // In a list: the table has the swipe, not the list.
                    parent?.requestDisallowInterceptTouchEvent(true)
                    invalidate()
                }
                return true
            }
            // As tall as the document: the parent scrolls.
            if (fits) return false
            scrollToY(scrollTop + dy / density)
            return true
        }

        override fun onFling(e1: MotionEvent?, e2: MotionEvent, vx: Float, vy: Float): Boolean {
            if (swipeTable == true) return true
            if (fits) return false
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

    private fun docX(px: Float) = (px - paddingLeft) / density
    private fun docY(py: Float) = (py - paddingTop) / density + scrollTop

    // A mouse or a stylus over the text: a hand over links, the hover text of a `[[…]]`.
    override fun onHoverEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_HOVER_MOVE || event.actionMasked == MotionEvent.ACTION_HOVER_ENTER) {
            val link = engine.linkAt(docX(event.x), docY(event.y))
            val tip = link?.takeIf { it.wiki }?.let { engine.wikiTooltip(it.target) }
            if (tooltipText?.toString() != tip) tooltipText = tip
        }
        return super.onHoverEvent(event)
    }

    override fun onResolvePointerIcon(event: MotionEvent, pointerIndex: Int): android.view.PointerIcon? {
        val overLink = engine.linkAt(docX(event.getX(pointerIndex)), docY(event.getY(pointerIndex))) != null
        val type = when {
            overLink -> android.view.PointerIcon.TYPE_HAND
            editable -> android.view.PointerIcon.TYPE_TEXT
            else -> return super.onResolvePointerIcon(event, pointerIndex)
        }
        return android.view.PointerIcon.getSystemIcon(context, type)
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        // An editor scrolls itself; a reader in a list leaves vertical moves to the list.
        if (event.actionMasked == MotionEvent.ACTION_DOWN && !fits) parent?.requestDisallowInterceptTouchEvent(true)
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
        return Triple(r.left * density + paddingLeft, (r.bottom - scrollTop) * density + paddingTop, (r.top - scrollTop) * density + paddingTop)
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
                parent?.requestDisallowInterceptTouchEvent(true)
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
                val at = engine.indexAt(docX(px), docY(py))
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
        onTagClick?.let { click ->
            engine.tagAt(x, y)?.let {
                click(it)
                return
            }
        }
        val folds = engine.foldRevision
        engine.pointer(true, x, y)
        if (engine.foldRevision != folds) {
            // A fold arrow (or the ⋯ of a folded heading): the section folded or opened, the
            // caret and the keyboard stay as they were.
            relayout(force = true)
            afterChange(scroll = false)
            return
        }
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
                    (r.left * density).toInt() + paddingLeft, ((r.top - scrollTop) * density).toInt() + paddingTop,
                    (r.right * density).toInt() + paddingLeft, ((r.bottom - scrollTop) * density).toInt() + paddingTop,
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

    // ---------------------------------------------------------------------------------------
    // Find and replace (the highlights are the engine's)
    // ---------------------------------------------------------------------------------------

    /**
     * Highlights every match of [query] and selects the first from the caret on (scrolled into
     * view); returns how many. An empty query ends the search. Searches the text as shown (also
     * across formatting, not in hidden markers or link addresses); [inSource] the Markdown source.
     */
    fun find(query: String, caseSensitive: Boolean = false, inSource: Boolean = false): Int {
        val n = engine.find(query, caseSensitive, inSource)
        afterChange()
        return n
    }

    /** Selects the next (or previous) match, wrapping around. */
    fun findNext(backwards: Boolean = false): Boolean {
        val ok = engine.findNext(backwards)
        afterChange()
        return ok
    }

    /** The number of matches and the index of the selected one (null: none selected). */
    val findStatus: Pair<Int, Int?> get() = engine.findStatus

    /** Replaces the selected match (then selects the next) or every match; one undo step each; returns how many. */
    fun replaceFound(with: String, all: Boolean = false): Int {
        val n = engine.replaceFound(with, all)
        afterChange()
        return n
    }

    /** Ends the search (no more highlights). */
    fun endFind() {
        engine.findClear()
        invalidate()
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
        onFindRequest?.let { request ->
            val action = when {
                event.isCtrlPressed && keyCode == KeyEvent.KEYCODE_F -> MdFindAction.SHOW
                event.isCtrlPressed && keyCode == KeyEvent.KEYCODE_G -> if (shift) MdFindAction.PREVIOUS else MdFindAction.NEXT
                keyCode == KeyEvent.KEYCODE_F3 -> if (shift) MdFindAction.PREVIOUS else MdFindAction.NEXT
                event.isCtrlPressed && keyCode == KeyEvent.KEYCODE_E -> MdFindAction.USE_SELECTION
                else -> null
            }
            if (action != null) {
                request(action)
                return true
            }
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
        val textChanged = rev != lastRevision
        if (rev != lastRevision) {
            lastRevision = rev
            // Typing hides the handles (as in Android's text fields).
            if (dragging < 0) handles = Handles.NONE
            if (serveImages()) engine.layout(laidWidth)
            onTextChange?.invoke(engine.source)
        }
        val fr = engine.foldRevision
        if (fr != lastFoldRevision) {
            lastFoldRevision = fr
            onFoldChange?.invoke(engine.folds)
        }
        val sel = engine.selection.toList()
        if (sel != lastSelection || textChanged) announceChange(textChanged)
        if (sel != lastSelection) {
            lastSelection = sel
            onSelectionChange?.invoke()
        }
        if (batchDepth == 0) updateIme()
        syncBlockViews()
        invalidate()
    }

    private fun updateIme() {
        val s = engine.selection
        val m = engine.markedRange
        imm()?.updateSelection(this, s[0], s[0] + s[1], m?.get(0) ?: -1, m?.let { it[0] + it[1] } ?: -1)
    }

    // ---------------------------------------------------------------------------------------
    // Screen readers (TalkBack)
    // ---------------------------------------------------------------------------------------

    /**
     * What a screen reader reads: an editor its Markdown as written (the caret's positions are
     * the source's), a reader the text shown, without markers ([MdEngine.readableText]).
     */
    val accessibleText: String get() = if (editable) engine.source else engine.readableText

    /** A reader's position in [accessibleText] while the screen reader moves through it. */
    private var readPosition = 0

    private fun a11yOn(): Boolean = context.getSystemService(AccessibilityManager::class.java)?.isEnabled == true

    override fun getAccessibilityClassName(): CharSequence = if (editable) "android.widget.EditText" else "android.widget.TextView"

    override fun onInitializeAccessibilityNodeInfo(info: AccessibilityNodeInfo) {
        super.onInitializeAccessibilityNodeInfo(info)
        info.text = accessibleText
        info.isMultiLine = true
        info.isFocusable = true
        info.movementGranularities = AccessibilityNodeInfo.MOVEMENT_GRANULARITY_CHARACTER or
            AccessibilityNodeInfo.MOVEMENT_GRANULARITY_WORD or
            AccessibilityNodeInfo.MOVEMENT_GRANULARITY_LINE or
            AccessibilityNodeInfo.MOVEMENT_GRANULARITY_PARAGRAPH
        info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_NEXT_AT_MOVEMENT_GRANULARITY)
        info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_PREVIOUS_AT_MOVEMENT_GRANULARITY)
        info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_SELECTION)
        info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_COPY)
        if (editable) {
            info.isEditable = true
            info.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE
            val s = engine.selection
            info.setTextSelection(s[0], s[0] + s[1])
            info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_PASTE)
            info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_CUT)
            info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_TEXT)
        } else {
            info.setTextSelection(readPosition, readPosition)
        }
        if (!fits && maxScroll() > 0f) {
            info.isScrollable = true
            if (scrollTop > 0f) info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_BACKWARD)
            if (scrollTop < maxScroll()) info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_FORWARD)
        }
    }

    override fun performAccessibilityAction(action: Int, arguments: Bundle?): Boolean {
        when (action) {
            AccessibilityNodeInfo.ACTION_NEXT_AT_MOVEMENT_GRANULARITY, AccessibilityNodeInfo.ACTION_PREVIOUS_AT_MOVEMENT_GRANULARITY -> {
                val g = arguments?.getInt(AccessibilityNodeInfo.ACTION_ARGUMENT_MOVEMENT_GRANULARITY_INT) ?: return false
                val extend = arguments.getBoolean(AccessibilityNodeInfo.ACTION_ARGUMENT_EXTEND_SELECTION_BOOLEAN)
                return traverse(g, action == AccessibilityNodeInfo.ACTION_NEXT_AT_MOVEMENT_GRANULARITY, extend)
            }
            AccessibilityNodeInfo.ACTION_SET_SELECTION -> {
                val n = accessibleText.length
                val a = (arguments?.getInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, 0) ?: 0).coerceIn(0, n)
                val b = (arguments?.getInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, a) ?: a).coerceIn(0, n)
                if (editable) {
                    engine.select(minOf(a, b), kotlin.math.abs(b - a))
                    afterChange()
                } else {
                    readPosition = b
                }
                return true
            }
            AccessibilityNodeInfo.ACTION_COPY -> return contextAction(android.R.id.copy)
            AccessibilityNodeInfo.ACTION_CUT -> return contextAction(android.R.id.cut)
            AccessibilityNodeInfo.ACTION_PASTE -> return contextAction(android.R.id.paste)
            AccessibilityNodeInfo.ACTION_SET_TEXT -> {
                if (!editable) return false
                engine.command(MdCommand.SELECT_ALL)
                engine.insertText(arguments?.getCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE)?.toString().orEmpty())
                afterChange()
                return true
            }
            AccessibilityNodeInfo.ACTION_SCROLL_FORWARD -> {
                scrollToY(scrollTop + viewHeight * 0.8f)
                return true
            }
            AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD -> {
                scrollToY(scrollTop - viewHeight * 0.8f)
                return true
            }
        }
        return super.performAccessibilityAction(action, arguments)
    }

    /** The screen reader moves by a character, word, line or paragraph: the caret (or the reader's position) moves there and the text passed is announced. */
    private fun traverse(granularity: Int, forward: Boolean, extend: Boolean): Boolean {
        val text = accessibleText
        if (text.isEmpty()) return false
        val s = engine.selection
        val from = if (editable) (if (forward) s[0] + s[1] else s[0]) else readPosition.coerceIn(0, text.length)
        val it: java.text.BreakIterator? = when (granularity) {
            AccessibilityNodeInfo.MOVEMENT_GRANULARITY_CHARACTER -> java.text.BreakIterator.getCharacterInstance()
            AccessibilityNodeInfo.MOVEMENT_GRANULARITY_WORD -> java.text.BreakIterator.getWordInstance()
            else -> null
        }
        val to: Int = if (it != null) {
            it.setText(text)
            var p = from
            // A word move skips the spaces and punctuation between words.
            do {
                p = if (forward) it.following(p.coerceAtMost(text.length - 1).coerceAtLeast(0)).let { q -> if (q == java.text.BreakIterator.DONE) text.length else q }
                else it.preceding(p.coerceAtLeast(1)).let { q -> if (q == java.text.BreakIterator.DONE) 0 else q }
                val seg = if (forward) text.substring(from, p) else text.substring(p, from)
            } while (granularity == AccessibilityNodeInfo.MOVEMENT_GRANULARITY_WORD && seg.isNotEmpty() && seg.none { c -> c.isLetterOrDigit() } && p in 1 until text.length)
            p
        } else if (forward) {
            // Lines and paragraphs: to the end of this line (this text's paragraphs are lines).
            val nl = text.indexOf('\n', from + if (from < text.length && text[from] == '\n') 1 else 0)
            if (nl < 0) text.length else nl
        } else {
            val nl = text.lastIndexOf('\n', (from - 2).coerceAtLeast(0))
            if (from <= 1 || nl < 0) 0 else nl + 1
        }
        if (to == from) return false
        if (editable) {
            val anchor = if (extend) (if (s[0] + s[1] == from) s[0] else s[0] + s[1]) else to
            engine.select(minOf(anchor, to), kotlin.math.abs(to - anchor))
            afterChange()
        } else {
            readPosition = to
        }
        val ev = AccessibilityEvent(AccessibilityEvent.TYPE_VIEW_TEXT_TRAVERSED_AT_MOVEMENT_GRANULARITY)
        onInitializeAccessibilityEvent(ev)
        ev.text.add(text)
        ev.fromIndex = minOf(from, to)
        ev.toIndex = maxOf(from, to)
        ev.action = if (forward) AccessibilityNodeInfo.ACTION_NEXT_AT_MOVEMENT_GRANULARITY else AccessibilityNodeInfo.ACTION_PREVIOUS_AT_MOVEMENT_GRANULARITY
        ev.movementGranularity = granularity
        if (a11yOn()) parent?.requestSendAccessibilityEvent(this, ev)
        return true
    }

    /** Tells a screen reader about a change of the text or the selection (only while one is on). */
    private fun announceChange(textChanged: Boolean) {
        if (!a11yOn() || !editable) return
        val text = engine.source
        if (textChanged) {
            val ev = AccessibilityEvent(AccessibilityEvent.TYPE_VIEW_TEXT_CHANGED)
            onInitializeAccessibilityEvent(ev)
            val old = lastAnnounced
            var a = 0
            while (a < old.length && a < text.length && old[a] == text[a]) a++
            var b = 0
            while (b < old.length - a && b < text.length - a && old[old.length - 1 - b] == text[text.length - 1 - b]) b++
            ev.fromIndex = a
            ev.removedCount = old.length - a - b
            ev.addedCount = text.length - a - b
            ev.beforeText = old
            ev.text.add(text)
            parent?.requestSendAccessibilityEvent(this, ev)
        }
        val s = engine.selection
        val ev = AccessibilityEvent(AccessibilityEvent.TYPE_VIEW_TEXT_SELECTION_CHANGED)
        onInitializeAccessibilityEvent(ev)
        ev.fromIndex = s[0]
        ev.toIndex = s[0] + s[1]
        ev.itemCount = text.length
        ev.text.add(text)
        parent?.requestSendAccessibilityEvent(this, ev)
        lastAnnounced = text
    }

    private var lastAnnounced = ""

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
