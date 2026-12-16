//! The Android binding: JNI entry points for `tech.xvanturing.markdownengine.MdNative` (Kotlin).
//!
//! Each one calls the C interface (ffi.rs), which already guards against panics and speaks UTF-16
//! offsets (as Java strings do). Text crosses as UTF-8 byte arrays (`String.toByteArray()`), not
//! JNI strings: their "modified UTF-8" encodes characters outside the BMP (emoji) differently.
//! The draw commands, glyphs and font files are handed over as direct `ByteBuffer`s on the
//! engine's own memory (valid until the next paint, resp. as long as the engine lives).

#![allow(non_snake_case, clippy::missing_safety_doc)]

use std::ffi::c_void;
use std::ptr;

use jni_sys::{JNIEnv, jboolean, jbyteArray, jclass, jfloat, jfloatArray, jint, jintArray, jlong, jobject, jobjectArray};

use crate::ffi::*;
use crate::layout::Engine;

unsafe fn fns(env: *mut JNIEnv) -> &'static jni_sys::JNINativeInterface__1_6 {
    unsafe { &(**env).v1_6 }
}

unsafe fn bytes_in(env: *mut JNIEnv, a: jbyteArray) -> Vec<u8> {
    if a.is_null() {
        return Vec::new();
    }
    let f = unsafe { fns(env) };
    let n = unsafe { (f.GetArrayLength)(env, a) }.max(0);
    let mut v = vec![0u8; n as usize];
    unsafe { (f.GetByteArrayRegion)(env, a, 0, n, v.as_mut_ptr().cast()) };
    v
}

unsafe fn bytes_out(env: *mut JNIEnv, b: &[u8]) -> jbyteArray {
    let f = unsafe { fns(env) };
    let a = unsafe { (f.NewByteArray)(env, b.len() as jint) };
    if !a.is_null() {
        unsafe { (f.SetByteArrayRegion)(env, a, 0, b.len() as jint, b.as_ptr().cast()) };
    }
    a
}

unsafe fn ints_out(env: *mut JNIEnv, v: &[i32]) -> jintArray {
    let f = unsafe { fns(env) };
    let a = unsafe { (f.NewIntArray)(env, v.len() as jint) };
    if !a.is_null() {
        unsafe { (f.SetIntArrayRegion)(env, a, 0, v.len() as jint, v.as_ptr()) };
    }
    a
}

unsafe fn floats_out(env: *mut JNIEnv, v: &[f32]) -> jfloatArray {
    let f = unsafe { fns(env) };
    let a = unsafe { (f.NewFloatArray)(env, v.len() as jint) };
    if !a.is_null() {
        unsafe { (f.SetFloatArrayRegion)(env, a, 0, v.len() as jint, v.as_ptr()) };
    }
    a
}

/// A direct ByteBuffer over `len` bytes at `p` (an empty one for none).
unsafe fn direct(env: *mut JNIEnv, p: *const u8, len: usize) -> jobject {
    static EMPTY: u8 = 0;
    let (p, len) = if p.is_null() || len == 0 { (&EMPTY as *const u8, 0) } else { (p, len) };
    unsafe { (fns(env).NewDirectByteBuffer)(env, p as *mut c_void, len as jlong) }
}

/// Bytes the C interface returned (valid until the next call) as a Java byte array.
unsafe fn returned(env: *mut JNIEnv, p: *const u8, len: usize) -> jbyteArray {
    let b = if p.is_null() { &[][..] } else { unsafe { std::slice::from_raw_parts(p, len) } };
    unsafe { bytes_out(env, b) }
}

