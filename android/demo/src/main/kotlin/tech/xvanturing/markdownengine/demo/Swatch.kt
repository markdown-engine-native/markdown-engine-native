package tech.xvanturing.markdownengine.demo

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import android.view.View
import tech.xvanturing.markdownengine.MdCustomBlockContext
import tech.xvanturing.markdownengine.MdCustomBlockProvider

/**
 * The demo's custom block: ```swatch, one colour per line (`#RRGGBB name`), drawn as swatches.
 * The same as the macOS demo's SwatchProvider.
 */
class SwatchProvider : MdCustomBlockProvider {
    override fun height(source: String, width: Float): Float {
        val n = parse(source).size
        return if (n == 0) ROW else n * ROW + 2 * PAD
    }

    override fun createView(context: Context, source: String, width: Float, block: MdCustomBlockContext): View =
        SwatchView(context, parse(source))

    companion object {
        const val ROW = 30f
        const val PAD = 10f

        fun parse(source: String): List<Pair<Int, String>> = source.lines().mapNotNull { line ->
            val parts = line.trim().split(" ", limit = 2)
            val hex = parts.firstOrNull() ?: return@mapNotNull null
            if (!hex.startsWith("#") || hex.length != 7) return@mapNotNull null
            val v = hex.drop(1).toIntOrNull(16) ?: return@mapNotNull null
            (0xFF000000.toInt() or v) to (parts.getOrNull(1) ?: hex)
        }
    }

    private class SwatchView(context: Context, private val rows: List<Pair<Int, String>>) : View(context) {
        private val d = resources.displayMetrics.density
        private val border = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            style = Paint.Style.STROKE
            strokeWidth = d
            color = 0x33808080
        }
        private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
        private val text = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            textSize = 13 * d
            color = 0xFF333333.toInt()
        }

        override fun onDraw(canvas: Canvas) {
            canvas.drawRoundRect(RectF(d / 2, d / 2, width - d / 2, height - d / 2), 6 * d, 6 * d, border)
            for ((k, row) in rows.withIndex()) {
                val y = (PAD + k * ROW) * d
                fill.color = row.first
                canvas.drawRoundRect(RectF(PAD * d, y + 4 * d, (PAD + 44) * d, y + 26 * d), 5 * d, 5 * d, fill)
                canvas.drawText(row.second, (PAD + 56) * d, y + 20 * d, text)
            }
        }
    }
}
