package tech.xvanturing.markdownengine

import android.graphics.BlendMode
import android.graphics.BlendModeColorFilter
import android.graphics.Canvas
import android.graphics.RectF
import android.graphics.drawable.Drawable

/**
 * What the host says about an ordinary link `[text](address)` / `<address>` (see
 * [MarkdownView.resolveLink]): whether the target exists (false: drawn grey), the hover text, and
 * an icon drawn in front of the link's text. [icon] is drawn fitted into a square about the size
 * of the text; [iconTint] (ARGB) recolours it, null keeps the drawable's own colours.
 */
data class MdLinkInfo(
    val exists: Boolean = true,
    val tooltip: String? = null,
    val icon: Drawable? = null,
    val iconTint: Int? = null,
)

/** A link's address drawn as an icon while editing (see [MdEngine.linkUrlAt]); positions are UTF-16. */
data class MdLinkUrl(
    /** The whole `(address "title")`. */
    val start: Int,
    val length: Int,
    /** The address alone (no angle brackets, no title). */
    val urlStart: Int,
    val urlLength: Int,
    /** The icon, in document points. */
    val rect: RectF,
)

/**
 * A tap on a link's address icon (see [MarkdownView.onLinkUrlClick]). Write a new address back with
 * `view.replace(urlStart, urlLength, newAddress)`: the caret stays in the link and the address stays an icon.
 */
class MdLinkUrlClick(
    /** The whole `(address "title")`, UTF-16. */
    val start: Int,
    val length: Int,
    /** The address alone, UTF-16. */
    val urlStart: Int,
    val urlLength: Int,
    /** The address as written (percent escapes kept). */
    val url: String,
    /** The icon, in the view's pixels (anchor a popup here). */
    val rect: RectF,
)

/** The host's answers about ordinary links and their icons (shared by the views and [MdTextBlock]). */
internal class MdLinkIcons {
    private val infos = HashMap<Int, MdLinkInfo>()

    /** Answers the engine's requests; true when it must lay out again. */
    fun serve(engine: MdEngine, resolve: ((String) -> MdLinkInfo?)?): Boolean {
        resolve ?: return false
        var any = false
        while (true) {
            val (id, target) = engine.nextLinkInfoRequest() ?: break
            val info = resolve(target)
            if (info != null) infos[id] = info else infos.remove(id)
            engine.setLinkInfo(id, info?.exists ?: true, info?.icon != null, info?.tooltip)
            any = true
        }
        return any
    }

    /** The engine forgot its answers ([MdEngine.linkInfoReset]): ids start over. */
    fun reset() = infos.clear()

    /** Draws the icon for address [id] fitted into [r] (document points). */
    fun draw(id: Int, r: RectF, canvas: Canvas) {
        val d = infos[id]?.icon ?: return
        val tint = infos[id]?.iconTint
        val iw = d.intrinsicWidth.takeIf { it > 0 } ?: 1
        val ih = d.intrinsicHeight.takeIf { it > 0 } ?: 1
        val k = minOf(r.width() / iw, r.height() / ih)
        canvas.save()
        canvas.translate(r.centerX() - iw * k / 2, r.centerY() - ih * k / 2)
        canvas.scale(k, k)
        val old = d.colorFilter
        if (tint != null) d.colorFilter = BlendModeColorFilter(tint, BlendMode.SRC_IN)
        d.setBounds(0, 0, iw, ih)
        d.draw(canvas)
        if (tint != null) d.colorFilter = old
        canvas.restore()
    }
}
