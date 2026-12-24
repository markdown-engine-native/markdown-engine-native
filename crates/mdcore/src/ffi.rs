//! C ABI for the platform shells. See `include/mdcore.h` for the contract.
//!
//! The engine is single-threaded: call every function for one engine from the same thread.
//! Pointers returned by `md_paint` / `md_font` / `md_source` / `md_substring` /
//! `md_selected_text` stay valid until the next call that changes the engine, or until
//! `md_engine_free`. Text positions are UTF-16 code units of the whole source (what macOS,
//! Android and Windows input methods use).

use crate::layout::Engine;
use crate::paint::{MdCmd, MdPathOp};

#[repr(C)]
pub struct MdPaintList {
    pub cmds: *const MdCmd,
    pub cmd_count: usize,
    pub glyph_ids: *const u16,
    /// x, y pairs: `glyph_pos[2*i]`, `glyph_pos[2*i+1]`
    pub glyph_pos: *const f32,
    pub glyph_count: usize,
    pub path_ops: *const MdPathOp,
    pub path_count: usize,
}

#[repr(C)]
pub struct MdFontInfo {
    pub data: *const u8,
    pub len: usize,
    pub index: u32,
    pub var_count: u32,
    pub var_tags: *const u32,
    pub var_values: *const f32,
}

#[repr(C)]
#[derive(Default)]
pub struct MdStats {
    pub init_ms: f64,
    pub parse_ms: f64,
    pub layout_ms: f64,
    pub paint_ms: f64,
    pub blocks: u32,
    pub blocks_reused: u32,
    pub paras_shaped: u32,
    pub paras_rebroken: u32,
    pub maths_typeset: u32,
    pub cmds: u32,
    pub glyphs: u32,
    pub chars: u32,
    pub fonts: u32,
}

#[repr(C)]
#[derive(Default)]
pub struct MdRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

fn rect(r: (f32, f32, f32, f32)) -> MdRect {
    MdRect { x: r.0, y: r.1, w: r.2, h: r.3 }
}

/// Every C entry point runs inside this: a panic (an engine bug) must not cross the C boundary,
/// where it would abort the host app. The call then returns a neutral value instead (false, 0,
/// null, nothing), and the engine keeps working with its previous state. What panicked, and in
/// which entry point, is kept for `md_take_panic` (hosts write it to their logs).
#[track_caller]
fn guard<R: FfiDefault>(f: impl FnOnce() -> R) -> R {
    let entry = std::panic::Location::caller();
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| {
        record_panic(entry);
        R::ffi_default()
    })
}

/// An edit (typing, the input method, a key command) inside `guard`: after a panic the text may
/// already have changed while the parse and the layout have not, so the document is parsed and
/// laid out again from the text as it is.
#[track_caller]
fn guard_edit(e: *mut Engine, f: impl FnOnce(&mut Engine)) {
    let entry = std::panic::Location::caller();
    let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(unsafe { &mut *e }))).is_ok();
    if !ok {
        record_panic(entry);
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let e = unsafe { &mut *e };
            e.reparse();
            e.relayout();
        }));
    }
}

thread_local! {
    /// The last panic on this thread ("file:line: message"), set by the hook; caught panics the
    /// engine handles itself (inside a parse) leave it here unused.
    static PANIC_SEEN: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// Panics the C interface caught, oldest first, until `md_take_panic` takes them.
static PANICS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Notes where a panic happened, then lets the host's (or the default) hook report it as before.
fn install_panic_hook() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let at = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
            let msg = info.payload_as_str().unwrap_or("");
            let _ = PANIC_SEEN.try_with(|p| {
                if let Ok(mut p) = p.try_borrow_mut() {
                    *p = format!("{at}: {msg}");
                }
            });
            previous(info);
        }));
    });
}

fn record_panic(entry: &std::panic::Location) {
    let seen = PANIC_SEEN.try_with(|p| p.borrow_mut().split_off(0)).unwrap_or_default();
    let line = format!("in ffi.rs:{}: {}", entry.line(), if seen.is_empty() { "(unknown)" } else { &seen });
    if let Ok(mut v) = PANICS.lock() {
        // A host that never reads them must not grow without end.
        if v.len() < 64 {
            v.push(line);
        }
    }
}

/// Takes the oldest panic the C interface caught (an engine bug the call survived): copies up to
/// `cap` bytes of UTF-8 (where it happened and its message) to `buf` and returns the full length;
/// 0 when there is none. Call it until it returns 0.
///
/// # Safety
/// `buf` points to `cap` writable bytes (or is null with `cap` 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_take_panic(buf: *mut u8, cap: usize) -> usize {
    let Some(s) = PANICS.lock().ok().and_then(|mut v| if v.is_empty() { None } else { Some(v.remove(0)) }) else { return 0 };
    let mut n = s.len().min(cap);
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    if n > 0 && !buf.is_null() {
        unsafe { std::ptr::copy_nonoverlapping(s.as_ptr(), buf, n) };
    }
    s.len()
}

trait FfiDefault {
    fn ffi_default() -> Self;
}

macro_rules! ffi_default_zero {
    ($($t:ty),*) => { $(impl FfiDefault for $t { fn ffi_default() -> Self { Default::default() } })* };
}
ffi_default_zero!((), bool, u32, u64, i32, i64, usize, f32);

impl<T> FfiDefault for *const T {
    fn ffi_default() -> Self {
        std::ptr::null()
    }
}

impl<T> FfiDefault for *mut T {
    fn ffi_default() -> Self {
        std::ptr::null_mut()
    }
}

unsafe fn bytes<'a>(p: *const u8, len: usize) -> &'a [u8] {
    if len == 0 || p.is_null() { &[] } else { unsafe { std::slice::from_raw_parts(p, len) } }
}

fn repl(start: i64, len: i64) -> Option<(usize, usize)> {
    (start >= 0).then(|| (start as usize, len.max(0) as usize))
}

#[unsafe(no_mangle)]
pub extern "C" fn md_engine_new(dark: bool, base_size: f32) -> *mut Engine {
    install_panic_hook();
    Box::into_raw(Box::new(Engine::new(dark, base_size)))
}

/// # Safety
/// `e` must come from `md_engine_new` and not be used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_engine_free(e: *mut Engine) {
    guard(move || {
        if !e.is_null() {
            drop(unsafe { Box::from_raw(e) });
        }
    })
}

/// # Safety
/// `e` valid; `utf8` points to `len` readable bytes (invalid UTF-8 is replaced).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_text(e: *mut Engine, utf8: *const u8, len: usize) {
    guard(move || {
        let e = unsafe { &mut *e };
        e.set_text(String::from_utf8_lossy(unsafe { bytes(utf8, len) }).into_owned());
        e.relayout();
    })
}

/// Replaces the document without laying it out (call md_layout with the right width next).
///
/// # Safety
/// Same as `md_set_text`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_text_no_layout(e: *mut Engine, utf8: *const u8, len: usize) {
    guard(move || {
        let e = unsafe { &mut *e };
        e.set_text(String::from_utf8_lossy(unsafe { bytes(utf8, len) }).into_owned());
    })
}

/// Sets the width that edits and md_set_text lay out at, without laying out now.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_width(e: *mut Engine, width: f32) {
    guard(move || {
        unsafe { &mut *e }.last_width = width.max(0.0);
    })
}

/// `n` copies of the text, every line of each later copy made unique (see `sample.rs`), as
/// the document. For honest timings on large documents.
///
/// # Safety
/// Same as `md_set_text`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_text_repeated(e: *mut Engine, utf8: *const u8, len: usize, n: u32) {
    guard(move || {
        let e = unsafe { &mut *e };
        let one = String::from_utf8_lossy(unsafe { bytes(utf8, len) });
        e.set_text(crate::sample::repeat_varied(&one, n as usize));
        e.relayout();
    })
}

/// The current source text (UTF-8, not NUL-terminated); its length goes to `out_len`.
///
/// # Safety
/// `e` valid, `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_source(e: *const Engine, out_len: *mut usize) -> *const u8 {
    guard(move || {
        let s = unsafe { &*e }.source();
        unsafe { *out_len = s.len() };
        s.as_ptr()
    })
}

/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_theme(e: *mut Engine, dark: bool, base_size: f32) {
    guard(move || {
        unsafe { &mut *e }.set_theme(dark, base_size);
    })
}

/// Editing on/off (caret, revealing markers under it) and whether markers are revealed at all.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_editable(e: *mut Engine, editable: bool, reveal_markers: bool) {
    guard(move || {
        let e = unsafe { &mut *e };
        e.editable = editable;
        e.reveal_markers = reveal_markers;
        e.relayout();
    })
}

/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_layout(e: *mut Engine, width: f32) -> f32 {
    guard(move || {
        unsafe { &mut *e }.layout(width)
    })
}

/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_doc_height(e: *const Engine) -> f32 {
    guard(move || {
        unsafe { &*e }.doc_height()
    })
}

/// # Safety
/// `e` valid, `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_paint(e: *mut Engine, y0: f32, y1: f32, out: *mut MdPaintList) {
    guard(move || {
        let e = unsafe { &mut *e };
        e.paint(y0, y1);
        let b = &e.paint_buf;
        unsafe {
            *out = MdPaintList {
                cmds: b.cmds.as_ptr(),
                cmd_count: b.cmds.len(),
                glyph_ids: b.glyph_ids.as_ptr(),
                glyph_pos: b.glyph_pos.as_ptr(),
                glyph_count: b.glyph_ids.len(),
                path_ops: b.path_ops.as_ptr(),
                path_count: b.path_ops.len(),
            };
        }
    })
}

