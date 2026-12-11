package tech.xvanturing.markdownengine.demo

import android.app.Activity
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.os.Bundle
import android.util.Log
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.widget.FrameLayout
import tech.xvanturing.markdownengine.MarkdownStaticView
import tech.xvanturing.markdownengine.MarkdownView
import tech.xvanturing.markdownengine.MdFindBar
import tech.xvanturing.markdownengine.MdWikiInfo
import java.io.File

/**
 * The demo: the sample document in the editor. Started from adb with `--es mode …` it runs a
 * test instead and writes its result into the app's files (read with `run-as`), then finishes:
 *
 * - `snapshot`: draws the editor showing `file` (an asset, default demo.md) into
 *   files/snapshot.png. Extras: `width` / `height` (dp, default the screen), `find` (text to put
 *   the caret before, editing mode), `hscroll` (points to scroll the wide table at `find`),
 *   `cjk` (true: CJK–Latin spacing).
 * - `cases`: runs tests/editing/\*.cases through the editor's real input paths (key events and the
 *   input connection) into files/cases.txt.
 * - `apitest`: checks touches (tap, handles, long press, swipes), the input method and the host
 *   interface on the live view ([ApiTest]) into files/apitest.txt.
 * - `chat`: replies in bubbles (MarkdownStaticView in a list) under an input field, to look at.
 *
 * Every test writes files/done when finished (scripts/test-android.sh waits for it).
 */
class MainActivity : Activity() {
    private lateinit var view: MarkdownView
    private var findBar: MdFindBar? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        File(filesDir, "done").delete()
        if (intent.getStringExtra("mode") != null) {
            // A test from adb: in front even over the lock screen, the screen on until it is done
            // (a test in the background gets no layout passes and no clipboard).
            setShowWhenLocked(true)
            setTurnScreenOn(true)
            window.addFlags(android.view.WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
        if (intent.getStringExtra("mode") == "perf") {
            // Before any engine exists: the first one is measured cold.
            setContentView(FrameLayout(this))
            window.decorView.post { finish(Perf.run(this), "perf.txt") }
            return
        }
        view = MarkdownView(this)
        view.images = { src ->
            runCatching {
                if (src.startsWith("pasted/")) BitmapFactory.decodeFile(File(filesDir, src).path)
                else assets.open(src.removePrefix("./")).use { BitmapFactory.decodeStream(it) }
            }.getOrNull()
        }
        // GIF / WebP from the assets: decoded as drawables, so animated ones play.
        view.imageDrawable = { src ->
            if (tech.xvanturing.markdownengine.MdSvg.isSvg(src)) {
                runCatching { assets.open(src.removePrefix("./")).use { tech.xvanturing.markdownengine.MdSvg.decode(it) } }.getOrNull()
            } else if (src.endsWith(".gif", true) || src.endsWith(".webp", true)) {
                runCatching { android.graphics.ImageDecoder.decodeDrawable(android.graphics.ImageDecoder.createSource(assets, src.removePrefix("./"))) }.getOrNull()
            } else {
                null
            }
        }
        // Pasted, dropped or keyboard pictures: kept in the app's files (pasted/…).
        view.onPasteImage = { img -> savePasted(img) }
        // [[note]] and ![[note]]: the sample documents shipped with the app are the notes.
        view.resolveWiki = { target -> MdWikiInfo(exists = note(target) != null) }
        view.resolveEmbed = { target -> note(target) }
        view.customBlocks = tech.xvanturing.markdownengine.MdCustomBlocks().register("swatch", SwatchProvider())
        when (intent.getStringExtra("mode")) {
            "snapshot" -> snapshot()
            "apitest" -> {
                setContentView(view)
                view.requestFocus()
                window.decorView.post { ApiTest(this, view) { finish(it, "apitest.txt") }.run() }
            }
            "chat" -> chat()
            "cases" -> {
                setContentView(FrameLayout(this))
                window.decorView.post { finish(CaseRunner(this).runAll(), "cases.txt") }
            }
            else -> {
                // The editor under a find bar (the title bar's Find, or Ctrl+F).
                val bar = MdFindBar(this).also { it.attach(view) }
                findBar = bar
                setContentView(android.widget.LinearLayout(this).apply {
                    orientation = android.widget.LinearLayout.VERTICAL
                    fitInsets(this)
                    addView(bar, android.widget.LinearLayout.LayoutParams(android.widget.LinearLayout.LayoutParams.MATCH_PARENT, android.widget.LinearLayout.LayoutParams.WRAP_CONTENT))
                    addView(view, android.widget.LinearLayout.LayoutParams(android.widget.LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f))
                })
                view.setText(asset(intent.getStringExtra("file") ?: "demo.md"))
                // For trying input methods by hand: the text after every change, in the log
                // (adb logcat -s MdDemo; ⏎ is a newline).
                view.onTextChange = { Log.i("MdDemo", "text: " + it.replace("\n", "⏎")) }
                view.requestFocus()
            }
        }
    }

    override fun onCreateOptionsMenu(menu: android.view.Menu): Boolean {
        if (findBar == null) return false
        menu.add(0, 1, 0, R.string.menu_find).setShowAsAction(android.view.MenuItem.SHOW_AS_ACTION_IF_ROOM)
        return true
    }

    override fun onOptionsItemSelected(item: android.view.MenuItem): Boolean {
        if (item.itemId == 1) {
            findBar?.show()
            return true
        }
        return super.onOptionsItemSelected(item)
    }

    override fun onDestroy() {
        super.onDestroy()
        if (::view.isInitialized) view.close()
    }

    /** Copies a pasted picture into files/pasted/ and returns the path the document refers to it by. */
    internal fun savePasted(img: tech.xvanturing.markdownengine.MdPastedImage): String? = runCatching {
        val dir = File(filesDir, "pasted").apply { mkdirs() }
        val name = "image-${System.currentTimeMillis()}.${img.fileExtension}"
        contentResolver.openInputStream(img.uri)!!.use { input -> File(dir, name).outputStream().use { input.copyTo(it) } }
        "pasted/$name"
    }.getOrNull()

    /**
     * Keeps [v]'s content clear of the status bar, the title bar and the keyboard: from Android 15
     * an app is drawn under them (edge to edge) and must leave the room itself.
     */
    private fun fitInsets(v: View) {
        v.setOnApplyWindowInsetsListener { view, insets ->
            val b = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout() or WindowInsets.Type.ime())
            view.setPadding(b.left, b.top, b.right, b.bottom)
            WindowInsets.CONSUMED
        }
    }

