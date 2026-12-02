package tech.xvanturing.markdownengine

import android.content.Context
import android.view.View

/** What a custom block's view may do with its block. */
class MdCustomBlockContext internal constructor(
    val id: Int,
    private val replace: (String) -> Unit,
    private val edit: () -> Unit,
) {
    /** Writes new source for the block (one undo step). The block is measured again and gets a new view. */
    fun replaceSource(source: String) = replace(source)

    /** Puts the caret in the block's source (in an editor; its source is then shown above the result). */
    fun editSource() = edit()
}

/**
 * Draws one custom block language (```anim, ```grapher …; see crates/mdcore/src/custom.rs): the
 * engine asks for the height at a width and reserves that rectangle; the text view puts
 * [createView] over it, scrolling with the text. Touches the view does not take reach the text
 * view (an editor then puts the caret in the block's source). A new source always comes with a
 * new view.
 */
interface MdCustomBlockProvider {
    /** The block's height in points for [source] at [width] points. */
    fun height(source: String, width: Float): Float

    fun createView(context: Context, source: String, width: Float, block: MdCustomBlockContext): View
}

/**
 * The host half of custom blocks for one text view ([MarkdownView.customBlocks] or a
 * [MarkdownStaticView]'s): the languages and their providers. The view answers the engine's
 * measurements and keeps one view per block (main thread only).
 */
class MdCustomBlocks {
    internal val providers = HashMap<String, MdCustomBlockProvider>()

    /** Draws fenced blocks of [lang] with [provider]. */
    fun register(lang: String, provider: MdCustomBlockProvider): MdCustomBlocks {
        providers[lang.lowercase()] = provider
        return this
    }
}