/// # Safety
/// `e` valid, `out` writable. Returns false for an unknown id.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_font(e: *const Engine, id: u32, out: *mut MdFontInfo) -> bool {
    guard(move || {
        let e = unsafe { &*e };
        let Some(f) = e.fonts.get(id) else { return false };
        let data = f.data.data();
        unsafe {
            *out = MdFontInfo {
                data: data.as_ptr(),
                len: data.len(),
                index: f.index,
                var_count: f.var_tags.len() as u32,
                var_tags: f.var_tags.as_ptr(),
                var_values: f.var_values.as_ptr(),
            };
        }
        true
    })
}

/// # Safety
/// `e` valid, `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_stats(e: *const Engine, out: *mut MdStats) {
    guard(move || {
        let e = unsafe { &*e };
        let s = &e.stats;
        unsafe {
            *out = MdStats {
                init_ms: s.init_ms,
                parse_ms: s.parse_ms,
                layout_ms: s.layout_ms,
                paint_ms: s.paint_ms,
                blocks: s.blocks,
                blocks_reused: s.blocks_reused,
                paras_shaped: s.paras_shaped,
                paras_rebroken: s.paras_rebroken,
                maths_typeset: s.maths_typeset,
                cmds: s.cmds,
                glyphs: s.glyphs,
                chars: s.chars,
                fonts: e.fonts.entries().len() as u32,
            };
        }
    })
}

/// Increases with every change of the text (edits, undo, composition).
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_revision(e: *const Engine) -> u64 {
    guard(move || {
        unsafe { &*e }.revision
    })
}

/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_background(e: *const Engine) -> u32 {
    guard(move || {
        unsafe { &*e }.theme.bg
    })
}

// ---------------------------------------------------------------------------
// Editing
// ---------------------------------------------------------------------------

/// Typed or committed text. `repl_start < 0`: replace the marked text, else the selection.
///
/// # Safety
/// `e` valid; `utf8` points to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_insert_text(e: *mut Engine, utf8: *const u8, len: usize, repl_start: i64, repl_len: i64) {
    guard_edit(e, move |e| {
        let s = String::from_utf8_lossy(unsafe { bytes(utf8, len) }).into_owned();
        e.insert_text(&s, repl(repl_start, repl_len));
    })
}

/// The input method's in-progress text; `sel_*` is the selection inside it.
///
/// # Safety
/// `e` valid; `utf8` points to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_marked_text(
    e: *mut Engine,
    utf8: *const u8,
    len: usize,
    sel_start: u32,
    sel_len: u32,
    repl_start: i64,
    repl_len: i64,
) {
    guard_edit(e, move |e| {
        let s = String::from_utf8_lossy(unsafe { bytes(utf8, len) }).into_owned();
        e.set_marked_text(&s, (sel_start as usize, sel_len as usize), repl(repl_start, repl_len));
    })
}

/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_unmark_text(e: *mut Engine) {
    guard_edit(e, move |e| e.unmark_text())
}

/// # Safety
/// `e` valid, outputs writable. Returns false when there is no marked text.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_marked_range(e: *const Engine, start: *mut u32, len: *mut u32) -> bool {
    guard(move || {
        match unsafe { &*e }.marked_range_u16() {
            Some((s, l)) => {
                unsafe {
                    *start = s as u32;
                    *len = l as u32;
                }
                true
            }
            None => false,
        }
    })
}

/// # Safety
/// `e` valid, outputs writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_selected_range(e: *const Engine, start: *mut u32, len: *mut u32) {
    guard(move || {
        let (s, l) = unsafe { &*e }.selected_range_u16();
        unsafe {
            *start = s as u32;
            *len = l as u32;
        }
    })
}

/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_selected_range(e: *mut Engine, start: u32, len: u32) {
    guard(move || {
        unsafe { &mut *e }.set_selected_range_u16(start as usize, len as usize);
    })
}

/// Selects UTF-16 range [start, start + len) so that it can be seen (a find going to a match):
/// folded sections holding it open, a match in a link address drawn as an icon shows that address
/// as text until the selection moves.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_select_revealing(e: *mut Engine, start: u32, len: u32) {
    guard(move || {
        let e = unsafe { &mut *e };
        let r = e.range_u8(start as usize, len as usize);
        e.select_revealing(r.start, r.end);
    })
}

/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_length_u16(e: *const Engine) -> u32 {
    guard(move || {
        crate::text::len_u16(unsafe { &*e }.source()) as u32
    })
}

/// UTF-8 bytes of a UTF-16 range of the source; the UTF-16 range actually returned goes to
/// `actual_start` / `actual_len` (it is clamped to the text).
///
/// # Safety
/// `e` valid, outputs writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_substring(
    e: *const Engine,
    start: u32,
    len: u32,
    out_len: *mut usize,
    actual_start: *mut u32,
    actual_len: *mut u32,
) -> *const u8 {
    guard(move || {
        let e = unsafe { &*e };
        let r = e.range_u8(start as usize, len as usize);
        let s = e.source();
        let a = crate::text::u8_to_u16(s, r.start);
        let b = crate::text::u8_to_u16(s, r.end);
        unsafe {
            *out_len = r.len();
            *actual_start = a as u32;
            *actual_len = (b - a) as u32;
        }
        s[r].as_ptr()
    })
}

/// First rectangle (document coordinates) of a UTF-16 range; the caret rectangle when empty.
///
/// # Safety
/// `e` valid, `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_first_rect(e: *mut Engine, start: u32, len: u32, out: *mut MdRect) -> bool {
    guard(move || {
        match unsafe { &mut *e }.first_rect_u16(start as usize, len as usize) {
            Some(r) => {
                unsafe { *out = rect(r) };
                true
            }
            None => false,
        }
    })
}

/// UTF-16 index under a document point.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_index_at(e: *mut Engine, x: f32, y: f32) -> u32 {
    guard(move || {
        unsafe { &mut *e }.index_at_u16(x, y) as u32
    })
}

/// Caret rectangle (document coordinates) at the selection's focus.
///
/// # Safety
/// `e` valid, `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_caret_rect(e: *mut Engine, out: *mut MdRect) -> bool {
    guard(move || {
        match unsafe { &mut *e }.caret() {
            Some(r) => {
                unsafe { *out = rect(r) };
                true
            }
            None => false,
        }
    })
}

/// A movement / editing command (`MD_CMD_*`, OR `MD_EXTEND` to extend the selection).
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_command(e: *mut Engine, code: u32) {
    guard_edit(e, move |e| e.command(code))
}

/// Mouse: `phase` 0 = down (with click count and Shift), 1 = drag.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_mouse(e: *mut Engine, phase: u32, x: f32, y: f32, clicks: u32, shift: bool) {
    guard(move || {
        let e = unsafe { &mut *e };
        if phase == 0 {
            e.mouse_down(x, y, clicks, shift);
        } else {
            e.mouse_drag(x, y);
        }
    })
}

/// While the mouse button is held (`on` before md_mouse phase 0, off at the release), markers stay
/// revealed where they were at the press, so the text does not move under the pointer while a
/// selection is made; the release reveals them at the caret (as Obsidian does). A text change ends it.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_hold_reveal(e: *mut Engine, on: bool) {
    guard(move || unsafe { &mut *e }.hold_reveal(on))
}

/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_undo(e: *mut Engine) -> bool {
    guard(move || {
        unsafe { &mut *e }.undo()
    })
}

/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_redo(e: *mut Engine) -> bool {
    guard(move || {
        unsafe { &mut *e }.redo()
    })
}

/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_can_undo(e: *const Engine) -> bool {
    guard(move || {
        unsafe { &*e }.can_undo()
    })
}

/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_can_redo(e: *const Engine) -> bool {
    guard(move || {
        unsafe { &*e }.can_redo()
    })
}

/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_auto_pair(e: *mut Engine, on: bool) {
    guard(move || {
        unsafe { &mut *e }.auto_pair = on;
    })
}

/// Cell holding the caret: row (0 = header), column, and the table's rows / columns.
///
/// # Safety
/// `e` valid, outputs writable. False when the caret is not in a table.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_table_state(e: *const Engine, row: *mut u32, col: *mut u32, rows: *mut u32, cols: *mut u32) -> bool {
    guard(move || {
        match unsafe { &*e }.table_state() {
            Some((r, c, nr, nc)) => {
                unsafe {
                    *row = r as u32;
                    *col = c as u32;
                    *rows = nr as u32;
                    *cols = nc as u32;
                }
                true
            }
            None => false,
        }
    })
}

/// Columns and rows the (merged) cell holding the caret covers.
///
/// # Safety
/// `e` valid, outputs writable. False when the caret is not in a table.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_table_span(e: *const Engine, cols: *mut u32, rows: *mut u32) -> bool {
    guard(move || match unsafe { &*e }.table_span() {
        Some((c, r)) => {
            unsafe {
                *cols = c as u32;
                *rows = r as u32;
            }
            true
        }
        None => false,
    })
}

