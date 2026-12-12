package tech.xvanturing.markdownengine

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.drawable.Drawable
import android.graphics.fonts.Font
import android.graphics.fonts.FontVariationAxis
import kotlin.math.tan

/**
 * Draws an [MdPaintList] on a [Canvas] in document points (scale the canvas to pixels first).
 * Glyphs are drawn by id with the very font file the engine shaped with ([Canvas.drawGlyphs],
 * Android 12+), so line breaks and positions are the engine's exactly.
 */
class MdPainter(private val engine: MdEngine) {
    private val fonts = HashMap<Int, Font?>()
    private val fill = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.FILL }
    private val stroke = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }
    private val text = Paint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG)
    private val rect = RectF()
    private val path = Path()
    private var ids = IntArray(256)
    private var pos = FloatArray(512)

    /** Pictures for image commands, by the engine's image id (null: a frame is drawn). */
    var image: ((Int) -> Bitmap?)? = null

    /** The host's icon for link address `id` (command 11): (id, square in document points, canvas). */
    internal var icon: ((Int, RectF, Canvas) -> Unit)? = null

    /** Pictures given as drawables (an animated GIF), tried before [image]. */
    var drawable: ((Int) -> Drawable?)? = null

    /** The image ids drawn by the last [draw] (an animated picture off screen is not drawn again). */
    val drawnImages = HashSet<Int>()

    /** Forgets the native fonts (the engine is gone, or its fonts changed). */
    fun clear() = fonts.clear()

    private fun font(id: Int): Font? = fonts.getOrPut(id) {
        val data = engine.fontData(id) ?: return@getOrPut null
        val info = engine.fontInfo(id) ?: return@getOrPut null
        runCatching {
            val b = Font.Builder(data).setTtcIndex(info[0])
            val n = info[1]
            if (n > 0) {
                val axes = Array(n) { k ->
                    val tag = info[2 + 2 * k]
                    val name = String(charArrayOf((tag ushr 24).toChar(), ((tag ushr 16) and 0xFF).toChar(), ((tag ushr 8) and 0xFF).toChar(), (tag and 0xFF).toChar()))
                    FontVariationAxis(name, Float.fromBits(info[3 + 2 * k]))
                }
                b.setFontVariationSettings(axes)
            }
            b.build().also {
                if (android.util.Log.isLoggable("MdPainter", android.util.Log.DEBUG)) {
                    android.util.Log.d("MdPainter", "font $id: ${engine.fontName(id)} (face ${info[0]}, ${info[1]} axes)")
                }
            }
        }.onFailure {
            android.util.Log.w("MdPainter", "font $id (face ${info[0]}, ${info[1]} axes, ${data.capacity()} bytes) cannot be used: $it")
        }.getOrNull()
    }

    fun draw(list: MdPaintList, canvas: Canvas) {
        val c = list.cmds
        drawnImages.clear()
        for (i in 0 until list.count) {
            val o = i * MdPaintList.CMD_SIZE
            val kind = c.getInt(o)
            val color = MdEngine.argb(c.getInt(o + 4))
            val x = c.getFloat(o + 24)
            val y = c.getFloat(o + 28)
            val w = c.getFloat(o + 32)
            val h = c.getFloat(o + 36)
            val size = c.getFloat(o + 40)
            val radius = c.getFloat(o + 44)
            when (kind) {
                GLYPHS -> glyphs(list, canvas, c.getInt(o + 8), c.getInt(o + 12), c.getInt(o + 16), c.getInt(o + 20), color, size, radius)
                FILL_RECT -> {
                    fill.color = color
                    rect.set(x, y, x + w, y + h)
                    if (radius > 0f) canvas.drawRoundRect(rect, radius, radius, fill) else canvas.drawRect(rect, fill)
                }
                STROKE_RECT -> {
                    stroke.color = color
                    stroke.strokeWidth = size
                    rect.set(x, y, x + w, y + h)
                    if (radius > 0f) canvas.drawRoundRect(rect, radius, radius, stroke) else canvas.drawRect(rect, stroke)
                }
                LINE -> {
                    stroke.color = color
                    stroke.strokeWidth = size
                    canvas.drawLine(x, y, w, h, stroke)
                }
                FILL_PATH, STROKE_PATH -> {
                    buildPath(list, c.getInt(o + 12), c.getInt(o + 16))
                    if (kind == FILL_PATH) {
                        fill.color = color
                        canvas.drawPath(path, fill)
                    } else {
                        stroke.color = color
                        stroke.strokeWidth = size
                        stroke.strokeCap = Paint.Cap.ROUND
                        stroke.strokeJoin = Paint.Join.ROUND
                        canvas.drawPath(path, stroke)
                    }
                }
                IMAGE -> {
                    rect.set(x, y, x + w, y + h)
                    val id = c.getInt(o + 8)
                    val d = drawable?.invoke(id)
                    val bmp = if (d == null) image?.invoke(id) else null
                    if (d != null && d.intrinsicWidth > 0 && d.intrinsicHeight > 0) {
                        // Bounds are whole numbers: scale the drawable's own size into the rectangle.
                        canvas.save()
                        canvas.translate(x, y)
                        canvas.scale(w / d.intrinsicWidth, h / d.intrinsicHeight)
                        d.setBounds(0, 0, d.intrinsicWidth, d.intrinsicHeight)
                        d.draw(canvas)
                        canvas.restore()
                        drawnImages += id
                    } else if (bmp != null) {
                        canvas.drawBitmap(bmp, null, rect, fill.apply { this.color = 0xFF000000.toInt() })
                    } else {
                        fill.color = 0x1F808080
                        canvas.drawRect(rect, fill)
                    }
                }
                CLIP -> {
                    canvas.save()
                    canvas.clipRect(x, y, x + w, y + h)
                }
                UNCLIP -> canvas.restore()
                ICON -> icon?.invoke(c.getInt(o + 8), RectF(x, y, x + w, y + h), canvas)
                // CUSTOM: drawn by the host's own views.
            }
        }
    }

    private fun glyphs(list: MdPaintList, canvas: Canvas, fontId: Int, start: Int, count: Int, flags: Int, color: Int, size: Float, skew: Float) {
        val font = font(fontId) ?: return
        if (ids.size < count) ids = IntArray(count * 2)
        if (pos.size < count * 2) pos = FloatArray(count * 4)
        val g = list.glyphIds
        val p = list.glyphPos
        for (k in 0 until count) {
            ids[k] = g.getShort((start + k) * 2).toInt() and 0xFFFF
            pos[2 * k] = p.getFloat((start + k) * 8)
            pos[2 * k + 1] = p.getFloat((start + k) * 8 + 4)
        }
        text.color = color
        text.textSize = size
        // Synthetic bold / oblique when the family has no such face.
        text.isFakeBoldText = flags and 1 != 0
        text.textSkewX = if (skew != 0f) -tan(Math.toRadians(skew.toDouble())).toFloat() else 0f
        canvas.drawGlyphs(ids, 0, pos, 0, count, font, text)
    }

    private fun buildPath(list: MdPaintList, start: Int, count: Int) {
        path.rewind()
        val b = list.pathOps
        for (k in start until start + count) {
            val o = k * MdPaintList.PATH_OP_SIZE
            val x = b.getFloat(o + 4)
            val y = b.getFloat(o + 8)
            when (b.getInt(o)) {
                0 -> path.moveTo(x, y)
                1 -> path.lineTo(x, y)
                2 -> path.quadTo(b.getFloat(o + 12), b.getFloat(o + 16), x, y)
                3 -> path.cubicTo(b.getFloat(o + 12), b.getFloat(o + 16), b.getFloat(o + 20), b.getFloat(o + 24), x, y)
                4 -> path.close()
            }
        }
    }

    private companion object {
        const val GLYPHS = 1
        const val FILL_RECT = 2
        const val STROKE_RECT = 3
        const val LINE = 4
        const val FILL_PATH = 5
        const val STROKE_PATH = 6
        const val IMAGE = 7
        const val CLIP = 9
        const val UNCLIP = 10
        const val ICON = 11
    }
}
