package tech.xvanturing.markdownengine.demo

import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.MotionEvent
import android.view.inputmethod.EditorInfo
import tech.xvanturing.markdownengine.MarkdownView
import tech.xvanturing.markdownengine.MdLink

/**
 * Checks the Android view's host interface and touch handling with synthesized touches on the
 * real view (as the macOS demo's ApiTest does with NSEvents): a tap puts the caret, the caret's
 * handle moves it, a long press selects a word, the selection's handle extends it, the input
 * method's composition, a sideways swipe over a wide table, a link tap in a reader. The steps run
 * one after another on the main thread with pauses (a long press needs time to be one).
 */
class ApiTest(private val view: MarkdownView, private val done: (String) -> Unit) {
    private val out = StringBuilder()
    private var failures = 0
    private val steps = ArrayList<Pair<Long, () -> Unit>>()
    private val main = Handler(Looper.getMainLooper())
    private val density = view.resources.displayMetrics.density
    private var downTime = 0L

    private fun check(ok: Boolean, what: String) {
        out.append(if (ok) "✓ " else "✗ ").append(what).append('\n')
        if (!ok) failures++
    }

    private fun step(delay: Long = 80, f: () -> Unit) {
        steps += delay to f
    }

    private fun touch(action: Int, x: Float, y: Float) {
        if (action == MotionEvent.ACTION_DOWN) downTime = SystemClock.uptimeMillis()
        val ev = MotionEvent.obtain(downTime, SystemClock.uptimeMillis(), action, x, y, 0)
        view.dispatchTouchEvent(ev)
        ev.recycle()
    }

    /** View pixels of the middle of the line at text position [pos] (its left edge). */
    private fun at(pos: Int): Pair<Float, Float> {
        val r = view.engine.firstRect(pos, 0)!!
        return r.left * density to ((r.top + r.bottom) / 2f - view.scrollTop) * density
    }

    /** View pixels just under the line at [pos] (where its handle is). */
    private fun under(pos: Int): Pair<Float, Float> {
        val r = view.engine.firstRect(pos, 0)!!
        return r.left * density to ((r.bottom - view.scrollTop) * density + 14 * density)
    }

