package tech.xvanturing.markdownengine

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.drawable.Drawable

/**
 * Markdown laid out at a fixed width and drawn on any [Canvas], without a view: a note bubble on a
 * page, a card. Lay out once at a reference size; zooming only scales the canvas, so line breaks
 * and proportions stay the same.
 *
 * ```
 * val block = MdTextBlock(refWidth, REF_FS, maxLines = 6).apply { markdown = text }
 * val h = block.height                       // points, at the reference size
 * canvas.save(); canvas.translate(x, y); canvas.scale(s, s); canvas.clipRect(0f, 0f, refWidth, h)
 * block.draw(canvas); canvas.restore()
 * ```
 *
 * Coordinates are the block's points (0, 0 at its top left; no margins). Formulas are typeset
 * while laying out (nothing arrives later). Pictures: [imageDrawable] / [images] are asked while
 * laying out; answer null for one that is still loading (it shows as a placeholder), then call
 * [reloadImages]: [onChange] tells when the height or the drawing changed. Custom blocks
 * (` ```anim `) are not drawn: their places are in [engine]`.customFrames`. Call [close] when done
 * (otherwise the engine is freed once the block is no longer reachable).
 */
class MdTextBlock @JvmOverloads constructor(
    width: Float,
    baseSize: Float = 16f,
    maxLines: Int = 0,
    dark: Boolean = false,
) : AutoCloseable {
    /** The engine, for what this class does not cover. */
    val engine = MdEngine(dark, baseSize)
    private val painter = MdPainter(engine)
    private val bitmaps = HashMap<Int, Bitmap>()
    private val drawables = HashMap<Int, Drawable>()
    private var dirty = true

    /** Loads the picture for an image source, or null (missing, or still loading: see [reloadImages]). */
    var images: ((String) -> Bitmap?)? = null

    /** Loads a picture as a drawable, tried before [images] (drawn as it is: an animation does not play). */
    var imageDrawable: ((String) -> Drawable?)? = null

    /** What a `[[…]]` stands for (exists, text shown); without it every target looks like an ordinary link. */
    var resolveWiki: ((String) -> MdWikiInfo)? = null

    /** What an ordinary link is (as [MarkdownView.resolveLink]); [reloadLinks] asks again. */
    var resolveLink: ((String) -> MdLinkInfo?)? = null
        set(v) {
            field = v
            engine.setLinkInfoEnabled(v != null)
            linkIcons.reset()
            dirty = true
        }
    private val linkIcons = MdLinkIcons()

    /** The height or the drawing changed (after [reloadImages], [tap] on an eye, [showAllHidden]): read [height] again, size the bubble and redraw. */
    var onChange: (() -> Unit)? = null

    init {
        engine.setEditable(false, false)
        engine.setFoldArrows(false)
        engine.setPage(0f, 0f, 0f, 0f, 0f)
        engine.setMaxLines(maxLines)
        engine.setTableCards(MdEngine.CARDS_NARROW)
        painter.image = { bitmaps[it] }
        painter.drawable = { drawables[it] }
        painter.icon = { id, r, c -> linkIcons.draw(id, r, c) }
    }

    /** The text shown. */
    var markdown: String = ""
        set(v) {
            field = v
            engine.setText(v)
            engine.resetImages()
            clearPictures()
            dirty = true
        }

    /** The width laid out at, in points. */
    var width: Float = width
        set(v) {
            if (v != field) {
                field = v
                dirty = true
            }
        }

    /** Only the first lines (0: all), the last ending in "…" when more follows. */
    var maxLines: Int = maxLines
        set(v) {
            if (v != field) {
                field = v
                engine.setMaxLines(v)
                dirty = true
            }
        }

    /** Dark or light colours, and the body text size in points. */
    fun setTheme(dark: Boolean, baseSize: Float) {
        engine.setTheme(dark, baseSize)
        painter.clear()
        dirty = true
    }

    /** Lays out again at the next use: after changing the look through [engine] (theme colours, heading sizes…). */
    fun relayout() {
        painter.clear()
        dirty = true
    }

    /** The height at [width], in points (up to the last line shown when [maxLines] cut it). */
    val height: Float
        get() {
            layout()
            return engine.docHeight
        }

    /** Lines were left out ([maxLines]). */
    val truncated: Boolean
        get() {
            layout()
            return engine.truncated
        }

    /** Draws the block with its top left at the canvas origin, in points (scale the canvas to pixels or to the zoom). */
    fun draw(canvas: Canvas) {
        layout()
        painter.draw(engine.paint(0f, engine.docHeight), canvas)
    }

    /** The link at block point (x, y), or null. */
    fun linkAt(x: Float, y: Float): MdLink? {
        layout()
        return engine.linkAt(x, y)
    }

    /**
     * Hidden content for studying (as [MarkdownView.hideContent]): `||answer||` and `> [!hide] title`
     * show a small eye until [tap]ped. Off by default.
     */
    var hideContent: Boolean = false
        set(v) {
            if (v != field) {
                field = v
                engine.setHide(v)
                dirty = true
            }
        }

    /** Shows (true) or hides (false) all hidden content ([hideContent]), then calls [onChange]. */
    fun showAllHidden(shown: Boolean) {
        engine.setHideAll(shown)
        dirty = true
        onChange?.invoke()
    }

    /**
     * A tap at block point (x, y), in points as [linkAt]: on the eye of hidden content it shows or
     * hides that content, on the arrow of a foldable callout (`> [!note]-` / `> [!note]+`) it folds or
     * opens it; then it calls [onChange] (the [height] may have changed) and returns true. Elsewhere
     * it returns false and the host handles the tap as usual.
     */
    fun tap(x: Float, y: Float): Boolean {
        layout()
        if (!engine.hideTap(x, y)) return false
        dirty = true
        onChange?.invoke()
        return true
    }

    /** The `#tag` at block point (x, y) (its name without `#`), or null. */
    fun tagAt(x: Float, y: Float): String? {
        layout()
        return engine.tagAt(x, y)
    }

    /** Asks [imageDrawable] / [images] again for these sources (null: every picture), then calls [onChange]. */
    fun reloadImages(sources: Collection<String>? = null) {
        val list = sources ?: generateSequence(0) { it + 1 }.map { engine.imageSource(it) }.takeWhile { it != null }.filterNotNull().toList()
        var any = false
        for (src in list.toSet()) {
            val id = engine.reloadImage(src) ?: continue
            bitmaps.remove(id)
            drawables.remove(id)
            any = true
        }
        if (any) {
            dirty = true
            onChange?.invoke()
        }
    }

    /** Asks [resolveLink] again about every link, then calls [onChange]. */
    fun reloadLinks() {
        engine.linkInfoReset()
        linkIcons.reset()
        dirty = true
        onChange?.invoke()
    }

    /** Asks [resolveWiki] again about every `[[…]]`, then calls [onChange]. */
    fun reloadWiki() {
        engine.wikiReset()
        dirty = true
        onChange?.invoke()
    }

    private fun layout() {
        if (!dirty) return
        dirty = false
        engine.layout(width)
        if (serve()) engine.layout(width)
    }

    private fun serve(): Boolean {
        var any = false
        resolveWiki?.let { resolve ->
            while (true) {
                val (id, target) = engine.nextWikiRequest() ?: break
                engine.setWiki(id, resolve(target))
                any = true
            }
        }
        if (linkIcons.serve(engine, resolveLink)) any = true
        while (true) {
            val (id, src) = engine.nextImageRequest() ?: break
            val d = imageDrawable?.invoke(src)?.takeIf { it.intrinsicWidth > 0 && it.intrinsicHeight > 0 }
            if (d != null) {
                drawables[id] = d
                engine.setImageSize(id, d.intrinsicWidth.toFloat(), d.intrinsicHeight.toFloat())
            } else {
                val bmp = images?.invoke(src)
                if (bmp != null) bitmaps[id] = bmp
                engine.setImageSize(id, bmp?.width?.toFloat() ?: 0f, bmp?.height?.toFloat() ?: 0f)
            }
            any = true
        }
        return any
    }

    private fun clearPictures() {
        bitmaps.clear()
        drawables.clear()
    }

    override fun close() {
        clearPictures()
        painter.clear()
        engine.close()
    }
}