/// `MD_TABLE_*` operation on the table holding the caret.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_table_op(e: *mut Engine, op: u32) -> bool {
    guard(move || {
        unsafe { &mut *e }.table_op(op)
    })
}

/// Starts (or updates) a search in the text as shown (also across formatting; not in hidden
/// markers or link addresses); returns the number of matches. An empty query ends it.
///
/// # Safety
/// `e` valid; `utf8` points to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_find(e: *mut Engine, utf8: *const u8, len: usize, case_sensitive: bool) -> u32 {
    unsafe { md_find_in(e, utf8, len, case_sensitive, false) }
}

/// `md_find`, or with `in_source` in the Markdown source itself (markers, link addresses and all).
///
/// # Safety
/// `e` valid; `utf8` points to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_find_in(e: *mut Engine, utf8: *const u8, len: usize, case_sensitive: bool, in_source: bool) -> u32 {
    guard(move || {
        let e = unsafe { &mut *e };
        let q = String::from_utf8_lossy(unsafe { bytes(utf8, len) }).into_owned();
        e.find_in(&q, case_sensitive, in_source) as u32
    })
}

/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_find_next(e: *mut Engine, backwards: bool) -> bool {
    guard(move || {
        unsafe { &mut *e }.find_next(backwards)
    })
}

/// Number of matches and the index of the selected one (-1 if none is selected).
///
/// # Safety
/// `e` valid, outputs writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_find_status(e: *const Engine, count: *mut u32, current: *mut i32) {
    guard(move || {
        let (n, cur) = unsafe { &*e }.find_status();
        unsafe {
            *count = n as u32;
            *current = cur.map_or(-1, |c| c as i32);
        }
    })
}

/// Replaces the selected match (`all` = false, then selects the next) or every match.
///
/// # Safety
/// `e` valid; `utf8` points to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_replace(e: *mut Engine, utf8: *const u8, len: usize, all: bool) -> u32 {
    guard(move || {
        let e = unsafe { &mut *e };
        let with = String::from_utf8_lossy(unsafe { bytes(utf8, len) }).into_owned();
        e.replace_found(&with, all) as u32
    })
}

/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_find_clear(e: *mut Engine) {
    guard(move || {
        unsafe { &mut *e }.clear_find();
    })
}

/// Plain-prose ranges (UTF-16 start, length pairs) in the rows `y0..y1`, for spell checking.
/// Writes at most `cap` pairs into `out`; returns how many there are.
///
/// # Safety
/// `e` valid; `out` has room for `2 * cap` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_prose_ranges(e: *const Engine, y0: f32, y1: f32, out: *mut u32, cap: usize) -> usize {
    guard(move || {
        let e = unsafe { &*e };
        let ranges = e.prose_ranges(y0, y1);
        let mut pos: Vec<usize> = ranges.iter().flat_map(|r| [r.start, r.end]).collect();
        pos.sort_unstable();
        let u16s = crate::text::u8_to_u16_sorted(e.source(), &pos);
        let lookup = |p: usize| u16s[pos.binary_search(&p).unwrap_or(0)];
        for (k, r) in ranges.iter().take(cap).enumerate() {
            let (a, b) = (lookup(r.start), lookup(r.end));
            unsafe {
                *out.add(2 * k) = a as u32;
                *out.add(2 * k + 1) = (b - a) as u32;
            }
        }
        ranges.len()
    })
}

/// Rectangles (document coordinates) covering a UTF-16 range; at most `cap` are written.
///
/// # Safety
/// `e` valid; `out` has room for `cap` rectangles.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_range_rects(e: *mut Engine, start: u32, len: u32, out: *mut MdRect, cap: usize) -> usize {
    guard(move || {
        let e = unsafe { &mut *e };
        let r = e.range_u8(start as usize, len as usize);
        let rects = e.range_rects(r.start, r.end, f32::MIN, f32::MAX);
        for (k, x) in rects.iter().take(cap).enumerate() {
            unsafe { *out.add(k) = rect(*x) };
        }
        rects.len().min(cap)
    })
}

/// The selected source text (Markdown), for copy.
///
/// # Safety
/// `e` valid, `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_selected_text(e: *const Engine, out_len: *mut usize) -> *const u8 {
    guard(move || {
        let s = unsafe { &*e }.selected_text();
        unsafe { *out_len = s.len() };
        s.as_ptr()
    })
}

/// The selection as shown (markers and link addresses left out): what "use the selection for
/// find" searches for. Valid until the next call that returns a string.
///
/// # Safety
/// `e` valid; `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_selected_shown_text(e: *mut Engine, out_len: *mut usize) -> *const u8 {
    guard(move || {
        let e = unsafe { &mut *e };
        e.scratch = e.selected_shown_text();
        unsafe { *out_len = e.scratch.len() };
        e.scratch.as_ptr()
    })
}

/// Whether text in an embedded note or an HTML block is selected (aside.rs): `md_selected_text`
/// gives it, the caret is hidden; `out` gets its first rectangle (for a menu).
///
/// # Safety
/// `e` valid; `out` writable or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_aside_selection(e: *mut Engine, out: *mut MdRect) -> bool {
    guard(move || {
        let e = unsafe { &mut *e };
        match e.aside_rect() {
            Some((x, y, w, h)) => {
                if !out.is_null() {
                    unsafe { *out = MdRect { x, y, w, h } };
                }
                true
            }
            None => false,
        }
    })
}

/// Whether the last press went into an embedded note's or an HTML block's text (an aside selection is
/// being made, maybe still empty): a view does not scroll to the caret for it.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_aside_active(e: *const Engine) -> bool {
    guard(move || unsafe { &*e }.aside_active())
}

/// Whether the selection starts in a code block, formula block, the properties, HTML source or a
/// table cell: paste plain text there (not HTML converted to Markdown).
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_caret_in_code(e: *const Engine) -> bool {
    guard(move || unsafe { &*e }.caret_in_code())
}

// ---------------------------------------------------------------------------
// Images (see image.rs): the host loads, the engine lays out and says where to draw.
// ---------------------------------------------------------------------------

/// The next image source the host has not been asked about (each is handed out once). Returns
/// its id + 1 and the source as written (UTF-8, not NUL-terminated), or 0 when there is none.
///
/// # Safety
/// `e` valid, `url`/`url_len` writable. The pointer stays valid until the next call on `e`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_image_next_request(e: *mut Engine, url: *mut *const u8, url_len: *mut usize) -> u32 {
    guard(move || {
        match unsafe { &mut *e }.images.next_request() {
            Some((id, u)) => {
                unsafe {
                    *url = u.as_ptr();
                    *url_len = u.len();
                }
                id + 1
            }
            None => 0,
        }
    })
}

/// The picture under document point (x, y) (a drawn one, not a placeholder): its id + 1, its
/// rectangle into `out`; 0 when there is none. Views open their picture viewer with it.
///
/// # Safety
/// `e` valid, `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_image_at(e: *const Engine, x: f32, y: f32, out: *mut MdRect) -> u32 {
    guard(move || match unsafe { &*e }.image_at(x, y) {
        Some((id, (rx, ry, rw, rh))) => {
            unsafe { *out = MdRect { x: rx, y: ry, w: rw, h: rh } };
            id + 1
        }
        None => 0,
    })
}

/// The source of image `id` as written. False for an unknown id.
///
/// # Safety
/// `e` valid, `url`/`url_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_image_url(e: *const Engine, id: u32, url: *mut *const u8, url_len: *mut usize) -> bool {
    guard(move || {
        match unsafe { &*e }.images.url(id) {
            Some(u) => {
                unsafe {
                    *url = u.as_ptr();
                    *url_len = u.len();
                }
                true
            }
            None => false,
        }
    })
}

/// The host's answer for image `id`: natural size in pixels, or 0 × 0 when it cannot be loaded.
/// Takes effect at the next md_layout.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_image_set_size(e: *mut Engine, id: u32, width: f32, height: f32) {
    guard(move || {
        unsafe { &mut *e }.images.set_size(id, width, height);
    })
}

/// Asks the host again for image `url` (its picture changed or arrived late): md_image_next_request
/// hands it out again under the same id, drawn as a placeholder until answered. Returns its id + 1,
/// or 0 when no image shows `url`. Lay out again afterwards.
///
/// # Safety
/// `e` valid; `url` readable for `len` bytes (may be null when 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_image_reload(e: *mut Engine, url: *const u8, len: usize) -> u32 {
    guard(move || {
        let url = String::from_utf8_lossy(unsafe { bytes(url, len) }).into_owned();
        unsafe { &mut *e }.images.reload(&url).map_or(0, |id| id + 1)
    })
}

/// Every `![[…]]` is a picture, whatever its extension (off by default), for hosts whose `![[…]]`
/// always name pictures and carry more than the name: `![[name|id|300]]` asks for `name|id` (a last
/// part that is a size, `300` / `300x200`, is the size), `name` is its alternative text.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_wiki_images(e: *mut Engine, on: bool) {
    guard(move || unsafe { &mut *e }.set_wiki_images(on))
}

/// Forgets every image source (call when another document is opened: relative paths change
/// meaning). Ids handed out before are no longer valid.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_image_reset(e: *mut Engine) {
    guard(move || {
        unsafe { &mut *e }.images.reset();
    })
}

