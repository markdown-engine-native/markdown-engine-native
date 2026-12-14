// Loads the engine core (mdcore.wasm) and wraps its C interface (crates/mdcore/include/mdcore.h).
//
// One module instance per page: fonts registered on it are shared by every engine, as on the
// other platforms. Text positions are UTF-16 code units, which is what JavaScript string indices
// are, so they pass through unchanged.

const enc = new TextEncoder()
const dec = new TextDecoder()

/** Draw command kinds (MD_CMD_*). */
export const CMD = { GLYPHS: 1, FILL_RECT: 2, STROKE_RECT: 3, LINE: 4, FILL_PATH: 5, STROKE_PATH: 6, IMAGE: 7, CUSTOM: 8, CLIP: 9, UNCLIP: 10 }

/** Editing commands for MdEngine.command (MD_*); OR EXTEND to extend the selection. */
export const EDIT = {
  LEFT: 1, RIGHT: 2, UP: 3, DOWN: 4, WORD_LEFT: 5, WORD_RIGHT: 6, LINE_START: 7, LINE_END: 8, LINE_LEFT: 11, LINE_RIGHT: 12,
  DOC_START: 9, DOC_END: 10, DELETE_BACK: 20, DELETE_FORWARD: 21, DELETE_WORD_BACK: 22,
  DELETE_TO_LINE_START: 23, NEWLINE: 30, TAB: 31, BACKTAB: 32, SOFT_NEWLINE: 33, SELECT_ALL: 40,
  EXTEND: 0x100,
}

/** Theme colour keys (MD_THEME_*), values 0xRRGGBBAA. */
export const THEME = {
  TEXT: 1, MUTED: 2, LINK: 3, MARKER: 4, CODE_BLOCK_BG: 5, CODE_BG: 6, QUOTE_BAR: 7, TABLE_BORDER: 8,
  TABLE_HEADER_BG: 9, BACKGROUND: 10, ACCENT: 11, HIGHLIGHT_BG: 12, RULE: 13, ERROR: 14, FIND_BG: 15,
  TABLE_STRIPE: 16, CURRENT_LINE: 17, HEADING_SCALE_1: 101, HEADING_GAP_1: 111, LIST_INDENT: 120,
}

export const FAMILY = { BODY: 1, MONO: 2 }

/** Which Markdown the engine reads (MD_DIALECT_*). */
export const DIALECT = { OBSIDIAN: 0, JOPLIN: 1, HTML: 2 }

/** Language under which attachments come as custom blocks (a link alone on its line, <video> / <audio>). */
export const ATTACHMENT = ' attachment'

/** Table operations (MD_TABLE_*) for MdEngine.tableOp. */
export const TABLE = {
  ROW_ABOVE: 1, ROW_BELOW: 2, COL_LEFT: 3, COL_RIGHT: 4, DELETE_ROW: 5, DELETE_COL: 6,
  ALIGN_LEFT: 7, ALIGN_CENTER: 8, ALIGN_RIGHT: 9, ALIGN_NONE: 10,
  MOVE_ROW_UP: 11, MOVE_ROW_DOWN: 12, MOVE_COL_LEFT: 13, MOVE_COL_RIGHT: 14,
  MERGE_RIGHT: 15, MERGE_DOWN: 16, UNMERGE: 17,
}
export const LINK = { URL: 1, WIKI: 2 }

// Struct sizes on wasm32 (pointers and size_t are 4 bytes).
const CMD_SIZE = 48
const PATH_OP_SIZE = 28

/** The loaded module: memory access and the raw exports. Create with `loadCore`. */
export class MdCore {
  constructor(instance) {
    this.x = instance.exports
    this._buf = null
    this._u8 = null
    this._dv = null
    // Out-parameters for calls (pointers, lengths, rectangles): 256 bytes kept for the page's life.
    this.out = this.x.md_alloc(256)
    this.x.md_wasm_init()
  }

  /** True in mdcore-full.wasm: Thai, Lao, Khmer and Burmese break lines between words. */
  get complexScripts() {
    return (this.x.md_features() & 1) !== 0
  }

  /** Fresh views on linear memory (it may grow during any call). */
  get u8() {
    this._sync()
    return this._u8
  }

  get dv() {
    this._sync()
    return this._dv
  }

