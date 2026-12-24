// mdcore — C interface of the demo Markdown engine core (hand-written; keep in sync with src/ffi.rs).
//
// Single-threaded: call every function for one engine from the same thread.
// Pointers returned by md_paint / md_font stay valid until the next md_set_* / md_layout /
// md_paint call on that engine, or until md_engine_free.
//
// Coordinates are points in document space: x to the right, y downward, origin at the top-left
// of the document. Glyph positions are baseline points. Colours are 0xRRGGBBAA.

#ifndef MDCORE_H
#define MDCORE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct MdEngine MdEngine;

// Engine bugs the interface survived: a panic inside a call is caught there (the call returns
// false / 0 / nothing; an edit has the document parsed and laid out again). Takes the oldest one
// ("in ffi.rs:LINE: FILE:LINE: message"), copies up to cap bytes of UTF-8 to buf and returns its
// full length; 0 = none left. Hosts write these to their logs.
size_t md_take_panic(uint8_t *buf, size_t cap);

enum {
    MD_CMD_GLYPHS = 1,      // font, size, color; glyphs [start, start+count); flags&1 = embolden; radius = skew (deg)
    MD_CMD_FILL_RECT = 2,   // x, y, w, h, color, radius
    MD_CMD_STROKE_RECT = 3, // x, y, w, h, color, radius, size = line width
    MD_CMD_LINE = 4,        // (x, y) -> (w, h), color, size = line width
    MD_CMD_FILL_PATH = 5,   // path ops [start, start+count), color
    MD_CMD_STROKE_PATH = 6, // path ops [start, start+count), color, size = line width
    MD_CMD_IMAGE = 7,       // font = image id (md_image_*), x, y, w, h: draw the host's picture into the rect
    MD_CMD_CUSTOM = 8,      // font = custom block id (md_custom_*), x, y, w, h: the host draws there / places its view
    MD_CMD_CLIP = 9,        // x, y, w, h: save the drawing state and clip to the rect (a table scrolled sideways)
    MD_CMD_UNCLIP = 10,     // restore the state saved by the matching MD_CMD_CLIP
    MD_CMD_ICON = 11,       // font = link address id (md_link_info_*), x, y, w, h, color = the link's colour:
                            // the host draws its icon for that address into the square
};

enum {
    MD_PATH_MOVE = 0,  // x, y
    MD_PATH_LINE = 1,  // x, y
    MD_PATH_QUAD = 2,  // control x1, y1; end x, y
    MD_PATH_CUBIC = 3, // controls x1, y1, x2, y2; end x, y
    MD_PATH_CLOSE = 4,
};

typedef struct MdCmd {
    uint32_t kind;
    uint32_t color;
    uint32_t font;
    uint32_t start;
    uint32_t count;
    uint32_t flags;
    float x, y, w, h;
    float size;
    float radius;
} MdCmd;

typedef struct MdPathOp {
    uint32_t op;
    float x, y, x1, y1, x2, y2;
} MdPathOp;

typedef struct MdPaintList {
    const MdCmd *cmds;
    size_t cmd_count;
    const uint16_t *glyph_ids;
    const float *glyph_pos; // x, y pairs
    size_t glyph_count;
    const MdPathOp *path_ops;
    size_t path_count;
} MdPaintList;

typedef struct MdFontInfo {
    const uint8_t *data; // whole font file (may be a collection)
    size_t len;
    uint32_t index;      // face index inside a collection
    uint32_t var_count;  // variation axes to apply (user-space values)
    const uint32_t *var_tags;
    const float *var_values;
} MdFontInfo;

typedef struct MdStats {
    double init_ms;
    double parse_ms;
    double layout_ms;
    double paint_ms;
    uint32_t blocks;
    uint32_t blocks_reused;
    uint32_t paras_shaped;
    uint32_t paras_rebroken;
    uint32_t maths_typeset;
    uint32_t cmds;
    uint32_t glyphs;
    uint32_t chars;
    uint32_t fonts;
} MdStats;

typedef struct MdRect {
    float x, y, w, h;
} MdRect;

// Commands for md_command (OR MD_EXTEND to extend the selection).
enum {
    MD_LEFT = 1, MD_RIGHT = 2, MD_UP = 3, MD_DOWN = 4,
    MD_WORD_LEFT = 5, MD_WORD_RIGHT = 6, MD_LINE_START = 7, MD_LINE_END = 8,
    // The left / right end of the visual line (Cmd+Left / Cmd+Right): start and end swap in
    // right-to-left text. LINE_START / LINE_END (Home / End) follow the text's order.
    MD_LINE_LEFT = 11, MD_LINE_RIGHT = 12,
    MD_DOC_START = 9, MD_DOC_END = 10,
    MD_DELETE_BACK = 20, MD_DELETE_FORWARD = 21, MD_DELETE_WORD_BACK = 22, MD_DELETE_TO_LINE_START = 23,
    MD_NEWLINE = 30, MD_TAB = 31, MD_BACKTAB = 32, MD_SOFT_NEWLINE = 33,
    MD_SELECT_ALL = 40,
    MD_EXTEND = 0x100,
};

