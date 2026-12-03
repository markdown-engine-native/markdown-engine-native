package tech.xvanturing.markdownengine

import android.graphics.Canvas
import android.graphics.Paint
import android.view.textservice.SentenceSuggestionsInfo
import android.view.textservice.SpellCheckerSession
import android.view.textservice.SuggestionsInfo
import android.view.textservice.TextInfo
import android.view.textservice.TextServicesManager

/**
 * Spell checking for a [MarkdownView] with the system's spell checker (the one Android's text
 * fields use, set in the system settings): the prose on screen (the engine leaves out code,
 * formulas and link addresses) is checked shortly after typing or scrolling stops, and words that
 * look like typos are underlined. Chinese is never flagged; a word being typed is left alone until
 * the caret leaves it. Without a spell checker (none installed, or turned off) nothing happens.
 */
internal class MdSpellChecker(private val view: MarkdownView) : SpellCheckerSession.SpellCheckerSessionListener {
    /** A word that looks misspelled: UTF-16 range and the checker's suggestions. */
    class Misspelling(val start: Int, val length: Int, val suggestions: List<String>)

    var found: List<Misspelling> = emptyList()
        private set

    /** Whether a spell checker answered at least once (tests: none on some devices). */
    var answered = false
        private set

    private var session: SpellCheckerSession? = null
    private var generation = 0
    private var ranges: List<Pair<Int, Int>> = emptyList()
    private var skipCaretWord = false
    private var skippingCaretWord = false
    private val ignored = HashSet<String>()
    private val run = Runnable { check() }
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = 0xFFE53935.toInt()
        style = Paint.Style.STROKE
        strokeWidth = 1.5f
    }

    /** Checks again shortly (after typing, scrolling, a new layout). */
    fun schedule() {
        view.removeCallbacks(run)
        view.postDelayed(run, 350)
    }

    /** The text changed: the positions found are stale (checked again shortly); the word at the caret is being typed. */
    fun textChanged() {
        found = emptyList()
        generation++
        skipCaretWord = true
    }

    /** A new document: nothing found yet (checked again shortly). */
    fun reset() {
        found = emptyList()
        generation++
        skipCaretWord = false
    }

    fun close() {
        view.removeCallbacks(run)
        session?.close()
        session = null
        found = emptyList()
        generation++
    }

    /** The misspelling at (or right after) text position [pos]. */
    fun at(pos: Int): Misspelling? = found.firstOrNull { pos >= it.start && pos <= it.start + it.length }

    /** Not flagged again in this view. */
    fun ignore(word: String) {
        ignored += word
        found = found.filter { view.engine.substring(it.start, it.length) != word }
        view.invalidate()
    }

    /** Checks now (tests; the view schedules it). */
    fun check() {
        view.removeCallbacks(run)
        if (!view.isAttachedToWindow) return
        val s = session ?: view.context.getSystemService(TextServicesManager::class.java)
            ?.newSpellCheckerSession(null, null, this, true)?.also { session = it } ?: return
        generation++
        skippingCaretWord = skipCaretWord
        skipCaretWord = false
        ranges = view.visibleProse()
        if (ranges.isEmpty()) {
            publish(emptyList())
            return
        }
        val infos = ranges.mapIndexed { i, (start, len) -> TextInfo(view.engine.substring(start, len), generation, i) }
        s.getSentenceSuggestions(infos.toTypedArray(), 5)
    }

    override fun onGetSuggestions(results: Array<out SuggestionsInfo>?) {}

    override fun onGetSentenceSuggestions(results: Array<out SentenceSuggestionsInfo>?) {
        results ?: return
        answered = true
        val sel = view.engine.selection
        val caret = if (skippingCaretWord && sel[1] == 0) sel[0] else -1
        val out = ArrayList<Misspelling>()
        for ((ri, r) in results.withIndex()) {
            r ?: continue
            for (j in 0 until r.suggestionsCount) {
                val si = r.getSuggestionsInfoAt(j) ?: continue
                // Answers to an older check are dropped; a checker that does not pass the
                // sequence numbers back answers in order.
                val seq = when {
                    si.cookie == generation -> si.sequence
                    results.size == ranges.size -> ri
                    else -> continue
                }
                val (base, len) = ranges.getOrNull(seq) ?: continue
                val a = si.suggestionsAttributes
                if (a and SuggestionsInfo.RESULT_ATTR_LOOKS_LIKE_TYPO == 0 || a and SuggestionsInfo.RESULT_ATTR_IN_THE_DICTIONARY != 0) continue
                val off = r.getOffsetAt(j)
                val n = r.getLengthAt(j)
                if (off < 0 || n <= 0 || off + n > len) continue
                val start = base + off
                val word = view.engine.substring(start, n)
                if (word.any { isCJK(it) } || word in ignored) continue
                if (caret in start..start + n) continue
                out += Misspelling(start, n, (0 until si.suggestionsCount).map { si.getSuggestionAt(it) })
            }
        }
        publish(out)
    }

    private fun publish(list: List<Misspelling>) {
        if (list.size == found.size && list.zip(found).all { (a, b) -> a.start == b.start && a.length == b.length }) {
            found = list
            return
        }
        found = list
        view.invalidate()
    }

    /** Underlines the misspellings in document rows [top]..[bottom] (canvas in document points). */
    fun draw(canvas: Canvas, top: Float, bottom: Float) {
        for (m in found) {
            for (r in view.engine.rangeRects(m.start, m.length)) {
                if (r.bottom < top || r.top > bottom) continue
                val y = r.top + r.height() * 0.84f
                canvas.drawLine(r.left, y, r.right, y, paint)
            }
        }
    }

    private fun isCJK(c: Char): Boolean {
        val u = c.code
        return u in 0x2E80..0x9FFF || u in 0xAC00..0xD7AF || u in 0xF900..0xFAFF || u in 0xFE30..0xFE4F || u in 0xFF00..0xFFEF || Character.isSurrogate(c)
    }
}
