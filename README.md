# markdown-engine-native

English | [简体中文](README.zh-CN.md)

A Markdown editor and viewer engine written from scratch. What you type is laid out as you type it; Markdown markers show only where the caret is, as in the live preview of Typora and Obsidian. One core is meant to serve macOS, iOS, Android, the web and Windows.

![Preview](docs/images/en/preview.png)

## Features

- **Live preview while writing**: markers such as `**` and `#` show where the caret is and hide again when it leaves; the file always stays plain Markdown.
- **Chinese and Latin text together**: punctuation compression and line-breaking rules for Chinese, long Chinese sentences wrap properly even in tables; double-click (long press on phones) selects Chinese by word, ⌥← / ⌥→ move by word; optional automatic spacing between Chinese characters and Latin letters or digits (a quarter of a character, display only — the file is not changed).
- **Columns that do not wrap**: a table's delimiter written with `=` instead of `-` (`:==`, `:=:`, `==:`, `===`) keeps that column on one line; a table that no longer fits scrolls sideways. This syntax is the engine's own; other apps do not read it. While editing, "Don't Wrap Column" in a table's context menu switches it.
- **Hidden answers** (for studying, optional): `||answer||` and `> [!hide] title` callouts show only a small eye until clicked, and hide again on a second click; the text does not change, a note opens with everything hidden, and everything can be shown at once. While editing, Hide in the context menu hides the selected text and Unhide takes it back.
- **Math**: inline and block formulas, aligned with the text; a formula with an error shows where it is wrong. Long formulas can stay drawn while editing (the app edits them in a popover), so a table does not change shape.
- **Tables**: real tables, edited right in the cells; add and delete rows and columns, change alignment; merged cells (written as in the Obsidian plugin Sheets Extended: a cell holding only `<` joins the one to its left, only `^` the one above), merged and split from the context menu; tables and block formulas wider than the page scroll sideways (a horizontal trackpad swipe, the scroll bar under the table, or simply moving the caret into a hidden cell).
- **Lists and tasks**: Return continues the numbering, Tab indents, task boxes can be clicked; `[ ]` and `[x]` outside a list (in a table cell, in a paragraph) are checkboxes too, and can be clicked as well; lists indented with tabs that come from other editors can be tidied into standard nested lists.
- **Links and wiki links**: ⌘-click opens a link, web addresses are recognised; Obsidian's `[[note]]`, `#tags`, `%%comments%%`, callouts and properties (the YAML at the top of a note); `![[note]]` on its own line shows that note's content, with working links and selectable text.
- **Pictures**: local and web pictures, with a display size; SVG (sharp at any zoom); a bare file name like `![[cat.png]]` not found next to the note is looked up in the whole vault by name (as Obsidian does); animated GIFs play (unless the system asks for reduced motion); clicking a picture opens it large, with zoom.
- **Footnotes and HTML**: footnotes numbered in order of reference (click to jump, hover to read), reference links; common HTML shows too — underline, superscript and subscript, line breaks, pictures, HTML tables, centring (`align="center"`), and `<details>` folded until its triangle is clicked (handy for answers to exercises). Obsidian's foldable callouts — `> [!note]- title` (folded) and `> [!note]+ title` (open) — fold and open from their triangle the same way, without changing the text.
- **Outline**: every heading listed, one click to jump there.
- **Folding by heading**: hover a heading and click the triangle beside it to fold its section; also ⌘⌥[ and ⌘⌥], or fold and unfold everything from the context menu.
- **Extensible**: apps can register their own code block types (step-by-step animations, function plots…), drawn by the app and scrolling and edited along with the text.
- **Code colouring**: more than twenty common languages.
- **Source mode**: switch to the Markdown as written — every marker visible and coloured by its syntax, like a code editor — and back, in place, keeping the undo history and the caret.
- **Different Markdown dialects**: Obsidian's by default; Joplin's reading as well (without Obsidian's extras), and Joplin's HTML notes edited as HTML source.
- **Pasting and dropping**: content copied from web pages, Word, Pages or Google Docs becomes Markdown (headings, bold, links, lists and tables kept); screenshots and picture files can be pasted or dropped in.
- **Right-to-left and other scripts**: Arabic, Hebrew, Persian and Urdu read right to left, each paragraph, list item, quote and table by its first letter — bullets, numbers, task boxes, quote bars and the first table column move to the right, and the arrow keys follow the text on screen; mixed English and numbers are ordered by the Unicode bidirectional algorithm. Thai, Lao, Khmer and Burmese, written without spaces, wrap between words (on the web in the full build, which carries their dictionaries). On the web, fonts for these scripts are read only when a note uses them.
- **Everyday editing**: find and replace, undo and redo, spell checking, Chinese input methods, dark mode; typing a bracket, a quote or `*` over a selection wraps it; read-only display too.

![Markers show only where the caret is while editing](docs/images/en/editing.png)

![Dark mode](docs/images/en/dark.png)

## Status

Early versions. macOS has a Swift package and a demo app that open, edit and save Markdown files; Android (12 and later) has a first editor view and a demo app; iOS and iPadOS (17 and later) have a read-only view and a first editor view; the web has a first editor view (Chrome, Edge, Firefox, Safari; fonts can be the page's own web fonts, fonts installed on the computer, or the open fonts that come with the package). All platforms display and edit with the same core; Windows has not started yet.

## Trying it

Build from source on macOS 15 or later with Xcode and Rust; the steps are in [DEV.md](DEV.md) (developer notes, in Chinese). macOS apps can use the editor and read-only views straight from the Swift package in this repository; web pages can use the ready-built web package attached to each [release](https://github.com/markdown-engine-native/markdown-engine-native/releases).

## License

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