    internal fun asset(name: String): String = assets.open(name).bufferedReader().use { it.readText() }

    /** The sample document named [target] (`name` or `name.md`, `#heading` ignored), or null. */
    private fun note(target: String): String? {
        val name = target.substringBefore('#').trim().removeSuffix(".md")
        return runCatching { asset("$name.md") }.getOrNull()
    }

    private fun dp(v: Float): Int = (v * resources.displayMetrics.density).toInt()

    private fun snapshot() {
        val root = FrameLayout(this)
        val w = intent.getFloatExtra("width", 0f)
        val h = intent.getFloatExtra("height", 0f)
        root.addView(view, FrameLayout.LayoutParams(if (w > 0) dp(w) else ViewGroup.LayoutParams.MATCH_PARENT, if (h > 0) dp(h) else ViewGroup.LayoutParams.MATCH_PARENT))
        setContentView(root)
        view.engine.setCjkLatinSpacing(intent.getBooleanExtra("cjk", false))
        val find = intent.getStringExtra("find")
        view.editable = find != null
        view.setText(asset(intent.getStringExtra("file") ?: "demo.md"))
        view.post {
            view.relayout(force = true)
            if (find != null) {
                val at = view.text.indexOf(find)
                if (at >= 0) {
                    view.engine.select(at)
                    view.requestFocus()
                    val y = view.engine.yOf(at)
                    val dx = intent.getFloatExtra("hscroll", 0f)
                    if (dx != 0f) view.engine.scrollTable(view.engine.contentX + 40f, y + 4f, dx)
                    view.scrollToY(y - 40f)
                }
            }
            view.post {
                val bmp = Bitmap.createBitmap(view.width, view.height, Bitmap.Config.ARGB_8888)
                view.draw(Canvas(bmp))
                File(filesDir, "snapshot.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
                finish("snapshot ${view.width}x${view.height}", "snapshot.txt")
            }
        }
    }

    /** Replies in bubbles in a scrolling list, an input field under them (as a chat would). */
    private fun chat() {
        val col = android.widget.LinearLayout(this).apply {
            orientation = android.widget.LinearLayout.VERTICAL
            setPadding(dp(12f), dp(12f), dp(12f), dp(12f))
        }
        val replies = listOf(
            "这一页的 **重点**：社会主义初级阶段的基本路线，核心是 ==以经济建设为中心==。",
            "公式：\$E = mc^2\$，还有\n\n\$\$\n\\int_0^1 x^2\\,dx = \\frac{1}{3}\n\$\$\n\n参见 [说明](https://example.com) 和 #读书笔记 。",
            "| 选项 | 内容 | 对错 |\n|---|---|---|\n| A | 以经济建设为中心 | 对 |\n| B | 坚持四项基本原则 | 错 |\n| C | 坚持改革开放 | 错 |",
            "1. 第一点\n2. 第二点\n   - 子项\n\n```\nlet x = 1\n```",
        )
        replies.forEachIndexed { i, md ->
            val bubble = MarkdownStaticView(this).apply {
                markdown = md
                val pad = dp(12f)
                setPadding(pad, pad, pad, pad)
                background = android.graphics.drawable.GradientDrawable().apply {
                    cornerRadius = dp(14f).toFloat()
                    setColor(if (i % 2 == 0) 0xFFF1F3F6.toInt() else 0xFFE7F0FF.toInt())
                }
            }
            col.addView(bubble, android.widget.LinearLayout.LayoutParams(android.widget.LinearLayout.LayoutParams.MATCH_PARENT, android.widget.LinearLayout.LayoutParams.WRAP_CONTENT).apply { bottomMargin = dp(10f) })
        }
        val root = android.widget.LinearLayout(this).apply { orientation = android.widget.LinearLayout.VERTICAL }
        root.addView(android.widget.ScrollView(this).apply { addView(col) }, android.widget.LinearLayout.LayoutParams(android.widget.LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f))
        root.addView(android.widget.EditText(this).apply { hint = "…" })
        setContentView(root)
    }

    /** Writes a test's report and the done marker, then closes the activity. */
    private fun finish(report: String, name: String) {
        File(filesDir, name).writeText(report)
        Log.i("MdDemo", report.lines().lastOrNull { it.isNotBlank() } ?: report)
        File(filesDir, "done").writeText("done")
        finish()
    }
}