  _sync() {
    const b = this.x.memory.buffer
    if (b !== this._buf) {
      this._buf = b
      this._u8 = new Uint8Array(b)
      this._dv = new DataView(b)
    }
  }

  u32(p) { return this.dv.getUint32(p, true) }
  i32(p) { return this.dv.getInt32(p, true) }
  f32(p) { return this.dv.getFloat32(p, true) }

  /** Bytes at (ptr, len) as a string. */
  str(ptr, len) {
    return len ? dec.decode(this.u8.subarray(ptr, ptr + len)) : ''
  }

  /** Reads a (const uint8_t **, size_t *) out pair at out+off / out+off+4. */
  outStr(off = 0) {
    return this.str(this.u32(this.out + off), this.u32(this.out + off + 4))
  }

  /** Calls f(ptr, len) with `s` (string or bytes) copied into module memory. */
  withBytes(s, f) {
    const bytes = typeof s === 'string' ? enc.encode(s) : s
    const len = bytes.length
    const p = len ? this.x.md_alloc(len) : 0
    if (len) this.u8.set(bytes, p)
    try {
      return f(p, len)
    } finally {
      if (len) this.x.md_dealloc(p, len)
    }
  }

  /** Markdown → HTML (formulas keep their TeX source). No engine needed. `dialect`: DIALECT.*. */
  toHtml(markdown, dialect = DIALECT.OBSIDIAN) {
    return this.withBytes(markdown, (p, n) => {
      this.x.md_to_html_dialect(p, n, dialect, this.out, this.out + 4)
      return this.outStr(0)
    })
  }

  /** HTML from the clipboard (web page, Word, Google Docs) → Markdown; null for code editors' HTML. */
  htmlToMarkdown(html) {
    return this.withBytes(html, (p, n) => (this.x.md_html_to_markdown(p, n, this.out, this.out + 4) ? this.outStr(0) : null))
  }

  /** Checks a formula: null when it is fine, otherwise the error message. */
  mathCheck(tex, display = false) {
    return this.withBytes(tex, (p, n) => (this.x.md_math_check(p, n, display, this.out, this.out + 4) ? null : this.outStr(0)))
  }

  /** Registers a TrueType / OpenType font file for every engine; returns its family names. */
  registerFont(bytes) {
    return this.withBytes(bytes, (p, n) => {
      const count = this.x.md_fonts_register(p, n, this.out, this.out + 4)
      return count ? this.outStr(0).split('\n') : []
    })
  }
}

let corePromise = null

/**
 * Loads mdcore.wasm once per page. `wasm`: its URL (default: next to this file, `../dist/mdcore.wasm`),
 * a Response, or the bytes.
 * @returns {Promise<MdCore>}
 */
export function loadCore(wasm) {
  if (corePromise) return corePromise
  corePromise = (async () => {
    let panicMsg = null
    const imports = {
      env: {
        md_host_now_ms: () => performance.now(),
        md_host_panic: (p, n) => {
          panicMsg = core ? core.str(p, n) : 'panic'
          console.error('[markdown-engine] engine panic:', panicMsg)
        },
      },
    }
    let core = null
    // The full build (Thai, Lao, Khmer, Burmese line breaks): `fullWasmUrl` from full.js, never named
    // here, so that bundlers do not copy it into builds that do not use it.
    const src = wasm ?? new URL('../dist/mdcore.wasm', import.meta.url)
    let result
    if (src instanceof ArrayBuffer || ArrayBuffer.isView(src)) {
      result = await WebAssembly.instantiate(src, imports)
    } else {
      const resp = src instanceof Response ? src : await fetch(src)
      if (!resp.ok) throw new Error(`markdown-engine: cannot load ${resp.url}: ${resp.status}`)
      result = WebAssembly.instantiateStreaming && resp.headers.get('content-type')?.includes('application/wasm')
        ? await WebAssembly.instantiateStreaming(resp, imports)
        : await WebAssembly.instantiate(await resp.arrayBuffer(), imports)
    }
    core = new MdCore(result.instance)
    return core
  })()
  corePromise.catch(() => { corePromise = null })
  return corePromise
}

/**
 * One document: text, layout, selection, undo. Thin wrapper over the md_* functions; views use it,
 * hosts reach it as `view.engine` for anything the view does not wrap.
 */