// ---------------------------------------------------------------------------
// Links (see links.rs): what is under the pointer; the host opens it.
// ---------------------------------------------------------------------------

/// The link drawn at document point (x, y). `kind`: 1 = web address / path (`[t](dest)`, bare
/// or `<…>` address), 2 = `[[name#heading|alias]]` (target `name#heading`). `start`/`len`: the
/// whole construct, UTF-16. The target stays valid until the next call on `e` that returns a string.
///
/// # Safety
/// `e` valid; out pointers writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_link_at(
    e: *mut Engine,
    x: f32,
    y: f32,
    kind: *mut u32,
    target: *mut *const u8,
    target_len: *mut usize,
    start: *mut u32,
    len: *mut u32,
) -> bool {
    guard(move || {
        let e = unsafe { &mut *e };
        let Some(hit) = e.link_at(x, y) else { return false };
        let a = crate::text::u8_to_u16(e.source(), hit.range.start);
        let b = crate::text::u8_to_u16(e.source(), hit.range.end);
        e.scratch = hit.target;
        unsafe {
            *kind = hit.kind as u32;
            *target = e.scratch.as_ptr();
            *target_len = e.scratch.len();
            *start = a as u32;
            *len = (b - a) as u32;
        }
        true
    })
}

/// The footnote drawn at a document point: a reference `[^1]` or a definition's label. `jump`: the
/// UTF-16 position to go to (a reference's definition text, a label's first reference); `text`:
/// for a reference the definition as plain text (hover text), empty for a label. Valid until the
/// next call that hands out text.
///
/// # Safety
/// `e` valid; out pointers writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_footnote_at(e: *mut Engine, x: f32, y: f32, jump: *mut u32, text: *mut *const u8, text_len: *mut usize) -> bool {
    guard(move || {
        let e = unsafe { &mut *e };
        let Some(hit) = e.footnote_at(x, y) else { return false };
        let j = crate::text::u8_to_u16(e.source(), hit.jump);
        e.scratch = hit.text;
        unsafe {
            *jump = j as u32;
            *text = e.scratch.as_ptr();
            *text_len = e.scratch.len();
        }
        true
    })
}

// ---------------------------------------------------------------------------
// Outline (see outline.rs)
// ---------------------------------------------------------------------------

/// Collects the document's headings; returns how many. Read them with md_outline_item (valid
/// until the next md_outline).
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_outline(e: *mut Engine) -> u32 {
    guard(move || {
        let e = unsafe { &mut *e };
        e.outline_cache = e.outline();
        e.outline_cache.len() as u32
    })
}

/// Heading `i` of the last md_outline: level 1–6, its text (markers removed; UTF-8, not
/// NUL-terminated) and the UTF-16 position of its line.
///
/// # Safety
/// `e` valid; out pointers writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_outline_item(e: *const Engine, i: u32, level: *mut u32, text: *mut *const u8, text_len: *mut usize, start: *mut u32) -> bool {
    guard(move || {
        let e = unsafe { &*e };
        let Some(h) = e.outline_cache.get(i as usize) else { return false };
        unsafe {
            *level = h.level as u32;
            *text = h.text.as_ptr();
            *text_len = h.text.len();
            *start = crate::text::u8_to_u16(e.source(), h.range.start) as u32;
        }
        true
    })
}

/// The heading a `#fragment` points to (heading text as Obsidian writes it, or a GitHub-style
/// anchor): UTF-16 position of its line.
///
/// # Safety
/// `e` valid; `utf8` readable for `len` bytes; `start` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_find_heading(e: *const Engine, utf8: *const u8, len: usize, start: *mut u32) -> bool {
    guard(move || {
        let e = unsafe { &*e };
        let frag = String::from_utf8_lossy(unsafe { bytes(utf8, len) }).into_owned();
        let Some(h) = e.find_heading(&frag) else { return false };
        unsafe { *start = crate::text::u8_to_u16(e.source(), h.range.start) as u32 };
        true
    })
}

/// Top of UTF-16 position `pos` in document coordinates (to scroll a heading into view).
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_y_of(e: *mut Engine, pos: u32) -> f32 {
    guard(move || {
        let e = unsafe { &mut *e };
        let p = crate::text::u16_to_u8(e.source(), pos as usize);
        e.y_of(p)
    })
}

// ---------------------------------------------------------------------------
// Folding headings (see fold.rs)
// ---------------------------------------------------------------------------

/// The pointer moved to a document point (negative: it left the view). True when the fold arrow
/// shown changed: draw again. Clicking an arrow is handled by `md_mouse_down`.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_hover(e: *mut Engine, x: f32, y: f32) -> bool {
    guard(move || unsafe { &mut *e }.set_hover(x, y))
}

/// Folds (`fold`) the innermost section holding the caret, or opens the folded heading the caret
/// is on. True when something changed.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_fold_at_caret(e: *mut Engine, fold: bool) -> bool {
    guard(move || unsafe { &mut *e }.fold_at_caret(fold))
}

/// Folds every foldable heading and callout (`> [!x]-` / `> [!x]+`), or opens them all.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_fold_all(e: *mut Engine, fold: bool) {
    guard(move || unsafe { &mut *e }.fold_all(fold))
}

/// Whether a heading or a foldable callout is folded (what md_fold_all(false) would open).
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_any_folded(e: *const Engine) -> bool {
    guard(move || unsafe { &*e }.any_folded())
}

/// The document as text to read aloud (screen readers): what is shown, without Markdown's markers
/// (see access.rs). Valid until the next call that returns a string.
///
/// # Safety
/// `e` valid, `out_len` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_readable_text(e: *mut Engine, out_len: *mut usize) -> *const u8 {
    guard(move || {
        let e = unsafe { &mut *e };
        e.scratch = e.readable_text();
        unsafe { *out_len = e.scratch.len() };
        e.scratch.as_ptr()
    })
}

/// Every foldable heading shows its arrow, not only the one under the pointer (touch screens).
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_fold_arrows(e: *mut Engine, on: bool) {
    guard(move || {
        let e = unsafe { &mut *e };
        e.fold_arrows = on;
    })
}

/// Increases when the user folds or opens a section (an arrow, a command, the selection moving
/// into a folded section); not when the host calls `md_set_folds`.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_fold_revision(e: *const Engine) -> u64 {
    guard(move || unsafe { &*e }.fold_revision)
}

/// The folded headings as UTF-16 positions of their lines: writes up to `cap` into `out` and
/// returns how many there are (call with `cap` 0 to ask).
///
/// # Safety
/// `e` valid; `out` writable for `cap` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_folds(e: *const Engine, out: *mut u32, cap: usize) -> usize {
    guard(move || {
        let e = unsafe { &*e };
        let pos = crate::text::u8_to_u16_sorted(e.source(), e.folds());
        for (k, p) in pos.iter().take(cap).enumerate() {
            unsafe { *out.add(k) = *p as u32 };
        }
        pos.len()
    })
}

/// Folds exactly these headings (UTF-16 positions on their lines; others open). Positions that
/// are not on a foldable heading are ignored.
///
/// # Safety
/// `e` valid; `positions` readable for `n` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_folds(e: *mut Engine, positions: *const u32, n: usize) {
    guard(move || {
        let e = unsafe { &mut *e };
        let raw: &[u32] = if n == 0 || positions.is_null() { &[] } else { unsafe { std::slice::from_raw_parts(positions, n) } };
        let starts: Vec<usize> = raw
            .iter()
            .map(|&p| {
                let b = crate::text::u16_to_u8(e.source(), p as usize);
                e.source()[..b].rfind('\n').map_or(0, |i| i + 1)
            })
            .collect();
        e.set_folds(&starts);
    })
}

/// Opens the sections that hide a UTF-16 position (before scrolling to a heading in them). True
/// when one opened.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_unfold_at(e: *mut Engine, pos: u32) -> bool {
    guard(move || {
        let e = unsafe { &mut *e };
        let p = crate::text::u16_to_u8(e.source(), pos as usize);
        e.unfold_at(p)
    })
}

// ---------------------------------------------------------------------------
// Custom blocks (see custom.rs): fenced blocks of registered languages, drawn by the host.
// ---------------------------------------------------------------------------

/// Registers a fence language the host draws (```anim …). Case-insensitive.
///
/// # Safety
/// `e` valid; `utf8` readable for `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_custom_register(e: *mut Engine, utf8: *const u8, len: usize) {
    guard(move || {
        let lang = String::from_utf8_lossy(unsafe { bytes(utf8, len) }).into_owned();
        unsafe { &mut *e }.customs.register(lang.trim());
    })
}

/// Unregisters every custom language (they become code blocks again).
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_custom_clear(e: *mut Engine) {
    guard(move || {
        unsafe { &mut *e }.customs.unregister_all();
    })
}

/// The next custom block to measure: its id, language, source (body lines, no fences) and the
/// width it gets. Answer with md_custom_set_height, then lay out again. False when none.
/// Strings stay valid until the next call on `e`.
///
/// # Safety
/// `e` valid; out pointers writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_custom_next_request(
    e: *mut Engine,
    id: *mut u32,
    lang: *mut *const u8,
    lang_len: *mut usize,
    source: *mut *const u8,
    source_len: *mut usize,
    width: *mut f32,
) -> bool {
    guard(move || {
        let e = unsafe { &mut *e };
        let Some((i, entry)) = e.customs.next_request() else { return false };
        unsafe {
            *id = i;
            *lang = entry.lang.as_ptr();
            *lang_len = entry.lang.len();
            *source = entry.source.as_ptr();
            *source_len = entry.source.len();
            *width = entry.width;
        }
        true
    })
}

