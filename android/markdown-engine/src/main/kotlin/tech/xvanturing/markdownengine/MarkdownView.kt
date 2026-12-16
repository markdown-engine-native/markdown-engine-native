package tech.xvanturing.markdownengine

import android.app.Activity
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.ContextWrapper
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.drawable.Animatable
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
import android.os.PersistableBundle
import android.text.Html
import android.view.ContentInfo
import android.view.DragEvent
import android.webkit.MimeTypeMap
import android.widget.PopupMenu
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
    private val drawables = HashMap<Int, Drawable>()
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
            if (v) spell.schedule() else spell.close()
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
    /** Shows only the first lines (0: all), the last ending in "…" when more follows ([MdEngine.setMaxLines]); the height stops there. */
    var maxLines: Int = 0
        set(v) {
            field = v
            engine.setMaxLines(v)
            relayout(force = true)
        }

    /**
     * Tables too wide for the view as cards, one per row, while the caret is not in them
     * ([MdEngine.setTableCards]): by default on narrow views (a phone held upright); a tablet or a
     * phone turned sideways keeps tables that scroll sideways.
     */
    var tableCards: Int = MdEngine.CARDS_NARROW
        set(v) {
            field = v
            engine.setTableCards(v)
            relayout(force = true)
        }

    /** Lines were left out ([maxLines]). */
    val truncated: Boolean get() = engine.truncated

    /**
     * The source position (UTF-16) of the character under view pixel ([x], [y]), or null when the
     * point is not on a character (between lines, past a line's end, in the margin). E.g. a tap on
     * a blank's number in a passage: the parent's click handler asks this (with [selectable] off).
     */
    fun positionAt(x: Float, y: Float): Int? {
        val px = (x - paddingLeft) / density
        val py = (y - paddingTop) / density + scrollTop
        val i = engine.indexAt(px, py)
        val n = engine.source.length
        for (at in intArrayOf(i, i - 1)) {
            if (at < 0 || at >= n) continue
            val len = if (Character.isHighSurrogate(engine.source[at]) && at + 1 < n) 2 else 1
            if (engine.rangeRects(at, len).any { it.contains(px, py) }) return at
        }
        return null
    }

    /** Backgrounds under the text: source ranges (UTF-16) and ARGB colours, replacing the previous ones ([MdEngine.setHighlights]). */
    fun setHighlights(ranges: List<Pair<IntRange, Int>>) {
        engine.setHighlights(ranges)
        invalidate()
    }

    /**
     * Off: the view handles no touch at all (no word selection, no handles, no link taps, no
     * sideways scrolling of wide tables): taps and long presses go to the parent (its onClick),
     * e.g. an exercise's option chosen by tapping its text. A selection there is cleared.
     */
    var selectable = true
        set(v) {
            field = v
            if (!v) {
                actionMode?.finish()
                val s = engine.selection
                if (s[1] > 0) engine.select(s[0], 0)
                handles = Handles.NONE
                invalidate()
            }
        }

    /**
     * More items for the menu over a selection, after the view's own (copy, select all…): worked
     * out each time the menu opens, for the selected source range (UTF-16 [start], [end]). A tap
     * on one closes the menu, then runs it.
     */
    var selectionMenuItems: ((start: Int, end: Int) -> List<Pair<String, () -> Unit>>)? = null

    /** Loads the picture for an image source (relative paths are the host's to resolve), or null. */
    var images: ((String) -> Bitmap?)? = null

    /**
     * Loads a picture as a drawable, tried before [images]: an animated GIF / WebP from
     * `ImageDecoder.decodeDrawable` plays while it is on screen (not when the system turned
     * animations off). Its intrinsic size is the picture's size.
     */
    var imageDrawable: ((String) -> Drawable?)? = null

    /**
     * Asks [imageDrawable] / [images] again for these image sources (null: every picture of the
     * document), e.g. once a picture fetched in the background is ready. Until then a source
     * answered with null shows as a placeholder with its alternative text. The callbacks run on
     * the main thread while laying out: decode large pictures in the background, answer null,
     * then call this.
     */
    fun reloadImages(sources: Collection<String>? = null) {
        val list = sources ?: generateSequence(0) { it + 1 }.map { engine.imageSource(it) }.takeWhile { it != null }.filterNotNull().toList()
        var any = false
        for (src in list.toSet()) {
            val id = engine.reloadImage(src) ?: continue
            bitmaps.remove(id)
            drawables.remove(id)?.let { d ->
                (d as? Animatable)?.stop()
                if (d.callback === this) d.callback = null
            }
            any = true
        }
        if (any) relayout(force = true)
    }

    /** A picture was tapped (in an editor: double-tapped): return true when handled; otherwise it opens in [MdImageViewer]. */
    var onImageClick: ((MdImageClick) -> Boolean)? = null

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
     * Says what an ordinary link is: asked for the address of every `[text](address)` and
     * `<address>` as written (bare web addresses are not asked about). Return null for an ordinary
     * link; [MdLinkInfo] can grey it out, give a hover text and an icon before its text. Call
     * [reloadLinks] when the answers change.
     */
    var resolveLink: ((String) -> MdLinkInfo?)? = null
        set(v) {
            field = v
            engine.setLinkInfoEnabled(v != null)
            linkIcons.reset()
            relayout(force = true)
        }
    private val linkIcons = MdLinkIcons()

    /** Asks [resolveLink] again about every link (the host's state changed: an exercise was done). */
    fun reloadLinks() {
        engine.linkInfoReset()
        linkIcons.reset()
        relayout(force = true)
    }

    /**
     * While editing, a link's `(address "title")` is drawn as one link icon (the text and its
     * brackets still show): the caret steps over it, Backspace right after it first selects it,
     * a tap calls [onLinkUrlClick]. Copy, cut, find and undo work on the text as written. Off by default.
     */
    var collapseLinkUrls = false
        set(v) {
            if (field == v) return
            field = v
            engine.setCollapseLinkUrls(v)
            relayout(force = true)
            afterChange(scroll = false)
        }

    /**
     * A link's address icon was tapped ([collapseLinkUrls]); the caret is already after the icon.
     * Return true when handled (a popup to edit the address, written back with
     * `replace(click.urlStart, click.urlLength, address)`); false places the caret as a tap does.
     */
    var onLinkUrlClick: ((MdLinkUrlClick) -> Boolean)? = null

    /**
     * Hidden content for studying: `||answer||` shows as a small eye, a `> [!hide] title` callout as
     * its title line with an eye (its content folded away); a tap on the eye shows it, the eye of
     * shown content hides it again. Only the view changes, not the text: a note opens with everything
     * hidden. Off by default; off, `||…||` is text and `[!hide]` an ordinary callout.
     */
    var hideContent = false
        set(v) {
            if (field == v) return
            field = v
            engine.setHide(v)
            relayout(force = true)
            afterChange(scroll = false)
        }

    /** Shows (true) or hides (false) all hidden content ([hideContent]), forgetting the eyes tapped. */
    fun showAllHidden(shown: Boolean) {
        engine.setHideAll(shown)
        relayout(force = true)
        afterChange(scroll = false)
    }

    /**
     * While editing, a formula with more than [longMathLength] characters of TeX stays drawn when the
     * caret goes to it, instead of opening into its source (which in a table cell wraps over lines and
     * pushes the table apart). The caret steps over it; ← / → arriving at it selects it, Backspace after
     * it / Delete before it selects it (the next press deletes it). A tap on it, or Enter while it is
     * selected, calls [onMathClick]. A find going into it shows its source. Off by default.
     */
    var collapseLongMath = false
        set(v) {
            if (field == v) return
            field = v
            engine.setCollapseLongMath(v, longMathLength)
            relayout(force = true)
            afterChange(scroll = false)
        }

    /** More characters of TeX (without the `$`) than this make a formula long; 40 by default, 0 = every formula. */
    var longMathLength = 40
        set(v) {
            if (field == v) return
            field = v
            engine.setCollapseLongMath(collapseLongMath, v)
            relayout(force = true)
            afterChange(scroll = false)
        }

    /**
     * A collapsed formula was tapped, or Enter pressed while it is selected ([collapseLongMath]).
     * Return true when handled (a popup to edit the TeX, written back with [replaceMath]); false: a tap
     * places the caret as usual.
     */
    var onMathClick: ((MdMathClick) -> Boolean)? = null

    /** Writes new TeX into the formula [click] came from (one undo step; the caret goes after it). */
    fun replaceMath(click: MdMathClick, tex: String): Boolean {
        if (!editable || !engine.replaceMath(click.start, tex)) return false
        relayout(force = true)
        afterChange()
        return true
    }

    private fun mathClick(m: MdMath): MdMathClick {
        val px = android.graphics.RectF(
            m.rect.left * density + paddingLeft, (m.rect.top - scrollTop) * density + paddingTop,
            m.rect.right * density + paddingLeft, (m.rect.bottom - scrollTop) * density + paddingTop,
        )
        return MdMathClick(m.tex, m.start, m.length, m.texStart, m.texLength, m.block, px)
    }

    /** Enter on a selected collapsed formula: the host edits it. True when it did. */
    internal fun enterOnMath(): Boolean {
        val click = onMathClick ?: return false
        val m = engine.selectedMath() ?: return false
        return click(mathClick(m))
    }

    /** Replaces UTF-16 range [start, start + length) with [text] as one undo step (the caret goes after it; [onTextChange] is called). */
    fun replace(start: Int, length: Int, text: String) {
        if (!editable) return
        engine.replace(start, length, text)
        relayout(force = true)
        afterChange()
    }

    /** The user collapsed / expanded the properties panel (keep it; set [propertiesCollapsed] on other documents). */
    var onPropertiesCollapsedChange: ((Boolean) -> Unit)? = null
    private var lastPropertiesCollapsed = false

    /** The properties panel (YAML front matter) shows only its header. */
    var propertiesCollapsed: Boolean
        get() = engine.propertiesCollapsed
        set(v) {
            engine.propertiesCollapsed = v
            lastPropertiesCollapsed = v
            relayout(force = true)
        }

    /** On editable documents without front matter: an empty properties bar with an add button. */
    var showsEmptyPropertiesBar = false
        set(v) {
            field = v
            engine.setShowsEmptyPropertiesBar(v)
            relayout(force = true)
        }

    /**
     * An image was pasted, dropped or sent by the keyboard (a screenshot, a picture from the
     * gallery or a browser): store it where the document can reach it and return the path or
     * address to write (`![](…)`), or null to leave it out. Without it (and [onPasteImageMarkdown])
     * images are not taken.
     */
    var onPasteImage: ((MdPastedImage) -> String?)? = null
        set(v) {
            field = v
            imm()?.restartInput(this)
        }

    /** Like [onPasteImage], but what it returns is inserted as written (`![[name.png]]`, a sized image …). Used instead of [onPasteImage] when both are set. */
    var onPasteImageMarkdown: ((MdPastedImage) -> String?)? = null
        set(v) {
            field = v
            imm()?.restartInput(this)
        }

    /** Underline misspelled words with the system's spell checker; a tap on one offers its suggestions (editors only). */
    var spellCheck = true
        set(v) {
            field = v
            if (v) spell.schedule() else spell.close()
            invalidate()
        }
    internal val spell = MdSpellChecker(this)
    private val popupAnchor = View(context).apply { importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO }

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
        engine.setTableCards(MdEngine.CARDS_NARROW)
        painter.image = { bitmaps[it] }
        painter.drawable = { drawables[it] }
        painter.icon = { id, r, c -> linkIcons.draw(id, r, c) }
        engine.setPropertiesLabel(context.getString(R.string.md_properties))
        lastPropertiesCollapsed = engine.propertiesCollapsed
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
        spell.close()
        removeBlockViews()
        clearDrawables()
        painter.clear()
        engine.close()
    }

    /** Replaces the document (not an edit: the history is cleared; [onTextChange] is not called). */
    fun setText(text: String) {
        engine.setText(text)
        spell.reset()
        spellingMenu?.dismiss()
        lastAnnounced = text
        readPosition = 0
        lastRevision = engine.revision
        lastSelection = engine.selection.toList()
        scrollTop = 0f
        // The pictures are dropped: the engine asks for them again (a list row reused for another reply).
        engine.resetImages()
        bitmaps.clear()
        clearDrawables()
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
        if (spellChecking) spell.schedule()
    }

    private val spellChecking: Boolean get() = spellCheck && editable

    /** Prose ranges around the visible part (spell checking). */
    internal fun visibleProse(): List<Pair<Int, Int>> = engine.proseRanges(scrollTop - 300f, scrollTop + viewHeight + 300f)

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
        if (linkIcons.serve(engine, resolveLink)) any = true
        while (true) {
            val (id, target) = engine.nextEmbedRequest() ?: break
            engine.setEmbed(id, resolveEmbed?.invoke(target))
            any = true
        }
        while (true) {
            val (id, src) = engine.nextImageRequest() ?: break
            val d = imageDrawable?.invoke(src)?.takeIf { it.intrinsicWidth > 0 && it.intrinsicHeight > 0 }
            if (d != null) {
                drawables[id] = d
                d.callback = this
                if (isAttachedToWindow && android.animation.ValueAnimator.areAnimatorsEnabled()) (d as? Animatable)?.start()
                engine.setImageSize(id, d.intrinsicWidth.toFloat(), d.intrinsicHeight.toFloat())
                any = true
                continue
            }
            val bmp = images?.invoke(src)
            if (bmp != null) bitmaps[id] = bmp
            engine.setImageSize(id, bmp?.width?.toFloat() ?: 0f, bmp?.height?.toFloat() ?: 0f)
            any = true
        }
        return any
    }

    private fun clearDrawables() {
        for (d in drawables.values) {
            (d as? Animatable)?.stop()
            if (d.callback === this) d.callback = null
        }
        drawables.clear()
    }

    /** An animated picture's next frame: drawn again when it is on screen. */
    override fun invalidateDrawable(drawable: Drawable) {
        val id = drawables.entries.firstOrNull { it.value === drawable }?.key ?: return super.invalidateDrawable(drawable)
        if (id in painter.drawnImages) postInvalidateOnAnimation()
    }

    override fun verifyDrawable(who: Drawable): Boolean = drawables.containsValue(who) || super.verifyDrawable(who)

    /** Whether picture [id]'s animation is playing (tests). */
    fun isImageAnimating(id: Int): Boolean = (drawables[id] as? Animatable)?.isRunning == true

    /** Picture [id] tapped: the host's [onImageClick], else the built-in viewer. */
    private fun openImage(id: Int, r: android.graphics.RectF) {
        val px = android.graphics.RectF(
            r.left * density + paddingLeft, (r.top - scrollTop) * density + paddingTop,
            r.right * density + paddingLeft, (r.bottom - scrollTop) * density + paddingTop,
        )
        if (onImageClick?.invoke(MdImageClick(id, engine.imageSource(id).orEmpty(), px)) == true) return
        MdImageViewer.show(context, bitmaps[id], drawables[id])
    }

    override fun onDraw(canvas: Canvas) {
        if (drawsBackground) canvas.drawColor(engine.background)
        canvas.save()
        canvas.translate(paddingLeft.toFloat(), paddingTop.toFloat())
        canvas.scale(density, density)
        canvas.translate(0f, -scrollTop)
        painter.draw(engine.paint(scrollTop, scrollTop + viewHeight), canvas)
        if (spellChecking) spell.draw(canvas, scrollTop, scrollTop + viewHeight)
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
        if (spellChecking) spell.schedule()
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
            if (spellChecking) spell.schedule()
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
            // The picture under the first tap (which put the caret there and moved the picture
            // down under its source).
            (tapImage ?: engine.imageAt(docX(e.x), docY(e.y)))?.let { (id, r) ->
                tapImage = null
                openImage(id, r)
                return true
            }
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
            val (x, y) = docX(event.x) to docY(event.y)
            val link = engine.linkAt(x, y)
            val tip = engine.linkUrlAt(x, y)?.let { u -> engine.substring(u.urlStart, u.urlLength).let { Uri.decode(it) } }
                ?: link?.let { if (it.wiki) engine.wikiTooltip(it.target) else engine.linkInfoTooltip(it.target) }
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
        // Not selectable: every touch goes to the parent (an exercise's option is tapped as a whole).
        if (!selectable) return false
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
                // Markers are revealed when the handle is let go (nothing moves under the finger).
                engine.holdReveal(true)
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
                engine.holdReveal(false)
                relayout(force = true)
                afterChange(scroll = false)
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

    /** The picture under the last tap (a double tap opens it). */
    private var tapImage: Pair<Int, android.graphics.RectF>? = null

    /** A tap at document point (x, y): opens a link, or puts the caret there. */
    fun tap(x: Float, y: Float) {
        actionMode?.finish()
        tapImage = engine.imageAt(x, y)
        // A link's address icon (while editing): the host edits the address; the caret goes after
        // the icon, so the link stays open and the icon where it was.
        val urlClick = onLinkUrlClick
        if (editable && urlClick != null) {
            engine.linkUrlAt(x, y)?.let { u ->
                engine.select(u.start + u.length)
                relayout(force = true)
                afterChange(scroll = false)
                val now = engine.linkUrlAt(x, y) ?: u
                val px = android.graphics.RectF(
                    now.rect.left * density + paddingLeft, (now.rect.top - scrollTop) * density + paddingTop,
                    now.rect.right * density + paddingLeft, (now.rect.bottom - scrollTop) * density + paddingTop,
                )
                val click = MdLinkUrlClick(now.start, now.length, now.urlStart, now.urlLength, engine.substring(now.urlStart, now.urlLength), px)
                if (urlClick(click)) return
            }
        }
        // A collapsed long formula: the host edits it (the caret goes after it).
        val mathClick = onMathClick
        if (editable && mathClick != null) {
            engine.mathAt(x, y)?.let { m ->
                engine.select(m.start + m.length)
                relayout(force = true)
                afterChange(scroll = false)
                if (mathClick(mathClick(engine.mathAt(x, y) ?: m))) return
            }
        }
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
        // A reader: a tap on a picture opens it (an editor puts the caret there; a double tap opens it).
        if (!editable) {
            engine.imageAt(x, y)?.let { (id, r) ->
                openImage(id, r)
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
        // A tap on a misspelled word: its suggestions.
        if (spellChecking) spell.at(engine.selection[0])?.let { showSpellingSuggestions(it) }
    }

    /** The spelling suggestions menu now shown under a misspelled word (null when none), e.g. to dismiss it. */
    var spellingMenu: PopupMenu? = null
        private set

    /** The words now underlined as misspelled (empty without a spell checker, or with [spellCheck] off). */
    val misspelledWords: List<IntRange> get() = if (spellChecking) spell.found.map { it.start until it.start + it.length } else emptyList()

    /** The checker's suggestions for a misspelled word, then Ignore and Add to dictionary, in a menu under the word. */
    internal fun showSpellingSuggestions(m: MdSpellChecker.Misspelling) {
        val r = engine.firstRect(m.start, m.length) ?: return
        val left = (r.left * density).toInt() + paddingLeft
        val top = ((r.top - scrollTop) * density).toInt() + paddingTop
        // A child only while the menu is shown: where the menu hangs from.
        if (popupAnchor.parent == null) addViewInLayout(popupAnchor, -1, LayoutParams(1, 1), true)
        popupAnchor.layout(left, top, left + max(1, (r.width() * density).toInt()), top + max(1, (r.height() * density).toInt()))
        val word = engine.substring(m.start, m.length)
        val add = Intent(USER_DICTIONARY_INSERT).putExtra("word", word).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        val canAdd = add.resolveActivity(context.packageManager) != null
        spellingMenu?.dismiss()
        spellingMenu = PopupMenu(context, popupAnchor).apply {
            if (m.suggestions.isEmpty()) menu.add(0, -1, 0, R.string.md_spell_no_suggestions).isEnabled = false
            m.suggestions.forEachIndexed { i, g -> menu.add(0, i, i, g) }
            menu.add(0, SPELL_IGNORE, 100, R.string.md_spell_ignore)
            if (canAdd) menu.add(0, SPELL_ADD, 101, R.string.md_spell_add)
            setOnMenuItemClickListener { item ->
                when (val id = item.itemId) {
                    SPELL_IGNORE -> spell.ignore(word)
                    SPELL_ADD -> {
                        runCatching { context.startActivity(add) }
                        spell.ignore(word)
                    }
                    else -> m.suggestions.getOrNull(id)?.let { replaceWord(m, it) }
                }
                true
            }
            setOnDismissListener {
                if (spellingMenu === it) {
                    spellingMenu = null
                    removeViewInLayout(popupAnchor)
                }
            }
            show()
        }
    }

    /** Replaces a misspelled word by a suggestion (one undo step). */
    internal fun replaceWord(m: MdSpellChecker.Misspelling, with: String) {
        if (!editable) return
        engine.select(m.start, m.length)
        engine.insertText(with)
        afterChange()
    }

    private fun selectWord(x: Float, y: Float) {
        engine.pointer(true, x, y, clicks = 2)
        if (editable) requestFocus()
        afterChange(scroll = false)
        if (engine.selection[1] > 0) {
            showHandles(Handles.SELECTION)
            startSelectionMenu()
        } else if (engine.asideSelection != null) {
            // A word in an embedded note or an HTML block: copied from the menu (no handles there).
            showHandles(Handles.NONE)
            startSelectionMenu()
        } else if (editable) {
            // No word there (an empty line): the caret, and a menu to paste.
            showHandles(Handles.CARET)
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

    private var hostItems: List<Pair<String, () -> Unit>> = emptyList()

    private fun startSelectionMenu() {
        actionMode?.finish()
        actionMode = startActionMode(object : ActionMode.Callback2() {
            override fun onCreateActionMode(mode: ActionMode, menu: Menu): Boolean {
                val selected = engine.selection[1] > 0
                val aside = !selected && engine.asideSelection != null
                val clip = context.getSystemService(ClipboardManager::class.java)
                if (editable && selected) menu.add(0, android.R.id.cut, 0, android.R.string.cut)
                if (selected || aside) menu.add(0, android.R.id.copy, 1, android.R.string.copy)
                if (editable && clip?.hasPrimaryClip() == true) {
                    menu.add(0, android.R.id.paste, 2, android.R.string.paste)
                    // Formatted text (a web page): also as plain text.
                    if (clip.primaryClipDescription?.hasMimeType(ClipDescription.MIMETYPE_TEXT_HTML) == true) {
                        menu.add(0, android.R.id.pasteAsPlainText, 3, android.R.string.paste_as_plain_text)
                    }
                }
                menu.add(0, android.R.id.selectAll, 4, android.R.string.selectAll)
                // Hidden text ([hideContent] on): hide the selection, or unhide the hidden text at it.
                when (if (editable) engine.spoilerAction else 0) {
                    MdEngine.SPOILER_HIDE -> menu.add(0, SPOILER_ITEM, 5, R.string.md_hide)
                    MdEngine.SPOILER_UNHIDE -> menu.add(0, SPOILER_ITEM, 5, R.string.md_unhide)
                }
                hostItems = if (selected) engine.selection.let { sel -> selectionMenuItems?.invoke(sel[0], sel[0] + sel[1]) }.orEmpty() else emptyList()
                hostItems.forEachIndexed { k, (title, _) -> menu.add(0, HOST_ITEM + k, 10 + k, title) }
                return true
            }

            override fun onPrepareActionMode(mode: ActionMode, menu: Menu) = false

            override fun onActionItemClicked(mode: ActionMode, item: MenuItem): Boolean {
                val k = item.itemId - HOST_ITEM
                if (k in hostItems.indices) {
                    val run = hostItems[k].second
                    mode.finish()
                    run()
                    return true
                }
                contextAction(item.itemId)
                if (item.itemId != android.R.id.selectAll) mode.finish()
                return true
            }

            override fun onDestroyActionMode(mode: ActionMode) {
                actionMode = null
            }

            override fun onGetContentRect(mode: ActionMode, view: View, outRect: Rect) {
                val s = engine.selection
                val r = (if (s[1] > 0) engine.firstRect(s[0], s[1]) else engine.asideSelection ?: engine.caretRect) ?: return
                outRect.set(
                    (r.left * density).toInt() + paddingLeft, ((r.top - scrollTop) * density).toInt() + paddingTop,
                    (r.right * density).toInt() + paddingLeft, ((r.bottom - scrollTop) * density).toInt() + paddingTop,
                )
            }
        }, ActionMode.TYPE_FLOATING)
    }

    /**
     * Cut, copy, paste, paste as plain text or select all (`android.R.id.*`). Copying puts the
     * Markdown on the clipboard with an HTML version next to it (other apps paste a formatted
     * table); pasting goes through [performReceiveContent] (see [onReceiveContent]).
     */
    fun contextAction(id: Int): Boolean {
        val clip = context.getSystemService(ClipboardManager::class.java)
        when (id) {
            android.R.id.copy -> copyToClipboard(engine.selectedText)
            android.R.id.cut -> if (editable) {
                copyToClipboard(engine.selectedText)
                engine.insertText("")
            }
            android.R.id.paste, android.R.id.pasteAsPlainText -> {
                if (!editable) return false
                val c = clip?.primaryClip ?: return false
                val flags = if (id == android.R.id.pasteAsPlainText) ContentInfo.FLAG_CONVERT_TO_PLAIN_TEXT else 0
                return performReceiveContent(ContentInfo.Builder(c, ContentInfo.SOURCE_CLIPBOARD).setFlags(flags).build()) == null
            }
            android.R.id.selectAll -> engine.command(MdCommand.SELECT_ALL)
            SPOILER_ITEM -> if (!editable || !engine.toggleSpoiler()) return false
            else -> return false
        }
        afterChange()
        return true
    }

    private fun copyToClipboard(s: String) {
        if (s.isEmpty()) return
        val c = ClipData.newHtmlText("Markdown", s, MdEngine.html(s))
        // Pasting it back into these views takes the Markdown, not the HTML.
        c.description.extras = PersistableBundle().apply { putBoolean(MARKDOWN_FLAVOUR, true) }
        context.getSystemService(ClipboardManager::class.java)?.setPrimaryClip(c)
    }

    // ---------------------------------------------------------------------------------------
    // Content coming in: paste, drop, pictures from the keyboard
    // ---------------------------------------------------------------------------------------

    /** Images are taken when the host stores them ([onPasteImage]); a host listener ([setOnReceiveContentListener]) comes first. */
    override fun getReceiveContentMimeTypes(): Array<String>? =
        super.getReceiveContentMimeTypes() ?: if (editable && (onPasteImage != null || onPasteImageMarkdown != null)) IMAGE_TYPES else null

    /**
     * Inserts what was pasted, dropped or sent by the keyboard at the selection: what these views
     * copied as its Markdown; images through [onPasteImage]; HTML from other apps (a web page, a
     * word processor) converted to Markdown; otherwise the plain text. In a code block, formula,
     * the properties or a table cell, and when pasting as plain text, always the plain text.
     */
    override fun onReceiveContent(payload: ContentInfo): ContentInfo? {
        if (!editable) return payload
        val plain = payload.flags and ContentInfo.FLAG_CONVERT_TO_PLAIN_TEXT != 0
        val s = insertion(payload.clip, plain)
        if (s.isNullOrEmpty()) return payload
        engine.insertText(s)
        afterChange()
        return null
    }

    private fun insertion(clip: ClipData, plain: Boolean): String? {
        val ours = clip.description.extras?.getBoolean(MARKDOWN_FLAVOUR) == true
        val items = (0 until clip.itemCount).map { clip.getItemAt(it) }
        if (!plain && !ours && !engine.caretInCode) {
            pastedImages(clip, items)?.let { return it }
            items.firstNotNullOfOrNull { it.htmlText }?.let { html -> MdEngine.markdownFromHtml(html)?.let { return it } }
        }
        return items.mapNotNull { item ->
            when {
                item.text != null -> item.text.toString()
                item.htmlText != null -> Html.fromHtml(item.htmlText, Html.FROM_HTML_MODE_LEGACY).toString().trimEnd()
                // A picture nobody stores: left out (not its address).
                item.uri != null && imageType(item.uri, clip) != null -> null
                else -> item.coerceToText(context)?.toString()
            }
        }.filter { it.isNotEmpty() }.joinToString("\n").ifEmpty { null }
    }

    /** `![](…)` for the pictures in [clip], as the host stored them; null when there are none (or no [onPasteImage]). */
    private fun pastedImages(clip: ClipData, items: List<ClipData.Item>): String? {
        val wrapped = onPasteImage?.let { handler ->
            { img: MdPastedImage -> handler(img)?.let { p -> "![](${if (p.any { it in " ()" }) "<$p>" else p})" } }
        }
        val store = onPasteImageMarkdown ?: wrapped ?: return null
        // A picture next to text (some apps copy both): the text wins.
        if (items.any { !it.text.isNullOrEmpty() || !it.htmlText.isNullOrEmpty() }) return null
        val parts = items.mapNotNull { item ->
            val uri = item.uri ?: return@mapNotNull null
            val type = imageType(uri, clip) ?: return@mapNotNull null
            val ext = MimeTypeMap.getSingleton().getExtensionFromMimeType(type) ?: type.substringAfter('/')
            store(MdPastedImage(uri, type, ext))
        }
        return parts.joinToString("\n").ifEmpty { null }
    }

    private fun imageType(uri: Uri, clip: ClipData): String? {
        val t = runCatching { context.contentResolver.getType(uri) }.getOrNull()
            ?: (0 until clip.description.mimeTypeCount).map { clip.description.getMimeType(it) }.firstOrNull { it.startsWith("image/") }
        return t?.takeIf { it.startsWith("image/") }
    }

    /** Text, a web page's selection or pictures dragged in from another app: inserted where they are dropped. */
    override fun onDragEvent(event: DragEvent): Boolean {
        if (!editable) return false
        if (event.action == DragEvent.ACTION_DROP) {
            val clip = event.clipData ?: return false
            // Reading a picture another app offers needs its permission.
            activity()?.requestDragAndDropPermissions(event)
            engine.select(engine.indexAt(docX(event.x), docY(event.y)))
            requestFocus()
            if (performReceiveContent(ContentInfo.Builder(clip, ContentInfo.SOURCE_DRAG_AND_DROP).build()) != null) afterChange(scroll = false)
        }
        return true
    }

    private fun activity(): Activity? {
        var c: Context? = context
        while (c is ContextWrapper) {
            if (c is Activity) return c
            c = c.baseContext
        }
        return null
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
        // Pictures from the keyboard (stickers, GIFs, the clipboard) when the host stores images.
        outAttrs.contentMimeTypes = receiveContentMimeTypes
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
            if (edit == MdCommand.NEWLINE && enterOnMath()) return true
            runCommand(edit)
            return true
        }
        if (event.isCtrlPressed) {
            when (keyCode) {
                KeyEvent.KEYCODE_A -> return contextAction(android.R.id.selectAll)
                KeyEvent.KEYCODE_C -> return contextAction(android.R.id.copy)
                KeyEvent.KEYCODE_X -> return contextAction(android.R.id.cut)
                KeyEvent.KEYCODE_V -> return contextAction(if (shift) android.R.id.pasteAsPlainText else android.R.id.paste)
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
        val pc = engine.propertiesCollapsed
        if (pc != lastPropertiesCollapsed) {
            lastPropertiesCollapsed = pc
            onPropertiesCollapsedChange?.invoke(pc)
        }
        // As tall as the document: a panel collapsed, a line added …
        if (fits && pixels(engine.docHeight) + paddingTop + paddingBottom != height) requestLayout()
        val sel = engine.selection.toList()
        if (textChanged) spell.textChanged()
        if (spellChecking && (textChanged || sel != lastSelection)) spell.schedule()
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
        drawables.values.forEach { (it as? Animatable)?.stop() }
        spell.close()
        spellingMenu?.dismiss()
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        if (android.animation.ValueAnimator.areAnimatorsEnabled()) drawables.values.forEach { (it as? Animatable)?.start() }
        if (spellChecking) spell.schedule()
    }

    companion object {
        /** Body text size in dp (scaled by the system font size). */
        const val BASE_SIZE = 16f

        /** Menu item ids of [selectionMenuItems] (after the view's own). */
        private const val HOST_ITEM = 0x4D440000

        /** The selection menu's Hide / Unhide (hidden text, [hideContent]); also for [contextAction]. */
        const val SPOILER_ITEM = 0x4D43FF00

        /** Marks what these views copied (an extra of the clip's description): pasting it back takes the Markdown, not the HTML. */
        const val MARKDOWN_FLAVOUR = "tech.xvanturing.markdownengine.markdown"

        private val IMAGE_TYPES = arrayOf("image/*")
        private const val SPELL_IGNORE = 1000
        private const val SPELL_ADD = 1001
        // Settings' "add a word to the user dictionary" screen (what Android's text fields open).
        private const val USER_DICTIONARY_INSERT = "com.android.settings.USER_DICTIONARY_INSERT"

        fun isNight(context: Context): Boolean =
            context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES
    }
}