export class MdEngine {
  /** @param {MdCore} core */
  constructor(core, { dark = false, fontSize = 16 } = {}) {
    this.core = core
    this.x = core.x
    this.e = this.x.md_engine_new(dark, fontSize)
    this.dark = dark
    this.fontSize = fontSize
  }

  free() {
    if (this.e) this.x.md_engine_free(this.e)
    this.e = 0
  }

  // ---- text and layout ----

  setText(text) { this.core.withBytes(text, (p, n) => this.x.md_set_text(this.e, p, n)) }
  setTextNoLayout(text) { this.core.withBytes(text, (p, n) => this.x.md_set_text_no_layout(this.e, p, n)) }

  get text() {
    const c = this.core
    const p = this.x.md_source(this.e, c.out)
    return c.str(p, c.u32(c.out))
  }

  get revision() { return Number(this.x.md_revision(this.e)) }
  layout(width) { return this.x.md_layout(this.e, width) }
  get docHeight() { return this.x.md_doc_height(this.e) }
  get background() { return this.x.md_background(this.e) >>> 0 }
  get contentX() { return this.x.md_content_x(this.e) }

  setTheme(dark, fontSize) {
    this.dark = dark
    this.fontSize = fontSize
    this.x.md_set_theme(this.e, dark, fontSize)
  }

  setEditable(editable, revealMarkers = editable) { this.x.md_set_editable(this.e, editable, revealMarkers) }
  /** Margins in points; negative = automatic. maxWidth 0 = no limit. */
  setPage(top, left, bottom, right, maxWidth = 0) { this.x.md_set_page(this.e, top, left, bottom, right, maxWidth) }
  setThemeColor(key, rgba) { this.x.md_theme_set_color(this.e, key, rgba >>> 0) }
  setThemeValue(key, value) { this.x.md_theme_set_value(this.e, key, value) }
  setThemeFamily(key, families) { this.core.withBytes(families ?? '', (p, n) => this.x.md_theme_set_family(this.e, key, p, n)) }
  resetTheme() { this.x.md_theme_reset(this.e) }
  setCjkSpacing(on) { this.x.md_set_cjk_spacing(this.e, on) }
  /** While editing, a link's (address "title") is drawn as one link icon the caret steps over (off by default). */
  setCollapseLinkUrls(on) { this.x.md_set_collapse_link_urls(this.e, on) }
  /** `||answer||` and `> [!hide]` callouts hide their content behind a small eye until clicked (off by default; parses again). */
  setHide(on) { this.x.md_set_hide(this.e, on) }
  /** Shows (true) or hides (false) all hidden content, forgetting the eyes clicked. */
  setHideAll(shown) { this.x.md_set_hide_all(this.e, shown) }
  /** While editing, formulas with more than `len` characters of TeX stay drawn with the caret at them (off by default). */
  setCollapseLongMath(on, len = 40) { this.x.md_set_collapse_long_math(this.e, on, Math.max(0, len)) }
  /** MdMath at out (wasm32: 4 u32, bool, 4 f32, pointer, size_t). */
  _math(ok) {
    if (!ok) return null
    const c = this.core, o = c.out
    return {
      start: c.u32(o), length: c.u32(o + 4), texStart: c.u32(o + 8), texLength: c.u32(o + 12), block: c.u8[o + 16] !== 0,
      rect: { x: c.f32(o + 20), y: c.f32(o + 24), w: c.f32(o + 28), h: c.f32(o + 32) }, tex: c.str(c.u32(o + 36), c.u32(o + 40)),
    }
  }
  /** The collapsed long formula drawn at document point (x, y), or null. */
  mathAt(x, y) { return this._math(this.x.md_math_at(this.e, x, y, this.core.out)) }
  /** The collapsed long formula the selection covers exactly (←/→ arriving at it selects it; Return then does nothing), or null. */
  selectedMath() { return this._math(this.x.md_selected_math(this.e, this.core.out)) }
  /** Replaces the TeX of the formula at UTF-16 offset `at` (one undo step; a block's lines keep their `> ` / indent). */
  replaceMath(at, tex) { return this.core.withBytes(tex, (p, n) => !!this.x.md_replace_math(this.e, at, p, n)) }
  setDefaultRtl(rtl) { this.x.md_set_default_rtl(this.e, rtl) }
  /** DIALECT.OBSIDIAN (default) or DIALECT.JOPLIN; parses again — set before setText. */
  setDialect(dialect) { this.x.md_set_dialect(this.e, dialect) }
  /** Offer links alone on their line and <video> / <audio> to the host (custom blocks of language ATTACHMENT). */
  setAttachments(on) { this.x.md_set_attachments(this.e, on) }
  /** Source mode: the Markdown as written, coloured, line after line (selection and history stay). */
  setSourceMode(on) { this.x.md_set_source_mode(this.e, on) }
  /** Source mode options: monospaced font (else the body font), the caret line's background. */
  setSourceOptions(mono, currentLine) { this.x.md_set_source_options(this.e, mono, currentLine) }
  /** Full-width brackets and quotes pair as you type (default on; with a selection they always wrap). */
  setAutoPairWide(on) { this.x.md_set_auto_pair_wide(this.e, on) }
  /** The properties panel's title (default "Properties"). */
  setPropertiesLabel(label) { this.core.withBytes(label, (p, n) => this.x.md_properties_set_label(this.e, p, n)) }
  setWikiImages(on) { this.x.md_set_wiki_images(this.e, on) }
  setFoldArrows(on) { this.x.md_set_fold_arrows(this.e, on) }
  setMaxLines(n) { this.x.md_set_max_lines(this.e, n) }
  setTableCards(mode) { this.x.md_set_table_cards(this.e, mode) }
  setAutoPair(on) { this.x.md_set_auto_pair(this.e, on) }
  purgeCaches() { this.x.md_purge_caches(this.e) }