MdEngine *md_engine_new(bool dark, float base_size);
void md_engine_free(MdEngine *e);
void md_set_text(MdEngine *e, const uint8_t *utf8, size_t len); // lays out at the last width (if any)
void md_set_text_no_layout(MdEngine *e, const uint8_t *utf8, size_t len);
// The width edits and md_set_text lay out at, without laying out now. md_layout with width <= 0 does nothing.
void md_set_width(MdEngine *e, float width);
// n copies, every line of each later copy made unique (honest timings on large documents).
void md_set_text_repeated(MdEngine *e, const uint8_t *utf8, size_t len, uint32_t n);
// Current source text (UTF-8, not NUL-terminated).
const uint8_t *md_source(const MdEngine *e, size_t *out_len);
void md_set_theme(MdEngine *e, bool dark, float base_size);
// Editing on/off (caret, markers revealed under it) and whether markers are revealed at all.
void md_set_editable(MdEngine *e, bool editable, bool reveal_markers);
float md_layout(MdEngine *e, float width);
float md_doc_height(const MdEngine *e);
void md_paint(MdEngine *e, float y0, float y1, MdPaintList *out);
bool md_font(const MdEngine *e, uint32_t id, MdFontInfo *out);
void md_stats(const MdEngine *e, MdStats *out);
uint32_t md_background(const MdEngine *e);
// Increases with every change of the text (edits, undo, composition).
uint64_t md_revision(const MdEngine *e);

// Editing. Positions are UTF-16 code units of the whole source. Every call that changes the
// text or the selection lays the document out again at the last width.
// repl_start < 0: replace the marked text (if any) or the selection.
void md_insert_text(MdEngine *e, const uint8_t *utf8, size_t len, int64_t repl_start, int64_t repl_len);
void md_set_marked_text(MdEngine *e, const uint8_t *utf8, size_t len, uint32_t sel_start, uint32_t sel_len,
                        int64_t repl_start, int64_t repl_len);
void md_unmark_text(MdEngine *e);
bool md_marked_range(const MdEngine *e, uint32_t *start, uint32_t *len);
void md_selected_range(const MdEngine *e, uint32_t *start, uint32_t *len);
void md_set_selected_range(MdEngine *e, uint32_t start, uint32_t len);
// Selects so that the range can be seen (a find going to a match): folded sections holding it open,
// a match inside a link address drawn as an icon (md_set_collapse_link_urls) shows that address as text
// until the selection moves; markers around the caret are revealed as always.
void md_select_revealing(MdEngine *e, uint32_t start, uint32_t len);
uint32_t md_length_u16(const MdEngine *e);
const uint8_t *md_substring(const MdEngine *e, uint32_t start, uint32_t len, size_t *out_len,
                            uint32_t *actual_start, uint32_t *actual_len);
bool md_first_rect(MdEngine *e, uint32_t start, uint32_t len, MdRect *out); // document coordinates
uint32_t md_index_at(MdEngine *e, float x, float y);
bool md_caret_rect(MdEngine *e, MdRect *out);
void md_command(MdEngine *e, uint32_t command);
void md_mouse(MdEngine *e, uint32_t phase /* 0 down, 1 drag */, float x, float y, uint32_t clicks, bool shift);
// Mouse held: md_hold_reveal(e, true) right before md_mouse phase 0 keeps markers revealed where they were
// (nothing moves under the pointer while selecting); md_hold_reveal(e, false) at the release reveals them at
// the caret (Obsidian), then lay out / draw again. A text change ends the hold.
void md_hold_reveal(MdEngine *e, bool on);
bool md_undo(MdEngine *e);
bool md_redo(MdEngine *e);
bool md_can_undo(const MdEngine *e);
bool md_can_redo(const MdEngine *e);
const uint8_t *md_selected_text(const MdEngine *e, size_t *out_len);
// The selection as shown (markers and link addresses left out): what "use the selection for find"
// searches for. Valid until the next call that returns a string.
const uint8_t *md_selected_shown_text(MdEngine *e, size_t *out_len);
// Text in an embedded note or an HTML block is selected (by a press there): md_selected_text gives
// it and the caret is hidden; `out` (may be NULL) gets its first rectangle, for a menu.
bool md_aside_selection(MdEngine *e, MdRect *out);
// The last press went into such text (an aside selection is being made, maybe still empty): a view
// does not scroll to the caret for it.
bool md_aside_active(const MdEngine *e);
// The selection starts in a code block, formula block, the properties, HTML source or a table cell:
// paste plain text there.
bool md_caret_in_code(const MdEngine *e);
void md_set_auto_pair(MdEngine *e, bool on);