/// Language and source of custom block `id`.
///
/// # Safety
/// `e` valid; out pointers writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_custom_info(
    e: *const Engine,
    id: u32,
    lang: *mut *const u8,
    lang_len: *mut usize,
    source: *mut *const u8,
    source_len: *mut usize,
) -> bool {
    guard(move || {
        let Some(entry) = unsafe { &*e }.customs.get(id) else { return false };
        unsafe {
            *lang = entry.lang.as_ptr();
            *lang_len = entry.lang.len();
            *source = entry.source.as_ptr();
            *source_len = entry.source.len();
        }
        true
    })
}

/// The host's measurement of custom block `id` at the width it was asked for.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_custom_set_height(e: *mut Engine, id: u32, height: f32) {
    guard(move || {
        unsafe { &mut *e }.customs.set_height(id, height);
    })
}

/// Asks to measure custom block `id` again although its source and width did not change (the
/// host's drawing changed size, e.g. folded). It comes back from md_custom_next_request under the
/// same id; until md_custom_set_height the old height stays. False for an unknown id.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_custom_remeasure(e: *mut Engine, id: u32) -> bool {
    guard(move || unsafe { &mut *e }.customs.remeasure(id))
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MdCustomFrame {
    pub id: u32,
    /// UTF-16 position of the block's first source line (put the caret there to edit it).
    pub source_start: u32,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Every measured custom block of the document in document coordinates, after the last
/// layout. Writes up to `cap` frames; returns how many there are.
///
/// # Safety
/// `e` valid; `out` writable for `cap` frames (may be null when `cap` is 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_custom_frames(e: *const Engine, out: *mut MdCustomFrame, cap: usize) -> usize {
    guard(move || {
        let e = unsafe { &*e };
        let frames = e.custom_frames();
        let pos: Vec<usize> = frames.iter().map(|f| f.src).collect();
        let u16s = crate::text::u8_to_u16_sorted(e.source(), &pos);
        for (k, f) in frames.iter().enumerate().take(cap) {
            unsafe {
                *out.add(k) = MdCustomFrame { id: f.id, source_start: u16s[k] as u32, x: f.x, y: f.y, w: f.w, h: f.h };
            }
        }
        frames.len()
    })
}

// ---------------------------------------------------------------------------
// [[…]] links resolved by the host (see wiki.rs)
// ---------------------------------------------------------------------------

/// The next `[[…]]` target the host has not been asked about (`name#heading`, alias removed).
/// Returns id + 1, or 0 when there is none. The string stays valid until the next call on `e`.
///
/// # Safety
/// `e` valid; out pointers writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_wiki_next_request(e: *mut Engine, target: *mut *const u8, target_len: *mut usize) -> u32 {
    guard(move || {
        match unsafe { &mut *e }.wikis.next_request() {
            Some((id, t)) => {
                unsafe {
                    *target = t.as_ptr();
                    *target_len = t.len();
                }
                id + 1
            }
            None => 0,
        }
    })
}

/// The host's answer for target `id`: whether it exists (missing targets are drawn grey), the
/// text to show instead of the target when no alias is written (len 0 = the target as written),
/// and a hover text (len 0 = none). Takes effect at the next md_layout.
///
/// # Safety
/// `e` valid; the strings readable for their lengths (may be null when the length is 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_wiki_set(
    e: *mut Engine,
    id: u32,
    exists: bool,
    display: *const u8,
    display_len: usize,
    tooltip: *const u8,
    tooltip_len: usize,
) {
    guard(move || {
        let d = String::from_utf8_lossy(unsafe { bytes(display, display_len) }).into_owned();
        let t = String::from_utf8_lossy(unsafe { bytes(tooltip, tooltip_len) }).into_owned();
        unsafe { &mut *e }.wikis.set(id, exists, &d, &t);
    })
}

/// The hover text the host gave for a target (as md_link_at returns it). False when none.
///
/// # Safety
/// `e` valid; `utf8` readable; out pointers writable. Valid until the next call on `e`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_wiki_tooltip(e: *const Engine, utf8: *const u8, len: usize, out: *mut *const u8, out_len: *mut usize) -> bool {
    guard(move || {
        let e = unsafe { &*e };
        let target = String::from_utf8_lossy(unsafe { bytes(utf8, len) }).into_owned();
        match e.wikis.by_target(&target) {
            Some(crate::wiki::WikiState::Resolved { tooltip: Some(t), .. }) => {
                unsafe {
                    *out = t.as_ptr();
                    *out_len = t.len();
                }
                true
            }
            _ => false,
        }
    })
}

/// Forgets every answer: all targets are asked again at the next layout (notes were created,
/// renamed or deleted; another document was opened).
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_wiki_reset(e: *mut Engine) {
    guard(move || {
        unsafe { &mut *e }.wikis.reset();
    })
}

// ---------------------------------------------------------------------------
// Ordinary links described by the host, and addresses drawn as icons (see linkinfo.rs)
// ---------------------------------------------------------------------------

/// Turns asking the host about ordinary links on or off (off forgets every answer).
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_link_info(e: *mut Engine, on: bool) {
    guard(move || unsafe { &mut *e }.set_link_info(on))
}

/// The next address of `[text](address)` / `<address>` the host has not been asked about, as
/// written. Returns id + 1, or 0 when there is none. The string stays valid until the next call on `e`.
///
/// # Safety
/// `e` valid; out pointers writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_link_info_next_request(e: *mut Engine, target: *mut *const u8, target_len: *mut usize) -> u32 {
    guard(move || match unsafe { &mut *e }.link_infos.next_request() {
        Some((id, t)) => {
            unsafe {
                *target = t.as_ptr();
                *target_len = t.len();
            }
            id + 1
        }
        None => 0,
    })
}

/// The host's answer for address `id`: whether the target exists (false: drawn grey), whether
/// the host draws an icon in front of the link (MD_CMD_ICON with this id), and a hover text
/// (len 0 = none). Takes effect at the next md_layout.
///
/// # Safety
/// `e` valid; `tooltip` readable for its length (may be null when the length is 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_link_info_set(e: *mut Engine, id: u32, exists: bool, icon: bool, tooltip: *const u8, tooltip_len: usize) {
    guard(move || {
        let t = String::from_utf8_lossy(unsafe { bytes(tooltip, tooltip_len) }).into_owned();
        unsafe { &mut *e }.link_infos.set(id, exists, icon, &t);
    })
}

/// The address with id `id` (as md_link_info_next_request gave it; for MD_CMD_ICON). False when
/// there is none. Valid until the next call on `e`.
///
/// # Safety
/// `e` valid; out pointers writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_link_info_target(e: *const Engine, id: u32, out: *mut *const u8, out_len: *mut usize) -> bool {
    guard(move || match unsafe { &*e }.link_infos.target(id) {
        Some(t) => {
            unsafe {
                *out = t.as_ptr();
                *out_len = t.len();
            }
            true
        }
        None => false,
    })
}

/// The hover text the host gave for an address (as md_link_at returns it). False when none.
///
/// # Safety
/// `e` valid; `utf8` readable; out pointers writable. Valid until the next call on `e`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_link_info_tooltip(e: *const Engine, utf8: *const u8, len: usize, out: *mut *const u8, out_len: *mut usize) -> bool {
    guard(move || {
        let e = unsafe { &*e };
        let target = String::from_utf8_lossy(unsafe { bytes(utf8, len) }).into_owned();
        match e.link_infos.by_target(&target) {
            Some(crate::linkinfo::LinkInfoState::Resolved { tooltip: Some(t), .. }) => {
                unsafe {
                    *out = t.as_ptr();
                    *out_len = t.len();
                }
                true
            }
            _ => false,
        }
    })
}

/// Forgets every answer: all addresses are asked again at the next layout (the host's state
/// changed).
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_link_info_reset(e: *mut Engine) {
    guard(move || unsafe { &mut *e }.link_infos.reset())
}

/// While editing, a link's `(address "title")` is drawn as one link icon the caret steps over
/// (off by default).
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_collapse_link_urls(e: *mut Engine, on: bool) {
    guard(move || unsafe { &mut *e }.set_collapse_link_urls(on))
}

/// A link's address drawn as an icon, under the pointer.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MdLinkUrl {
    /// The whole `(address "title")`, UTF-16.
    pub start: u32,
    pub len: u32,
    /// The address alone (no angle brackets, no title), UTF-16.
    pub url_start: u32,
    pub url_len: u32,
    /// The icon in document coordinates.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// The link icon (a collapsed address) at document point (x, y). False when there is none.
