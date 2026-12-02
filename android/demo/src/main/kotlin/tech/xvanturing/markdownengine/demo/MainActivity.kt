package tech.xvanturing.markdownengine.demo

import android.app.Activity
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.os.Bundle
import android.util.Log
import android.view.ViewGroup
import android.widget.FrameLayout
import tech.xvanturing.markdownengine.MarkdownView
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
 *
 * Every test writes files/done when finished (scripts/test-android.sh waits for it).
 */
class MainActivity : Activity() {
    private lateinit var view: MarkdownView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        File(filesDir, "done").delete()
        view = MarkdownView(this)
        view.images = { src -> runCatching { assets.open(src.removePrefix("./")).use { BitmapFactory.decodeStream(it) } }.getOrNull() }
        when (intent.getStringExtra("mode")) {
            "snapshot" -> snapshot()
            "apitest" -> {
                setContentView(view)
                view.requestFocus()
                window.decorView.post { ApiTest(view) { finish(it, "apitest.txt") }.run() }
            }
            "cases" -> {
                setContentView(FrameLayout(this))
                window.decorView.post { finish(CaseRunner(this).runAll(), "cases.txt") }
            }
            else -> {
                setContentView(view)
                view.setText(asset(intent.getStringExtra("file") ?: "demo.md"))
                // For trying input methods by hand: the text after every change, in the log
                // (adb logcat -s MdDemo; ⏎ is a newline).
                view.onTextChange = { Log.i("MdDemo", "text: " + it.replace("\n", "⏎")) }
                view.requestFocus()
            }
        }
    }

    override fun onDestroy() {
        super.onDestroy()
        view.close()
    }

    internal fun asset(name: String): String = assets.open(name).bufferedReader().use { it.readText() }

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

    /** Writes a test's report and the done marker, then closes the activity. */
    private fun finish(report: String, name: String) {
        File(filesDir, name).writeText(report)
        Log.i("MdDemo", report.lines().lastOrNull { it.isNotBlank() } ?: report)
        File(filesDir, "done").writeText("done")
        finish()
    }
}
