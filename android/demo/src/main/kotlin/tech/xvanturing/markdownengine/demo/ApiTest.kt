package tech.xvanturing.markdownengine.demo

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.graphics.Bitmap
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.InputDevice
import android.view.MotionEvent
import android.view.View
import android.view.ContentInfo
import android.view.accessibility.AccessibilityNodeInfo
import android.view.inputmethod.InputContentInfo
import android.view.textservice.SentenceSuggestionsInfo
import android.view.textservice.SpellCheckerSession
import android.view.textservice.SuggestionsInfo
import android.view.textservice.TextServicesManager
import android.view.inputmethod.EditorInfo
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import tech.xvanturing.markdownengine.MarkdownStaticView
import tech.xvanturing.markdownengine.MdCustomBlockContext
import tech.xvanturing.markdownengine.MdCustomBlockProvider
import tech.xvanturing.markdownengine.MdCustomBlocks
import tech.xvanturing.markdownengine.MdFindBar
import tech.xvanturing.markdownengine.MarkdownView
import tech.xvanturing.markdownengine.MdLink
import tech.xvanturing.markdownengine.MdPastedImage
import tech.xvanturing.markdownengine.MdWikiInfo
import tech.xvanturing.markdownengine.MdLinkInfo
import tech.xvanturing.markdownengine.MdLinkUrlClick

/**
 * Checks the Android view's host interface and touch handling with synthesized touches on the
 * real view (as the macOS demo's ApiTest does with NSEvents): a tap puts the caret, the caret's
 * handle moves it, a long press selects a word, the selection's handle extends it, the input
 * method's composition, a sideways swipe over a wide table, a link tap in a reader. The steps run
 * one after another on the main thread with pauses (a long press needs time to be one).
 */
class ApiTest(private val activity: MainActivity, private val view: MarkdownView, private val done: (String) -> Unit) {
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
        // Hidden text (hideContent): the selection menu's Hide wraps the selection, Unhide takes it off.
        step {
            val t = "单位是 牛顿 吧\n"
            view.setText(t)
            val w = t.indexOf("牛顿")
            view.engine.select(w, 2)
            check(view.engine.spoilerAction == 0, "hideContent off: no Hide")
            view.hideContent = true
            view.engine.select(w, 2)
            check(view.engine.spoilerAction == tech.xvanturing.markdownengine.MdEngine.SPOILER_HIDE, "a selection: Hide (${view.engine.spoilerAction})")
            val before = changes
            check(view.contextAction(MarkdownView.SPOILER_ITEM) && view.engine.source == "单位是 ||牛顿|| 吧\n" && changes == before + 1 && lastText == view.engine.source,
                "Hide wraps the selection, onTextChange (${view.engine.source.replace("\n", "⏎")})")
            check(view.engine.spoilerAction == tech.xvanturing.markdownengine.MdEngine.SPOILER_UNHIDE, "the caret after it: Unhide")
            check(view.contextAction(MarkdownView.SPOILER_ITEM) && view.engine.source == t, "Unhide takes the bars off")
            view.hideContent = false
            // A table column that does not wrap (`:==`).
            val tb = "前\n\n|a|b|\n|:--|---|\n|1|2|\n"
            view.setText(tb)
            view.engine.select(0)
            check(view.engine.tableNowrap == null, "tableNowrap outside a table: null")
            view.engine.select(tb.indexOf("1"))
            check(view.engine.tableNowrap == false, "tableNowrap: false for `:--`")
            check(view.engine.tableOp(tech.xvanturing.markdownengine.MdEngine.TABLE_TOGGLE_NOWRAP) && view.engine.source == "前\n\n|a|b|\n|:==|---|\n|1|2|\n" && view.engine.tableNowrap == true,
                "TABLE_TOGGLE_NOWRAP writes `:==` (${view.engine.source.replace("\n", "⏎")})")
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
            // (On a phone it would be cards.)
            view.tableCards = tech.xvanturing.markdownengine.MdEngine.CARDS_NEVER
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
        cardTables()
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
        findAndReplace()
        screenReader()
        folding()
        customBlocks()
        wikiLinks()
        linkInfos()
        properties()
        pasting()
        spelling()
        pictures()
        embedSelection()
        vault()
        svg()
        textBlocks()
        staticViews(table, cells)
        next(0)
    }

    /** A table as cards stays cards while it is edited, and after the editor lost the focus with the caret in it. */
    private fun cardTables() {
        val doc = "前面一段\n\n| 概念 | 提出者 | 年代 | 主要内容 | 备注 | 来源 |\n|---|---|---|---|---|---|\n" +
            "| 剩余价值 | 马克思 | 1867 | 工人在剩余劳动时间里创造的、被资本家无偿占有的价值 | 重点内容，常考选择题 | 《资本论》第一卷 |\n" +
            "| 边际效用 | 杰文斯 |  | 消费者每增加一单位商品所得到的满足程度的增量 | 了解即可，不用背 | 《政治经济学理论》 |\n\n后面一段\n"
        // Cards: the row's second cell is under its first one, and nothing scrolls sideways.
        fun cards(): Boolean {
            val a = view.engine.firstRect(view.text.indexOf("边际效用"), 0)!!
            val b = view.engine.firstRect(view.text.indexOf("杰文斯"), 0)!!
            return b.top > a.top + 5f && !view.engine.scrollTable(view.width / density / 2, a.top + 5f, 50f)
        }
        fun tap(x: Float, y: Float) {
            touch(MotionEvent.ACTION_DOWN, x, y)
            touch(MotionEvent.ACTION_UP, x, y)
        }
        step {
            view.tableCards = tech.xvanturing.markdownengine.MdEngine.CARDS_NARROW
            // As wide as a phone, whatever the screen: on a tablet the table fits and stays one.
            view.layoutParams = view.layoutParams.apply { width = (360 * density).toInt() }
            view.setText(doc)
            view.scrollToY(0f)
        }
        step(200) {
            check(cards(), "a wide table shows as cards")
            val (x, y) = at(doc.indexOf("杰文斯") + 1)
            tap(x, y)
        }
        step(400) {
            val at = view.engine.selection[0]
            check(at in doc.indexOf("杰文斯")..doc.indexOf("杰文斯") + 3 && cards(), "a tap on a cell puts the caret there, still cards (at $at)")
            view.engine.select(doc.indexOf("杰文斯") + 3)
            view.onCreateInputConnection(EditorInfo())!!.commitText("等人", 1)
            check(view.text.contains("| 杰文斯等人 |") && cards(), "typing keeps the cards")
            // The empty cell: the line under this one.
            val r = view.engine.firstRect(view.text.indexOf("杰文斯"), 0)!!
            tap((r.left + 8f) * density, (r.top + (r.bottom - r.top) * 1.8f - view.scrollTop) * density)
        }
        step(400) {
            view.onCreateInputConnection(EditorInfo())!!.commitText("1871", 1)
            check(view.text.contains("| 杰文斯等人 | 1871") && cards(), "a tap on an empty cell, typed into it (${view.text.lines()[5]})")
            // The first card's header is the header row.
            val (x, y) = at(view.text.indexOf("提出者") + 1)
            tap(x, y)
        }
        step(400) {
            view.engine.select(view.text.indexOf("提出者") + 3)
            view.onCreateInputConnection(EditorInfo())!!.commitText("们", 1)
            check(view.text.contains("| 概念 | 提出者们 |") && cards(), "a header is edited in the first card (${view.text.lines()[2]})")
            view.clearFocus()
        }
        step(200) {
            check(cards(), "the editor without the focus: still cards")
            view.layoutParams = view.layoutParams.apply { width = android.view.ViewGroup.LayoutParams.MATCH_PARENT }
            view.requestFocus()
        }
    }

