package tech.xvanturing.markdownengine.demo

import android.content.ClipData
import android.content.ClipboardManager
import android.graphics.Bitmap
import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.widget.FrameLayout
import tech.xvanturing.markdownengine.MarkdownView
import tech.xvanturing.markdownengine.MdCustomBlockContext
import tech.xvanturing.markdownengine.MdCustomBlockProvider
import tech.xvanturing.markdownengine.MdCustomBlocks
import tech.xvanturing.markdownengine.MdEngine

/**
 * Runs the editing scenarios (tests/editing/\*.cases, the format mdcore::testkit reads) through
 * the real editor view on Android, as the macOS demo's CaseRunner does on the Mac: named keys
 * (`<Enter>`, `<BS>`, arrows …) are key events (a hardware keyboard), typed characters and
 * `<Commit:…>` go through the input connection's commitText and `<Marked:…>` its
 * setComposingText (a soft keyboard / input method), `<Paste:…>` through the clipboard.
 *
 * Checks after every step that the caret has a rectangle; at the end the result (text and
 * selection) and that undoing everything restores the original.
 */
class CaseRunner(private val activity: MainActivity) {
    sealed class Key {
        data class Named(val code: Int, val shift: Boolean = false, val ctrl: Boolean = false, val alt: Boolean = false) : Key()
        data class Marked(val text: String) : Key()
        data class Commit(val text: String) : Key()
        data class Paste(val text: String) : Key()
        data class TableOp(val op: Int) : Key()
        data class Fold(val fold: Boolean) : Key()
        data object Undo : Key()
        data object Redo : Key()
        data object SelectAll : Key()
    }

    class Case(val line: Int) {
        var title = ""
        val options = HashMap<String, String>()
        var before = ""
        var after = ""
        var keys: List<Key> = emptyList()
    }

    private fun unescape(s: String): String {
        val out = StringBuilder()
        var i = 0
        while (i < s.length) {
            val c = s[i]
            if (c == '\\' && i + 1 < s.length) {
                out.append(when (val n = s[i + 1]) { 'n' -> '\n'; 't' -> '\t'; else -> n })
                i += 2
            } else {
                out.append(c)
                i++
            }
        }
        return out.toString()
    }

