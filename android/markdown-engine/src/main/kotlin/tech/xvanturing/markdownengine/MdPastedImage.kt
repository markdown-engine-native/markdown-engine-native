package tech.xvanturing.markdownengine

import android.net.Uri

/**
 * An image pasted, dropped or sent by the keyboard into a [MarkdownView] (see
 * [MarkdownView.onPasteImage]). Read it right away with `context.contentResolver.openInputStream(uri)`:
 * the permission to read an image dropped from another app or sent by the keyboard does not last.
 */
class MdPastedImage(
    val uri: Uri,
    /** "image/png", "image/jpeg" … */
    val mimeType: String,
    /** Extension for a file name: "png", "jpg", "gif" … */
    val fileExtension: String,
)