///
/// # Safety
/// `e` valid; `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_link_url_at(e: *mut Engine, x: f32, y: f32, out: *mut MdLinkUrl) -> bool {
    guard(move || {
        let e = unsafe { &mut *e };
        let Some(hit) = e.link_url_at(x, y) else { return false };
        let u = |p: usize| crate::text::u8_to_u16(e.source(), p) as u32;
        let (a, b, c, d) = (u(hit.range.start), u(hit.range.end), u(hit.url.start), u(hit.url.end));
        unsafe {
            *out = MdLinkUrl { start: a, len: b - a, url_start: c, url_len: d - c, x: hit.rect.0, y: hit.rect.1, w: hit.rect.2, h: hit.rect.3 };
        }
        true
    })
}

// ---------------------------------------------------------------------------
// Hidden content for studying (see hide.rs)
// ---------------------------------------------------------------------------

/// `||hidden||` and `> [!hide]` callouts hide their content behind a small eye until clicked
/// (off by default; parses again).
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_hide(e: *mut Engine, on: bool) {
    guard(move || unsafe { &mut *e }.set_hide(on))
}

/// Shows (true) or hides (false) all hidden content; forgets the eyes clicked.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_hide_all(e: *mut Engine, shown: bool) {
    guard(move || unsafe { &mut *e }.set_hide_all(shown))
}

/// A tap at document point (x, y): on an eye of hidden content it shows / hides that content (lay
/// out again: the height may change) and returns true; elsewhere it does nothing and returns false.
/// For drawings without md_mouse_down (a block on a page); md_mouse_down handles eyes itself.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_hide_tap(e: *mut Engine, x: f32, y: f32) -> bool {
    guard(move || unsafe { &mut *e }.hide_tap(x, y))
}

/// A right-click at document point (x, y), before the view shows its context menu: as
/// md_mouse_down with one click, except that on the eye of hidden text the text is not shown and
/// the caret goes after it (so md_spoiler_action offers to unhide it).
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_context_press(e: *mut Engine, x: f32, y: f32) {
    guard(move || unsafe { &mut *e }.context_press(x, y))
}

/// What the context menu can do with hidden text at the selection: MD_SPOILER_HIDE (wrap the
/// selection in `||…||`), MD_SPOILER_UNHIDE (take the `||` off the hidden text holding the
/// selection or the caret), or 0. Always 0 unless hidden content is on (md_set_hide) and editing.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_spoiler_action(e: *const Engine) -> u32 {
    guard(move || unsafe { &*e }.spoiler_action().map_or(0, |a| a as u32))
}

/// Does what md_spoiler_action says, as one undo step (lay out again). True when the text changed.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_toggle_spoiler(e: *mut Engine) -> bool {
    guard(move || unsafe { &mut *e }.toggle_spoiler())
}

// ---------------------------------------------------------------------------
// Long formulas the host edits (see longmath.rs)
// ---------------------------------------------------------------------------

/// While editing, formulas with more than `len` characters of TeX stay drawn with the caret at
/// them (no source); the caret steps over them, the host edits them (off by default).
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_collapse_long_math(e: *mut Engine, on: bool, len: u32) {
    guard(move || unsafe { &mut *e }.set_collapse_long_math(on, len))
}

/// A collapsed long formula.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct MdMath {
    /// The whole formula (`$…$`, or the `$$` block's lines), UTF-16.
    pub start: u32,
    pub len: u32,
    /// The TeX between the delimiters as written, UTF-16 (a block in a quote or list includes the
    /// `> ` / indent of its inner lines: write back with `md_replace_math`).
    pub tex_start: u32,
    pub tex_len: u32,
    /// A `$$` block (display style).
    pub block: bool,
    /// The formula drawn, in document coordinates.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// The TeX (UTF-8, prefixes of a block's lines removed), valid until the next call on `e`.
    pub tex: *const u8,
    pub tex_bytes: usize,
}

fn put_math(e: &mut Engine, hit: Option<(crate::longmath::MathHit, (f32, f32, f32, f32))>, out: *mut MdMath) -> bool {
    let Some((m, rect)) = hit else { return false };
    let u = |p: usize| crate::text::u8_to_u16(e.source(), p) as u32;
    let (a, b, c, d) = (u(m.range.start), u(m.range.end), u(m.tex_range.start), u(m.tex_range.end));
    e.math_tex_out = m.tex;
    unsafe {
        *out = MdMath {
            start: a,
            len: b - a,
            tex_start: c,
            tex_len: d - c,
            block: m.block,
            x: rect.0,
            y: rect.1,
            w: rect.2,
            h: rect.3,
            tex: e.math_tex_out.as_ptr(),
            tex_bytes: e.math_tex_out.len(),
        };
    }
    true
}

/// The collapsed formula drawn at document point (x, y). False when there is none.
///
/// # Safety
/// `e` valid; `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_math_at(e: *mut Engine, x: f32, y: f32, out: *mut MdMath) -> bool {
    guard(move || {
        let e = unsafe { &mut *e };
        let hit = e.math_at(x, y);
        put_math(e, hit, out)
    })
}

/// The collapsed formula the selection covers exactly (← / → arriving at it selects it; Return
/// then does nothing in the engine: the host edits it). False when there is none.
///
/// # Safety
/// `e` valid; `out` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_selected_math(e: *mut Engine, out: *mut MdMath) -> bool {
    guard(move || {
        let e = unsafe { &mut *e };
        let hit = e.selected_math();
        put_math(e, hit, out)
    })
}

/// Replaces the TeX of the formula at UTF-16 offset `at` (its start, say) with `utf8`, as one undo
/// step; the caret goes after the formula. A block's lines get their `> ` / indent back. False
/// when there is no formula there.
///
/// # Safety
/// `e` valid; `utf8` readable for `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_replace_math(e: *mut Engine, at: u32, utf8: *const u8, len: usize) -> bool {
    guard(move || {
        let e = unsafe { &mut *e };
        let s = String::from_utf8_lossy(unsafe { bytes(utf8, len) }).into_owned();
        let p = crate::text::u16_to_u8(e.source(), at as usize);
        e.replace_math(p, &s)
    })
}

// ---------------------------------------------------------------------------
// Embedded notes ![[note]] (see embed.rs)
// ---------------------------------------------------------------------------

/// The next note an `![[…]]` alone on its line embeds that the host has not been asked about
/// (`note#heading`, alias removed). Returns id + 1, or 0 when there is none. The string stays
/// valid until the next call on `e`.
///
/// # Safety
/// `e` valid; out pointers writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_embed_next_request(e: *mut Engine, target: *mut *const u8, target_len: *mut usize) -> u32 {
    guard(move || match unsafe { &mut *e }.embeds.next_request() {
        Some((id, t)) => {
            unsafe {
                *target = t.as_ptr();
                *target_len = t.len();
            }
            id + 1
        }
        None => 0,
    })
}

/// The host's answer for embed `id`: the note's Markdown (`found`), or no such note. The engine
/// shows the section a `#heading` names itself. Takes effect at the next md_layout.
///
/// # Safety
/// `e` valid; `utf8` readable for `len` bytes (may be null when 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_embed_set(e: *mut Engine, id: u32, found: bool, utf8: *const u8, len: usize) {
    guard(move || {
        let md = String::from_utf8_lossy(unsafe { bytes(utf8, len) }).into_owned();
        unsafe { &mut *e }.embeds.set(id, found.then_some(md.as_str()));
    })
}

/// Rewrites lists whose first item is indented four columns or more (tabs from another editor;
/// Markdown shows them as plain `- item` lines) with standard indentation, as one undoable change.
/// False when there is none or the engine is read-only.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_format_lists(e: *mut Engine) -> bool {
    guard(move || unsafe { &mut *e }.format_lists())
}

/// Scrolls the table wider than the text column under document point (x, y) — its scroll bar
/// included — sideways by `dx` points (positive shows more of its right side) and lays out again.
/// False when there is no such table there or it is already at that end (pass the movement on).
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_scroll_table(e: *mut Engine, x: f32, y: f32, dx: f32) -> bool {
    guard(move || unsafe { &mut *e }.scroll_table_at(x, y, dx))
}

/// A quarter-em gap between Chinese / Japanese characters and Latin letters or digits right next
/// to them (off by default). Only the display changes: the text and the caret stops stay as written.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_cjk_spacing(e: *mut Engine, on: bool) {
    guard(move || {
        unsafe { &mut *e }.set_cjk_spacing(on);
    })
}

/// What this build has: `MD_FEATURE_COMPLEX_SCRIPTS` (Thai, Lao, Khmer, Burmese break lines between
/// words; the browser's mdcore-full.wasm, and the native libraries by default).
#[unsafe(no_mangle)]
pub extern "C" fn md_features() -> u32 {
    if cfg!(feature = "complex-scripts") { 1 } else { 0 }
}

/// The document's own direction: that of lines without a strong letter (bidi.rs).
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_default_rtl(e: *mut Engine, rtl: bool) {
    guard(move || unsafe { &mut *e }.set_default_rtl(rtl))
}

/// Whether the host gives notes for `![[note]]` alone on its line (off by default: those stay
/// links, as before).
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_embeds(e: *mut Engine, on: bool) {
    guard(move || {
        let e = unsafe { &mut *e };
        if e.embeds_on != on {
            e.embeds_on = on;
            e.relayout();
        }
    })
}

/// Forgets every answer: embedded notes are asked again at the next layout (one was edited,
/// created or deleted; another document was opened).
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_embed_reset(e: *mut Engine) {
    guard(move || unsafe { &mut *e }.embeds.reset())
}

