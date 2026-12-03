package tech.xvanturing.markdownengine

import android.app.Dialog
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.RectF
import android.graphics.drawable.Drawable
import android.view.GestureDetector
import android.view.MotionEvent
import android.view.ScaleGestureDetector
import android.view.View
import android.view.ViewGroup
import kotlin.math.max
import kotlin.math.min

/** A picture that was tapped (see [MarkdownView.onImageClick]). */
class MdImageClick(
    /** The engine's image id. */
    val id: Int,
    /** The source as written in the document (`img/cat.png`, a web address …). */
    val source: String,
    /** Where the picture is drawn, in the view's pixels. */
    val rect: RectF,
)

/**
 * The built-in picture viewer: the picture on a black screen, fitted to it; pinch to zoom, drag
 * to move, double-tap to zoom in or back, a single tap or Back closes it. Animated pictures play.
 */
object MdImageViewer {
    /** The viewer shown now, or null (e.g. to close it when the document goes away). */
    var current: Dialog? = null
        private set

    /** Shows [bitmap] or [drawable] full screen. */
    fun show(context: Context, bitmap: Bitmap?, drawable: Drawable?): Dialog? {
        if (bitmap == null && drawable == null) return null
        current?.dismiss()
        val dialog = Dialog(context, android.R.style.Theme_Black_NoTitleBar_Fullscreen)
        val view = ZoomView(context, bitmap, drawable) { dialog.dismiss() }
        dialog.setContentView(view, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        // A drawable tells one view about its frames: the viewer while it is open.
        val owner = drawable?.callback
        drawable?.callback = view
        dialog.setOnDismissListener {
            if (drawable?.callback === view) drawable.callback = owner
            if (current === dialog) current = null
        }
        current = dialog
        dialog.show()
        return dialog
    }

    private class ZoomView(context: Context, private val bitmap: Bitmap?, private val drawable: Drawable?, private val close: () -> Unit) : View(context) {
        private val m = Matrix()
        private val paint = Paint(Paint.FILTER_BITMAP_FLAG or Paint.ANTI_ALIAS_FLAG)
        private val iw = (bitmap?.width ?: drawable?.intrinsicWidth ?: 1).coerceAtLeast(1).toFloat()
        private val ih = (bitmap?.height ?: drawable?.intrinsicHeight ?: 1).coerceAtLeast(1).toFloat()
        private var fit = 1f
        private val scale get() = FloatArray(9).also { m.getValues(it) }[Matrix.MSCALE_X]

        init {
            setBackgroundColor(0xFF000000.toInt())
            importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        }

        private val pinch = ScaleGestureDetector(context, object : ScaleGestureDetector.SimpleOnScaleGestureListener() {
            override fun onScale(d: ScaleGestureDetector): Boolean {
                val f = (scale * d.scaleFactor).coerceIn(fit * 0.5f, fit * 12f) / scale
                m.postScale(f, f, d.focusX, d.focusY)
                settle()
                return true
            }
        })

        private val gestures = GestureDetector(context, object : GestureDetector.SimpleOnGestureListener() {
            override fun onDown(e: MotionEvent) = true

            override fun onScroll(e1: MotionEvent?, e2: MotionEvent, dx: Float, dy: Float): Boolean {
                m.postTranslate(-dx, -dy)
                settle()
                return true
            }

            override fun onSingleTapConfirmed(e: MotionEvent): Boolean {
                close()
                return true
            }

            override fun onDoubleTap(e: MotionEvent): Boolean {
                val target = if (scale > fit * 1.1f) fit else fit * 2.5f
                val f = target / scale
                m.postScale(f, f, e.x, e.y)
                settle()
                return true
            }
        })

        override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
            fit = min(w / iw, h / ih)
            m.setScale(fit, fit)
            m.postTranslate((w - iw * fit) / 2f, (h - ih * fit) / 2f)
        }

        /** Keeps the picture on screen: centred when smaller than the screen, edges inside otherwise. */
        private fun settle() {
            val r = RectF(0f, 0f, iw, ih).also { m.mapRect(it) }
            val dx = if (r.width() <= width) width / 2f - r.centerX() else min(0f, -r.left).let { if (it != 0f) it else max(0f, width - r.right) }
            val dy = if (r.height() <= height) height / 2f - r.centerY() else min(0f, -r.top).let { if (it != 0f) it else max(0f, height - r.bottom) }
            m.postTranslate(dx, dy)
            invalidate()
        }

        override fun onTouchEvent(event: MotionEvent): Boolean {
            pinch.onTouchEvent(event)
            if (!pinch.isInProgress) gestures.onTouchEvent(event)
            return true
        }

        override fun onDraw(canvas: Canvas) {
            canvas.save()
            canvas.concat(m)
            if (drawable != null) {
                drawable.setBounds(0, 0, iw.toInt(), ih.toInt())
                drawable.draw(canvas)
            } else if (bitmap != null) {
                canvas.drawBitmap(bitmap, 0f, 0f, paint)
            }
            canvas.restore()
        }

        override fun verifyDrawable(who: Drawable): Boolean = who === drawable || super.verifyDrawable(who)
    }
}
