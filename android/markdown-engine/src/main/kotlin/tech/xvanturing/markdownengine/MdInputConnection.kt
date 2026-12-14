package tech.xvanturing.markdownengine

import android.view.KeyEvent
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.ExtractedText
import android.view.inputmethod.ExtractedTextRequest
import kotlin.math.max
import kotlin.math.min

/**
 * What the input method talks to: compositions (pinyin being typed) become the engine's marked
 * text, committed text is typed, deletions and Enter run the editor's commands (so a list item
 * continues, a pair of brackets is removed together). Positions are UTF-16 offsets, as in the
 * engine. Every change ends in [MarkdownView.afterChange], which reports the new selection and
 * composition to the input method (once per batch edit).
 */
class MdInputConnection(private val view: MarkdownView) : BaseInputConnection(view, true) {
    private val engine get() = view.engine
    private var batch = 0

    private fun changed(): Boolean {
        view.afterChange()
        return true
    }

    override fun beginBatchEdit(): Boolean {
        batch++
        view.batchDepth = batch
        return true
    }

    override fun endBatchEdit(): Boolean {
        if (batch > 0) batch--
        view.batchDepth = batch
        if (batch == 0) view.afterChange()
        return batch > 0
    }

    override fun closeConnection() {
        super.closeConnection()
        batch = 0
        view.batchDepth = 0
    }

    override fun commitText(text: CharSequence, newCursorPosition: Int): Boolean {
        val s = text.toString()
        // Enter from a soft keyboard: the editor's new line (continues a list, …).
        if (s == "\n" && engine.markedRange == null) {
            // On a selected collapsed formula: the host edits it.
            if (view.enterOnMath()) return true
            engine.command(MdCommand.NEWLINE)
        } else {
            engine.insertText(s)
        }
        return changed()
    }

    override fun setComposingText(text: CharSequence, newCursorPosition: Int): Boolean {
        val s = text.toString()
        val marked = engine.markedRange
        if (s.isEmpty()) {
            // The composition was cleared: remove its text.
            if (marked != null) engine.insertText("", marked[0] until marked[0] + marked[1])
            engine.unmarkText()
        } else {
            engine.setMarkedText(s, s.length)
        }
        return changed()
    }

    override fun setComposingRegion(start: Int, end: Int): Boolean {
        val (a, b) = min(start, end) to max(start, end)
        if (a == b) {
            engine.unmarkText()
        } else {
            val t = engine.substring(a, b - a)
            engine.setMarkedText(t, t.length, 0, a until b)
        }
        return changed()
    }

    override fun finishComposingText(): Boolean {
        engine.unmarkText()
        return changed()
    }

    override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
        val s = engine.selection
        val (start, end) = s[0] to s[0] + s[1]
        val len = engine.source.length
        if (afterLength > 0 && end < len) {
            engine.insertText("", end until min(len, end + afterLength))
            engine.select(start, end - start)
        }
        if (beforeLength > 0 && start > 0) {
            val src = engine.source
            val one = if (start >= 2 && Character.isSurrogatePair(src[start - 2], src[start - 1])) 2 else 1
            if (s[1] == 0 && beforeLength == one) {
                // A plain backspace: the editor's own (removes a bracket pair, ends a list, …).
                engine.command(MdCommand.DELETE_BACK)
            } else {
                engine.insertText("", max(0, start - beforeLength) until start)
            }
        }
        return changed()
    }

    override fun deleteSurroundingTextInCodePoints(beforeLength: Int, afterLength: Int): Boolean {
        val src = engine.source
        val s = engine.selection
        var a = s[0]
        repeat(beforeLength) { if (a > 0) a = src.offsetByCodePoints(a, -1) }
        var b = s[0] + s[1]
        repeat(afterLength) { if (b < src.length) b = src.offsetByCodePoints(b, 1) }
        return deleteSurroundingText(s[0] - a, b - (s[0] + s[1]))
    }

    override fun setSelection(start: Int, end: Int): Boolean {
        val len = engine.source.length
        val a = start.coerceIn(0, len)
        val b = end.coerceIn(0, len)
        engine.select(min(a, b), abs(b - a))
        return changed()
    }

    private fun abs(x: Int) = if (x < 0) -x else x

    override fun getTextBeforeCursor(n: Int, flags: Int): CharSequence {
        val src = engine.source
        val a = engine.selection[0].coerceIn(0, src.length)
        return src.substring(max(0, a - n), a)
    }

    override fun getTextAfterCursor(n: Int, flags: Int): CharSequence {
        val src = engine.source
        val s = engine.selection
        val b = (s[0] + s[1]).coerceIn(0, src.length)
        return src.substring(b, min(src.length, b + n))
    }

    override fun getSelectedText(flags: Int): CharSequence? {
        val s = engine.selection
        return if (s[1] == 0) null else engine.selectedText
    }

    override fun getExtractedText(request: ExtractedTextRequest?, flags: Int): ExtractedText {
        val s = engine.selection
        return ExtractedText().apply {
            text = engine.source
            startOffset = 0
            partialStartOffset = -1
            partialEndOffset = -1
            selectionStart = s[0]
            selectionEnd = s[0] + s[1]
            this.flags = 0
        }
    }

    override fun getCursorCapsMode(reqModes: Int): Int = 0

    override fun performEditorAction(actionCode: Int): Boolean {
        if (actionCode == EditorInfo.IME_ACTION_UNSPECIFIED || actionCode == EditorInfo.IME_ACTION_NONE) {
            engine.command(MdCommand.NEWLINE)
            return changed()
        }
        return false
    }

    override fun performContextMenuAction(id: Int): Boolean = view.contextAction(id)

    override fun sendKeyEvent(event: KeyEvent): Boolean {
        view.dispatchKeyEvent(event)
        return true
    }
}