  /**
   * Draw commands for document rows y0..y1. The returned object reads module memory directly and
   * is valid until the next call that changes the engine.
   */
  paint(y0, y1) {
    const c = this.core
    const o = c.out
    this.x.md_paint(this.e, y0, y1, o)
    return {
      cmds: c.u32(o), count: c.u32(o + 4),
      glyphIds: c.u32(o + 8), glyphPos: c.u32(o + 12), glyphCount: c.u32(o + 16),
      pathOps: c.u32(o + 20), pathCount: c.u32(o + 24),
    }
  }

  /** Glyph outline in ems (y down) as path ops, or null. */
  glyphOutline(font, glyph) {
    const c = this.core
    if (!this.x.md_glyph_outline(this.e, font, glyph, c.out, c.out + 4)) return null
    return { ptr: c.u32(c.out), count: c.u32(c.out + 4) }
  }

  // ---- selection and editing ----

  get selection() {
    const c = this.core
    this.x.md_selected_range(this.e, c.out, c.out + 4)
    return { start: c.u32(c.out), length: c.u32(c.out + 4) }
  }

  select(start, length = 0) { this.x.md_set_selected_range(this.e, start, length) }

  get markedRange() {
    const c = this.core
    return this.x.md_marked_range(this.e, c.out, c.out + 4) ? { start: c.u32(c.out), length: c.u32(c.out + 4) } : null
  }

  /** Types text, replacing the selection (or the given UTF-16 range). */
  insertText(text, replStart = -1, replLength = 0) {
    this.core.withBytes(text, (p, n) => this.x.md_insert_text(this.e, p, n, BigInt(replStart), BigInt(replLength)))
  }

  /** Input method composition: the text being composed and the selection inside it. */
  setMarkedText(text, selStart, selLength, replStart = -1, replLength = 0) {
    this.core.withBytes(text, (p, n) => this.x.md_set_marked_text(this.e, p, n, selStart, selLength, BigInt(replStart), BigInt(replLength)))
  }

  unmarkText() { this.x.md_unmark_text(this.e) }
  command(cmd) { this.x.md_command(this.e, cmd) }
  /** phase 0 = down, 1 = drag. */
  mouse(phase, x, y, clicks, shift) { this.x.md_mouse(this.e, phase, x, y, clicks, shift) }
  /** Keeps what is revealed as it is while the button is down (true before mouse(0, …), false at the release; draw again after). */
  holdReveal(on) { this.x.md_hold_reveal(this.e, on) }
  undo() { return !!this.x.md_undo(this.e) }
  redo() { return !!this.x.md_redo(this.e) }
  get canUndo() { return !!this.x.md_can_undo(this.e) }
  get canRedo() { return !!this.x.md_can_redo(this.e) }
  /** Replaces a UTF-16 range as one undo step (host edits). */
  replaceRange(start, length, text) { this.core.withBytes(text, (p, n) => this.x.md_replace_range(this.e, start, length, p, n)) }