// Tables: the cell holding the caret, and structure operations (one undo step each).
enum {
    MD_TABLE_ROW_ABOVE = 1, MD_TABLE_ROW_BELOW = 2, MD_TABLE_COL_LEFT = 3, MD_TABLE_COL_RIGHT = 4,
    MD_TABLE_DELETE_ROW = 5, MD_TABLE_DELETE_COL = 6,
    MD_TABLE_ALIGN_LEFT = 7, MD_TABLE_ALIGN_CENTER = 8, MD_TABLE_ALIGN_RIGHT = 9, MD_TABLE_ALIGN_NONE = 10,
    // Move the caret's row / column (the header row cannot move, nothing moves above it).
    MD_TABLE_MOVE_ROW_UP = 11, MD_TABLE_MOVE_ROW_DOWN = 12, MD_TABLE_MOVE_COL_LEFT = 13, MD_TABLE_MOVE_COL_RIGHT = 14,
    // Merged cells (a cell holding only `<` joins the cell to its left, `^` the cell above): merge
    // the caret's cell with the cell(s) to its right / below (their text is kept after a <br>),
    // or split it back into single cells. A merged row / column cannot move.
    MD_TABLE_MERGE_RIGHT = 15, MD_TABLE_MERGE_DOWN = 16, MD_TABLE_UNMERGE = 17,
    // The caret's column does not wrap / wraps again: its `-` in the delimiter row become `=` or
    // back (`:--` ↔ `:==`), nothing else changes. Not in Joplin mode.
    MD_TABLE_TOGGLE_NOWRAP = 18,
};
bool md_table_state(const MdEngine *e, uint32_t *row, uint32_t *col, uint32_t *rows, uint32_t *cols);
// Columns and rows the (merged) cell holding the caret covers; 1 × 1 when not merged. False outside a table.
bool md_table_span(const MdEngine *e, uint32_t *cols, uint32_t *rows);
bool md_table_op(MdEngine *e, uint32_t op);
// Alignment of the caret's column as MD_TABLE_ALIGN_LEFT / CENTER / RIGHT / NONE; 0 outside a table.
uint32_t md_table_align(const MdEngine *e);
// Whether the caret's column is written not to wrap (`:==`): *nowrap. False outside a table and in
// Joplin mode (no MD_TABLE_TOGGLE_NOWRAP there).
bool md_table_nowrap(const MdEngine *e, bool *nowrap);

// Find and replace. md_find searches the text as shown (also across formatting: **粗体**English is
// found as 粗体English; not in hidden markers or link addresses, so every match can be highlighted)
// and selects the first match at or after the selection; empty query ends. md_find_in with in_source
// searches the Markdown source instead. Replacing a match that runs across hidden markers replaces
// only what is shown and keeps the markers.
uint32_t md_find(MdEngine *e, const uint8_t *utf8, size_t len, bool case_sensitive);
uint32_t md_find_in(MdEngine *e, const uint8_t *utf8, size_t len, bool case_sensitive, bool in_source);
bool md_find_next(MdEngine *e, bool backwards);
void md_find_status(const MdEngine *e, uint32_t *count, int32_t *current);
uint32_t md_replace(MdEngine *e, const uint8_t *utf8, size_t len, bool all);
void md_find_clear(MdEngine *e);

// Spell checking support: prose ranges (UTF-16 start/length pairs) in rows y0..y1, and the
// rectangles of any UTF-16 range.
size_t md_prose_ranges(const MdEngine *e, float y0, float y1, uint32_t *out, size_t cap);
size_t md_range_rects(MdEngine *e, uint32_t start, uint32_t len, MdRect *out, size_t cap);

// Images. The engine does not read files: after md_layout, ask for the sources it met, load
// them (relative to the document, from the network, ...), report each natural size in pixels
// (0 x 0 = cannot be loaded), lay out again. MD_CMD_IMAGE then names the id to draw.
// md_image_next_request returns id + 1, or 0 when there is nothing new; each source is handed
// out once. md_image_reset forgets all sources (another document was opened).
uint32_t md_image_next_request(MdEngine *e, const uint8_t **url, size_t *url_len);
bool md_image_url(const MdEngine *e, uint32_t id, const uint8_t **url, size_t *url_len);
// The picture under document point (x, y) (drawn, not a placeholder): its id + 1 and rectangle; 0 when
// there is none (views open their picture viewer with it).
uint32_t md_image_at(const MdEngine *e, float x, float y, MdRect *out);
void md_image_set_size(MdEngine *e, uint32_t id, float width, float height);
void md_image_reset(MdEngine *e);
// Ask again for one source (its picture changed or arrived late): handed out again by
// md_image_next_request under the same id, a placeholder until answered. Returns id + 1, 0 when no
// image shows it. Lay out again afterwards.
uint32_t md_image_reload(MdEngine *e, const uint8_t *url, size_t len);
// Every ![[...]] is a picture whatever its extension (off by default; for hosts whose ![[...]]
// always name pictures, e.g. ![[name|id]]): a last |300 or |300x200 is the size, the rest
// (name|id) the source handed to the host, name the alternative text. Parses again.
void md_set_wiki_images(MdEngine *e, bool on);

