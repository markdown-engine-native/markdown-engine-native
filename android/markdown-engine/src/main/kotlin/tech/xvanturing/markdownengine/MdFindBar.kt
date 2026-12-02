package tech.xvanturing.markdownengine

import android.content.Context
import android.text.Editable
import android.text.InputType
import android.text.TextWatcher
import android.util.AttributeSet
import android.view.Gravity
import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.EditorInfo
import android.widget.Button
import android.widget.CheckBox
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.TextView

/** Find commands a text view asks for (from a hardware keyboard). */
enum class MdFindAction { SHOW, NEXT, PREVIOUS, USE_SELECTION }

/**
 * A ready-made find (and replace) bar for a [MarkdownView]: the query, "3 of 12", previous / next,
 * match case, close; a second row replaces the selected match or all of them. Typing searches as
 * you go; Enter goes to the next match. Hidden until [show]; put it above or below the view and
 * [attach] it (that also wires Ctrl+F / Ctrl+G / F3 / Ctrl+E). Optional: an app can build its own
 * on [MarkdownView.find] and friends.
 */
class MdFindBar @JvmOverloads constructor(context: Context, attrs: AttributeSet? = null) : LinearLayout(context, attrs) {
    private var view: MarkdownView? = null

    val queryField = EditText(context).apply {
        hint = context.getString(R.string.md_find_hint)
        isSingleLine = true
        inputType = InputType.TYPE_CLASS_TEXT
        imeOptions = EditorInfo.IME_ACTION_SEARCH or EditorInfo.IME_FLAG_NO_EXTRACT_UI
    }
    val countLabel = TextView(context).apply { gravity = Gravity.CENTER_VERTICAL }
    val previousButton = small("↑", R.string.md_find_previous)
    val nextButton = small("↓", R.string.md_find_next)
    val caseBox = CheckBox(context).apply {
        text = "Aa"
        contentDescription = context.getString(R.string.md_find_case)
    }
    val replaceToggle = small("⇄", R.string.md_find_show_replace)
    val closeButton = small("✕", R.string.md_find_close)
    val replaceField = EditText(context).apply {
        hint = context.getString(R.string.md_replace_hint)
        isSingleLine = true
        inputType = InputType.TYPE_CLASS_TEXT
        imeOptions = EditorInfo.IME_ACTION_DONE or EditorInfo.IME_FLAG_NO_EXTRACT_UI
    }
    val replaceButton = Button(context, null, android.R.attr.borderlessButtonStyle).apply { setText(R.string.md_replace) }
    val replaceAllButton = Button(context, null, android.R.attr.borderlessButtonStyle).apply { setText(R.string.md_replace_all) }
    private val replaceRow = LinearLayout(context)

    /** The replace row is shown (off: find only). */
    var replaceVisible: Boolean
        get() = replaceRow.visibility == View.VISIBLE
        set(v) {
            replaceRow.visibility = if (v) View.VISIBLE else View.GONE
        }

    /** The bar was closed (it hides itself and ends the search). */
    var onClose: (() -> Unit)? = null

    private fun small(label: String, description: Int) = Button(context, null, android.R.attr.borderlessButtonStyle).apply {
        text = label
        contentDescription = context.getString(description)
        minWidth = 0
        minimumWidth = 0
    }

    init {
        orientation = VERTICAL
        visibility = View.GONE
        val row = LinearLayout(context).apply { gravity = Gravity.CENTER_VERTICAL }
        row.addView(queryField, LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))
        for (v in listOf(countLabel, previousButton, nextButton, caseBox, replaceToggle, closeButton)) row.addView(v)
        addView(row, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
        replaceRow.gravity = Gravity.CENTER_VERTICAL
        replaceRow.addView(replaceField, LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))
        replaceRow.addView(replaceButton)
        replaceRow.addView(replaceAllButton)
        replaceRow.visibility = View.GONE
        addView(replaceRow, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))

        queryField.addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
            override fun afterTextChanged(s: Editable?) = search()
        })
        queryField.setOnEditorActionListener { _, action, event ->
            if (action == EditorInfo.IME_ACTION_SEARCH || event?.keyCode == KeyEvent.KEYCODE_ENTER) {
                next(event?.isShiftPressed == true)
                true
            } else {
                false
            }
        }
        previousButton.setOnClickListener { next(true) }
        nextButton.setOnClickListener { next(false) }
        caseBox.setOnCheckedChangeListener { _, _ -> search() }
        replaceToggle.setOnClickListener { replaceVisible = !replaceVisible }
        closeButton.setOnClickListener { close() }
        replaceButton.setOnClickListener { replace(false) }
        replaceAllButton.setOnClickListener { replace(true) }
    }

    /** Searches [view]; its find keys (Ctrl+F …) now drive this bar. */
    fun attach(view: MarkdownView) {
        this.view = view
        view.onFindRequest = { handle(it) }
    }

    fun handle(action: MdFindAction) {
        when (action) {
            MdFindAction.SHOW -> show()
            MdFindAction.NEXT -> next(false)
            MdFindAction.PREVIOUS -> next(true)
            MdFindAction.USE_SELECTION -> {
                val sel = view?.engine?.selectedShownText.orEmpty()
                if (sel.isNotEmpty()) queryField.setText(sel)
                show()
            }
        }
    }

    /** Shows the bar with the query selected (searches again if there is one). */
    fun show() {
        visibility = View.VISIBLE
        queryField.requestFocus()
        queryField.selectAll()
        search()
    }

    /** Hides the bar and ends the search. */
    fun close() {
        visibility = View.GONE
        view?.endFind()
        view?.requestFocus()
        onClose?.invoke()
    }

    private fun search() {
        val v = view ?: return
        v.find(queryField.text.toString(), caseBox.isChecked)
        refresh()
    }

    private fun next(backwards: Boolean) {
        if (queryField.text.isEmpty()) return show()
        view?.findNext(backwards)
        refresh()
    }

    private fun replace(all: Boolean) {
        val v = view ?: return
        if (queryField.text.isEmpty()) return
        v.replaceFound(replaceField.text.toString(), all)
        refresh()
    }

    private fun refresh() {
        val v = view ?: return
        val (n, current) = v.findStatus
        countLabel.text = when {
            queryField.text.isEmpty() -> ""
            n == 0 -> context.getString(R.string.md_find_none)
            else -> context.getString(R.string.md_find_count, (current ?: -1) + 1, n)
        }
        replaceButton.isEnabled = current != null
        replaceAllButton.isEnabled = n > 0
    }
}