    /** Find and replace through the view and through the ready-made bar; Ctrl+F shows the bar. */
    private fun findAndReplace() {
        val doc = "第一段 苹果\n\n第二段 苹果 苹果\n\n第三段 香蕉\n"
        val first = doc.indexOf("苹果")
        val second = doc.indexOf("苹果", first + 1)
        val bar = MdFindBar(activity)
        step {
            view.editable = true
            view.setText(doc)
            check(view.find("苹果") == 3 && view.engine.selection.toList() == listOf(first, 2), "find counts the matches and selects the first (${view.findStatus}, ${view.engine.selection.toList()})")
            view.findNext()
            check(view.engine.selection[0] == second, "findNext selects the next match")
            view.findNext(backwards = true)
            check(view.engine.selection[0] == first && view.findStatus == (3 to 0), "and back (${view.findStatus})")
            check(view.replaceFound("梨") == 1 && view.findStatus.first == 2 && view.engine.selection[0] == doc.indexOf("苹果", first + 1) - 1, "replacing the match selects the next (${view.findStatus}, ${view.engine.selection.toList()})")
            check(view.replaceFound("梨", all = true) == 2 && view.text == doc.replace("苹果", "梨"), "replace all (${view.text.lines()})")
            view.engine.undo()
            view.engine.undo()
            check(view.text == doc, "each replacement is one undo step")
            view.endFind()
            check(view.findStatus.first == 0, "endFind ends the search")
            // As shown: across formatting, not in link addresses; inSource finds the markers.
            view.setText("**粗体**English，[文档](https://e.com/apple)\n")
            check(view.find("粗体English") == 1 && view.find("apple") == 0 && view.find("**", inSource = true) == 2, "find matches the text as shown (and the source with inSource)")
            view.engine.select(0, "**粗体**English".length)
            check(view.engine.selectedText == "**粗体**English" && view.engine.selectedShownText == "粗体English", "selectedShownText is the selection as shown (\"${view.engine.selectedShownText}\")")
            view.find("粗体English")
            view.replaceFound("X")
            check(view.text.startsWith("**X**，"), "replacing across formatting keeps the markers (${view.text.lines().first()})")
            view.setText(doc)
            // The bar: Ctrl+F shows it; typing searches; its buttons go to the next match and replace.
            bar.attach(view)
            view.dispatchKeyEvent(android.view.KeyEvent(0, 0, android.view.KeyEvent.ACTION_DOWN, android.view.KeyEvent.KEYCODE_F, 0, android.view.KeyEvent.META_CTRL_ON or android.view.KeyEvent.META_CTRL_LEFT_ON))
            check(bar.visibility == View.VISIBLE, "Ctrl+F shows the find bar")
            bar.queryField.setText("苹果")
            check(bar.countLabel.text.contains("3"), "typing in the bar searches (\"${bar.countLabel.text}\")")
            bar.nextButton.performClick()
            check(view.engine.selection[0] == second, "its next button selects the next match")
            bar.replaceField.setText("桃")
            bar.replaceAllButton.performClick()
            check(view.text == doc.replace("苹果", "桃") && bar.countLabel.text.isNotEmpty(), "its replace all (${view.text.lines()}, \"${bar.countLabel.text}\")")
            bar.closeButton.performClick()
            check(bar.visibility == View.GONE && view.findStatus.first == 0, "closing it ends the search")
            view.onFindRequest = null
        }
    }