// Links. The link drawn at a document point (on its text, not just its line); the host opens it.
// kind 1 = web address or path as written ([t](dest), bare https:// / www. address, <...>),
// 2 = [[name#heading|alias]] (target "name#heading"). start/len: the construct, UTF-16.
enum { MD_LINK_URL = 1, MD_LINK_WIKI = 2 };
bool md_link_at(MdEngine *e, float x, float y, uint32_t *kind, const uint8_t **target, size_t *target_len,
                uint32_t *start, uint32_t *len);
// Folding headings (Obsidian): a top-level heading's section, up to the next heading of the same or a
// higher level, can be folded. The arrow shows for the heading under the pointer (md_set_hover: true when
// it changed, draw again; negative x / y = the pointer left) and for folded ones; md_mouse_down on an
// arrow or a folded heading's ... toggles it. md_fold_revision increases with every user fold change
// (not md_set_folds); md_folds / md_set_folds read / set them as UTF-16 positions of heading lines.
// A selection moving into a folded section (find, undo, host) opens it; md_unfold_at before scrolling
// to a heading inside one.
bool md_set_hover(MdEngine *e, float x, float y);
bool md_fold_at_caret(MdEngine *e, bool fold);
// Folds every foldable heading and callout (`> [!x]-` / `> [!x]+`, callout.rs), or opens them all.
void md_fold_all(MdEngine *e, bool fold);
// Whether a heading or a foldable callout is folded (what md_fold_all(false) would open).
bool md_any_folded(const MdEngine *e);
uint64_t md_fold_revision(const MdEngine *e);
size_t md_folds(const MdEngine *e, uint32_t *out, size_t cap);
void md_set_folds(MdEngine *e, const uint32_t *positions, size_t n);
bool md_unfold_at(MdEngine *e, uint32_t pos);

// Footnotes: the reference [^1] or definition label drawn at a document point. jump: UTF-16 position
// to go to (a reference's definition text, a label's first reference); text: for a reference the
// definition as plain text (hover text), empty for a label.
bool md_footnote_at(MdEngine *e, float x, float y, uint32_t *jump, const uint8_t **text, size_t *text_len);
// Obsidian tags: the #tag drawn at a document point (name without #); all tags of the document (the
// tags property, then #tags in the text, each once), one per line.
bool md_tag_at(MdEngine *e, float x, float y, const uint8_t **tag, size_t *tag_len);
void md_tags(MdEngine *e, const uint8_t **out, size_t *out_len);

// Outline. md_outline collects the headings and returns how many; md_outline_item reads one
// (level 1-6, text with markers removed, UTF-16 position of its line) until the next md_outline.
// md_find_heading: the heading a #fragment points to (Obsidian heading text or GitHub anchor).
// md_y_of: top of a UTF-16 position in document coordinates (scroll it into view).
uint32_t md_outline(MdEngine *e);
bool md_outline_item(const MdEngine *e, uint32_t i, uint32_t *level, const uint8_t **text, size_t *text_len, uint32_t *start);
bool md_find_heading(const MdEngine *e, const uint8_t *utf8, size_t len, uint32_t *start);
float md_y_of(MdEngine *e, uint32_t pos);

// Custom blocks: fenced blocks of languages the host registers (```anim ...) are drawn by the host,
// usually with a native view over the rectangle the engine reserves. After md_layout, measure the
// new requests (id, language, source = body lines without fences, width) with md_custom_set_height
// and lay out again; then md_custom_frames lists where every block is (document coordinates) to
// place the views. A source edit gives the block a new id; a width change asks again for the same id.
// With the caret in the block its source is shown above the result.
typedef struct {
    uint32_t id;
    uint32_t source_start; // UTF-16 position of the first source line (set the selection there to edit)
    float x, y, w, h;
} MdCustomFrame;
void md_custom_register(MdEngine *e, const uint8_t *utf8, size_t len);
void md_custom_clear(MdEngine *e);
bool md_custom_next_request(MdEngine *e, uint32_t *id, const uint8_t **lang, size_t *lang_len,
                            const uint8_t **source, size_t *source_len, float *width);
bool md_custom_info(const MdEngine *e, uint32_t id, const uint8_t **lang, size_t *lang_len,
                    const uint8_t **source, size_t *source_len);