  /** Selected Markdown source. */
  get selectedText() {
    const c = this.core
    const p = this.x.md_selected_text(this.e, c.out)
    return c.str(p, c.u32(c.out))
  }

  /** The selection as it shows (hidden markers left out) — what "find the selection" should look for. */
  get selectedShownText() {
    const c = this.core
    const p = this.x.md_selected_shown_text(this.e, c.out)
    return c.str(p, c.u32(c.out))
  }

  /** Selection inside an embedded note / HTML block (copyable text there). */
  get asideSelection() {
    const c = this.core
    return this.x.md_aside_selection(this.e, c.out) ? rect(c, c.out) : null
  }

  get asideActive() { return !!this.x.md_aside_active(this.e) }
  get caretInCode() { return !!this.x.md_caret_in_code(this.e) }

  get caretRect() {
    const c = this.core
    return this.x.md_caret_rect(this.e, c.out) ? rect(c, c.out) : null
  }

  firstRect(start, length) {
    const c = this.core
    return this.x.md_first_rect(this.e, start, length, c.out) ? rect(c, c.out) : null
  }

  rangeRects(start, length, cap = 64) {
    const c = this.core
    const buf = this.x.md_alloc(cap * 16)
    try {
      const n = this.x.md_range_rects(this.e, start, length, buf, cap)
      const out = []
      for (let i = 0; i < Math.min(n, cap); i++) out.push(rect(c, buf + i * 16))
      return out
    } finally {
      this.x.md_dealloc(buf, cap * 16)
    }
  }

  indexAt(x, y) { return this.x.md_index_at(this.e, x, y) }
  yOf(pos) { return this.x.md_y_of(this.e, pos) }

  // ---- links, tags, footnotes, hover ----

  /** The link drawn at a document point: { kind: LINK.URL | LINK.WIKI, target, start, length } or null. */
  linkAt(x, y) {
    const c = this.core
    const o = c.out
    if (!this.x.md_link_at(this.e, x, y, o, o + 4, o + 8, o + 12, o + 16)) return null
    return { kind: c.u32(o), target: c.str(c.u32(o + 4), c.u32(o + 8)), start: c.u32(o + 12), length: c.u32(o + 16) }
  }

  tagAt(x, y) {
    const c = this.core
    return this.x.md_tag_at(this.e, x, y, c.out, c.out + 4) ? c.outStr(0) : null
  }

  /** Footnote at a point: { jump (UTF-16 position to scroll to), text } or null. */
  footnoteAt(x, y) {
    const c = this.core
    const o = c.out
    if (!this.x.md_footnote_at(this.e, x, y, o, o + 4, o + 8)) return null
    return { jump: c.u32(o), text: c.str(c.u32(o + 4), c.u32(o + 8)) }
  }

  /** Pointer position for hover effects (fold arrows); negative = left. True when it should be drawn again. */
  setHover(x, y) { return !!this.x.md_set_hover(this.e, x, y) }

  /** Scrolls a wide table / formula under (x, y) sideways by dx; true when it took it. */
  scrollTable(x, y, dx) { return !!this.x.md_scroll_table(this.e, x, y, dx) }

  // ---- images ----

  /** Next image source the host should load: { id, url } or null. */
  nextImageRequest() {
    const c = this.core
    const r = this.x.md_image_next_request(this.e, c.out, c.out + 4)
    return r ? { id: r - 1, url: c.outStr(0) } : null
  }

  imageUrl(id) {
    const c = this.core
    return this.x.md_image_url(this.e, id, c.out, c.out + 4) ? c.outStr(0) : null
  }

  /** Natural size in pixels; 0 x 0 = cannot be loaded. */
  setImageSize(id, width, height) { this.x.md_image_set_size(this.e, id, width, height) }
  resetImages() { this.x.md_image_reset(this.e) }
  reloadImage(url) {
    const r = this.core.withBytes(url, (p, n) => this.x.md_image_reload(this.e, p, n))
    return r ? r - 1 : null
  }

  imageAt(x, y) {
    const c = this.core
    const r = this.x.md_image_at(this.e, x, y, c.out)
    return r ? { id: r - 1, rect: rect(c, c.out) } : null
  }