    private fun parseKeys(s: String): List<Key> {
        val keys = ArrayList<Key>()
        var i = 0
        while (i < s.length) {
            val c = s[i]
            if (c == '\\' && i + 1 < s.length) {
                keys += Key.Commit(when (val n = s[i + 1]) { 'n' -> "\n"; 't' -> "\t"; else -> n.toString() })
                i += 2
                continue
            }
            if (c != '<') {
                // A whole code point (an emoji is two chars).
                val cp = s.codePointAt(i)
                keys += Key.Commit(String(Character.toChars(cp)))
                i += Character.charCount(cp)
                continue
            }
            var j = i + 1
            val raw = StringBuilder()
            while (j < s.length && s[j] != '>') {
                if (s[j] == '\\' && j + 1 < s.length) {
                    raw.append(s[j]).append(s[j + 1])
                    j += 2
                    continue
                }
                raw.append(s[j])
                j++
            }
            require(j < s.length) { "unterminated <$raw" }
            i = j + 1
            val parts = raw.toString().split(":", limit = 2)
            val name = parts[0]
            val arg = parts.getOrNull(1)?.let { unescape(it) }
            val shift = name.startsWith("S-")
            val base = if (shift) name.removePrefix("S-") else name
            keys += when {
                base == "Enter" -> Key.Named(KeyEvent.KEYCODE_ENTER, shift)
                base == "Tab" -> Key.Named(KeyEvent.KEYCODE_TAB, shift)
                base == "BS" -> Key.Named(KeyEvent.KEYCODE_DEL)
                base == "Del" -> Key.Named(KeyEvent.KEYCODE_FORWARD_DEL)
                base == "M-BS" -> Key.Named(KeyEvent.KEYCODE_DEL, alt = true)
                base == "Left" -> Key.Named(KeyEvent.KEYCODE_DPAD_LEFT, shift)
                base == "Right" -> Key.Named(KeyEvent.KEYCODE_DPAD_RIGHT, shift)
                base == "Up" -> Key.Named(KeyEvent.KEYCODE_DPAD_UP, shift)
                base == "Down" -> Key.Named(KeyEvent.KEYCODE_DPAD_DOWN, shift)
                base == "Home" -> Key.Named(KeyEvent.KEYCODE_MOVE_HOME, shift)
                base == "End" -> Key.Named(KeyEvent.KEYCODE_MOVE_END, shift)
                base == "M-Left" -> Key.Named(KeyEvent.KEYCODE_DPAD_LEFT, shift, alt = true)
                base == "M-Right" -> Key.Named(KeyEvent.KEYCODE_DPAD_RIGHT, shift, alt = true)
                base == "DocStart" -> Key.Named(KeyEvent.KEYCODE_MOVE_HOME, shift, ctrl = true)
                base == "DocEnd" -> Key.Named(KeyEvent.KEYCODE_MOVE_END, shift, ctrl = true)
                base == "Marked" && arg != null -> Key.Marked(arg)
                base == "Commit" && arg != null -> Key.Commit(arg)
                base == "Paste" && arg != null -> Key.Paste(arg)
                base == "Undo" -> Key.Undo
                base == "Redo" -> Key.Redo
                base == "SelectAll" -> Key.SelectAll
                base == "TableOp" && arg != null -> Key.TableOp(arg.trim().toInt())
                base == "Fold" -> Key.Fold(true)
                base == "Unfold" -> Key.Fold(false)
                else -> throw IllegalArgumentException("unknown key <$raw>")
            }
        }
        return keys
    }

    private fun isDirective(l: String) =
        l.startsWith("===") || l == "before:" || l == "after:" || l.startsWith("keys:") || l.startsWith("ref:") || l.startsWith("options:")

    private fun blockText(lines: List<String>): String {
        val l = lines.toMutableList()
        while (l.lastOrNull() == "") l.removeAt(l.size - 1)
        val newline = l.lastOrNull() == "⏎"
        if (newline) l.removeAt(l.size - 1)
        return l.joinToString("\n") + if (newline) "\n" else ""
    }

    fun parse(src: String): List<Case> {
        val lines = src.split("\n")
        val cases = ArrayList<Case>()
        var i = 0
        while (i < lines.size) {
            if (!lines[i].startsWith("===")) {
                i++
                continue
            }
            val c = Case(i + 1)
            c.title = lines[i].trimStart('=').trim()
            i++
            while (i < lines.size && !lines[i].startsWith("===")) {
                val l = lines[i]
                when {
                    l.startsWith("options:") -> {
                        for (kv in l.removePrefix("options:").split(" ").filter { it.isNotEmpty() }) {
                            val p = kv.split("=", limit = 2)
                            c.options[p[0]] = p.getOrElse(1) { "on" }
                        }
                        i++
                    }
                    l.startsWith("keys:") -> {
                        c.keys = parseKeys(l.removePrefix("keys:").trim(' '))
                        i++
                    }
                    l == "before:" || l == "after:" -> {
                        i++
                        val start = i
                        while (i < lines.size && !isDirective(lines[i])) i++
                        val text = blockText(lines.subList(start, i))
                        if (l == "before:") c.before = text else c.after = text
                    }
                    else -> i++
                }
            }
            cases += c
        }
        return cases
    }

    /** Marked text → (plain text, selection start, length) in UTF-16. */
    private fun split(s: String): Triple<String, Int, Int> {
        val text = StringBuilder()
        var caret: Int? = null
        var a: Int? = null
        var f: Int? = null
        for (ch in s) {
            when (ch) {
                '‸' -> caret = text.length
                '⟦' -> a = text.length
                '⟧' -> f = text.length
                else -> text.append(ch)
            }
        }
        caret?.let { return Triple(text.toString(), it, 0) }
        if (a != null && f != null) return Triple(text.toString(), minOf(a, f), kotlin.math.abs(f - a))
        return Triple(text.toString(), text.length, 0)
    }

