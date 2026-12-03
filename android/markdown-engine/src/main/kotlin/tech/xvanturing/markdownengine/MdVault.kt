package tech.xvanturing.markdownengine

import java.io.File

/**
 * The files of a notes folder (an Obsidian vault) by name: `![[cat.png]]` or `![](cat.png)`
 * written without its folder is found wherever it is in the vault, as Obsidian finds it. A source
 * with folders (`img/cat.png`) matches files whose path ends that way. When several files match,
 * the one in the document's own folder wins, then the one with the shortest path.
 *
 * Use it in [MarkdownView.images] / [MarkdownView.imageDrawable] when a picture is not where the
 * document says. The vault is read once, on the first lookup (hidden folders such as `.obsidian`
 * and `.git` left out); [reload] after files were added, moved or deleted. Not thread-safe.
 */
class MdVault @JvmOverloads constructor(
    val root: File,
    /** Which files are indexed (lower-case extensions); null: every file. */
    private val extensions: Set<String>? = IMAGE_EXTENSIONS,
) {
    private var byName: Map<String, List<File>>? = null

    /** Reads the vault again on the next lookup. */
    fun reload() {
        byName = null
    }

    /** The file [source] names (`cat.png`, `img/cat.png`, percent-encoded or not), preferring the folder [near]; null when there is none. */
    @JvmOverloads
    fun find(source: String, near: File? = null): File? {
        var s = source.trim()
        s = runCatching { java.net.URLDecoder.decode(s.replace("+", "%2B"), "UTF-8") }.getOrDefault(s)
        while (s.startsWith("./")) s = s.substring(2)
        val parts = s.split('/').filter { it.isNotEmpty() && it != "." }
        val name = parts.lastOrNull()?.lowercase() ?: return null
        if (".." in parts) return null
        var candidates = index()[name].orEmpty()
        if (parts.size > 1) {
            val tail = "/" + parts.joinToString("/").lowercase()
            candidates = candidates.filter { it.path.lowercase().endsWith(tail) }
        }
        val folder = near?.canonicalFile?.path
        return candidates.minWithOrNull(
            compareBy<File>({ if (it.parentFile?.path == folder) 0 else 1 }, { it.path.count { c -> c == '/' } }, { it.path }),
        )
    }

    private fun index(): Map<String, List<File>> {
        byName?.let { return it }
        val map = HashMap<String, MutableList<File>>()
        val top = root.canonicalFile
        top.walkTopDown().onEnter { it == top || !it.name.startsWith(".") }.forEach { f ->
            if (!f.isFile || f.name.startsWith(".")) return@forEach
            if (extensions != null && f.extension.lowercase() !in extensions) return@forEach
            map.getOrPut(f.name.lowercase()) { ArrayList() } += f
        }
        byName = map
        return map
    }

    companion object {
        /** Picture files (the default). */
        val IMAGE_EXTENSIONS = setOf("png", "jpg", "jpeg", "gif", "webp", "heic", "heif", "tif", "tiff", "bmp", "svg", "avif")
    }
}
