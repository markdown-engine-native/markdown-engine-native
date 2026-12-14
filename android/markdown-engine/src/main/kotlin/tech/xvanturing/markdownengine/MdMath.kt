package tech.xvanturing.markdownengine

import android.graphics.RectF

/** A collapsed long formula (see [MarkdownView.collapseLongMath]); positions are UTF-16. */
data class MdMath(
    /** The whole formula (`$…$`, or the `$$` block's lines). */
    val start: Int,
    val length: Int,
    /** The TeX between the delimiters as written. */
    val texStart: Int,
    val texLength: Int,
    /** A `$$` block (display style). */
    val block: Boolean,
    /** The TeX (a block's lines without their `> ` / indent). */
    val tex: String,
    /** The formula drawn, in document points. */
    val rect: RectF,
)

/**
 * A tap on a collapsed long formula, or Enter while it is selected (see [MarkdownView.onMathClick]).
 * Write new TeX back with `view.replaceMath(click, tex)`.
 */
class MdMathClick(
    /** The TeX, without the `$` / `$$`. */
    val tex: String,
    /** The whole formula, UTF-16. */
    val start: Int,
    val length: Int,
    /** The TeX between the delimiters as written, UTF-16. */
    val texStart: Int,
    val texLength: Int,
    /** A `$$` block. */
    val block: Boolean,
    /** The formula, in the view's pixels (anchor a popup here). */
    val rect: RectF,
)