void md_custom_set_height(MdEngine *e, uint32_t id, float height);
// Measure block id again with the same source and width (the host's drawing changed size, e.g.
// folded): it comes back from md_custom_next_request under the same id, the old height staying
// until md_custom_set_height. Lay out again after answering. False for an unknown id.
bool md_custom_remeasure(MdEngine *e, uint32_t id);
size_t md_custom_frames(const MdEngine *e, MdCustomFrame *out, size_t cap);

// Embedded notes: with md_set_embeds(e, true) (off by default: such lines stay links), ![[note]] /
// ![[note#heading]] alone on its line is drawn as a box with the note's content (notes: names without
// an extension or ending in .md; images are pictures, other files links). After md_layout, md_embed_next_request hands out each new note (id + 1, 0 when none); answer
// with md_embed_set (the note's Markdown, found = false: no such note); then lay out again. The engine
// shows the section #heading names. md_embed_reset asks again for all (a note changed). A click on the
// box is a wiki link (md_link_at kind 2).
uint32_t md_embed_next_request(MdEngine *e, const uint8_t **target, size_t *target_len);
void md_embed_set(MdEngine *e, uint32_t id, bool found, const uint8_t *utf8, size_t len);
void md_embed_reset(MdEngine *e);
void md_set_embeds(MdEngine *e, bool on);

// A quarter-em gap between Chinese / Japanese characters and Latin letters or digits right next to
// them, as Word and CSS text-autospace add (off by default). Display only: the text, copying and
// the caret stops stay as written.
void md_set_cjk_spacing(MdEngine *e, bool on);

// The document's own direction (false: left to right). Every paragraph, heading, list item, quote
// and table reads in the direction of its first strong letter anyway (Arabic, Hebrew, Persian, Urdu:
// right to left, with list markers, quote bars and the first table column on the right); this is the
// direction of lines without one (empty lines, digits only) and of source-mode lines. For a
// right-to-left interface or such notes.
void md_set_default_rtl(MdEngine *e, bool rtl);

// What this build has. MD_FEATURE_COMPLEX_SCRIPTS: Thai, Lao, Khmer and Burmese (written without
// spaces) break lines between words, from dictionaries compiled in (about 1.8 MB). The native
// libraries have it; in the browser, mdcore-full.wasm has it and mdcore.wasm does not (such text
// then wraps only at spaces).
enum { MD_FEATURE_COMPLEX_SCRIPTS = 1 };
uint32_t md_features(void);

// The document as text to read aloud (screen readers): what is shown, without Markdown's markers; one
// line per paragraph, heading, list item (with its bullet or number) or table row (cells separated by
// ", "); code and formulas as written. Valid until the next call that returns a string.
const uint8_t *md_readable_text(MdEngine *e, size_t *out_len);

// Every foldable heading shows its fold arrow in the left margin, not only the one under the pointer
// (touch screens have no hover). Off by default.
void md_set_fold_arrows(MdEngine *e, bool on);

// Tables and block formulas wider than the text column are drawn clipped to it (MD_CMD_CLIP ... MD_CMD_UNCLIP) with a
// thin scroll bar under them, and scroll sideways each on its own. Send horizontal wheel / trackpad
// movement over one here: dx points (positive shows more of its right side; the opposite of
// AppKit's scrollingDeltaX). False when there is no wide table or formula under (x, y) (document points, its
// bar included) or it is already at that end: pass the movement on. Dragging the bar goes through
// md_mouse; moving the caret into a hidden part scrolls the table to show it.
bool md_scroll_table(MdEngine *e, float x, float y, float dx);

// Lists whose first item is indented 4 columns or more (written with tabs in another editor, tabs
// and spaces often mixed) are not lists in Markdown: they show as "- item" lines. This rewrites them
// with standard indentation (a child under its parent's text, as Tab writes it; nesting as the
// previous editor read it: a tab counts as two spaces, deeper than the item above = its child) as
// one undoable change. False when there is none or the engine is read-only.
bool md_format_lists(MdEngine *e);

// [[...]] links resolved by the host. After md_layout, md_wiki_next_request hands out each new target
// ("name#heading", alias removed; returns id + 1, 0 = none); answer with md_wiki_set: exists (missing
// targets are drawn grey), display text used when no alias is written (len 0 = as written), hover
// text (len 0 = none); then lay out again. Unanswered targets look like ordinary links.
// md_wiki_reset asks again for everything (notes created / renamed / deleted).
uint32_t md_wiki_next_request(MdEngine *e, const uint8_t **target, size_t *target_len);
void md_wiki_set(MdEngine *e, uint32_t id, bool exists, const uint8_t *display, size_t display_len,
                 const uint8_t *tooltip, size_t tooltip_len);
bool md_wiki_tooltip(const MdEngine *e, const uint8_t *target, size_t len, const uint8_t **out, size_t *out_len);
void md_wiki_reset(MdEngine *e);