fn e(h: jlong) -> *mut Engine {
    h as *mut Engine
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_create(_: *mut JNIEnv, _: jclass, dark: jboolean, size: jfloat) -> jlong {
    md_engine_new(dark, size) as jlong
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_free(_: *mut JNIEnv, _: jclass, h: jlong) {
    unsafe { md_engine_free(e(h)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_setText(env: *mut JNIEnv, _: jclass, h: jlong, utf8: jbyteArray) {
    let b = unsafe { bytes_in(env, utf8) };
    unsafe { md_set_text(e(h), b.as_ptr(), b.len()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_source(env: *mut JNIEnv, _: jclass, h: jlong) -> jbyteArray {
    let mut n = 0;
    let p = unsafe { md_source(e(h), &mut n) };
    unsafe { returned(env, p, n) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_setTheme(_: *mut JNIEnv, _: jclass, h: jlong, dark: jboolean, size: jfloat) {
    unsafe { md_set_theme(e(h), dark, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_setEditable(_: *mut JNIEnv, _: jclass, h: jlong, editable: jboolean, reveal: jboolean) {
    unsafe { md_set_editable(e(h), editable, reveal) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_setPage(
    _: *mut JNIEnv,
    _: jclass,
    h: jlong,
    top: jfloat,
    left: jfloat,
    bottom: jfloat,
    right: jfloat,
    max_width: jfloat,
) {
    unsafe { md_set_page(e(h), top, left, bottom, right, max_width) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_layout(_: *mut JNIEnv, _: jclass, h: jlong, width: jfloat) -> jfloat {
    unsafe { md_layout(e(h), width) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_docHeight(_: *mut JNIEnv, _: jclass, h: jlong) -> jfloat {
    unsafe { md_doc_height(e(h)) }
}

/// The commands for document rows y0..y1: [commands (48 bytes each), glyph ids (u16), glyph
/// positions (x, y f32 pairs), path ops (28 bytes each)], valid until the next paint.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_paint(env: *mut JNIEnv, _: jclass, h: jlong, y0: jfloat, y1: jfloat) -> jobjectArray {
    let mut l = MdPaintList {
        cmds: ptr::null(),
        cmd_count: 0,
        glyph_ids: ptr::null(),
        glyph_pos: ptr::null(),
        glyph_count: 0,
        path_ops: ptr::null(),
        path_count: 0,
    };
    unsafe { md_paint(e(h), y0, y1, &mut l) };
    let f = unsafe { fns(env) };
    let class = unsafe { (f.FindClass)(env, c"java/nio/ByteBuffer".as_ptr()) };
    let out = unsafe { (f.NewObjectArray)(env, 4, class, ptr::null_mut()) };
    if out.is_null() {
        return out;
    }
    let parts = [
        (l.cmds as *const u8, l.cmd_count * std::mem::size_of::<crate::paint::MdCmd>()),
        (l.glyph_ids as *const u8, l.glyph_count * 2),
        (l.glyph_pos as *const u8, l.glyph_count * 8),
        (l.path_ops as *const u8, l.path_count * std::mem::size_of::<crate::paint::MdPathOp>()),
    ];
    for (k, (p, n)) in parts.into_iter().enumerate() {
        let b = unsafe { direct(env, p, n) };
        unsafe { (f.SetObjectArrayElement)(env, out, k as jint, b) };
    }
    out
}

/// Font `id`'s file bytes (a direct buffer on the engine's copy), or null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_fontData(env: *mut JNIEnv, _: jclass, h: jlong, id: jint) -> jobject {
    let mut fi = MdFontInfo { data: ptr::null(), len: 0, index: 0, var_count: 0, var_tags: ptr::null(), var_values: ptr::null() };
    if !unsafe { md_font(e(h), id as u32, &mut fi) } {
        return ptr::null_mut();
    }
    unsafe { direct(env, fi.data, fi.len) }
}

/// Font `id`: [face index in the file, axis count, tag, value bits (f32), tag, value bits, …].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_fontInfo(env: *mut JNIEnv, _: jclass, h: jlong, id: jint) -> jintArray {
    let mut fi = MdFontInfo { data: ptr::null(), len: 0, index: 0, var_count: 0, var_tags: ptr::null(), var_values: ptr::null() };
    if !unsafe { md_font(e(h), id as u32, &mut fi) } {
        return ptr::null_mut();
    }
    let n = fi.var_count as usize;
    let mut v = vec![fi.index as i32, n as i32];
    for k in 0..n {
        v.push(unsafe { *fi.var_tags.add(k) } as i32);
        v.push(unsafe { *fi.var_values.add(k) }.to_bits() as i32);
    }
    unsafe { ints_out(env, &v) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_background(_: *mut JNIEnv, _: jclass, h: jlong) -> jint {
    unsafe { md_background(e(h)) as jint }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_revision(_: *mut JNIEnv, _: jclass, h: jlong) -> jlong {
    unsafe { md_revision(e(h)) as jlong }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_insertText(
    env: *mut JNIEnv,
    _: jclass,
    h: jlong,
    utf8: jbyteArray,
    repl_start: jlong,
    repl_len: jlong,
) {
    let b = unsafe { bytes_in(env, utf8) };
    unsafe { md_insert_text(e(h), b.as_ptr(), b.len(), repl_start, repl_len) }
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_setMarkedText(
    env: *mut JNIEnv,
    _: jclass,
    h: jlong,
    utf8: jbyteArray,
    sel_start: jint,
    sel_len: jint,
    repl_start: jlong,
    repl_len: jlong,
) {
    let b = unsafe { bytes_in(env, utf8) };
    unsafe { md_set_marked_text(e(h), b.as_ptr(), b.len(), sel_start.max(0) as u32, sel_len.max(0) as u32, repl_start, repl_len) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_unmarkText(_: *mut JNIEnv, _: jclass, h: jlong) {
    unsafe { md_unmark_text(e(h)) }
}

/// The composition (UTF-16 start, length), or null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_markedRange(env: *mut JNIEnv, _: jclass, h: jlong) -> jintArray {
    let (mut s, mut n) = (0, 0);
    if !unsafe { md_marked_range(e(h), &mut s, &mut n) } {
        return ptr::null_mut();
    }
    unsafe { ints_out(env, &[s as i32, n as i32]) }
}

/// The selection (UTF-16 start, length).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_selectedRange(env: *mut JNIEnv, _: jclass, h: jlong) -> jintArray {
    let (mut s, mut n) = (0, 0);
    unsafe { md_selected_range(e(h), &mut s, &mut n) };
    unsafe { ints_out(env, &[s as i32, n as i32]) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_setSelectedRange(_: *mut JNIEnv, _: jclass, h: jlong, start: jint, len: jint) {
    unsafe { md_set_selected_range(e(h), start.max(0) as u32, len.max(0) as u32) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_substring(env: *mut JNIEnv, _: jclass, h: jlong, start: jint, len: jint) -> jbyteArray {
    let (mut n, mut a, mut l) = (0, 0, 0);
    let p = unsafe { md_substring(e(h), start.max(0) as u32, len.max(0) as u32, &mut n, &mut a, &mut l) };
    unsafe { returned(env, p, n) }
}

fn rect_floats(r: &MdRect) -> [f32; 4] {
    [r.x, r.y, r.w, r.h]
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_caretRect(env: *mut JNIEnv, _: jclass, h: jlong) -> jfloatArray {
    let mut r = MdRect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 };
    if !unsafe { md_caret_rect(e(h), &mut r) } {
        return ptr::null_mut();
    }
    unsafe { floats_out(env, &rect_floats(&r)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_firstRect(env: *mut JNIEnv, _: jclass, h: jlong, start: jint, len: jint) -> jfloatArray {
    let mut r = MdRect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 };
    if !unsafe { md_first_rect(e(h), start.max(0) as u32, len.max(0) as u32, &mut r) } {
        return ptr::null_mut();
    }
    unsafe { floats_out(env, &rect_floats(&r)) }
}

/// The rectangles covering a UTF-16 range: x, y, w, h per rectangle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_rangeRects(env: *mut JNIEnv, _: jclass, h: jlong, start: jint, len: jint) -> jfloatArray {
    let mut buf: Vec<MdRect> = (0..256).map(|_| MdRect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 }).collect();
    let n = unsafe { md_range_rects(e(h), start.max(0) as u32, len.max(0) as u32, buf.as_mut_ptr(), buf.len()) };
    let v: Vec<f32> = buf[..n.min(buf.len())].iter().flat_map(rect_floats).collect();
    unsafe { floats_out(env, &v) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_indexAt(_: *mut JNIEnv, _: jclass, h: jlong, x: jfloat, y: jfloat) -> jint {
    unsafe { md_index_at(e(h), x, y) as jint }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_command(_: *mut JNIEnv, _: jclass, h: jlong, code: jint) {
    unsafe { md_command(e(h), code as u32) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_mouse(
    _: *mut JNIEnv,
    _: jclass,
    h: jlong,
    phase: jint,
    x: jfloat,
    y: jfloat,
    clicks: jint,
    shift: jboolean,
) {
    unsafe { md_mouse(e(h), phase as u32, x, y, clicks.max(0) as u32, shift) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_undo(_: *mut JNIEnv, _: jclass, h: jlong) -> jboolean {
    unsafe { md_undo(e(h)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_redo(_: *mut JNIEnv, _: jclass, h: jlong) -> jboolean {
    unsafe { md_redo(e(h)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_selectedText(env: *mut JNIEnv, _: jclass, h: jlong) -> jbyteArray {
    let mut n = 0;
    let p = unsafe { md_selected_text(e(h), &mut n) };
    unsafe { returned(env, p, n) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_selectedShownText(env: *mut JNIEnv, _: jclass, h: jlong) -> jbyteArray {
    let mut n = 0;
    let p = unsafe { md_selected_shown_text(e(h), &mut n) };
    unsafe { returned(env, p, n) }
}

/// The link under document point (x, y): its kind (0 address, 2 `[[…]]`) as the first byte, then
/// its target; null when there is none.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_linkAt(env: *mut JNIEnv, _: jclass, h: jlong, x: jfloat, y: jfloat) -> jbyteArray {
    let (mut kind, mut p, mut n, mut s, mut l) = (0u32, ptr::null(), 0usize, 0u32, 0u32);
    if !unsafe { md_link_at(e(h), x, y, &mut kind, &mut p, &mut n, &mut s, &mut l) } {
        return ptr::null_mut();
    }
    let mut v = vec![kind as u8];
    if !p.is_null() {
        v.extend_from_slice(unsafe { std::slice::from_raw_parts(p, n) });
    }
    unsafe { bytes_out(env, &v) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_scrollTable(_: *mut JNIEnv, _: jclass, h: jlong, x: jfloat, y: jfloat, dx: jfloat) -> jboolean {
    unsafe { md_scroll_table(e(h), x, y, dx) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_setCjkSpacing(_: *mut JNIEnv, _: jclass, h: jlong, on: jboolean) {
    unsafe { md_set_cjk_spacing(e(h), on) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_setDefaultRtl(_: *mut JNIEnv, _: jclass, h: jlong, rtl: jboolean) {
    unsafe { md_set_default_rtl(e(h), rtl) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_formatLists(_: *mut JNIEnv, _: jclass, h: jlong) -> jboolean {
    unsafe { md_format_lists(e(h)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_setAutoPair(_: *mut JNIEnv, _: jclass, h: jlong, on: jboolean) {
    unsafe { md_set_auto_pair(e(h), on) }
}

/// The next image source the engine wants measured: its id as four bytes (little-endian), then the
/// source; null when there is none.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_imageNextRequest(env: *mut JNIEnv, _: jclass, h: jlong) -> jbyteArray {
    let (mut p, mut n) = (ptr::null(), 0usize);
    let id = unsafe { md_image_next_request(e(h), &mut p, &mut n) };
    if id == 0 {
        return ptr::null_mut();
    }
    let mut v = (id - 1).to_le_bytes().to_vec();
    if !p.is_null() {
        v.extend_from_slice(unsafe { std::slice::from_raw_parts(p, n) });
    }
    unsafe { bytes_out(env, &v) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_imageSetSize(_: *mut JNIEnv, _: jclass, h: jlong, id: jint, w: jfloat, ht: jfloat) {
    unsafe { md_image_set_size(e(h), id as u32, w, ht) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_yOf(_: *mut JNIEnv, _: jclass, h: jlong, pos: jint) -> jfloat {
    unsafe { md_y_of(e(h), pos.max(0) as u32) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_contentX(_: *mut JNIEnv, _: jclass, h: jlong) -> jfloat {
    unsafe { md_content_x(e(h)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_canUndo(_: *mut JNIEnv, _: jclass, h: jlong) -> jboolean {
    unsafe { md_can_undo(e(h)) }
}

/// A table operation (`MD_TABLE_*`) on the table holding the caret.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_tableOp(_: *mut JNIEnv, _: jclass, h: jlong, op: jint) -> jboolean {
    unsafe { md_table_op(e(h), op as u32) }
}

/// Whether the caret's column does not wrap: 1, 0, or -1 outside a table / in Joplin mode.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_tableNowrap(_: *mut JNIEnv, _: jclass, h: jlong) -> jint {
    let mut v = false;
    if unsafe { md_table_nowrap(e(h), &mut v) } { v as jint } else { -1 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_foldAll(_: *mut JNIEnv, _: jclass, h: jlong, fold: jboolean) {
    unsafe { md_fold_all(e(h), fold) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_foldAtCaret(_: *mut JNIEnv, _: jclass, h: jlong, fold: jboolean) -> jboolean {
    unsafe { md_fold_at_caret(e(h), fold) }
}

/// Folds exactly the headings starting at these UTF-16 positions.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_setFolds(env: *mut JNIEnv, _: jclass, h: jlong, positions: jintArray) {
    let f = unsafe { fns(env) };
    let n = if positions.is_null() { 0 } else { unsafe { (f.GetArrayLength)(env, positions) }.max(0) };
    let mut v = vec![0i32; n as usize];
    if n > 0 {
        unsafe { (f.GetIntArrayRegion)(env, positions, 0, n, v.as_mut_ptr()) };
    }
    let p: Vec<u32> = v.iter().map(|&x| x.max(0) as u32).collect();
    unsafe { md_set_folds(e(h), p.as_ptr(), p.len()) }
}

/// The outline: level and UTF-16 start of each heading, as pairs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_outline(env: *mut JNIEnv, _: jclass, h: jlong) -> jintArray {
    let n = unsafe { md_outline(e(h)) };
    let mut v = Vec::with_capacity(2 * n as usize);
    for i in 0..n {
        let (mut level, mut t, mut tl, mut start) = (0u32, ptr::null(), 0usize, 0u32);
        if unsafe { md_outline_item(e(h), i, &mut level, &mut t, &mut tl, &mut start) } {
            v.push(level as i32);
            v.push(start as i32);
        }
    }
    unsafe { ints_out(env, &v) }
}

/// Every `![[…]]` is a picture, its source `name|id` (see `md_set_wiki_images`).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_setWikiImages(_: *mut JNIEnv, _: jclass, h: jlong, on: jboolean) {
    unsafe { md_set_wiki_images(e(h), on) }
}

/// `![[note]]` alone on its line is shown as the note (the host answers [`embedNextRequest`]).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_setEmbeds(_: *mut JNIEnv, _: jclass, h: jlong, on: jboolean) {
    unsafe { md_set_embeds(e(h), on) }
}

/// The next note an `![[…]]` wants: its id as four bytes (little-endian), then the target
/// (`note#heading`); null when there is none.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_embedNextRequest(env: *mut JNIEnv, _: jclass, h: jlong) -> jbyteArray {
    let (mut p, mut n) = (ptr::null(), 0usize);
    let id = unsafe { md_embed_next_request(e(h), &mut p, &mut n) };
    if id == 0 {
        return ptr::null_mut();
    }
    let mut v = (id - 1).to_le_bytes().to_vec();
    if !p.is_null() {
        v.extend_from_slice(unsafe { std::slice::from_raw_parts(p, n) });
    }
    unsafe { bytes_out(env, &v) }
}

/// The note's Markdown for embed `id` (null: there is no such note).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_embedSet(env: *mut JNIEnv, _: jclass, h: jlong, id: jint, utf8: jbyteArray) {
    let found = !utf8.is_null();
    let b = unsafe { bytes_in(env, utf8) };
    unsafe { md_embed_set(e(h), id as u32, found, b.as_ptr(), b.len()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_embedReset(_: *mut JNIEnv, _: jclass, h: jlong) {
    unsafe { md_embed_reset(e(h)) }
}

/// Font `id`'s PostScript name (for diagnostics), or null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_fontName(env: *mut JNIEnv, _: jclass, h: jlong, id: jint) -> jbyteArray {
    let e = unsafe { &*e(h) };
    match e.fonts.get(id as u32) {
        Some(f) => unsafe { bytes_out(env, f.name.as_bytes()) },
        None => ptr::null_mut(),
    }
}

/// The `#tag` under document point (x, y): its name without `#`, or null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_tagAt(env: *mut JNIEnv, _: jclass, h: jlong, x: jfloat, y: jfloat) -> jbyteArray {
    let (mut p, mut n) = (ptr::null(), 0usize);
    if !unsafe { md_tag_at(e(h), x, y, &mut p, &mut n) } {
        return ptr::null_mut();
    }
    unsafe { returned(env, p, n) }
}

/// The next `[[…]]` target the host has not been asked about: its id as four bytes (little-endian),
/// then the target (`name#heading`, alias removed); null when there is none.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_wikiNextRequest(env: *mut JNIEnv, _: jclass, h: jlong) -> jbyteArray {
    let (mut p, mut n) = (ptr::null(), 0usize);
    let id = unsafe { md_wiki_next_request(e(h), &mut p, &mut n) };
    if id == 0 {
        return ptr::null_mut();
    }
    let mut v = (id - 1).to_le_bytes().to_vec();
    if !p.is_null() {
        v.extend_from_slice(unsafe { std::slice::from_raw_parts(p, n) });
    }
    unsafe { bytes_out(env, &v) }
}

/// The host's answer for `[[…]]` target `id`: whether it exists, the text shown when no alias is
/// written (null: as written), the hover text (null: none).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_wikiSet(
    env: *mut JNIEnv,
    _: jclass,
    h: jlong,
    id: jint,
    exists: jboolean,
    display: jbyteArray,
    tooltip: jbyteArray,
) {
    let d = unsafe { bytes_in(env, display) };
    let t = unsafe { bytes_in(env, tooltip) };
    unsafe { md_wiki_set(e(h), id as u32, exists, d.as_ptr(), d.len(), t.as_ptr(), t.len()) }
}

/// The hover text the host gave for `[[target]]`, or null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_wikiTooltip(env: *mut JNIEnv, _: jclass, h: jlong, target: jbyteArray) -> jbyteArray {
    let t = unsafe { bytes_in(env, target) };
    let (mut p, mut n) = (ptr::null(), 0usize);
    if !unsafe { md_wiki_tooltip(e(h), t.as_ptr(), t.len(), &mut p, &mut n) } {
        return ptr::null_mut();
    }
    unsafe { returned(env, p, n) }
}

/// Asks again about every `[[…]]` target (notes were created, renamed or deleted).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_wikiReset(_: *mut JNIEnv, _: jclass, h: jlong) {
    unsafe { md_wiki_reset(e(h)) }
}

/// Turns asking about ordinary links on or off (see `md_set_link_info`).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_setLinkInfo(_: *mut JNIEnv, _: jclass, h: jlong, on: jboolean) {
    unsafe { md_set_link_info(e(h), on) }
}

/// The next link address the host has not been asked about: its id as four bytes (little-endian),
/// then the address as written; null when there is none.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_linkInfoNextRequest(env: *mut JNIEnv, _: jclass, h: jlong) -> jbyteArray {
    let (mut p, mut n) = (ptr::null(), 0usize);
    let id = unsafe { md_link_info_next_request(e(h), &mut p, &mut n) };
    if id == 0 {
        return ptr::null_mut();
    }
    let mut v = (id - 1).to_le_bytes().to_vec();
    if !p.is_null() {
        v.extend_from_slice(unsafe { std::slice::from_raw_parts(p, n) });
    }
    unsafe { bytes_out(env, &v) }
}

/// The host's answer for link address `id`: exists, whether it draws an icon, the hover text (null: none).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_linkInfoSet(
    env: *mut JNIEnv,
    _: jclass,
    h: jlong,
    id: jint,
    exists: jboolean,
    icon: jboolean,
    tooltip: jbyteArray,
) {
    let t = unsafe { bytes_in(env, tooltip) };
    unsafe { md_link_info_set(e(h), id as u32, exists, icon, t.as_ptr(), t.len()) }
}

/// The hover text the host gave for a link address, or null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_linkInfoTooltip(env: *mut JNIEnv, _: jclass, h: jlong, target: jbyteArray) -> jbyteArray {
    let t = unsafe { bytes_in(env, target) };
    let (mut p, mut n) = (ptr::null(), 0usize);
    if !unsafe { md_link_info_tooltip(e(h), t.as_ptr(), t.len(), &mut p, &mut n) } {
        return ptr::null_mut();
    }
    unsafe { returned(env, p, n) }
}

/// Asks again about every link address.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_linkInfoReset(_: *mut JNIEnv, _: jclass, h: jlong) {
    unsafe { md_link_info_reset(e(h)) }
}

/// Keeps what is revealed as it is while a handle is dragged (see `md_hold_reveal`).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_holdReveal(_: *mut JNIEnv, _: jclass, h: jlong, on: jboolean) {
    unsafe { md_hold_reveal(e(h), on) }
}

/// Replaces UTF-16 range [start, start + len) with `utf8` as one undo step; the caret goes after it
/// (see `md_replace_range`).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_replaceRange(env: *mut JNIEnv, _: jclass, h: jlong, start: jint, len: jint, utf8: jbyteArray) {
    let b = unsafe { bytes_in(env, utf8) };
    unsafe { md_replace_range(e(h), start.max(0) as u32, len.max(0) as u32, b.as_ptr(), b.len()) }
}

/// While editing, links' addresses are drawn as icons (see `md_set_collapse_link_urls`).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_setCollapseLinkUrls(_: *mut JNIEnv, _: jclass, h: jlong, on: jboolean) {
    unsafe { md_set_collapse_link_urls(e(h), on) }
}

/// The link icon at a document point: [start, len, url start, url len (UTF-16), x, y, w, h], or null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_linkUrlAt(env: *mut JNIEnv, _: jclass, h: jlong, x: jfloat, y: jfloat) -> jfloatArray {
    let mut u = MdLinkUrl::default();
    if !unsafe { md_link_url_at(e(h), x, y, &mut u) } {
        return ptr::null_mut();
    }
    unsafe { floats_out(env, &[u.start as f32, u.len as f32, u.url_start as f32, u.url_len as f32, u.x, u.y, u.w, u.h]) }
}

/// Hidden content for studying (see `md_set_hide`).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_setHide(_: *mut JNIEnv, _: jclass, h: jlong, on: jboolean) {
    unsafe { md_set_hide(e(h), on) }
}

/// Shows / hides all hidden content (see `md_set_hide_all`).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_setHideAll(_: *mut JNIEnv, _: jclass, h: jlong, shown: jboolean) {
    unsafe { md_set_hide_all(e(h), shown) }
}

/// A tap on an eye of hidden content (see `md_hide_tap`).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_hideTap(_: *mut JNIEnv, _: jclass, h: jlong, x: jfloat, y: jfloat) -> jboolean {
    unsafe { md_hide_tap(e(h), x, y) }
}

/// What the context menu can do with hidden text (see `md_spoiler_action`).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_spoilerAction(_: *mut JNIEnv, _: jclass, h: jlong) -> jint {
    unsafe { md_spoiler_action(e(h)) as jint }
}

/// Hides the selection or unhides the hidden text at it (see `md_toggle_spoiler`).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_toggleSpoiler(_: *mut JNIEnv, _: jclass, h: jlong) -> jboolean {
    unsafe { md_toggle_spoiler(e(h)) }
}

/// While editing, long formulas stay drawn with the caret at them (see `md_set_collapse_long_math`).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_setCollapseLongMath(_: *mut JNIEnv, _: jclass, h: jlong, on: jboolean, len: jint) {
    unsafe { md_set_collapse_long_math(e(h), on, len.max(0) as u32) }
}

fn math_floats(m: &MdMath) -> [f32; 9] {
    [m.start as f32, m.len as f32, m.tex_start as f32, m.tex_len as f32, if m.block { 1.0 } else { 0.0 }, m.x, m.y, m.w, m.h]
}

/// The collapsed formula at a document point: [start, len, TeX start, TeX len (UTF-16), block,
/// x, y, w, h], or null; its TeX then from `mathTex`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_mathAt(env: *mut JNIEnv, _: jclass, h: jlong, x: jfloat, y: jfloat) -> jfloatArray {
    let mut m = MdMath { start: 0, len: 0, tex_start: 0, tex_len: 0, block: false, x: 0.0, y: 0.0, w: 0.0, h: 0.0, tex: ptr::null(), tex_bytes: 0 };
    if !unsafe { md_math_at(e(h), x, y, &mut m) } {
        return ptr::null_mut();
    }
    unsafe { floats_out(env, &math_floats(&m)) }
}

/// The collapsed formula the selection covers exactly, as `mathAt` gives it, or null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_selectedMath(env: *mut JNIEnv, _: jclass, h: jlong) -> jfloatArray {
    let mut m = MdMath { start: 0, len: 0, tex_start: 0, tex_len: 0, block: false, x: 0.0, y: 0.0, w: 0.0, h: 0.0, tex: ptr::null(), tex_bytes: 0 };
    if !unsafe { md_selected_math(e(h), &mut m) } {
        return ptr::null_mut();
    }
    unsafe { floats_out(env, &math_floats(&m)) }
}

/// The TeX of the formula `mathAt` / `selectedMath` last returned (UTF-8).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_mathTex(env: *mut JNIEnv, _: jclass, h: jlong) -> jbyteArray {
    let e = unsafe { &*e(h) };
    unsafe { bytes_out(env, e.math_tex_out.as_bytes()) }
}

/// Replaces the TeX of the formula at UTF-16 offset `at` (see `md_replace_math`).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_replaceMath(env: *mut JNIEnv, _: jclass, h: jlong, at: jint, utf8: jbyteArray) -> jboolean {
    let b = unsafe { bytes_in(env, utf8) };
    unsafe { md_replace_math(e(h), at.max(0) as u32, b.as_ptr(), b.len()) }
}

/// Registers a fenced block language the host draws (```anim …).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_customRegister(env: *mut JNIEnv, _: jclass, h: jlong, lang: jbyteArray) {
    let b = unsafe { bytes_in(env, lang) };
    unsafe { md_custom_register(e(h), b.as_ptr(), b.len()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_customClear(_: *mut JNIEnv, _: jclass, h: jlong) {
    unsafe { md_custom_clear(e(h)) }
}

/// Bytes `[id u32][width f32][language length u32][language][source]` (little-endian).
unsafe fn custom_entry(env: *mut JNIEnv, id: u32, width: f32, lang: *const u8, lang_len: usize, src: *const u8, src_len: usize) -> jbyteArray {
    let mut v = Vec::with_capacity(12 + lang_len + src_len);
    v.extend_from_slice(&id.to_le_bytes());
    v.extend_from_slice(&width.to_bits().to_le_bytes());
    v.extend_from_slice(&(lang_len as u32).to_le_bytes());
    if !lang.is_null() {
        v.extend_from_slice(unsafe { std::slice::from_raw_parts(lang, lang_len) });
    }
    if !src.is_null() {
        v.extend_from_slice(unsafe { std::slice::from_raw_parts(src, src_len) });
    }
    unsafe { bytes_out(env, &v) }
}

/// The next custom block to measure (see `custom_entry`), or null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_customNextRequest(env: *mut JNIEnv, _: jclass, h: jlong) -> jbyteArray {
    let (mut id, mut lp, mut ll, mut sp, mut sl, mut w) = (0u32, ptr::null(), 0usize, ptr::null(), 0usize, 0f32);
    if !unsafe { md_custom_next_request(e(h), &mut id, &mut lp, &mut ll, &mut sp, &mut sl, &mut w) } {
        return ptr::null_mut();
    }
    unsafe { custom_entry(env, id, w, lp, ll, sp, sl) }
}

/// Custom block `id`'s language and source (see `custom_entry`, width 0), or null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_customInfo(env: *mut JNIEnv, _: jclass, h: jlong, id: jint) -> jbyteArray {
    let (mut lp, mut ll, mut sp, mut sl) = (ptr::null(), 0usize, ptr::null(), 0usize);
    if !unsafe { md_custom_info(e(h), id as u32, &mut lp, &mut ll, &mut sp, &mut sl) } {
        return ptr::null_mut();
    }
    unsafe { custom_entry(env, id as u32, 0.0, lp, ll, sp, sl) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_customSetHeight(_: *mut JNIEnv, _: jclass, h: jlong, id: jint, height: jfloat) {
    unsafe { md_custom_set_height(e(h), id as u32, height) }
}

/// Where every custom block is: [id, source start (UTF-16), x, y, w, h as f32 bits] per block.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_customFrames(env: *mut JNIEnv, _: jclass, h: jlong) -> jintArray {
    let mut buf = vec![MdCustomFrame::default(); 256];
    let n = unsafe { md_custom_frames(e(h), buf.as_mut_ptr(), buf.len()) }.min(buf.len());
    let mut v = Vec::with_capacity(6 * n);
    for f in &buf[..n] {
        v.extend_from_slice(&[f.id as i32, f.source_start as i32, f.x.to_bits() as i32, f.y.to_bits() as i32, f.w.to_bits() as i32, f.h.to_bits() as i32]);
    }
    unsafe { ints_out(env, &v) }
}

/// A custom block's view writes its source back (one undo step).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_customReplaceSource(env: *mut JNIEnv, _: jclass, h: jlong, id: jint, utf8: jbyteArray) -> jboolean {
    let b = unsafe { bytes_in(env, utf8) };
    unsafe { md_custom_replace_source(e(h), id as u32, b.as_ptr(), b.len()) }
}

/// Starts (or updates) a search (in the text as shown, or with `in_source` in the source) and
/// selects the first match from the caret on; returns the number of matches. An empty query ends it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_find(
    env: *mut JNIEnv,
    _: jclass,
    h: jlong,
    utf8: jbyteArray,
    case_sensitive: jboolean,
    in_source: jboolean,
) -> jint {
    let b = unsafe { bytes_in(env, utf8) };
    unsafe { md_find_in(e(h), b.as_ptr(), b.len(), case_sensitive, in_source) as jint }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_findNext(_: *mut JNIEnv, _: jclass, h: jlong, backwards: jboolean) -> jboolean {
    unsafe { md_find_next(e(h), backwards) }
}

/// [number of matches, index of the selected one (-1: none)].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_findStatus(env: *mut JNIEnv, _: jclass, h: jlong) -> jintArray {
    let (mut n, mut cur) = (0u32, -1i32);
    unsafe { md_find_status(e(h), &mut n, &mut cur) };
    unsafe { ints_out(env, &[n as i32, cur]) }
}

/// Replaces the selected match (then selects the next) or every match; returns how many.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_replaceFound(env: *mut JNIEnv, _: jclass, h: jlong, utf8: jbyteArray, all: jboolean) -> jint {
    let b = unsafe { bytes_in(env, utf8) };
    unsafe { md_replace(e(h), b.as_ptr(), b.len(), all) as jint }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_findClear(_: *mut JNIEnv, _: jclass, h: jlong) {
    unsafe { md_find_clear(e(h)) }
}

/// Every foldable heading shows its arrow (touch screens have no hover).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_setFoldArrows(_: *mut JNIEnv, _: jclass, h: jlong, on: jboolean) {
    unsafe { md_set_fold_arrows(e(h), on) }
}

/// Increases when the user folds or opens a section.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_foldRevision(_: *mut JNIEnv, _: jclass, h: jlong) -> jlong {
    unsafe { md_fold_revision(e(h)) as jlong }
}

/// The folded headings (UTF-16 positions of their lines).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_folds(env: *mut JNIEnv, _: jclass, h: jlong) -> jintArray {
    let mut buf = vec![0u32; 4096];
    let n = unsafe { md_folds(e(h), buf.as_mut_ptr(), buf.len()) }.min(buf.len());
    let v: Vec<i32> = buf[..n].iter().map(|&p| p as i32).collect();
    unsafe { ints_out(env, &v) }
}

/// The document as text to read aloud (screen readers; see access.rs).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_readableText(env: *mut JNIEnv, _: jclass, h: jlong) -> jbyteArray {
    let mut n = 0;
    let p = unsafe { md_readable_text(e(h), &mut n) };
    unsafe { returned(env, p, n) }
}

// ---------------------------------------------------------------------------------------------
// Properties panel, clipboard HTML, spell checking
// ---------------------------------------------------------------------------------------------

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_propertiesSetCollapsed(_: *mut JNIEnv, _: jclass, h: jlong, collapsed: jboolean) {
    unsafe { md_properties_set_collapsed(e(h), collapsed) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_propertiesCollapsed(_: *mut JNIEnv, _: jclass, h: jlong) -> jboolean {
    unsafe { md_properties_collapsed(e(h)) }
}

/// The panel header's label (the host's language: 属性 / Properties).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_propertiesSetLabel(env: *mut JNIEnv, _: jclass, h: jlong, utf8: jbyteArray) {
    let b = unsafe { bytes_in(env, utf8) };
    unsafe { md_properties_set_label(e(h), b.as_ptr(), b.len()) }
}

/// An empty properties bar with an add button on editable documents without front matter.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_propertiesSetBar(_: *mut JNIEnv, _: jclass, h: jlong, show: jboolean) {
    unsafe { md_properties_set_bar(e(h), show) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_propertiesAdd(_: *mut JNIEnv, _: jclass, h: jlong) -> jboolean {
    unsafe { md_properties_add(e(h)) }
}

/// Markdown → HTML (the clipboard's second flavour).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_toHtml(env: *mut JNIEnv, _: jclass, utf8: jbyteArray) -> jbyteArray {
    let b = unsafe { bytes_in(env, utf8) };
    let (mut p, mut n) = (ptr::null(), 0);
    unsafe { md_to_html(b.as_ptr(), b.len(), &mut p, &mut n) };
    unsafe { returned(env, p, n) }
}

/// HTML from the clipboard as Markdown; null when plain text is the better paste.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_htmlToMarkdown(env: *mut JNIEnv, _: jclass, utf8: jbyteArray) -> jbyteArray {
    let b = unsafe { bytes_in(env, utf8) };
    let (mut p, mut n) = (ptr::null(), 0);
    if !unsafe { md_html_to_markdown(b.as_ptr(), b.len(), &mut p, &mut n) } {
        return ptr::null_mut();
    }
    unsafe { returned(env, p, n) }
}

/// Plain-prose ranges (UTF-16 start, length pairs) in the rows y0..y1, for spell checking.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_proseRanges(env: *mut JNIEnv, _: jclass, h: jlong, y0: jfloat, y1: jfloat) -> jintArray {
    let mut buf = vec![0u32; 2 * 2048];
    let n = unsafe { md_prose_ranges(e(h), y0, y1, buf.as_mut_ptr(), 2048) }.min(2048);
    let v: Vec<i32> = buf[..2 * n].iter().map(|&p| p as i32).collect();
    unsafe { ints_out(env, &v) }
}

/// The selection starts in a code block, formula block, the properties, HTML source or a table
/// cell: paste plain text there.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_caretInCode(_: *mut JNIEnv, _: jclass, h: jlong) -> jboolean {
    unsafe { md_caret_in_code(e(h)) }
}

/// The picture under document point (x, y): [id, x, y, w, h], or null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_imageAt(env: *mut JNIEnv, _: jclass, h: jlong, x: jfloat, y: jfloat) -> jfloatArray {
    let mut r = MdRect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 };
    let id = unsafe { md_image_at(e(h), x, y, &mut r) };
    if id == 0 {
        return ptr::null_mut();
    }
    unsafe { floats_out(env, &[(id - 1) as f32, r.x, r.y, r.w, r.h]) }
}

/// The source of image `id` as written, or null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_imageUrl(env: *mut JNIEnv, _: jclass, h: jlong, id: jint) -> jbyteArray {
    let (mut p, mut n) = (ptr::null(), 0);
    if !unsafe { md_image_url(e(h), id as u32, &mut p, &mut n) } {
        return ptr::null_mut();
    }
    unsafe { returned(env, p, n) }
}

/// Text in an embedded note or an HTML block is selected: its first rectangle [x, y, w, h], or null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_asideSelection(env: *mut JNIEnv, _: jclass, h: jlong) -> jfloatArray {
    let mut r = MdRect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 };
    if !unsafe { md_aside_selection(e(h), &mut r) } {
        return ptr::null_mut();
    }
    unsafe { floats_out(env, &[r.x, r.y, r.w, r.h]) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_setMaxLines(_: *mut JNIEnv, _: jclass, h: jlong, lines: jint) {
    unsafe { md_set_max_lines(e(h), lines.max(0) as u32) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_truncated(_: *mut JNIEnv, _: jclass, h: jlong) -> jboolean {
    unsafe { md_truncated(e(h)) }
}

/// Highlights under the text: (UTF-16 start, length, 0xRRGGBBAA) triples.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_setHighlights(env: *mut JNIEnv, _: jclass, h: jlong, triples: jintArray) {
    let f = unsafe { fns(env) };
    let n = if triples.is_null() { 0 } else { unsafe { (f.GetArrayLength)(env, triples) }.max(0) };
    let mut v = vec![0i32; n as usize];
    if n > 0 {
        unsafe { (f.GetIntArrayRegion)(env, triples, 0, n, v.as_mut_ptr()) };
    }
    let items: Vec<MdHighlight> =
        v.chunks_exact(3).map(|c| MdHighlight { start: c[0].max(0) as u32, len: c[1].max(0) as u32, color: c[2] as u32 }).collect();
    unsafe { md_set_highlights(e(h), items.as_ptr(), items.len()) }
}

/// Asks for image source `url` again at the next layout: its id (0-based), or -1 when the document has no such source.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_imageReload(env: *mut JNIEnv, _: jclass, h: jlong, url: jbyteArray) -> jint {
    let u = unsafe { bytes_in(env, url) };
    (unsafe { md_image_reload(e(h), u.as_ptr(), u.len()) }) as jint - 1
}

/// Forgets every image source (another document: the host's pictures were dropped too).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_imageReset(_: *mut JNIEnv, _: jclass, h: jlong) {
    unsafe { md_image_reset(e(h)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_setTableCards(_: *mut JNIEnv, _: jclass, h: jlong, mode: jint) {
    unsafe { md_set_table_cards(e(h), mode.max(0) as u32) }
}

/// Theme overrides (colours 0xRRGGBBAA; values: heading scales / gaps, list indent), kept across setTheme.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_themeSetColor(_: *mut JNIEnv, _: jclass, h: jlong, key: jint, rgba: jint) {
    unsafe { md_theme_set_color(e(h), key as u32, rgba as u32) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_themeSetValue(_: *mut JNIEnv, _: jclass, h: jlong, key: jint, value: jfloat) {
    unsafe { md_theme_set_value(e(h), key as u32, value) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_themeReset(_: *mut JNIEnv, _: jclass, h: jlong) {
    unsafe { md_theme_reset(e(h)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_themeSetFamily(env: *mut JNIEnv, _: jclass, h: jlong, key: jint, families: jbyteArray) {
    let b = unsafe { bytes_in(env, families) };
    unsafe { md_theme_set_family(e(h), key as u32, b.as_ptr(), b.len()) }
}

/// Whether RaTeX can lay out `tex` (no `$`; `display` = block formula): null when it can, else its message.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_tech_xvanturing_markdownengine_MdNative_mathCheck(env: *mut JNIEnv, _: jclass, tex: jbyteArray, display: jboolean) -> jbyteArray {
    let t = unsafe { bytes_in(env, tex) };
    let (mut p, mut n) = (ptr::null(), 0usize);
    if unsafe { md_math_check(t.as_ptr(), t.len(), display, &mut p, &mut n) } {
        return ptr::null_mut();
    }
    if p.is_null() || n == 0 {
        return unsafe { bytes_out(env, b"RaTeX could not lay this out") };
    }
    unsafe { returned(env, p, n) }
}