// ---------------------------------------------------------------------------
// Formula check (no engine needed)
// ---------------------------------------------------------------------------

thread_local! {
    static MATH_ERROR: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// Whether RaTeX can lay out the TeX `utf8` (without `$`; `display` = block formula). On false,
/// `err` / `err_len` (may be null) get RaTeX's message, valid until the next call on this thread.
///
/// # Safety
/// `utf8` readable for `len` bytes; `err` / `err_len` writable or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_math_check(utf8: *const u8, len: usize, display: bool, err: *mut *const u8, err_len: *mut usize) -> bool {
    guard(move || {
        let tex = String::from_utf8_lossy(unsafe { bytes(utf8, len) }).into_owned();
        match crate::math::check(&tex, display) {
            Ok(()) => true,
            Err(msg) => {
                MATH_ERROR.with(|m| {
                    let mut m = m.borrow_mut();
                    *m = msg;
                    if !err.is_null() && !err_len.is_null() {
                        unsafe {
                            *err = m.as_ptr();
                            *err_len = m.len();
                        }
                    }
                });
                false
            }
        }
    })
}

// ---------------------------------------------------------------------------
// Page geometry
// ---------------------------------------------------------------------------

/// Margins (points) and the widest text column (0 = no limit; a narrower column is centred
/// between the margins). Negative values mean automatic (left / right 6 % of the width within
/// 16–56 pt, top 1.6 × and bottom 2 × the text size). The document height is exactly
/// top + content + bottom. Takes effect at the next md_layout.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_page(e: *mut Engine, top: f32, left: f32, bottom: f32, right: f32, max_width: f32) {
    guard(move || {
        unsafe { &mut *e }.page = crate::layout::Page { top, left, bottom, right, max_width };
    })
}

/// Left edge of the text column in document coordinates (after the last md_layout).
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_content_x(e: *const Engine) -> f32 {
    guard(move || {
        unsafe { &*e }.content_x
    })
}

/// Frees the layout caches of an engine that is off screen (text, selection, undo and host
/// answers stay). Call md_layout again before painting or asking for geometry.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_purge_caches(e: *mut Engine) {
    guard(move || {
        unsafe { &mut *e }.purge_caches();
    })
}

// ---------------------------------------------------------------------------
// Theme overrides (keys in theme.rs / mdcore.h); kept across md_set_theme
// ---------------------------------------------------------------------------

/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_theme_set_color(e: *mut Engine, key: u32, rgba: u32) {
    guard(move || {
        unsafe { &mut *e }.set_theme_color(key, rgba);
    })
}

/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_theme_set_value(e: *mut Engine, key: u32, value: f32) {
    guard(move || {
        unsafe { &mut *e }.set_theme_value(key, value);
    })
}

/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_theme_reset(e: *mut Engine) {
    guard(move || {
        unsafe { &mut *e }.reset_theme_overrides();
    })
}

/// Alignment of the caret's column, as the matching MD_TABLE_ALIGN_* code; 0 outside a table.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_table_align(e: *const Engine) -> u32 {
    guard(move || {
        unsafe { &*e }.table_align().unwrap_or(0)
    })
}

/// Whether the caret's column is written not to wrap (`:==`), in `*nowrap`; false outside a table
/// and in Joplin mode.
///
/// # Safety
/// `e` valid, `nowrap` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_table_nowrap(e: *const Engine, nowrap: *mut bool) -> bool {
    guard(move || match unsafe { &*e }.table_nowrap() {
        Some(v) => {
            unsafe { *nowrap = v };
            true
        }
        None => false,
    })
}

thread_local! {
    static HTML_OUT: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// Markdown → HTML (for the clipboard: a copied table pastes as a real table in Numbers, Excel,
/// Word). Bold, links, highlights … become HTML; formulas keep their TeX source; front matter is
/// left out. No engine needed. The result stays valid until the next call on this thread.
///
/// # Safety
/// `utf8` readable for `len` bytes; out pointers writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_to_html(utf8: *const u8, len: usize, out: *mut *const u8, out_len: *mut usize) {
    guard(move || {
        let src = String::from_utf8_lossy(unsafe { bytes(utf8, len) }).into_owned();
        HTML_OUT.with(|h| {
            let mut h = h.borrow_mut();
            *h = crate::html::to_html(&src);
            unsafe {
                *out = h.as_ptr();
                *out_len = h.len();
            }
        });
    })
}

/// The tag (`#tag`) drawn at a document point: its name without `#`. Valid until the next call
/// that hands out text.
///
/// # Safety
/// `e` valid; out pointers writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_tag_at(e: *mut Engine, x: f32, y: f32, tag: *mut *const u8, tag_len: *mut usize) -> bool {
    guard(move || {
        let e = unsafe { &mut *e };
        let Some(t) = e.tag_at(x, y) else { return false };
        e.scratch = t;
        unsafe {
            *tag = e.scratch.as_ptr();
            *tag_len = e.scratch.len();
        }
        true
    })
}

/// The document's tags without `#` (the `tags` property, then `#tags` in the text, each once),
/// one per line. Valid until the next call that hands out text.
///
/// # Safety
/// `e` valid; out pointers writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_tags(e: *mut Engine, out: *mut *const u8, out_len: *mut usize) {
    guard(move || {
        let e = unsafe { &mut *e };
        e.scratch = e.tags().join("\n");
        unsafe {
            *out = e.scratch.as_ptr();
            *out_len = e.scratch.len();
        }
    })
}

/// HTML from the clipboard (a web page, Word, Pages, Google Docs …) → Markdown to paste. False
/// when plain text is the better paste (nothing left after converting, or a code editor's copy);
/// then `out` is not set. No engine needed; the result stays valid until the next call on this
/// thread.
///
/// # Safety
/// `utf8` readable for `len` bytes; out pointers writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_html_to_markdown(utf8: *const u8, len: usize, out: *mut *const u8, out_len: *mut usize) -> bool {
    guard(move || {
        let html = String::from_utf8_lossy(unsafe { bytes(utf8, len) }).into_owned();
        let Some(md) = crate::html_in::html_to_markdown(&html) else { return false };
        HTML_OUT.with(|h| {
            let mut h = h.borrow_mut();
            *h = md;
            unsafe {
                *out = h.as_ptr();
                *out_len = h.len();
            }
        });
        true
    })
}

// ---------------------------------------------------------------------------
// Host edits and highlights
// ---------------------------------------------------------------------------

/// Replaces the UTF-16 range with `utf8` as one undo step (a completion written back); the
/// caret goes after the new text. Does nothing in a read-only engine.
///
/// # Safety
/// `e` valid; `utf8` readable for `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_replace_range(e: *mut Engine, start: u32, range_len: u32, utf8: *const u8, len: usize) {
    guard(move || {
        let e = unsafe { &mut *e };
        let s = String::from_utf8_lossy(unsafe { bytes(utf8, len) }).into_owned();
        let a = crate::text::u16_to_u8(e.source(), start as usize);
        let b = crate::text::u16_to_u8(e.source(), (start + range_len) as usize);
        e.replace_range(a..b, &s);
    })
}

/// A custom block's view writes its source back (body lines, no fences) as one undo step.
/// False when no block has this id after the last layout.
///
/// # Safety
/// `e` valid; `utf8` readable for `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_custom_replace_source(e: *mut Engine, id: u32, utf8: *const u8, len: usize) -> bool {
    guard(move || {
        let e = unsafe { &mut *e };
        let s = String::from_utf8_lossy(unsafe { bytes(utf8, len) }).into_owned();
        e.replace_custom_source(id, &s)
    })
}

/// Shows only the first `lines` lines (0: all), the last one ending in "…" when more follows
/// (maxlines.rs: wrapped lines, a display formula, a table row each count one). Takes effect at
/// the next `md_layout`, whose height then stops after that line.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_max_lines(e: *mut Engine, lines: u32) {
    guard(move || {
        let e = unsafe { &mut *e };
        e.max_lines = lines;
    })
}

/// Tables too wide for the column shown as cards, one per row ("header  cell" lines), also while
/// they are edited: 0 never (the default; they scroll sideways), 1 when the column is narrow
/// (under about 28 characters: a phone held upright), 2 always. An editor shows empty cells too,
/// and the first card's headers are the header row's cells.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_table_cards(e: *mut Engine, mode: u32) {
    guard(move || {
        let e = unsafe { &mut *e };
        e.table_cards = mode.min(2) as u8;
    })
}

/// The host draws the selection itself (iOS: the system, with its handles): md_paint leaves it out.
/// Off by default. The marked text's underline, find matches and highlights are painted as always.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_host_selection(e: *mut Engine, on: bool) {
    guard(move || {
        let e = unsafe { &mut *e };
        e.host_selection = on;
    })
}

/// Whether a press at document point (x, y) works something drawn there (a fold arrow, the eye of
/// hidden content, the ▸ of a `<details>` or a foldable callout, a properties button, an editor's
/// checkbox) rather than placing the caret: md_mouse there does it. For touch screens, where a tap
/// elsewhere belongs to the system's text selection or to the view around this one.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_control_at(e: *mut Engine, x: f32, y: f32) -> bool {
    guard(move || unsafe { &mut *e }.control_at(x, y))
}