    /** What a screen reader gets: an editor its source and caret, a reader the text without markers; moving by words / characters, setting the selection. */
    private fun screenReader() {
        val doc = "# 标题\n\n**粗体** hello world\n"
        fun move(v: MarkdownView, forward: Boolean, granularity: Int) = v.performAccessibilityAction(
            if (forward) AccessibilityNodeInfo.ACTION_NEXT_AT_MOVEMENT_GRANULARITY else AccessibilityNodeInfo.ACTION_PREVIOUS_AT_MOVEMENT_GRANULARITY,
            Bundle().apply { putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_MOVEMENT_GRANULARITY_INT, granularity) },
        )
        step {
            view.editable = true
            view.setText(doc)
            val info = view.createAccessibilityNodeInfo()
            check(info.className == "android.widget.EditText" && info.text?.toString() == doc && info.isEditable && info.isMultiLine, "an editor is an editable text for a screen reader, with its source (${info.className})")
            val hello = doc.indexOf("hello")
            view.engine.select(hello)
            move(view, true, AccessibilityNodeInfo.MOVEMENT_GRANULARITY_WORD)
            check(view.engine.selection.toList() == listOf(hello + 5, 0), "moving by a word puts the caret after hello (${view.engine.selection.toList()})")
            move(view, false, AccessibilityNodeInfo.MOVEMENT_GRANULARITY_CHARACTER)
            check(view.engine.selection[0] == hello + 4, "moving back by a character (${view.engine.selection.toList()})")
            check(view.createAccessibilityNodeInfo().textSelectionStart == hello + 4, "and the node reports the caret there")
            view.performAccessibilityAction(AccessibilityNodeInfo.ACTION_SET_SELECTION, Bundle().apply {
                putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, hello)
                putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, hello + 5)
            })
            check(view.engine.selectedText == "hello", "a screen reader sets the selection (\"${view.engine.selectedText}\")")
            // In the window (a view not attached gets no class name).
            val r = MarkdownStaticView(activity)
            r.markdown = doc
            activity.addContentView(r, android.view.ViewGroup.LayoutParams(android.view.ViewGroup.LayoutParams.MATCH_PARENT, android.view.ViewGroup.LayoutParams.WRAP_CONTENT))
            val ri = r.createAccessibilityNodeInfo()
            check(ri.className == "android.widget.TextView" && ri.text?.toString() == "标题\n粗体 hello world", "a reader gives the text shown, without markers (${ri.className}: \"${ri.text}\")")
            move(r, true, AccessibilityNodeInfo.MOVEMENT_GRANULARITY_WORD)
            check(r.createAccessibilityNodeInfo().textSelectionStart == 2, "a screen reader moves through a reader by words (${r.createAccessibilityNodeInfo().textSelectionStart})")
            (r.parent as? android.view.ViewGroup)?.removeView(r)
            r.close()
        }
    }

    /** Fold arrows are always shown on a touch screen; a tap on one folds the section (and again opens it) without moving the caret. */
    private fun folding() {
        val doc = "# 第一章\n\n内容一\n\n# 第二章\n\n内容二\n"
        var told: IntArray? = null
        var caret = 0
        fun arrow(): Pair<Float, Float> {
            val r = view.engine.firstRect(doc.indexOf("第一章"), 0)!!
            val x = view.engine.contentX - 16f * 0.95f
            return (x * density + view.paddingLeft) to (((r.top + r.bottom) / 2f - view.scrollTop) * density + view.paddingTop)
        }
        step {
            view.editable = true
            view.setText(doc)
            view.onFoldChange = { told = it }
            view.engine.select(doc.indexOf("内容二"))
            caret = view.engine.selection[0]
            val (x, y) = arrow()
            touch(MotionEvent.ACTION_DOWN, x, y)
            touch(MotionEvent.ACTION_UP, x, y)
        }
        step(400) {
            val hidden = view.engine.rangeRects(doc.indexOf("内容一"), 3).isEmpty()
            check(view.engine.folds.toList() == listOf(0) && hidden, "a tap on a heading's arrow folds its section (${view.engine.folds.toList()}, 内容一 hidden: $hidden)")
            check(view.engine.selection[0] == caret && view.handles != MarkdownView.Handles.CARET, "the caret stays where it was, no handle (${view.engine.selection.toList()})")
            check(told?.toList() == listOf(0), "onFoldChange gets the folded headings (${told?.toList()})")
            val (x, y) = arrow()
            touch(MotionEvent.ACTION_DOWN, x, y)
            touch(MotionEvent.ACTION_UP, x, y)
        }
        step(400) {
            check(view.engine.folds.isEmpty() && view.engine.rangeRects(doc.indexOf("内容一"), 3).isNotEmpty(), "a second tap opens it (${view.engine.folds.toList()})")
            view.onFoldChange = null
        }
    }

    /** Custom blocks: the provider's view over the block; touches it ignores put the caret in the source; it can write the source back; a drag on it scrolls. */
    private fun customBlocks() {
        val doc = "前面\n\n```anim\nstep 1\nstep 2\n```\n\n后面\n" + (1..40).joinToString("") { "\n段落 $it\n" }
        var ctx: MdCustomBlockContext? = null
        var top0 = 0
        step {
            view.editable = true
            view.customBlocks = MdCustomBlocks().register("anim", object : MdCustomBlockProvider {
                override fun height(source: String, width: Float) = 120f
                override fun createView(context: android.content.Context, source: String, width: Float, block: MdCustomBlockContext): View {
                    ctx = block
                    return View(context).apply { setBackgroundColor(0x2200AA00) }
                }
            })
            view.setText(doc)
            view.scrollToY(0f)
        }
        step(200) {
            val child = view.getChildAt(0)
            check(view.childCount == 1 && child != null && kotlin.math.abs(child.height - 120 * density) <= 2, "a custom block gets the provider's view, as tall as it said (${view.childCount} views, ${child?.height})")
            top0 = child?.top ?: 0
            touch(MotionEvent.ACTION_DOWN, child.left + 20 * density, child.top + 20 * density)
            touch(MotionEvent.ACTION_UP, child.left + 20 * density, child.top + 20 * density)
        }
        step(300) {
            val s = view.engine.selection[0]
            val inSource = s >= doc.indexOf("step 1") && s <= doc.indexOf("step 2") + 6
            val child = view.getChildAt(0)
            check(inSource && child != null && child.top > top0, "a tap the view does not take puts the caret in the block's source, shown above the result (caret $s, view ${top0} → ${child?.top})")
            ctx?.replaceSource("step 1\nstep 2\nstep 3")
            check(view.text.contains("step 3\n```"), "the view writes its source back")
            view.engine.undo()
            check(view.text == doc, "and one undo restores it")
            view.engine.select(0)
            view.relayout(force = true)
            view.scrollToY(0f)
        }
        step(200) {
            val child = view.getChildAt(0)
            val (x, y) = (child.left + child.width / 2f) to (child.top + child.height / 2f)
            touch(MotionEvent.ACTION_DOWN, x, y)
            for (k in 1..8) touch(MotionEvent.ACTION_MOVE, x, y - k * 40 * density)
            touch(MotionEvent.ACTION_UP, x, y - 320 * density)
        }
        step(300) {
            check(view.scrollTop > 100, "a drag that starts on a custom block's view scrolls the editor (top ${view.scrollTop})")
            view.customBlocks = null
            view.editable = false
        }
    }

    /** How wide `[[书名#page=152]]` is drawn (all its pieces, wherever the line breaks). */
    private fun linkWidth(doc: String): Float {
        val a = doc.indexOf("[[书名")
        return view.engine.rangeRects(a, doc.indexOf("]]", a) + 2 - a).sumOf { it.width().toDouble() }.toFloat()
    }

    /** `[[…]]`: the host says what each target is; a tap opens it; a mouse over it shows its hover text. */
    private fun wikiLinks() {
        val asked = ArrayList<String>()
        val doc = "见 [[读书笔记]] 和 [[没有的笔记]]，还有 [[书名#page=152]]。\n"
        var opened: MdLink? = null
        var before = 0f
        step {
            view.onLinkClick = { opened = it; true }
            view.setText(doc)
            before = linkWidth(doc)
            view.resolveWiki = { t ->
                asked += t
                when (t) {
                    "读书笔记" -> MdWikiInfo(true, tooltip = "读书笔记：12 条批注")
                    "书名#page=152" -> MdWikiInfo(true, display = "p.152")
                    else -> MdWikiInfo(false)
                }
            }
        }
        step(200) {
            check(asked == listOf("读书笔记", "没有的笔记", "书名#page=152"), "resolveWiki is asked about each target once ($asked)")
            val after = linkWidth(doc)
            check(after < before - 10, "the display text the host gives replaces the target (width of [[书名#page=152]]: $before → $after)")
            val (x, y) = at(doc.indexOf("读书") + 1)
            touch(MotionEvent.ACTION_DOWN, x, y)
            touch(MotionEvent.ACTION_UP, x, y)
        }
        step(400) {
            check(opened == MdLink(true, "读书笔记"), "a tap on a [[link]] opens it as a note ($opened)")
            val (x, y) = at(doc.indexOf("读书") + 1)
            val ev = MotionEvent.obtain(SystemClock.uptimeMillis(), SystemClock.uptimeMillis(), MotionEvent.ACTION_HOVER_MOVE, x, y, 0)
            ev.source = InputDevice.SOURCE_MOUSE
            view.dispatchGenericMotionEvent(ev)
            ev.recycle()
            check(view.tooltipText?.toString() == "读书笔记：12 条批注", "a mouse over a [[link]] shows its hover text (${view.tooltipText})")
            asked.clear()
            view.reloadWiki()
            check(asked.size == 3, "reloadWiki asks again ($asked)")
            view.resolveWiki = null
        }
    }

    /**
     * Ordinary links described by the host (an icon before exercise links) and, while editing,
     * addresses drawn as one icon: a tap on it calls onLinkUrlClick, the address written back keeps
     * the caret after the icon.
     */
    private fun linkInfos() {
        val ex = "unireader://open?ws=%2FUsers%2Fx&ex=09C0A673"
        val doc = "做题 [2024 #21]($ex) 和 [网页](https://e.com/a)\n\n| 题 | 链接 |\n|---|---|\n| 1 | [2024 #21]($ex) |\n"
        val asked = ArrayList<String>()
        var clicked: MdLinkUrlClick? = null
        val wasEditable = view.editable
        val paren = doc.indexOf("($ex)")
        step {
            view.editable = true
            view.onLinkClick = { true }
            view.setText(doc)
            view.resolveLink = { t ->
                asked += t
                if (t.startsWith("unireader:")) MdLinkInfo(tooltip = "做对了", icon = android.graphics.drawable.ColorDrawable(0xFF2E7D32.toInt()).apply { setBounds(0, 0, 10, 10) }) else null
            }
            view.collapseLinkUrls = true
            view.onLinkUrlClick = { clicked = it; true }
        }
        step(200) {
            check(asked == listOf(ex, "https://e.com/a"), "resolveLink is asked about each address once ($asked)")
            check(view.engine.linkInfoTooltip(ex) == "做对了", "the link's hover text is kept")
            // Into the link: its address is one icon.
            view.engine.select(doc.indexOf("2024") + 2)
            view.relayout(force = true)
        }
        step(200) {
            val r = view.engine.rangeRects(paren, ex.length + 2)
            check(r.size == 1 && r[0].width() < 30f, "the address is drawn as one small icon (${r.map { it.width() }})")
            if (r.isNotEmpty()) {
                val x = r[0].centerX() * density
                val y = (r[0].centerY() - view.scrollTop) * density
                touch(MotionEvent.ACTION_DOWN, x, y)
                touch(MotionEvent.ACTION_UP, x, y)
            }
        }
        step(400) {
            val c = clicked
            check(c != null && c.url == ex && c.urlStart == paren + 1 && c.urlLength == ex.length && c.start == paren && c.rect.width() > 0f,
                "a tap on the icon calls onLinkUrlClick with the address, its range and the icon's rect (${c?.url} ${c?.urlStart} ${c?.rect})")
            check(view.engine.selection.toList() == listOf(paren + ex.length + 2, 0), "a tap on the icon puts the caret after it (${view.engine.selection.toList()})")
            val ex2 = "unireader://open?ex=NEW"
            view.replace(paren + 1, ex.length, ex2)
            check(view.text.contains("[2024 #21]($ex2)") && view.engine.selection.toList() == listOf(paren + ex2.length + 2, 0),
                "replace of the address keeps the caret after the icon (${view.engine.selection.toList()})")
            check(view.engine.rangeRects(paren, ex2.length + 2).let { it.size == 1 && it[0].width() < 30f }, "the new address is an icon too")
            asked.clear()
            view.reloadLinks()
            check(asked.contains(ex) && asked.contains(ex2), "reloadLinks asks again ($asked)")
            view.collapseLinkUrls = false
            check(view.engine.rangeRects(paren, ex2.length + 2).sumOf { it.width().toDouble() } > 60.0, "collapseLinkUrls off: the address is text")
            view.resolveLink = null
            view.onLinkUrlClick = null
            view.onLinkClick = null
            view.editable = wasEditable
        }
    }

    /** The properties panel: a tap on its header collapses it (and tells the host); setting it; the empty bar. */
    private fun properties() {
        val doc = "---\ntitle: 笔记\ntags: 读书\n---\n\n正文\n"
        val seen = ArrayList<Boolean>()
        var openH = 0f
        step {
            // In a reader (as in a note card): a tap elsewhere in the panel does not open its YAML.
            view.editable = false
            view.setText(doc)
            view.onPropertiesCollapsedChange = { seen += it }
            openH = view.engine.docHeight
            // The triangle and label at the left of the panel's header: tap along it until it collapses.
            run probe@{
                for (dy in 0..80 step 4) for (dx in 0..40 step 6) {
                    view.tap(view.engine.contentX + dx, dy.toFloat())
                    if (view.propertiesCollapsed) return@probe
                }
            }
        }
        step(200) {
            check(view.propertiesCollapsed && seen == listOf(true) && view.engine.docHeight < openH - 10, "a tap on the properties header collapses the panel and calls onPropertiesCollapsedChange ($seen, height $openH → ${view.engine.docHeight})")
            view.propertiesCollapsed = false
            check(seen == listOf(true) && kotlin.math.abs(view.engine.docHeight - openH) < 1, "propertiesCollapsed = false opens it without calling back (${view.engine.docHeight})")
            view.onPropertiesCollapsedChange = null
            view.editable = true
            view.setText("正文\n")
            val h0 = view.engine.docHeight
            view.showsEmptyPropertiesBar = true
            check(view.engine.docHeight > h0 + 10, "showsEmptyPropertiesBar shows the empty bar ($h0 → ${view.engine.docHeight})")
            check(view.engine.addProperty() && view.text.startsWith("---\n"), "addProperty starts the front matter (${view.text.lines().take(2)})")
            view.showsEmptyPropertiesBar = false
        }
    }

    /** Copy and paste, HTML from other apps, pictures (pasted and from the keyboard). */
    private fun pasting() {
        val cm = activity.getSystemService(ClipboardManager::class.java)
        val first = "**粗体** 和 [链接](https://e.com)"
        val doc = "$first\n\n尾\n"
        val stored = ArrayList<MdPastedImage>()
        val png = java.io.File(activity.cacheDir, "pasted.png")
        fun receive(clip: ClipData, plain: Boolean = false): ContentInfo? =
            view.performReceiveContent(ContentInfo.Builder(clip, ContentInfo.SOURCE_CLIPBOARD).setFlags(if (plain) ContentInfo.FLAG_CONVERT_TO_PLAIN_TEXT else 0).build())
        step {
            view.setText(doc)
            view.engine.select(0, first.length)
            view.contextAction(android.R.id.copy)
            val c = cm.primaryClip
            val item = c?.getItemAt(0)
            check(item?.text == first && item.htmlText?.contains("href=\"https://e.com\"") == true && c.description.extras?.getBoolean(MarkdownView.MARKDOWN_FLAVOUR) == true,
                "copy puts the Markdown on the clipboard with HTML next to it (${item?.htmlText?.take(90)})")
            view.engine.select(view.text.length)
            view.contextAction(android.R.id.paste)
            check(view.text == doc + first, "what these views copied pastes back as its Markdown (${view.text.lines().last()})")
            // HTML from another app (a web page): converted; as plain text: the words.
            cm.setPrimaryClip(ClipData.newHtmlText("web", "Bold and link", "<p><b>Bold</b> and <a href=\"https://e.com\">link</a></p>"))
            view.setText("尾\n")
            view.contextAction(android.R.id.paste)
            check(view.text.startsWith("**Bold** and [link](https://e.com)"), "HTML from another app pastes as Markdown (${view.text.lines().first()})")
            view.setText("尾\n")
            view.contextAction(android.R.id.pasteAsPlainText)
            check(view.text.startsWith("Bold and link"), "paste as plain text takes the words (${view.text.lines().first()})")
            view.setText("```\n\n```\n")
            view.engine.select(4)
            view.contextAction(android.R.id.paste)
            check(view.text == "```\nBold and link\n```\n", "in a code block the plain text is pasted (${view.text.replace("\n", "⏎")})")
            // Pictures: the host stores them and says what to write.
            java.io.FileOutputStream(png).use { Bitmap.createBitmap(4, 4, Bitmap.Config.ARGB_8888).compress(Bitmap.CompressFormat.PNG, 100, it) }
            view.onPasteImage = { stored += it; "assets/my pic.png" }
            view.setText("尾\n")
            val picture = ClipData(ClipDescription("picture", arrayOf("image/png")), ClipData.Item(Uri.fromFile(png)))
            check(receive(picture) == null && view.text.startsWith("![](<assets/my pic.png>)") && stored.singleOrNull()?.fileExtension == "png",
                "a pasted picture goes to onPasteImage and is written as ![](…) (${view.text.lines().first()}, ${stored.map { it.mimeType }})")
            view.setText("尾\n")
            val both = ClipData(ClipDescription("mixed", arrayOf("text/plain", "image/png")), ClipData.Item("文字")).apply { addItem(ClipData.Item(Uri.fromFile(png))) }
            receive(both)
            check(view.text == "文字尾\n" && stored.size == 1, "text next to a picture: the text is pasted (${view.text.replace("\n", "⏎")})")
            view.onPasteImageMarkdown = { "![[${it.uri.lastPathSegment}]]" }
            view.setText("尾\n")
            receive(picture)
            check(view.text.startsWith("![[pasted.png]]"), "onPasteImageMarkdown is written as given (${view.text.lines().first()})")
            view.onPasteImageMarkdown = null
            view.onPasteImage = null
            view.setText("尾\n")
            check(receive(picture) != null && view.text == "尾\n", "without onPasteImage a picture is not taken")
            // Pictures from the keyboard (stickers, GIFs): the input method is told they are taken.
            view.onPasteImage = { stored += it; "kb.gif" }
            val ei = EditorInfo()
            val ic = view.onCreateInputConnection(ei)!!
            check(ei.contentMimeTypes?.contains("image/*") == true, "the input method is told pictures are taken (${ei.contentMimeTypes?.toList()})")
            val info = InputContentInfo(Uri.parse("content://tech.xvanturing.markdownengine.demo.none/sticker.gif"), ClipDescription("sticker", arrayOf("image/gif")))
            check(ic.commitContent(info, 0, null) && view.text.startsWith("![](kb.gif)") && stored.last().fileExtension == "gif",
                "a picture from the keyboard goes to onPasteImage (${view.text.lines().first()})")
            view.onPasteImage = null
            val plainEi = EditorInfo()
            view.onCreateInputConnection(plainEi)
            check(plainEi.contentMimeTypes == null, "without onPasteImage the input method is not offered pictures")
        }
    }

    /** Spell checking with the system's checker: underlined words, the suggestions menu, the word being typed. */
    private fun spelling() {
        val doc = "This sentense has one mistake.\n\n中文段落里的 English words 不标。\n\n`codde` 不查。\n"
        val tsm = activity.getSystemService(TextServicesManager::class.java)
        var available = false
        step {
            // Is there a spell checker at all (none on some devices, or turned off)?
            val probe = tsm?.newSpellCheckerSession(null, null, object : SpellCheckerSession.SpellCheckerSessionListener {
                override fun onGetSuggestions(results: Array<out SuggestionsInfo>?) {}
                override fun onGetSentenceSuggestions(results: Array<out SentenceSuggestionsInfo>?) {}
            }, true)
            available = probe != null
            probe?.close()
            view.setText(doc)
            view.requestFocus()
        }
        step(2000) {
            if (!available) {
                out.append("- skipped: no spell checker on this device (spell checking)\n")
                return@step
            }
            val words = view.misspelledWords.map { doc.substring(it.first, it.last + 1) }
            check(words == listOf("sentense"), "the system's spell checker underlines the misspelled word, not Chinese or code ($words)")
            // A word being typed is left alone until the caret leaves it.
            view.engine.select(doc.indexOf("mistake.") + "mistake".length)
            view.onCreateInputConnection(EditorInfo())!!.commitText(" wrng", 1)
        }
        step(1500) {
            if (!available) return@step
            val words = view.misspelledWords.map { view.text.substring(it.first, it.last + 1) }
            check("wrng" !in words, "the word being typed is not underlined ($words)")
            view.onCreateInputConnection(EditorInfo())!!.commitText(" ", 1)
        }
        fun tapWord(w: String) {
            val r = view.engine.firstRect(view.text.indexOf(w) + 2, 0)!!
            val (x, y) = r.left * density to ((r.top + r.bottom) / 2f - view.scrollTop) * density
            touch(MotionEvent.ACTION_DOWN, x, y)
            touch(MotionEvent.ACTION_UP, x, y)
        }
        fun menuTitles(): List<String> = view.spellingMenu?.menu?.let { m -> (0 until m.size()).map { m.getItem(it).title.toString() } }.orEmpty()
        val ignore = activity.getString(tech.xvanturing.markdownengine.R.string.md_spell_ignore)
        var suggestion = ""
        step(1500) {
            if (!available) return@step
            val words = view.misspelledWords.map { view.text.substring(it.first, it.last + 1) }
            check("wrng" in words, "it is once the caret leaves it ($words)")
            tapWord("wrng")
        }
        step(500) {
            if (!available) return@step
            val titles = menuTitles()
            // The checker's suggestions come first (items 0 …), then Ignore.
            suggestion = view.spellingMenu?.menu?.findItem(0)?.title?.toString().orEmpty()
            check(suggestion.isNotEmpty() && ignore in titles, "a tap on it shows the checker's suggestions and Ignore ($titles)")
            if (suggestion.isNotEmpty()) view.spellingMenu!!.menu.performIdentifierAction(0, 0)
            view.spellingMenu?.dismiss()
            check(suggestion.isNotEmpty() && "wrng" !in view.text && " $suggestion " in view.text, "choosing a suggestion replaces the word (${view.text.lines().first()})")
        }
        step(1200) {
            if (!available) return@step
            tapWord("sentense")
        }
        step(500) {
            if (!available) return@step
            val menu = view.spellingMenu?.menu
            val item = menu?.let { m -> (0 until m.size()).map { m.getItem(it) }.firstOrNull { it.title == ignore } }
            if (item != null) menu.performIdentifierAction(item.itemId, 0)
            view.spellingMenu?.dismiss()
            val words = view.misspelledWords.map { view.text.substring(it.first, it.last + 1) }
            check(item != null && "sentense" !in words, "Ignore takes the underline away ($words)")
            view.spellCheck = false
            check(view.misspelledWords.isEmpty(), "spellCheck = false removes the underlines")
            view.spellCheck = true
        }
    }

    /** Pictures: a tap (a double tap in an editor) goes to onImageClick or the viewer; animated drawables play. */
    private fun pictures() {
        val doc = "前\n\n![图](pic.png)\n\n![动图](anim.gif)\n\n后\n"
        val bmp = Bitmap.createBitmap(120, 80, Bitmap.Config.ARGB_8888).apply { eraseColor(0xFF3366CC.toInt()) }
        val anim = android.graphics.drawable.AnimationDrawable().apply {
            addFrame(android.graphics.drawable.ColorDrawable(0xFFFF0000.toInt()).also { it.setBounds(0, 0, 60, 40) }, 60)
            addFrame(android.graphics.drawable.ColorDrawable(0xFF0000FF.toInt()).also { it.setBounds(0, 0, 60, 40) }, 60)
            isOneShot = false
        }
        // ColorDrawable has no size of its own: wrap it in one that says 60 × 40 (and counts draws).
        var draws = 0
        val sized = object : android.graphics.drawable.DrawableWrapper(anim), android.graphics.drawable.Animatable {
            override fun draw(canvas: android.graphics.Canvas) {
                draws++
                super.draw(canvas)
            }
            override fun getIntrinsicWidth() = 60
            override fun getIntrinsicHeight() = 40
            override fun start() = anim.start()
            override fun stop() = anim.stop()
            override fun isRunning() = anim.isRunning
        }
        var clicked: tech.xvanturing.markdownengine.MdImageClick? = null
        fun pictureAt(src: String): Pair<Int, android.graphics.RectF>? {
            for (y in 0..((view.engine.docHeight).toInt()) step 4) {
                val hit = view.engine.imageAt(view.engine.contentX + 10f, y.toFloat()) ?: continue
                if (view.engine.imageSource(hit.first) == src) return hit
            }
            return null
        }
        var tapped = 0f to 0f
        fun tapPicture(src: String) {
            val r = pictureAt(src)?.second ?: return
            tapped = (r.centerX() * density + view.paddingLeft) to ((r.centerY() - view.scrollTop) * density + view.paddingTop)
            touch(MotionEvent.ACTION_DOWN, tapped.first, tapped.second)
            touch(MotionEvent.ACTION_UP, tapped.first, tapped.second)
        }
        var drawsBefore = 0
        step {
            view.editable = false
            view.images = { if (it == "pic.png") bmp else null }
            view.imageDrawable = { if (it == "anim.gif") sized else null }
            view.setText(doc)
            view.onImageClick = { clicked = it; true }
            tapPicture("pic.png")
            drawsBefore = draws
        }
        step(400) {
            check(pictureAt("pic.png") != null && pictureAt("anim.gif") != null, "imageAt finds both pictures")
            check(clicked?.source == "pic.png" && (clicked?.rect?.width() ?: 0f) > 100f, "a tap on a picture in a reader calls onImageClick (${clicked?.source}, ${clicked?.rect})")
            val id = pictureAt("anim.gif")?.first ?: -1
            // Each frame draws it again (the reader has no caret blinking that would too).
            check(view.isImageAnimating(id) && draws - drawsBefore >= 3, "an animated drawable plays and is drawn at each frame (running ${view.isImageAnimating(id)}, ${draws - drawsBefore} draws)")
            // No handler: the built-in viewer.
            view.onImageClick = null
            tapPicture("pic.png")
        }
        step(400) {
            check(tech.xvanturing.markdownengine.MdImageViewer.current?.isShowing == true, "without onImageClick the picture opens in the viewer")
            tech.xvanturing.markdownengine.MdImageViewer.current?.dismiss()
            // An editor: a tap puts the caret there; a double tap opens the picture.
            view.editable = true
            view.onImageClick = { clicked = it; true }
            clicked = null
            tapPicture("anim.gif")
        }
        // The second tap of a double tap (at least 40 ms later), where the first was.
        step(120) {
            touch(MotionEvent.ACTION_DOWN, tapped.first, tapped.second)
            touch(MotionEvent.ACTION_UP, tapped.first, tapped.second)
        }
        step(400) {
            check(clicked?.source == "anim.gif", "a double tap on a picture in an editor calls onImageClick (${clicked?.source})")
            check(tech.xvanturing.markdownengine.MdImageViewer.current == null, "the viewer closed")
            view.onImageClick = null
            view.imageDrawable = null
            view.images = null
            view.setText("尾\n")
            check(!anim.isRunning, "a new document stops the animation")
        }
    }

    /**
     * MdTextBlock (a bubble drawn on a page's canvas): height, a line limit with "…", drawing into a
     * bitmap, a picture that arrives later; the views' maxLines; a picture asked for again after setText.
     */
    private fun textBlocks() {
        step {
            val long = "第一行文字，" + "很长的批注内容，".repeat(60)
            val block = tech.xvanturing.markdownengine.MdTextBlock(240f, 15f)
            block.markdown = long
            val full = block.height
            block.maxLines = 3
            val cut = block.height
            check(block.truncated && cut < full / 3 && cut > 15f * 3, "MdTextBlock: three lines of a long note ($cut of $full)")
            val bmp = android.graphics.Bitmap.createBitmap((240 * density).toInt(), (cut * density).toInt() + 1, android.graphics.Bitmap.Config.ARGB_8888)
            val c = android.graphics.Canvas(bmp)
            c.drawColor(android.graphics.Color.WHITE)
            c.scale(density, density)
            block.draw(c)
            runCatching { java.io.File(activity.filesDir, "textblock.png").outputStream().use { bmp.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it) } }
            // Ink on the last line, near its right end (the "…").
            val y = ((cut - 8f) * density).toInt()
            val inkRight = (bmp.width - 1 downTo 0).firstOrNull { bmp.getPixel(it, y) != android.graphics.Color.WHITE } ?: -1
            check(inkRight > bmp.width * 0.8, "MdTextBlock: the last line runs to its end with \"…\" (ink up to ${inkRight}px of ${bmp.width})")
            block.maxLines = 0
            check(!block.truncated && block.height == full, "MdTextBlock: no limit, the whole note")
            // Hidden content: a tap on the eye shows it (onChange, taller), elsewhere false.
            run {
                val hb = tech.xvanturing.markdownengine.MdTextBlock(240f, 15f)
                var ch = 0
                hb.onChange = { ch++ }
                hb.hideContent = true
                val src = "答：||F = ma||\n\n> [!hide] 答案\n> 加速度跟力成正比。\n"
                hb.markdown = src
                val h0 = hb.height
                val eye = hb.engine.firstRect(src.indexOf("||F"), "||F = ma||".length)
                check(eye != null && eye.width() < 40f, "MdTextBlock: hidden text is a small eye ($eye)")
                check(!hb.tap(1f, 1f), "MdTextBlock.tap off the eye: false")
                check(eye != null && hb.tap(eye.centerX(), eye.centerY()) && ch == 1, "MdTextBlock.tap on the eye: true, onChange ($ch)")
                val shown = hb.engine.firstRect(src.indexOf("F = ma"), 6)
                check(shown != null && shown.width() > 30f, "MdTextBlock: the answer is drawn after the tap ($shown)")
                hb.showAllHidden(true)
                check(hb.height > h0 + 15f && ch == 2, "MdTextBlock.showAllHidden: the callout opens (${h0} → ${hb.height})")
                hb.close()
            }
            // A picture that arrives later: null first, then reloadImages.
            val pic = android.graphics.Bitmap.createBitmap(200, 120, android.graphics.Bitmap.Config.ARGB_8888)
            var ready = false
            var asked = 0
            var changed = 0
            block.images = { asked++; if (ready) pic else null }
            block.onChange = { changed++ }
            block.markdown = "图：\n\n![](a.png)\n"
            val before = block.height
            ready = true
            block.reloadImages(listOf("a.png"))
            val after = block.height
            check(asked == 2 && changed == 1 && after > before + 50f, "MdTextBlock: reloadImages asks again and calls onChange ($asked asks, $changed changes, $before → $after)")
            // The look: smaller headings, a fixed text colour (a paper-coloured bubble).
            block.markdown = "# 标题\n\n## 小标题\n\n正文"
            val tall = block.height
            block.engine.setHeadingScales(floatArrayOf(1.15f, 1.1f, 1.05f, 1f, 1f, 1f))
            block.engine.setHeadingGaps(floatArrayOf(0.6f, 0.6f, 0.5f, 0.5f, 0.5f, 0.5f))
            block.engine.setThemeColor(tech.xvanturing.markdownengine.MdThemeColor.TEXT, 0xFF1F1F21.toInt())
            block.relayout()
            val compact = block.height
            val list = block.engine.paint(0f, compact)
            val colors = (0 until list.count).filter { list.cmds.getInt(it * 48) == 1 }.map { list.cmds.getInt(it * 48 + 4) }
            check(compact < tall * 0.85f && 0x1F1F21FF in colors, "theme overrides: smaller headings ($tall → $compact), text colour (${colors.map { Integer.toHexString(it) }.distinct()})")
            block.close()
        }
        step {
            // The view: maxLines, and a picture asked for again after setText (a reused list row).
            val r = MarkdownStaticView(activity)
            r.layout(0, 0, (300 * density).toInt(), 10)
            r.markdown = "很长的回复内容，".repeat(80)
            val full = r.heightForWidth((300 * density).toInt())
            r.maxLines = 2
            val two = r.heightForWidth((300 * density).toInt())
            check(r.truncated && two < full / 4, "MarkdownStaticView.maxLines: two lines (${two}px of ${full}px)")
            val pic = android.graphics.Bitmap.createBitmap(200, 120, android.graphics.Bitmap.Config.ARGB_8888)
            var asked = 0
            r.maxLines = 0
            r.images = { asked++; pic }
            r.markdown = "![](p.png)"
            r.markdown = "![](p.png)"
            check(asked == 2, "setText asks for its pictures again ($asked asks)")
            var later: android.graphics.Bitmap? = null
            r.images = { later }
            r.markdown = "![](q.png)"
            val h0 = r.heightForWidth((300 * density).toInt())
            later = pic
            r.reloadImages()
            val h1 = r.heightForWidth((300 * density).toInt())
            check(h1 > h0, "MarkdownView.reloadImages: the picture that arrived later is shown (${h0}px → ${h1}px)")
            // A wide table at a phone's width: cards (nothing scrolls sideways); every cell findable.
            val table = "| 概念 | 提出者 | 年代 | 主要内容 |\n|---|---|---|---|\n| 剩余价值 | 马克思 | 1867 | 工人在剩余劳动时间里创造的、被资本家无偿占有的价值 |\n"
            r.markdown = table
            val narrow = r.heightForWidth((320 * density).toInt())
            val cell = table.indexOf("无偿占有")
            val inside = r.engine.rangeRects(cell, 4).all { it.right <= 320f + 0.5f }
            check(!r.engine.scrollTable(10f, 30f, 200f) && inside, "a wide table at 320 dp shows as cards (no sideways scroll, cell inside: $inside)")
            r.tableCards = tech.xvanturing.markdownengine.MdEngine.CARDS_NEVER
            check(r.heightForWidth((320 * density).toInt()) < narrow && r.engine.scrollTable(10f, 30f, 200f), "tableCards = CARDS_NEVER: the table scrolls sideways")
            // A tap's source position (a blank's number in a passage); nothing past the line's end.
            val passage = "短文里的空 **(21)** 要点到。"
            r.markdown = passage
            r.heightForWidth((320 * density).toInt())
            val k = passage.indexOf("21")
            val q = r.engine.rangeRects(k, 1).first()
            val hit = r.positionAt(q.centerX() * density + r.paddingLeft, q.centerY() * density + r.paddingTop)
            val miss = r.positionAt(310 * density, q.centerY() * density + r.paddingTop)
            val ok = listOf("a \\xlongequal{x} b", "\\begin{cases} 1 & x>0 \\\\ 0 & x \\le 0 \\end{cases}", "\\boxed{x}").map { tech.xvanturing.markdownengine.MdEngine.mathError(it, true) }
            val bad = tech.xvanturing.markdownengine.MdEngine.mathError("\\frac{1}", true)
            check(ok.all { it == null } && !bad.isNullOrEmpty(), "MdEngine.mathError: null for formulas RaTeX lays out ($ok), its message otherwise ($bad)")
            check(hit == k && miss == null, "positionAt: the character under a tap ($hit, wanted $k), null past the line's end ($miss)")
            r.close()
        }
    }

    /** MdSvg: an SVG decoded to a drawable of its own size, drawn in the view. */
    private fun svg() {
        val src = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"120\" height=\"60\"><rect width=\"120\" height=\"60\" fill=\"#1971C2\"/></svg>"
        val noSize = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 40 20\"><rect width=\"40\" height=\"20\" fill=\"red\"/></svg>"
        step {
            val d = tech.xvanturing.markdownengine.MdSvg.decode(src.byteInputStream())
            check(d != null && d.intrinsicWidth == 120 && d.intrinsicHeight == 60, "MdSvg decodes an SVG at its own size (${d?.intrinsicWidth} × ${d?.intrinsicHeight})")
            val v = tech.xvanturing.markdownengine.MdSvg.decode(noSize.byteInputStream())
            check(v?.intrinsicWidth == 40 && v.intrinsicHeight == 20, "without width and height: its viewBox (${v?.intrinsicWidth} × ${v?.intrinsicHeight})")
            check(tech.xvanturing.markdownengine.MdSvg.decode("not svg".byteInputStream()) == null, "something else is not decoded")
            check(tech.xvanturing.markdownengine.MdSvg.isSvg("a/logo.svg?v=2") && !tech.xvanturing.markdownengine.MdSvg.isSvg("logo.png"), "isSvg")
            // In the view: drawn where the engine put it, scaled as vectors.
            if (d != null) {
                val bmp = Bitmap.createBitmap(240, 120, Bitmap.Config.ARGB_8888)
                val c = android.graphics.Canvas(bmp)
                c.scale(2f, 2f)
                d.setBounds(0, 0, 120, 60)
                d.draw(c)
                val px = bmp.getPixel(200, 100)
                check(android.graphics.Color.blue(px) > 150 && android.graphics.Color.red(px) < 80, "it draws scaled (${Integer.toHexString(px)})")
            }
            view.editable = false
            view.imageDrawable = { s -> if (tech.xvanturing.markdownengine.MdSvg.isSvg(s)) tech.xvanturing.markdownengine.MdSvg.decode(src.byteInputStream()) else null }
            view.setText("前\n\n![标志](logo.svg)\n\n后\n")
            var found: android.graphics.RectF? = null
            for (y in 0..view.engine.docHeight.toInt() step 3) {
                val hit = view.engine.imageAt(view.engine.contentX + 10f, y.toFloat()) ?: continue
                found = hit.second
                break
            }
            check(found != null && kotlin.math.abs(found.width() - 120f) < 0.5f, "an SVG in a document has its own size ($found)")
            view.imageDrawable = null
            view.editable = true
        }
    }

    /** MdVault: pictures found anywhere in a notes folder by name. */
    private fun vault() {
        step {
            val root = java.io.File(activity.cacheDir, "vault").apply { deleteRecursively() }
            for (p in listOf("notes/doc.md", "attachments/cat.png", "other/img/dog.png", "notes/dup.png", "x/dup.png", ".obsidian/hidden.png")) {
                java.io.File(root, p).apply { parentFile?.mkdirs() }.writeText("x")
            }
            val notes = java.io.File(root, "notes")
            val v = tech.xvanturing.markdownengine.MdVault(root)
            val rel = { f: java.io.File? -> f?.path?.removePrefix(root.canonicalPath) ?: "null" }
            check(rel(v.find("cat.png", notes)) == "/attachments/cat.png", "MdVault finds a picture by name (${rel(v.find("cat.png", notes))})")
            check(rel(v.find("img/dog.png")) == "/other/img/dog.png" && v.find("zz/dog.png") == null, "a path written in part matches the end of the file's path")
            check(rel(v.find("dup.png", notes)) == "/notes/dup.png", "of two with one name, the one in the document's folder")
            check(v.find("hidden.png") == null && v.find("missing.png") == null && v.find("../cat.png") == null && v.find("doc.md") == null, "hidden folders, missing files, .. and non-pictures are not found")
            root.deleteRecursively()
        }
    }

    /** Text in an embedded note: a long press selects a word there, the menu copies it. */
    private fun embedSelection() {
        val cm = activity.getSystemService(ClipboardManager::class.java)
        var spot = 0f to 0f
        step {
            view.editable = false
            view.resolveEmbed = { "第一段文字 hello world 在笔记里。" }
            view.setText("前面的段落\n\n![[笔记]]\n\n后面的段落\n")
            // Where the note's "hello" is: the point whose double press selects it.
            run find@{
                for (y in 0..view.engine.docHeight.toInt() step 3) {
                    for (x in 20..300 step 6) {
                        view.engine.pointer(true, view.engine.contentX + x, y.toFloat(), clicks = 2)
                        if (view.engine.selectedText == "hello") {
                            spot = (view.engine.contentX + x) * density + view.paddingLeft to (y - view.scrollTop) * density + view.paddingTop
                            return@find
                        }
                    }
                }
            }
            view.engine.pointer(true, 1f, 1f)
            touch(MotionEvent.ACTION_DOWN, spot.first, spot.second)
        }
        step(900) { touch(MotionEvent.ACTION_UP, spot.first, spot.second) }
        step(300) {
            check(view.engine.selectedText == "hello" && view.engine.asideSelection != null, "a long press in an embedded note selects a word there (\"${view.engine.selectedText}\")")
            check(view.handles == MarkdownView.Handles.NONE, "without handles (${view.handles})")
            view.contextAction(android.R.id.copy)
            check(cm.primaryClip?.getItemAt(0)?.text == "hello", "the menu's Copy copies it (${cm.primaryClip?.getItemAt(0)?.text})")
            view.resolveEmbed = null
            view.editable = true
        }
    }

    /** Readers in a list: measured to their content; the list scrolls; tables, links, tags, selection work. */
    private fun staticViews(table: String, cells: List<String>) {
        val scroll = ScrollView(activity)
        val col = LinearLayout(activity).apply { orientation = LinearLayout.VERTICAL }
        val messages = listOf(
            "短的一条。",
            "这一条长一些：" + "很长的回复内容，".repeat(400),
            "看 [这个链接](https://example.com/b) 和标签 #读书 。",
            table,
            "最后一条，下面是输入框。",
        )
        val readers = messages.map { m ->
            MarkdownStaticView(activity).apply {
                // The swipe below needs a table that scrolls (on a phone a wide one would be cards).
                tableCards = tech.xvanturing.markdownengine.MdEngine.CARDS_NEVER
                markdown = m
                // As a bubble would: the text inside the padding.
                val pad = (10 * density).toInt()
                setPadding(pad, pad, pad, pad)
            }
        }
        val input = EditText(activity)
        var menuAsked: Pair<Int, Int>? = null
        @Suppress("UNUSED_VARIABLE") var menuRan = false
        var link: MdLink? = null
        var tag: String? = null
        step {
            readers.forEach { r ->
                col.addView(r, LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply { bottomMargin = (12 * density).toInt() })
            }
            col.addView(input)
            scroll.addView(col)
            readers[2].onLinkClick = { link = it; true }
            readers[2].onTagClick = { tag = it }
            activity.setContentView(scroll)
            input.requestFocus()
        }
        step(500) {
            val ok = readers.all { it.height > 0 && kotlin.math.abs(it.height - it.heightForWidth(it.width)) <= 1 }
            check(ok, "a reader is as tall as its text (${readers.map { it.height }})")
            check(readers[1].height > readers[0].height * 5, "a long reply is taller than a short one (${readers[0].height} / ${readers[1].height})")
        }
        // Where a point of a reader is in the scroll view.
        // (x, y in document pixels of the reader, inside its padding.)
        fun inScroll(r: View, x: Float, y: Float): Pair<Float, Float> {
            val a = IntArray(2).also { r.getLocationInWindow(it) }
            val b = IntArray(2).also { scroll.getLocationInWindow(it) }
            return (a[0] - b[0] + r.paddingLeft + x) to (a[1] - b[1] + r.paddingTop + y)
        }
        fun send(action: Int, p: Pair<Float, Float>) {
            if (action == MotionEvent.ACTION_DOWN) downTime = SystemClock.uptimeMillis()
            val ev = MotionEvent.obtain(downTime, SystemClock.uptimeMillis(), action, p.first, p.second, 0)
            scroll.dispatchTouchEvent(ev)
            ev.recycle()
        }
        // A vertical drag over a reader scrolls the list.
        step {
            val start = inScroll(readers[1], readers[1].width / 2f, readers[1].height * 0.6f)
            send(MotionEvent.ACTION_DOWN, start)
            for (k in 1..10) send(MotionEvent.ACTION_MOVE, start.first to start.second - k * 60 * density)
            send(MotionEvent.ACTION_UP, start.first to start.second - 600 * density)
        }
        var scrolled = 0
        step(600) {
            scrolled = scroll.scrollY
            check(scrolled > 0, "a vertical drag over a reader scrolls the list (scrollY $scrolled; content ${col.height}, list ${scroll.height})")
            scroll.scrollTo(0, readers[3].top - (40 * density).toInt())
        }
        // A sideways swipe over its wide table scrolls the table, not the list.
        val t = readers[3]
        val last = table.indexOf(cells[7])
        step(300) {
            scrolled = scroll.scrollY
            val r = t.engine.firstRect(table.indexOf(cells[0]), 0)!!
            val start = inScroll(t, t.width * 0.8f, (r.top + r.bottom) / 2f * density)
            send(MotionEvent.ACTION_DOWN, start)
            for (k in 1..40) send(MotionEvent.ACTION_MOVE, start.first - k * t.width * 0.1f to start.second + k * 0.5f)
            send(MotionEvent.ACTION_UP, start.first - 40 * t.width * 0.1f to start.second + 20)
        }
        step(300) {
            val shown = t.engine.rangeRects(last, cells[7].length).isNotEmpty()
            check(shown && scroll.scrollY == scrolled, "a sideways swipe in a reader scrolls its table, not the list (last column shown: $shown, list ${scroll.scrollY} vs $scrolled)")
            scroll.scrollTo(0, 0)
        }
        // A tap on a link or a tag in a reader; a long press selects without taking the focus.
        fun tapAt(r: MarkdownStaticView, pos: Int) {
            val f = r.engine.firstRect(pos, 0)!!
            val p = inScroll(r, f.left * density + 4 * density, (f.top + f.bottom) / 2f * density)
            send(MotionEvent.ACTION_DOWN, p)
            send(MotionEvent.ACTION_UP, p)
        }
        val m = messages[2]
        step(300) { tapAt(readers[2], m.indexOf("这个")) }
        step(400) { tapAt(readers[2], m.indexOf("读书")) }
        step(400) {
            check(link?.target == "https://example.com/b", "a tap on a link in a reader in a list calls onLinkClick ($link)")
            check(tag == "读书", "a tap on a tag calls onTagClick ($tag)")
            readers[0].selectionMenuItems = { a, b -> menuAsked = a to b; listOf("高亮" to { menuRan = true }) }
            val f = readers[0].engine.firstRect(1, 0)!!
            send(MotionEvent.ACTION_DOWN, inScroll(readers[0], f.left * density + 4 * density, (f.top + f.bottom) / 2f * density))
        }
        step(900) {
            val f = readers[0].engine.firstRect(1, 0)!!
            send(MotionEvent.ACTION_UP, inScroll(readers[0], f.left * density + 4 * density, (f.top + f.bottom) / 2f * density))
        }
        step(300) {
            check(readers[0].engine.selectedText.isNotEmpty() && readers[0].handles == MarkdownView.Handles.SELECTION, "a long press in a reader selects a word (\"${readers[0].engine.selectedText}\")")
            val sel = readers[0].engine.selection
            check(menuAsked == sel[0] to sel[0] + sel[1], "the selection menu asks selectionMenuItems for the selected range ($menuAsked, selection ${sel.toList()})")
            // Not selectable: touches go to the parent.
            readers[4].selectable = false
            val f = readers[4].engine.firstRect(1, 0)!!
            val ev = MotionEvent.obtain(SystemClock.uptimeMillis(), SystemClock.uptimeMillis(), MotionEvent.ACTION_DOWN, f.left * density + 4 * density, (f.top + f.bottom) / 2f * density, 0)
            check(!readers[4].onTouchEvent(ev), "selectable = false: the view leaves touches to its parent")
            ev.recycle()
            check(input.hasFocus(), "the input field keeps the focus")
            readers.forEach { it.close() }
        }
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