    private fun marked(text: String, start: Int, len: Int): String {
        val lo = start.coerceAtMost(text.length)
        val hi = (start + len).coerceAtMost(text.length)
        if (len == 0) return text.substring(0, lo) + "‸" + text.substring(lo)
        return text.substring(0, lo) + "⟦" + text.substring(lo, hi) + "⟧" + text.substring(hi)
    }

    /** Runs every scenario file in the assets' editing folder; returns the report. */
    fun runAll(): String {
        val out = StringBuilder()
        var pass = 0
        var fail = 0
        var skip = 0
        val files = activity.assets.list("editing").orEmpty().filter { it.endsWith(".cases") }.sorted()
        for (name in files) {
            val cases = try {
                parse(activity.asset("editing/$name"))
            } catch (e: Exception) {
                fail++
                out.append("✗ $name: ${e.message}\n")
                continue
            }
            for (c in cases) {
                val problems = try {
                    runCase(c)
                } catch (e: Exception) {
                    listOf("crashed: $e")
                }
                if (problems.isEmpty()) {
                    pass++
                    out.append("✓ $name: ${c.title}\n")
                } else {
                    fail++
                    out.append("✗ $name: ${c.title} (line ${c.line})\n")
                    problems.forEach { out.append("  - ").append(it).append('\n') }
                }
            }
        }
        out.append("android key-path scenarios: $pass passed, $fail failed, $skip skipped\n")
        return out.toString()
    }