/// Whether the last layout left lines out (`md_set_max_lines`).
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_truncated(e: *const Engine) -> bool {
    guard(move || unsafe { &*e }.truncation.is_some())
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MdHighlight {
    pub start: u32,
    pub len: u32,
    /// 0xRRGGBBAA
    pub color: u32,
}

/// Highlights drawn under the text (UTF-16 ranges and colours), replacing the previous ones;
/// count 0 clears them. They do not move with edits: meant for read-only views.
///
/// # Safety
/// `e` valid; `ranges` readable for `count` items (may be null when count is 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_highlights(e: *mut Engine, ranges: *const MdHighlight, count: usize) {
    guard(move || {
        let e = unsafe { &mut *e };
        let items = if count == 0 || ranges.is_null() { &[][..] } else { unsafe { std::slice::from_raw_parts(ranges, count) } };
        let src = e.source().to_string();
        e.underlays = items
            .iter()
            .map(|h| {
                let a = crate::text::u16_to_u8(&src, h.start as usize);
                let b = crate::text::u16_to_u8(&src, (h.start + h.len) as usize);
                (a..b, h.color)
            })
            .collect();
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (One test: the panics kept are global.)
    #[test]
    fn a_panic_becomes_a_neutral_value_and_is_kept_for_the_host() {
        install_panic_hook();
        while unsafe { md_take_panic(std::ptr::null_mut(), 0) } > 0 {}
        assert_eq!(guard(|| -> u32 { panic!("engine bug") }), 0);
        assert!(guard(|| -> *const u8 { panic!("engine bug") }).is_null());
        assert!(!guard(|| -> bool { panic!("boom {}", 7) }));
        let mut buf = [0u8; 256];
        let mut kept = Vec::new();
        loop {
            let n = unsafe { md_take_panic(buf.as_mut_ptr(), buf.len()) };
            if n == 0 {
                break;
            }
            kept.push(String::from_utf8(buf[..n].to_vec()).unwrap());
        }
        assert_eq!(kept.len(), 3, "{kept:?}");
        assert!(kept[2].starts_with("in ffi.rs:") && kept[2].contains("src/ffi.rs:") && kept[2].ends_with("boom 7"), "{kept:?}");
    }
}


// ---------------------------------------------------------------------------
// Properties panel (YAML front matter; see properties.rs)
// ---------------------------------------------------------------------------

/// Collapse the panel to its header (the host keeps this state, e.g. one for all notes).
/// Takes effect at the next md_layout.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_properties_set_collapsed(e: *mut Engine, collapsed: bool) {
    guard(move || {
        unsafe { &mut *e }.properties_collapsed = collapsed;
    })
}

/// Whether the panel is collapsed (it changes when its triangle is clicked).
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_properties_collapsed(e: *const Engine) -> bool {
    guard(move || unsafe { &*e }.properties_collapsed)
}

/// The panel header's text, in the host's language (default "Properties").
///
/// # Safety
/// `e` valid; `utf8` readable for `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_properties_set_label(e: *mut Engine, utf8: *const u8, len: usize) {
    guard(move || {
        let label = String::from_utf8_lossy(unsafe { bytes(utf8, len) }).into_owned();
        unsafe { &mut *e }.properties_label = label;
    })
}

/// Show an empty properties bar with an add button at the top of editable documents that have
/// no front matter (clicking it creates the `---` block). Takes effect at the next md_layout.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_properties_set_bar(e: *mut Engine, show: bool) {
    guard(move || {
        unsafe { &mut *e }.properties_bar = show;
    })
}

/// Adds a property (a new line in the front matter, or a new front matter block) and puts the
/// caret there, as the panel's add button does. False in a read-only engine.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_properties_add(e: *mut Engine) -> bool {
    guard(move || unsafe { &mut *e }.add_property())
}

thread_local! {
    static FONT_NAMES: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    static OUTLINE: std::cell::RefCell<(Vec<crate::paint::PathOp>, Vec<MdPathOp>)> = const { std::cell::RefCell::new((Vec::new(), Vec::new())) };
}

/// Source mode on or off: the Markdown as written, every marker shown, one line after another at
/// the same height, coloured by its syntax (fenced code by its language); nothing typeset, no
/// pictures, attachments or custom blocks asked for. The selection, history and text stay.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_source_mode(e: *mut Engine, on: bool) {
    guard(move || unsafe { &mut *e }.set_source_mode(on))
}

/// Source mode options: `mono` the monospaced font (default) or the body font; `current_line` a
/// faint background on the caret's line (default on).
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_source_options(e: *mut Engine, mono: bool, current_line: bool) {
    guard(move || {
        let e = unsafe { &mut *e };
        e.current_line = current_line;
        e.set_source_font(mono);
        e.relayout();
    })
}

/// Full-width brackets and quotes（【「《“‘ pair as you type (default on). With a selection they
/// always wrap it (a closing ” / ’ wraps with the pair too).
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_auto_pair_wide(e: *mut Engine, on: bool) {
    guard(move || unsafe { &mut *e }.auto_pair_wide = on)
}

/// Which Markdown the engine reads: `MD_DIALECT_OBSIDIAN` (0, the default), `MD_DIALECT_JOPLIN`
/// (1: markdown-it with Joplin's defaults) or `MD_DIALECT_HTML` (2: an HTML note, never read as
/// Markdown, shown in source mode only, coloured as HTML). Parses the document again; set it before md_set_text.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_dialect(e: *mut Engine, dialect: u32) {
    guard(move || {
        let e = unsafe { &mut *e };
        e.set_html_note(dialect == 2);
        e.set_joplin(dialect == 1);
    })
}

/// Attachments (off by default): a link alone on its line, and a `<video>` / `<audio>` block, are
/// handed to the host as custom blocks of language `" attachment"` (leading blank), source "target\n
/// link text" (or "address\nvideo" / "\naudio"). The host answers with md_custom_set_height as for
/// custom blocks: a height shows its element (a player, a PDF viewer) below the link — in place of
/// the `<video>` / `<audio>` element —, 0 leaves an ordinary link. Lays out again.
///
/// # Safety
/// `e` valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_set_attachments(e: *mut Engine, on: bool) {
    guard(move || unsafe { &mut *e }.set_attachments(on))
}

/// md_to_html in a dialect (`MD_DIALECT_*`).
///
/// # Safety
/// As md_to_html.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_to_html_dialect(utf8: *const u8, len: usize, dialect: u32, out: *mut *const u8, out_len: *mut usize) {
    crate::parse::with_joplin(dialect == 1, || unsafe { md_to_html(utf8, len, out, out_len) })
}

/// Registers a font file (TrueType / OpenType / collection; WOFF2 too in the browser build) for
/// every engine of the process. The
/// family names it holds, one per line, go to `names` (valid until the next call on this thread);
/// returns how many there are (0: not a font). Engines use it from their next layout on when a
/// family list names it (`md_theme_set_family`). In the browser there are no system fonts: the web
/// shell registers all of them.
///
/// # Safety
/// `data` readable for `len` bytes; out pointers writable or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_fonts_register(data: *const u8, len: usize, names: *mut *const u8, names_len: *mut usize) -> u32 {
    guard(move || {
        let found = crate::fonts::register(unsafe { bytes(data, len) }.to_vec());
        FONT_NAMES.with(|n| {
            let mut n = n.borrow_mut();
            *n = found.join("\n");
            if !names.is_null() && !names_len.is_null() {
                unsafe {
                    *names = n.as_ptr();
                    *names_len = n.len();
                }
            }
        });
        found.len() as u32
    })
}

/// Replaces the body (`MD_FAMILY_BODY`) or code (`MD_FAMILY_MONO`) font family list, CSS-style
/// (`"Inter", "Noto Sans SC", sans-serif`); empty goes back to the built-in list. Kept across
/// md_set_theme, dropped by md_theme_reset. Takes effect at the next md_layout.
///
/// # Safety
/// `e` valid; `utf8` readable for `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_theme_set_family(e: *mut Engine, key: u32, utf8: *const u8, len: usize) {
    guard(move || {
        let e = unsafe { &mut *e };
        e.set_theme_family(key, &String::from_utf8_lossy(unsafe { bytes(utf8, len) }));
    })
}

/// The outline of glyph `glyph` of font `font` (an id from the draw commands), in ems: multiply
/// by the run's size; y grows downward from the baseline. For shells that cannot draw a glyph by
/// its id (the browser's canvas): build a path once per (font, glyph) and reuse it. False when
/// the glyph has no outline (a space; a bitmap emoji). Valid until the next call on this thread.
///
/// # Safety
/// `e` valid; out pointers writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn md_glyph_outline(e: *const Engine, font: u32, glyph: u32, ops: *mut *const MdPathOp, count: *mut usize) -> bool {
    guard(move || {
        let e = unsafe { &*e };
        let Some(entry) = e.fonts.get(font) else { return false };
        OUTLINE.with(|o| {
            let mut o = o.borrow_mut();
            let (raw, c) = &mut *o;
            raw.clear();
            c.clear();
            let ok = crate::fonts::glyph_outline(entry, glyph.min(u16::MAX as u32) as u16, raw);
            c.extend(raw.iter().map(|op| op.to_c()));
            unsafe {
                *ops = c.as_ptr();
                *count = c.len();
            }
            ok
        })
    })
}