  // ---- [[wiki]] links and ![[embeds]] ----

  nextWikiRequest() {
    const c = this.core
    const r = this.x.md_wiki_next_request(this.e, c.out, c.out + 4)
    return r ? { id: r - 1, target: c.outStr(0) } : null
  }

  setWiki(id, exists, display = '', tooltip = '') {
    const c = this.core
    const d = enc.encode(display)
    const t = enc.encode(tooltip)
    c.withBytes(d, (dp, dn) => c.withBytes(t, (tp, tn) => this.x.md_wiki_set(this.e, id, exists, dp, dn, tp, tn)))
  }

  wikiTooltip(target) {
    const c = this.core
    return c.withBytes(target, (p, n) => (this.x.md_wiki_tooltip(this.e, p, n, c.out, c.out + 4) ? c.outStr(0) : null))
  }

  resetWiki() { this.x.md_wiki_reset(this.e) }
  setEmbeds(on) { this.x.md_set_embeds(this.e, on) }

  nextEmbedRequest() {
    const c = this.core
    const r = this.x.md_embed_next_request(this.e, c.out, c.out + 4)
    return r ? { id: r - 1, target: c.outStr(0) } : null
  }

  setEmbed(id, found, markdown = '') { this.core.withBytes(markdown, (p, n) => this.x.md_embed_set(this.e, id, found, p, n)) }
  resetEmbeds() { this.x.md_embed_reset(this.e) }

  // ---- outline, folding, find ----

  /** Headings: [{ level, text, start }]. */
  get outline() {
    const c = this.core
    const n = this.x.md_outline(this.e)
    const out = []
    const o = c.out
    for (let i = 0; i < n; i++) {
      if (this.x.md_outline_item(this.e, i, o, o + 4, o + 8, o + 12)) {
        out.push({ level: c.u32(o), text: c.str(c.u32(o + 4), c.u32(o + 8)), start: c.u32(o + 12) })
      }
    }
    return out
  }

  findHeading(text) {
    const c = this.core
    return c.withBytes(text, (p, n) => (this.x.md_find_heading(this.e, p, n, c.out) ? c.u32(c.out) : null))
  }

  get foldRevision() { return Number(this.x.md_fold_revision(this.e)) }

  get folds() {
    const cap = 256
    const buf = this.x.md_alloc(cap * 4)
    try {
      const n = Math.min(this.x.md_folds(this.e, buf, cap), cap)
      const out = []
      for (let i = 0; i < n; i++) out.push(this.core.u32(buf + i * 4))
      return out
    } finally {
      this.x.md_dealloc(buf, cap * 4)
    }
  }

  setFolds(positions) {
    const n = positions.length
    const buf = n ? this.x.md_alloc(n * 4) : 0
    for (let i = 0; i < n; i++) this.core.dv.setUint32(buf + i * 4, positions[i], true)
    this.x.md_set_folds(this.e, buf, n)
    if (n) this.x.md_dealloc(buf, n * 4)
  }

  foldAll(fold) { this.x.md_fold_all(this.e, fold) }
  foldAtCaret(fold) { return !!this.x.md_fold_at_caret(this.e, fold) }
  unfoldAt(pos) { return !!this.x.md_unfold_at(this.e, pos) }

  /** Finds in the shown text (or the source); returns the number of matches. */
  find(query, caseSensitive = false, inSource = false) {
    return this.core.withBytes(query, (p, n) => this.x.md_find_in(this.e, p, n, caseSensitive, inSource))
  }

  findNext(backwards = false) { return !!this.x.md_find_next(this.e, backwards) }

  get findStatus() {
    const c = this.core
    this.x.md_find_status(this.e, c.out, c.out + 4)
    return { count: c.u32(c.out), current: c.i32(c.out + 4) }
  }

  replaceFound(text, all = false) { return this.core.withBytes(text, (p, n) => this.x.md_replace(this.e, p, n, all)) }
  endFind() { this.x.md_find_clear(this.e) }

  // ---- custom blocks (```anim … drawn by the host) ----

  customRegister(lang) { this.core.withBytes(lang, (p, n) => this.x.md_custom_register(this.e, p, n)) }
  customClear() { this.x.md_custom_clear(this.e) }