    private fun runCase(c: Case): List<String> {
        val problems = ArrayList<String>()
        val (text, selStart, selLen) = split(c.before)
        val (wantText, wantStart, wantLen) = split(c.after)
        val root = activity.window.decorView.findViewById<FrameLayout>(android.R.id.content).getChildAt(0) as FrameLayout
        val view = MarkdownView(activity)
        val engine = view.engine
        // As on the Mac: a 700 × 600 editor, 15 pt text.
        engine.setTheme(false, 15f)
        view.revealMarkers = c.options["reveal"] != "off"
        engine.setAutoPair(c.options["auto_pair"] != "off")
        engine.setCjkLatinSpacing(c.options["cjk"] == "on")
        // `link_urls=collapse`: links' addresses drawn as icons (as mdcore::testkit has it).
        view.collapseLinkUrls = c.options["link_urls"] == "collapse"
        // `long_math=10`: formulas longer than 10 characters collapsed (as mdcore::testkit has it).
        view.hideContent = c.options["hide"] == "on"
        c.options["long_math"]?.toIntOrNull()?.let {
            view.longMathLength = it
            view.collapseLongMath = true
        }
        // ![[note]] boxes, as mdcore::testkit has them (no note given).
        view.resolveEmbed = { null }
        // `custom=anim:80`: a custom block language measured at 80 pt (as mdcore::testkit does).
        c.options["custom"]?.let { v ->
            val parts = v.split(":")
            val h = parts.getOrNull(1)?.toFloatOrNull() ?: 60f
            view.customBlocks = MdCustomBlocks().register(parts[0], object : MdCustomBlockProvider {
                override fun height(source: String, width: Float) = h
                override fun createView(context: android.content.Context, source: String, width: Float, block: MdCustomBlockContext) = View(context)
            })
        }
        // `images=WxH`: every picture has that size; `images=missing`: none can be loaded.
        c.options["images"]?.let { v ->
            val p = v.split("x").mapNotNull { it.toIntOrNull() }
            view.images = { if (p.size == 2) Bitmap.createBitmap(p[0], p[1], Bitmap.Config.ARGB_8888) else null }
        }
        val density = activity.resources.displayMetrics.density
        // `cards=320`: 320 wide, wide tables as cards (as mdcore::testkit has it).
        val cards = c.options["cards"]?.toIntOrNull()
        view.tableCards = if (cards != null) MdEngine.CARDS_NARROW else MdEngine.CARDS_NEVER
        val (w, h) = ((cards ?: 700) * density).toInt() to (600 * density).toInt()
        root.removeAllViews()
        root.addView(view, FrameLayout.LayoutParams(w, h))
        view.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY))
        view.layout(0, 0, w, h)
        view.setText(text)
        view.requestFocus()
        c.options["fold"]?.let { f ->
            if (f == "all") engine.foldAll(true) else f.toIntOrNull()?.let { n -> engine.outline.getOrNull(n - 1)?.let { engine.setFolds(intArrayOf(it.second)) } }
            view.relayout(force = true)
        }
        engine.select(selStart, selLen)
        val s0 = engine.selection
        if (s0[0] != selStart || s0[1] != selLen) {
            problems += "`before` puts the caret where it cannot be: wanted ${marked(text, selStart, selLen)}, got ${marked(text, s0[0], s0[1])}"
        }
        val ic: InputConnection = view.onCreateInputConnection(EditorInfo()) ?: return listOf("no input connection")
        fun key(k: Key.Named) {
            var meta = 0
            if (k.shift) meta = meta or KeyEvent.META_SHIFT_ON or KeyEvent.META_SHIFT_LEFT_ON
            if (k.ctrl) meta = meta or KeyEvent.META_CTRL_ON or KeyEvent.META_CTRL_LEFT_ON
            if (k.alt) meta = meta or KeyEvent.META_ALT_ON or KeyEvent.META_ALT_LEFT_ON
            view.dispatchKeyEvent(KeyEvent(0, 0, KeyEvent.ACTION_DOWN, k.code, 0, meta))
            view.dispatchKeyEvent(KeyEvent(0, 0, KeyEvent.ACTION_UP, k.code, 0, meta))
        }
        for ((n, k) in c.keys.withIndex()) {
            when (k) {
                is Key.Named -> key(k)
                // A tab typed as a character is the Tab key.
                is Key.Commit -> if (k.text == "\t") key(Key.Named(KeyEvent.KEYCODE_TAB)) else ic.commitText(k.text, 1)
                is Key.Marked -> ic.setComposingText(k.text, 1)
                is Key.Paste -> {
                    activity.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("test", k.text))
                    view.contextAction(android.R.id.paste)
                }
                Key.Undo -> key(Key.Named(KeyEvent.KEYCODE_Z, ctrl = true))
                Key.Redo -> key(Key.Named(KeyEvent.KEYCODE_Z, shift = true, ctrl = true))
                Key.SelectAll -> key(Key.Named(KeyEvent.KEYCODE_A, ctrl = true))
                is Key.TableOp -> if (engine.tableOp(k.op)) view.relayout(force = true)
                is Key.Fold -> if (engine.foldAtCaret(k.fold)) view.relayout(force = true)
            }
            if (engine.caretRect == null) {
                val s = engine.selection
                problems += "after key ${n + 1}: no caret rectangle at ${s[0]}+${s[1]}"
            }
        }
        val s = engine.selection
        val got = marked(engine.source, s[0], s[1])
        val want = marked(wantText, wantStart, wantLen)
        if (got != want) problems += "result differs\n    want: ${quote(want)}\n    got:  ${quote(got)}"
        var guard = 0
        while (engine.canUndo && guard < 10_000) {
            engine.undo()
            guard++
        }
        if (engine.source != text) problems += "undoing everything gives ${quote(engine.source)}, not the original"
        root.removeView(view)
        view.close()
        return problems
    }

    private fun quote(s: String) = "\"" + s.replace("\\", "\\\\").replace("\n", "\\n").replace("\t", "\\t") + "\""
}