    fun run() {
        val doc = "第一段文字 hello world\n\n第二段内容\n"
        var changes = 0
        var lastText = ""
        step {
            view.setText(doc)
            view.onTextChange = { changes++; lastText = it }
        }
        // A tap puts the caret there and shows its handle.
        val world = doc.indexOf("world") + 2
        step {
            val (x, y) = at(world)
            touch(MotionEvent.ACTION_DOWN, x, y)
            touch(MotionEvent.ACTION_UP, x, y)
        }
        step(400) {
            check(view.engine.selection[0] == world && view.engine.selection[1] == 0, "a tap puts the caret there (${view.engine.selection.toList()}, wanted $world)")
            check(view.handles == MarkdownView.Handles.CARET, "a tap shows the caret's handle (${view.handles})")
        }
        // Dragging the caret's handle moves the caret.
        val second = doc.indexOf("第二段") + 2
        step {
            val (x, y) = under(world)
            val (x0, y0) = at(world)
            val (x1, y1) = at(second)
            touch(MotionEvent.ACTION_DOWN, x, y)
            touch(MotionEvent.ACTION_MOVE, x + (x1 - x0) / 2, y + (y1 - y0) / 2)
            touch(MotionEvent.ACTION_MOVE, x + (x1 - x0), y + (y1 - y0))
            touch(MotionEvent.ACTION_UP, x + (x1 - x0), y + (y1 - y0))
        }
        step {
            check(view.engine.selection[0] == second, "dragging the caret's handle moves the caret (${view.engine.selection.toList()}, wanted $second)")
        }
        // A long press selects a word and shows the selection's handles.
        val hello = doc.indexOf("hello") + 1
        step {
            val (x, y) = at(hello)
            touch(MotionEvent.ACTION_DOWN, x, y)
        }
        step(900) {
            val (x, y) = at(hello)
            touch(MotionEvent.ACTION_UP, x, y)
        }
        step(200) {
            check(view.engine.selectedText == "hello", "a long press selects the word (\"${view.engine.selectedText}\")")
            check(view.handles == MarkdownView.Handles.SELECTION, "and shows the selection's handles (${view.handles})")
        }
        // A long press in Chinese selects the dictionary's word, not the whole run.
        val zh = "社会主义初级阶段\n"
        step {
            view.setText(zh)
            val (x, y) = at(zh.indexOf("义"))
            touch(MotionEvent.ACTION_DOWN, x + 4 * density, y)
        }
        step(900) {
            val (x, y) = at(zh.indexOf("义"))
            touch(MotionEvent.ACTION_UP, x + 4 * density, y)
        }
        step(200) {
            check(view.engine.selectedText == "主义", "a long press in Chinese selects a word (\"${view.engine.selectedText}\")")
            view.setText(doc)
            view.engine.select(doc.indexOf("hello"), 5)
        }
        // Dragging the end handle to the end of "world" extends the selection.
        val worldEnd = doc.indexOf("world") + 5
        step {
            val end = doc.indexOf("hello") + 5
            val (x, y) = under(end)
            val (x0, _) = at(end)
            val (x1, _) = at(worldEnd)
            touch(MotionEvent.ACTION_DOWN, x + 6 * density, y)
            touch(MotionEvent.ACTION_MOVE, x + 6 * density + (x1 - x0) / 2, y)
            touch(MotionEvent.ACTION_MOVE, x + 6 * density + (x1 - x0), y)
            touch(MotionEvent.ACTION_UP, x + 6 * density + (x1 - x0), y)
        }
        step(200) {
            check(view.engine.selectedText == "hello world", "dragging the end handle extends the selection (\"${view.engine.selectedText}\")")
        }
        // The input method: a composition is marked, committing types it; the host hears it.
        step {
            view.engine.select(doc.indexOf("\n"))
            changes = 0
            val ic = view.onCreateInputConnection(EditorInfo())!!
            ic.setComposingText("ni", 1)
            check(view.engine.markedRange?.get(1) == 2 && view.text.contains("worldni"), "setComposingText shows the composition (${view.engine.markedRange?.toList()})")
            ic.commitText("你", 1)
            check(view.engine.markedRange == null && view.text.contains("world你\n"), "commitText types the chosen word (${view.text.lines().first()})")
            check(changes >= 1 && lastText == view.text, "onTextChange hears it ($changes)")
            check(view.handles == MarkdownView.Handles.NONE, "typing hides the handles (${view.handles})")
        }
        // A sideways swipe over a wide table scrolls it to its last column.
        val cells = (1..8).map { "这一格写了比较长的说明文字$it" }
        val table = "| " + (1..8).joinToString(" | ") { "第${it}列" } + " |\n|" + "---|".repeat(8) + "\n| " + cells.joinToString(" | ") + " |\n"
        val last = table.indexOf(cells[7])
        var hidden = false
        step {
            view.setText(table)
            hidden = view.engine.rangeRects(last, cells[7].length).isEmpty()
        }
        var before = 0f
        fun swipe() {
            val (_, y) = at(table.indexOf(cells[0]))
            val x0 = view.width * 0.9f
            touch(MotionEvent.ACTION_DOWN, x0, y)
            for (k in 1..8) touch(MotionEvent.ACTION_MOVE, x0 - k * view.width * 0.1f, y)
            touch(MotionEvent.ACTION_UP, x0 - 8 * view.width * 0.1f, y)
        }
        step {
            before = view.engine.firstRect(table.indexOf(cells[1]), 0)!!.left
            swipe()
        }
        step(200) {
            val moved = before - view.engine.firstRect(table.indexOf(cells[1]), 0)!!.left
            val swiped = 8 * view.width * 0.1f / density
            check(kotlin.math.abs(moved - swiped) < 2f, "a sideways swipe moves the table with the finger (by $moved, the finger $swiped)")
            swipe()
        }
        repeat(3) { step(200) { swipe() } }
        step(200) {
            val shown = view.engine.rangeRects(last, cells[7].length).isNotEmpty()
            check(hidden && shown, "swiping on reaches the table's last column (hidden before: $hidden, shown after: $shown)")
        }
        // A reader: a tap on a link calls onLinkClick.
        var clicked: MdLink? = null
        val linkDoc = "看 [这个链接](https://example.com/a) 吧\n"
        step {
            view.editable = false
            view.onLinkClick = { clicked = it; true }
            view.setText(linkDoc)
        }
        step {
            val (x, y) = at(linkDoc.indexOf("这个") + 1)
            touch(MotionEvent.ACTION_DOWN, x, y)
            touch(MotionEvent.ACTION_UP, x, y)
        }
        step(400) {
            check(clicked?.target == "https://example.com/a" && clicked?.wiki == false, "a tap on a link in a reader calls onLinkClick ($clicked)")
        }
        next(0)
    }

    private fun next(i: Int) {
        if (i >= steps.size) {
            out.append("android api: ${if (failures == 0) "all passed" else "$failures failed"}\n")
            done(out.toString())
            return
        }
        val (delay, f) = steps[i]
        main.postDelayed({
            try {
                f()
            } catch (e: Throwable) {
                check(false, "step ${i + 1} crashed: $e")
            }
            next(i + 1)
        }, delay)
    }
}