// Ordinary links described by the host (md_set_link_info(e, true) turns it on). After md_layout,
// md_link_info_next_request hands out each new address of [text](address) / <address> as written
// (id + 1, 0 = none; bare web addresses are not asked about); answer with md_link_info_set: exists
// (false: drawn grey), icon (true: a square before the link's text where the host draws its own
// icon, MD_CMD_ICON with this id), a hover text (len 0 = none); then lay out again. md_link_info_target
// gives an id's address back; md_link_info_reset asks again for everything (the host's state changed).
void md_set_link_info(MdEngine *e, bool on);
uint32_t md_link_info_next_request(MdEngine *e, const uint8_t **target, size_t *target_len);
void md_link_info_set(MdEngine *e, uint32_t id, bool exists, bool icon, const uint8_t *tooltip, size_t tooltip_len);
bool md_link_info_target(const MdEngine *e, uint32_t id, const uint8_t **out, size_t *out_len);
bool md_link_info_tooltip(const MdEngine *e, const uint8_t *target, size_t len, const uint8_t **out, size_t *out_len);
void md_link_info_reset(MdEngine *e);

// While editing (markers shown, not source mode), a link's (address "title") is drawn as one link
// icon: the caret steps over it as one character, Backspace right after it (Delete right before it)
// first selects it, md_replace_range of the address keeps the caret after the icon. Copy, find, undo work
// on the source as always. [text][label], <address>, bare addresses and images are not collapsed.
// md_link_url_at: the icon under a document point (start/len: the whole (...), url_start/url_len:
// the address alone, UTF-16; x, y, w, h: the icon). Off by default.
typedef struct {
    uint32_t start, len;
    uint32_t url_start, url_len;
    float x, y, w, h;
} MdLinkUrl;
void md_set_collapse_link_urls(MdEngine *e, bool on);
bool md_link_url_at(MdEngine *e, float x, float y, MdLinkUrl *out);

// Hidden content for studying (off by default; parses again): `||answer||` shows as a small eye in a
// pill, a `> [!hide] title` callout as its title line with an eye, its content folded away. A click
// on the eye (md_mouse_down) shows it, the eye of shown content hides it again. View state only (the
// text does not change): a note opens with everything hidden. md_set_hide_all shows / hides all
// and forgets the clicks. Off, `||…||` is text and `[!hide]` an ordinary callout.
void md_set_hide(MdEngine *e, bool on);
void md_set_hide_all(MdEngine *e, bool shown);
// A tap at document point (x, y) on an eye shows / hides its content, on a foldable callout's arrow
// folds / opens it (lay out again) and returns true; elsewhere nothing happens (false). For drawings
// without md_mouse_down, which handles eyes and arrows itself.
bool md_hide_tap(MdEngine *e, float x, float y);
// A right-click at document point (x, y), before the view shows its context menu: as md_mouse_down
// with one click, except that on the eye of hidden text the text is not shown and the caret goes
// after it (so md_spoiler_action offers to unhide it).
void md_context_press(MdEngine *e, float x, float y);
// What the context menu can do with hidden text at the selection: MD_SPOILER_HIDE (wrap the selection
// in `||…||`, `\|\|…\|\|` in a table cell), MD_SPOILER_UNHIDE (take the `||` off the hidden text
// holding the selection or the caret), or 0 (nothing: hidden content off, read-only, nothing
// selected, the selection over several paragraphs or cells, in code or a formula …).
enum { MD_SPOILER_HIDE = 1, MD_SPOILER_UNHIDE = 2 };
uint32_t md_spoiler_action(const MdEngine *e);
// Does what md_spoiler_action says as one undo step (lay out again); true when the text changed.
// Hiding puts the caret after the hidden text, unhiding selects the text that was hidden.
bool md_toggle_spoiler(MdEngine *e);

// Long formulas the host edits (off by default): while editing, a formula with more than `len`
// characters of TeX stays drawn with the caret at it (no source, so a table does not change shape).
// The caret steps over it; ←/→ arriving at it selects it (Return then does nothing here: call
// md_selected_math and edit it), Backspace after it / Delete before it selects it, the next press
// deletes it. A find (md_select_revealing) going into one shows its source until the selection moves.
typedef struct {
    uint32_t start, len;          // the whole formula ($…$ or the $$ block's lines), UTF-16
    uint32_t tex_start, tex_len;  // the TeX between the delimiters as written, UTF-16
    bool block;                   // a $$ block
    float x, y, w, h;             // the formula drawn, document coordinates
    const uint8_t *tex;           // the TeX, UTF-8 (a block's line prefixes removed), valid until
    size_t tex_bytes;             // the next call on e
} MdMath;
void md_set_collapse_long_math(MdEngine *e, bool on, uint32_t len);
bool md_math_at(MdEngine *e, float x, float y, MdMath *out);
bool md_selected_math(MdEngine *e, MdMath *out);
// Replaces the TeX of the formula at UTF-16 offset `at` (one undo step; the caret goes after it;
// a block's lines get their `> ` / indent back). False when there is no formula there.
bool md_replace_math(MdEngine *e, uint32_t at, const uint8_t *utf8, size_t len);