  /** Next block to measure: { id, lang, source, width } or null. */
  nextCustomRequest() {
    const c = this.core
    const o = c.out
    if (!this.x.md_custom_next_request(this.e, o, o + 4, o + 8, o + 12, o + 16, o + 20)) return null
    return { id: c.u32(o), lang: c.str(c.u32(o + 4), c.u32(o + 8)), source: c.str(c.u32(o + 12), c.u32(o + 16)), width: c.f32(o + 20) }
  }

  customInfo(id) {
    const c = this.core
    const o = c.out
    if (!this.x.md_custom_info(this.e, id, o, o + 4, o + 8, o + 12)) return null
    return { lang: c.str(c.u32(o), c.u32(o + 4)), source: c.str(c.u32(o + 8), c.u32(o + 12)) }
  }

  setCustomHeight(id, height) { this.x.md_custom_set_height(this.e, id, height) }

  /** Where every custom block is: [{ id, sourceStart, x, y, w, h }]. */
  customFrames(cap = 128) {
    const c = this.core
    const size = 24
    const buf = this.x.md_alloc(cap * size)
    try {
      const n = Math.min(this.x.md_custom_frames(this.e, buf, cap), cap)
      const out = []
      for (let i = 0; i < n; i++) {
        const p = buf + i * size
        out.push({ id: c.u32(p), sourceStart: c.u32(p + 4), x: c.f32(p + 8), y: c.f32(p + 12), w: c.f32(p + 16), h: c.f32(p + 20) })
      }
      return out
    } finally {
      this.x.md_dealloc(buf, cap * size)
    }
  }

  /** Replaces a custom block's source (one undo step). */
  customReplaceSource(id, text) { return !!this.core.withBytes(text, (p, n) => this.x.md_custom_replace_source(this.e, id, p, n)) }

  // ---- tables ----

  /** Caret in a table: { row, col, rows, cols } or null. */
  get tableState() {
    const c = this.core
    const o = c.out
    return this.x.md_table_state(this.e, o, o + 4, o + 8, o + 12) ? { row: c.u32(o), col: c.u32(o + 4), rows: c.u32(o + 8), cols: c.u32(o + 12) } : null
  }

  /** TABLE.* operation at the caret; true when it changed the table. */
  tableOp(op) { return !!this.x.md_table_op(this.e, op) }

  /** Caret column's alignment (TABLE.ALIGN_*), 0 outside a table. */
  get tableAlign() { return this.x.md_table_align(this.e) }

  // ---- misc ----

  /** Plain text without markers, one block per line (screen readers). */
  get readableText() {
    const c = this.core
    const p = this.x.md_readable_text(this.e, c.out)
    return c.str(p, c.u32(c.out))
  }

  get tags() {
    const c = this.core
    this.x.md_tags(this.e, c.out, c.out + 4)
    const s = c.outStr(0)
    return s ? s.split('\n') : []
  }

  /** Draws a host colour under UTF-16 ranges: [{ start, length, color }]. */
  setHighlights(ranges) {
    const n = ranges.length
    const size = 12
    const buf = n ? this.x.md_alloc(n * size) : 0
    const dv = this.core.dv
    ranges.forEach((r, i) => {
      dv.setUint32(buf + i * size, r.start, true)
      dv.setUint32(buf + i * size + 4, r.length, true)
      dv.setUint32(buf + i * size + 8, r.color >>> 0, true)
    })
    this.x.md_set_highlights(this.e, buf, n)
    if (n) this.x.md_dealloc(buf, n * size)
  }

  stats() {
    const c = this.core
    const buf = this.x.md_alloc(96)
    try {
      this.x.md_stats(this.e, buf)
      const dv = c.dv
      return {
        initMs: dv.getFloat64(buf, true), parseMs: dv.getFloat64(buf + 8, true),
        layoutMs: dv.getFloat64(buf + 16, true), paintMs: dv.getFloat64(buf + 24, true),
        blocks: c.u32(buf + 32), parasShaped: c.u32(buf + 40), cmds: c.u32(buf + 52), glyphs: c.u32(buf + 56), fonts: c.u32(buf + 64),
      }
    } finally {
      this.x.md_dealloc(buf, 96)
    }
  }
}

function rect(c, p) {
  return { x: c.f32(p), y: c.f32(p + 4), w: c.f32(p + 8), h: c.f32(p + 12) }
}

export { CMD_SIZE, PATH_OP_SIZE }
