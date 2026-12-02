package tech.xvanturing.markdownengine

import android.content.Context
import android.util.AttributeSet

/**
 * Read-only Markdown for lists (a chat reply, a note bubble, an exercise): as tall as its
 * document at the width it gets, so a list row or a column can size it; the list scrolls, not
 * the view. Text can be selected (long press, handles) and copied; a tap opens a link
 * ([onLinkClick]) or a tag ([onTagClick]); a sideways swipe over a wide table or formula scrolls
 * it. No margins and a transparent background by default ([drawsBackground]); it does not take
 * the focus, so a chat's input field keeps the keyboard. [heightForWidth] gives the height
 * without a layout pass. Set the text with [markdown].
 */
class MarkdownStaticView @JvmOverloads constructor(context: Context, attrs: AttributeSet? = null) : MarkdownView(context, attrs, true) {
    /** The text shown. */
    var markdown: String
        get() = text
        set(v) = setText(v)
}