// Formula check, no engine needed: can RaTeX lay out this TeX (without $; display = block formula)?
// On false, err / err_len (may be NULL) get the reason, valid until the next call on this thread.
bool md_math_check(const uint8_t *utf8, size_t len, bool display, const uint8_t **err, size_t *err_len);

// Page geometry (points): margins and the widest text column (0 = no limit; a narrower column is
// centred between the margins). Negative = automatic (left / right 6 % of width within 16-56 pt, top
// 1.6x and bottom 2x the text size). Document height = top + content + bottom exactly. Takes effect
// at the next md_layout. md_content_x: left edge of the text column.
void md_set_page(MdEngine *e, float top, float left, float bottom, float right, float max_width);
float md_content_x(const MdEngine *e);
// Frees the layout caches of an engine that is off screen (text, selection, undo and host answers stay).
// Call md_layout again before painting or asking for geometry.
void md_purge_caches(MdEngine *e);

// Theme overrides on top of the light / dark theme, kept across md_set_theme; md_theme_reset drops
// them. Colours are 0xRRGGBBAA. Values: heading size (x text size), space above a heading (x text
// size), list indent per level (pt; 0 = by marker kind). Take effect at the next md_layout.
enum {
    MD_THEME_TEXT = 1, MD_THEME_MUTED = 2, MD_THEME_LINK = 3, MD_THEME_MARKER = 4,
    MD_THEME_CODE_BLOCK_BG = 5, MD_THEME_CODE_BG = 6, MD_THEME_QUOTE_BAR = 7, MD_THEME_TABLE_BORDER = 8,
    MD_THEME_TABLE_HEADER_BG = 9, MD_THEME_BACKGROUND = 10, MD_THEME_ACCENT = 11, MD_THEME_HIGHLIGHT_BG = 12,
    MD_THEME_RULE = 13, MD_THEME_ERROR = 14, MD_THEME_FIND_BG = 15, MD_THEME_TABLE_STRIPE = 16, MD_THEME_CURRENT_LINE = 17,
    MD_THEME_HEADING_SCALE_1 = 101, // ... 106 for level 6 (defaults 2.0 1.5 1.25 1.0 0.875 0.85)
    MD_THEME_HEADING_GAP_1 = 111,   // ... 116 for level 6 (defaults 1.5 1.5 1.2 1.2 1.2 1.2)
    MD_THEME_LIST_INDENT = 120,
};
void md_theme_set_color(MdEngine *e, uint32_t key, uint32_t rgba);
void md_theme_set_value(MdEngine *e, uint32_t key, float value);
void md_theme_reset(MdEngine *e);

// Fonts. md_fonts_register adds a font file (TrueType / OpenType / collection; in the browser build
// also WOFF2) for every engine of
// the process; the family names it holds go to `names`, one per line (valid until the next call on
// this thread); returns how many (0 = not a font). Engines pick it up at their next md_layout once
// a family list names it. In the browser there are no system fonts: the web shell registers them all.
// md_theme_set_family replaces the body / code family list, CSS-style (`"Inter", "Noto Sans SC",
// sans-serif`); empty = built-in list. Kept across md_set_theme, dropped by md_theme_reset.
enum { MD_FAMILY_BODY = 1, MD_FAMILY_MONO = 2 };
uint32_t md_fonts_register(const uint8_t *data, size_t len, const uint8_t **names, size_t *names_len);
void md_theme_set_family(MdEngine *e, uint32_t key, const uint8_t *utf8, size_t len);
// Outline of a glyph from the draw commands, in ems (multiply by the run's size; y down from the
// baseline), for shells that cannot draw a glyph by id (the browser's canvas). False = no outline
// (a space, a bitmap emoji). Valid until the next call on this thread.
bool md_glyph_outline(const MdEngine *e, uint32_t font, uint32_t glyph, const MdPathOp **ops, size_t *count);

// Attachments (off by default): a link alone on its line and a <video> / <audio> block are handed to the
// host as custom blocks of language " attachment" (leading blank: no fence can name it), source
// "target\nlink text" ("address\nvideo" / "address\naudio"). Answer with md_custom_set_height: a height
// shows the host's element (player, PDF viewer) below the link — in place of a <video> / <audio>
// element —, 0 leaves an ordinary link. md_custom_frames lists them with the custom blocks.
void md_set_attachments(MdEngine *e, bool on);

