package tech.xvanturing.markdownengine.demo

import android.os.Debug
import tech.xvanturing.markdownengine.MarkdownStaticView
import tech.xvanturing.markdownengine.MdEngine

/**
 * What an engine costs (`--es mode perf`): creating one, its first layout, and the memory it holds,
 * for an empty engine, a plain reply and a reply with a formula and a table; the first engine of
 * the process separately (it scans the system fonts). Width 320 pt, as a phone's chat bubble.
 */
object Perf {
    private const val PLAIN = "这一页的**重点**是社会主义初级阶段的基本路线，核心是以经济建设为中心。\n\n" +
        "1. 坚持四项基本原则\n2. 坚持改革开放\n3. 自力更生、艰苦创业\n\n" +
        "补充说明：基本路线是党在社会主义初级阶段的总纲，其中的「一个中心、两个基本点」相互贯通、相互依存。参见 [教材](https://example.com) 第三章。"
    private const val RICH = PLAIN + "\n\n公式：\$E = mc^2\$，以及\n\n\$\$\n\\int_0^1 x^2\\,dx = \\frac{1}{3}\n\$\$\n\n" +
        "| 选项 | 内容 | 对错 |\n|---|---|---|\n| A | 以经济建设为中心 | 对 |\n| B | 坚持四项基本原则 | 错 |\n| C | 坚持改革开放 | 错 |\n"

    private fun heapKb(): Long {
        Runtime.getRuntime().gc()
        System.runFinalization()
        return Debug.getNativeHeapAllocatedSize() / 1024
    }

    fun run(activity: MainActivity): String {
        val out = StringBuilder()
        var t = System.nanoTime()
        val first = MdEngine(false, 16f)
        val firstCreate = (System.nanoTime() - t) / 1e6
        first.setPage(0f, 0f, 0f, 0f)
        first.setText(PLAIN)
        t = System.nanoTime()
        first.layout(320f)
        val firstLayout = (System.nanoTime() - t) / 1e6
        first.close()
        out.append("first engine of the process: create %.1f ms, first layout of a plain reply %.1f ms\n".format(firstCreate, firstLayout))

        val n = 30
        for ((name, text) in listOf("empty" to null, "plain reply (${PLAIN.length} chars)" to PLAIN, "formula + table reply (${RICH.length} chars)" to RICH)) {
            val before = heapKb()
            val engines = ArrayList<MdEngine>()
            var create = 0.0
            var layout = 0.0
            var paint = 0.0
            for (i in 0 until n) {
                t = System.nanoTime()
                val e = MdEngine(false, 16f)
                create += (System.nanoTime() - t) / 1e6
                e.setPage(0f, 0f, 0f, 0f)
                if (text != null) {
                    // Each a little different, so nothing is shared by accident.
                    e.setText(text + "\n\n第 $i 条")
                    t = System.nanoTime()
                    val h = e.layout(320f)
                    layout += (System.nanoTime() - t) / 1e6
                    t = System.nanoTime()
                    e.paint(0f, h)
                    paint += (System.nanoTime() - t) / 1e6
                }
                engines += e
            }
            val after = heapKb()
            out.append("%s: create %.2f ms, first layout %.2f ms, paint %.2f ms, memory %d KB each (average of %d)\n".format(name, create / n, layout / n, paint / n, (after - before) / n, n))
            engines.forEach { it.close() }
        }

        // The view around the engine (a list row): creating one and measuring it.
        val before = heapKb()
        val views = ArrayList<MarkdownStaticView>()
        var create = 0.0
        var measure = 0.0
        val px = (320 * activity.resources.displayMetrics.density).toInt()
        for (i in 0 until n) {
            t = System.nanoTime()
            val v = MarkdownStaticView(activity)
            create += (System.nanoTime() - t) / 1e6
            t = System.nanoTime()
            v.markdown = RICH + "\n\n第 $i 条"
            v.heightForWidth(px)
            measure += (System.nanoTime() - t) / 1e6
            views += v
        }
        val after = heapKb()
        out.append("MarkdownStaticView: create %.2f ms, set text + measure (formula + table) %.2f ms, memory %d KB each\n".format(create / n, measure / n, (after - before) / n))
        views.forEach { it.close() }
        out.append("perf done\n")
        return out.toString()
    }
}
