package tech.xvanturing.markdownengine

import android.graphics.drawable.Drawable
import android.graphics.drawable.PictureDrawable
import com.caverock.androidsvg.SVG
import java.io.InputStream
import kotlin.math.ceil

/**
 * SVG pictures (Android has no SVG decoder of its own; this one uses the AndroidSVG library).
 * Use it in [MarkdownView.imageDrawable]: the drawable is drawn as vectors, sharp at any size
 * and when zoomed in the picture viewer.
 */
object MdSvg {
    /** Whether [source] names an SVG file (`logo.svg`, `a/b.svg?v=2`). */
    @JvmStatic
    fun isSvg(source: String): Boolean = source.substringBefore('#').substringBefore('?').endsWith(".svg", ignoreCase = true)

    /**
     * The SVG in [input] as a drawable of its own size (its width and height, else its viewBox;
     * 300 × 150 without either, as browsers), or null when it cannot be read. Closes nothing.
     */
    @JvmStatic
    fun decode(input: InputStream): Drawable? = runCatching {
        val svg = SVG.getFromInputStream(input)
        var w = svg.documentWidth
        var h = svg.documentHeight
        val box = svg.documentViewBox
        if (w <= 0f || h <= 0f) {
            if (box != null && box.width() > 0f && box.height() > 0f) {
                w = box.width()
                h = box.height()
            } else {
                w = 300f
                h = 150f
            }
        }
        // Scaled to whatever size it is drawn at.
        if (box == null) svg.setDocumentViewBox(0f, 0f, w, h)
        PictureDrawable(svg.renderToPicture(ceil(w).toInt(), ceil(h).toInt()))
    }.getOrNull()
}