// Which Markdown the engine reads. OBSIDIAN (default): #tags, %%comments%%, [[links]], ![[embeds]],
// callouts, table cell merges (< / ^), ![alt|300] sizes. JOPLIN: markdown-it with Joplin's defaults —
// none of those; task boxes only in bullet lists; bare domains (pan.baidu.com) and addresses after
// quotes are links. Parses the document again: set it before md_set_text. md_to_html_dialect: md_to_html
// in a dialect.
// HTML: an HTML note (Joplin's markup_language 2), never read as Markdown, shown in source mode only.
enum { MD_DIALECT_OBSIDIAN = 0, MD_DIALECT_JOPLIN = 1, MD_DIALECT_HTML = 2 };
// Source mode: the Markdown as written — every marker shown, one line after another at the same height,
// coloured by its syntax (fenced code by its language) — nothing typeset, no pictures, attachments or
// custom blocks asked for. Selection, history and text stay; switching is not a change. Options: the
// monospaced font (default) or the body font; a faint background on the caret's line (default on;
// colour MD_THEME_CURRENT_LINE). Tab in source mode types a tab; Shift+Tab outdents the line; a
// selection over several lines is indented / outdented by one tab in both modes.
void md_set_source_mode(MdEngine *e, bool on);
void md_set_source_options(MdEngine *e, bool mono, bool current_line);
// Full-width brackets and quotes pair as you type (default on); with a selection they always wrap.
void md_set_auto_pair_wide(MdEngine *e, bool on);
void md_set_dialect(MdEngine *e, uint32_t dialect);
void md_to_html_dialect(const uint8_t *utf8, size_t len, uint32_t dialect, const uint8_t **out, size_t *out_len);

// Markdown -> HTML (clipboard: a copied table pastes as a real table). Formulas keep their TeX source,
// front matter is left out; starts with <meta charset="utf-8">. No engine needed; the result stays
// valid until the next call on this thread.
void md_to_html(const uint8_t *utf8, size_t len, const uint8_t **out, size_t *out_len);
// HTML -> Markdown (pasting from a web page, Word, Pages, Google Docs). False when plain text is the
// better paste (nothing left, or a code editor's copy). No engine needed; valid until the next call
// on this thread.
bool md_html_to_markdown(const uint8_t *utf8, size_t len, const uint8_t **out, size_t *out_len);

// Host edits: replace a UTF-16 range with text as one undo step (caret after it); a custom block's view
// writes its source back (body lines, no fences; container prefixes kept). Nothing in a read-only engine.
void md_replace_range(MdEngine *e, uint32_t start, uint32_t range_len, const uint8_t *utf8, size_t len);
bool md_custom_replace_source(MdEngine *e, uint32_t id, const uint8_t *utf8, size_t len);

// Line limit: only the first `lines` lines (0: all; wrapped lines, a display formula, a table row each
// count one), the last ending in "…" when more follows. From the next md_layout on, whose height stops
// after that line. md_truncated: the last layout left lines out.
void md_set_max_lines(MdEngine *e, uint32_t lines);
// Tables too wide for the column as cards, one per row, also while they are edited (an editor shows
// empty cells too; the first card's headers are the header row's cells):
// 0 never (default: they scroll sideways), 1 on narrow columns (a phone held upright), 2 always.
void md_set_table_cards(MdEngine *e, uint32_t mode);
bool md_truncated(const MdEngine *e);
// The host draws the selection itself (iOS: the system, with its handles): md_paint leaves it out. Off
// by default; the marked text's underline, find matches and highlights are painted as always.
void md_set_host_selection(MdEngine *e, bool on);
// Whether a press at document point (x, y) works something drawn there (a fold arrow, the eye of hidden
// content, the arrow of a <details> or a foldable callout, a properties button, an editor's checkbox)
// rather than placing the caret; md_mouse there does it.
bool md_control_at(MdEngine *e, float x, float y);

// Highlights under the text (UTF-16 ranges, 0xRRGGBBAA), replacing the previous set; count 0 clears.
// They do not follow edits: meant for read-only views.
typedef struct { uint32_t start, len, color; } MdHighlight;
void md_set_highlights(MdEngine *e, const MdHighlight *ranges, size_t count);

// Properties panel (YAML front matter). A header row (disclosure triangle, label, add button) and one row
// per key (a delete button each); single-line values are edited right in the panel, anything else opens the
// YAML. Read-only engines only collapse / expand. md_properties_collapsed changes when the triangle is
// clicked: keep it and set it on other documents. md_properties_set_bar: an empty bar with an add button
// on editable documents without front matter.
void md_properties_set_collapsed(MdEngine *e, bool collapsed);
bool md_properties_collapsed(const MdEngine *e);
void md_properties_set_label(MdEngine *e, const uint8_t *utf8, size_t len);
void md_properties_set_bar(MdEngine *e, bool show);
bool md_properties_add(MdEngine *e);

#ifdef __cplusplus
}
#endif

#endif // MDCORE_H
