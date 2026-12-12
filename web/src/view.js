// MarkdownView: the editor (or read-only viewer) for web pages.
//
// The engine lays out and draws; this view puts the drawing on a canvas, scrolls it, and passes
// keys, the input method, the mouse and the clipboard to the engine. Structure:
//
//   container (the host's element)
//   └ .mde-scroller        scrolls (overflow: auto), takes focus clicks
//     ├ canvas             sticky at the top, as big as the visible part, redrawn on scroll
//     ├ .mde-spacer        makes the scroll height equal to the document height
//     ├ .mde-blocks        the host's elements for custom blocks (not yet)
//     └ textarea           invisible, at the caret: receives typing, the input method, the clipboard
//
// Markdown text is the only data: setText / text / onTextChange.

import { MdEngine, EDIT, FAMILY, LINK, DIALECT, ATTACHMENT, loadCore } from './core.js'
import { MdPainter, css } from './painter.js'
import { fontsOf } from './fonts.js'

const IS_MAC = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent)
/** Clipboard type marking Markdown copied from these views (pasted back as the source). */
export const MARKDOWN_FLAVOUR = 'text/x-markdown-engine'

const STYLE_ID = 'mde-style'
const STYLE = `
.mde-scroller{position:relative;overflow:auto;height:100%;width:100%;outline:none;cursor:text;overscroll-behavior:contain;-webkit-tap-highlight-color:transparent}
.mde-scroller.mde-readonly{cursor:default}
.mde-scroller canvas{position:sticky;top:0;left:0;display:block}
.mde-spacer{width:1px}
.mde-blocks{position:absolute;left:0;top:0;width:0;height:0}
.mde-input{position:absolute;width:1px;height:1em;padding:0;margin:0;border:0;outline:none;resize:none;overflow:hidden;opacity:0;color:transparent;background:transparent;caret-color:transparent;white-space:pre;font-size:16px;z-index:-1}
`

function injectStyle() {
  if (typeof document === 'undefined' || document.getElementById(STYLE_ID)) return
  const s = document.createElement('style')
  s.id = STYLE_ID
  s.textContent = STYLE
  document.head.appendChild(s)
}

/**
 * Makes a view in `container` (loads the engine and the fonts the first time).
 * @param {HTMLElement} container
 * @param {object} [options] see MarkdownView; also `wasm` (the .wasm to load, default dist/mdcore.wasm; the
 *   full build that also breaks Thai, Lao, Khmer and Burmese lines between words: `fullWasmUrl` from
 *   'markdown-engine-native/full') and `fonts`
 *   (MdFonts.configure options, used when the page's fonts are not configured yet)
 */
export async function createMarkdownView(container, options = {}) {
  const core = await loadCore(options.wasm)
  const fonts = fontsOf(core)
  if (!fonts.configured) {
    fonts.configured = true
    await fonts.configure(options.fonts ?? {})
  } else {
    await fonts.ready
  }
  return new MarkdownView(container, core, options)
}

export class MarkdownView {
  /**
   * @param {HTMLElement} container
   * @param {import('./core.js').MdCore} core from loadCore
   * @param {object} [o]
   * @param {boolean} [o.editable=true]
   * @param {boolean} [o.dark=false]
   * @param {number} [o.fontSize=16] body text size in CSS pixels
   * @param {string} [o.text='']
   * @param {string} [o.baseUrl] relative image addresses are resolved against it (default: the page)
   * @param {boolean} [o.drawsBackground=true] false: transparent, the container's background shows
   * @param {{top?:number,left?:number,bottom?:number,right?:number,maxWidth?:number}} [o.page] margins (negative = automatic)
   * @param {'obsidian'|'joplin'} [o.dialect='obsidian'] which Markdown: Obsidian's extras (#tags, %%comments%%,
   *   [[links]], callouts, table merges, ![a|300] sizes) or Joplin's (markdown-it with Joplin's defaults)
   * @param {string} [o.propertiesLabel] title of the properties panel (default: 属性 / Properties by the browser's language)
   * @param {'live'|'source'} [o.mode='live'] live preview, or the Markdown as written (setMode switches)
   * @param {'mono'|'body'} [o.sourceFont='mono'] source mode's font
   * @param {boolean} [o.highlightCurrentLine=true] source mode: a faint background on the caret's line
   * @param {string} [o.placeholder] shown while the document is empty
   * @param {boolean} [o.autoPairFullWidth=true] full-width brackets / quotes pair as you type (with a selection they always wrap)
   * @param {'ltr'|'rtl'} [o.direction='ltr'] the document's own direction: that of empty lines and lines without
   *   letters. Paragraphs, list items, quotes and tables read in the direction of their first letter anyway
   *   (Arabic, Hebrew, Persian, Urdu: right to left, markers and the first table column on the right)
   */
  constructor(container, core, o = {}) {
    injectStyle()
    this.core = core
    this.fonts = fontsOf(core)
    this.container = container
    this.editable = o.editable ?? true
    this.drawsBackground = o.drawsBackground ?? true
    this.baseUrl = o.baseUrl
    this.engine = new MdEngine(core, { dark: !!o.dark, fontSize: o.fontSize ?? 16 })
    this.painter = new MdPainter(this.engine)
    this.painter.image = (id) => this._images.get(id)?.img ?? null

    // ---- host hooks ----
    /** (text) → void: the user changed the text (not setText). */
    this.onTextChange = null
    /** () → void */
    this.onSelectionChange = null
    /** ({ kind: 'url' | 'wiki', target }) → boolean: true = handled. Unhandled web links open in a new tab. */
    this.onLinkClick = null
    /** (tag) → void; tags are clickable only when set. */
    this.onTagClick = null
    /** ({ id, url, rect }) → void */
    this.onImageClick = null
    /** (url) → string | URL | Blob | HTMLImageElement | ImageBitmap | null | Promise of one: where to load a picture from. */
    this.resolveImage = null
    /** (target) → { exists, display?, tooltip? } | null | Promise: what a [[target]] is. */
    this.resolveWiki = null
    /** (target) → markdown | null | Promise: the note for a ![[note]] on its own line (set before setText). */
    this.resolveEmbed = null
    /** (File) → path | null | Promise: a pasted / dropped picture was stored; the path goes into ![](path). */
    this.onPasteImage = null
    /** (KeyboardEvent) → boolean: true = the host handled the key. */
    this.keyInterceptor = null
    /** (positions) → void: the user folded / unfolded a heading. */
    this.onFoldChange = null
    /** ('show' | 'next' | 'previous' | 'useSelection') → void: Cmd/Ctrl+F, G, E. */
    this.onFind = null

    this._images = new Map() // id → { img, url }
    this._customProviders = new Map() // lang → provider
    this._customEls = new Map() // block id → element
    this._attachProviders = new Map() // attachment block id → provider | null
    this._resolveAttachment = null
    this._lastRevision = -1
    this._lastSel = ''
    this._lastFoldRevision = this.engine.foldRevision
    this._width = 0
    this._caretOn = true
    this._blink = 0
    this._frame = 0
    this._composing = false
    this._dragging = false
    this._destroyed = false

    this._buildDom()
    this._applyPage(o.page)
    if (o.dialect === 'joplin') this.engine.setDialect(DIALECT.JOPLIN)
    if (o.dialect === 'html') this.engine.setDialect(DIALECT.HTML)
    this.placeholder = o.placeholder ?? ''
    this._sourceMono = (o.sourceFont ?? 'mono') !== 'body'
    this._currentLine = o.highlightCurrentLine ?? true
    this.engine.setSourceOptions(this._sourceMono, this._currentLine)
    if (o.autoPairFullWidth === false) this.engine.setAutoPairWide(false)
    if (o.direction === 'rtl') this.engine.setDefaultRtl(true)
    this._direction = o.direction === 'rtl' ? 'rtl' : 'ltr'
    this._coverTimer = 0
    this._html = o.dialect === 'html'
    this._mode = o.mode === 'source' || this._html ? 'source' : 'live'
    if (this._mode === 'source') this.engine.setSourceMode(true)
    const zh = typeof navigator !== 'undefined' && /^zh/i.test(navigator.language || '')
    this.engine.setPropertiesLabel(o.propertiesLabel ?? (zh ? '属性' : 'Properties'))
    this.engine.setEditable(this.editable, this.editable)
    this._applyFonts()
    this._offFonts = this.fonts.onChange(() => {
      this._applyFonts()
      this._relayout(true)
    })
    if (o.text) this.setText(o.text)
    this._resizeObserver = new ResizeObserver(() => this._relayout())
    this._resizeObserver.observe(this.scroller)
    this._relayout()
  }

  // ------------------------------------------------------------------------------------------
  // Public interface
  // ------------------------------------------------------------------------------------------

  /** The Markdown source. */
  get text() {
    return this.engine.text
  }

  /** The document's own direction ('ltr' / 'rtl'): that of empty lines and lines without letters. */
  get direction() {
    return this._direction
  }

  set direction(dir) {
    this._direction = dir === 'rtl' ? 'rtl' : 'ltr'
    this.engine.setDefaultRtl(this._direction === 'rtl')
    this._relayout(true)
  }

  /** Replaces the document (not a user change: onTextChange is not called; undo starts over). */
  setText(text) {
    this._images = new Map()
    this.engine.resetImages()
    this.engine.setEmbeds(!!this.resolveEmbed)
    this.engine.setText(text ?? '')
    this.fonts.coverText(text ?? '')
    // Answers given right away (custom block heights, [[…]], notes) need another layout.
    if (this._serve() && this._width > 0) this.engine.layout(this._width)
    this._lastRevision = this.engine.revision
    this._lastSel = ''
    this.scroller.scrollTop = 0
    this._afterLayout()
    this.draw()
  }

  /** Selection in UTF-16 positions of the source. */
  get selection() {
    return this.engine.selection
  }

  select(start, length = 0, scrollIntoView = true) {
    this.engine.select(start, length)
    this._changed({ scroll: scrollIntoView })
  }

  /** Replaces a range of the source as one undo step (toolbar buttons). Selects after the new text. */
  replace(start, length, text) {
    this.engine.replaceRange(start, length, text)
    this._changed()
  }

  /** Types text at the selection, as if the user typed it (auto-pairing aside). */
  insert(text) {
    this.engine.insertText(text)
    this._changed()
  }

  get selectedText() {
    return this.engine.selectedText
  }

  focus() {
    this.input.focus({ preventScroll: true })
  }

  get hasFocus() {
    return document.activeElement === this.input
  }

  setEditable(editable) {
    this.editable = editable
    this.engine.setEditable(editable, editable)
    this.scroller.classList.toggle('mde-readonly', !editable)
    this.input.readOnly = !editable
    this._relayout(true)
  }

  /** 'live' or 'source' (an HTML note is always source). */
  get mode() {
    return this._mode
  }

  /**
   * Switches between live preview and source in place: text, history, selection stay; the caret's
   * line stays where it was on screen. Not a change (no onTextChange).
   */
  setMode(mode) {
    const want = mode === 'source' ? 'source' : 'live'
    if (want === this._mode) return
    const e = this.engine
    const top = this.scroller.scrollTop
    const before = this._caretY()
    if (this._html) return
    e.setSourceMode(want === 'source')
    this._mode = want
    this._relayout(true)
    const after = this._caretY()
    if (before != null && after != null) this.scroller.scrollTop = Math.max(0, after - (before - top))
    else this._scrollToCaret()
    this.draw()
  }

  _caretY() {
    const e = this.engine
    const s = e.selection
    const r = e.caretRect ?? e.firstRect(s.start + s.length, 0)
    return r ? r.y : null
  }

  /** Source mode's font ('mono' / 'body') and the caret line's background. */
  setSourceOptions({ font, highlightCurrentLine } = {}) {
    if (font) this._sourceMono = font !== 'body'
    if (highlightCurrentLine != null) this._currentLine = !!highlightCurrentLine
    this.engine.setSourceOptions(this._sourceMono, this._currentLine)
    this._relayout(true)
  }

  setDark(dark) {
    this.engine.setTheme(dark, this.engine.fontSize)
    this._relayout(true)
  }

  setFontSize(size) {
    this.engine.setTheme(this.engine.dark, size)
    this._relayout(true)
  }

  /** Theme colour override (THEME key, 0xRRGGBBAA). */
  setThemeColor(key, rgba) {
    this.engine.setThemeColor(key, rgba)
    this._relayout(true)
  }

  setPage(page) {
    this._applyPage(page)
    this._relayout(true)
  }

  /** Scrolls so that a source position is near the top. */
  scrollToPosition(pos) {
    this.engine.unfoldAt(pos)
    this._relayout(true)
    this.scroller.scrollTop = Math.max(0, this.engine.yOf(pos) - 16)
    this.draw()
  }

  /** Asks again about every [[target]] (notes created / renamed). */
  reloadWiki() {
    this.engine.resetWiki()
    this._relayout(true)
  }

  /** Asks again for every ![[note]]. */
  reloadEmbeds() {
    this.engine.resetEmbeds()
    this._relayout(true)
  }

  /** Loads the given picture addresses again (changed / arrived); others stay. */
  reloadImages(urls) {
    for (const u of urls) {
      const id = this.engine.reloadImage(u)
      if (id != null) this._images.delete(id)
    }
    this._relayout(true)
  }

  // Find: counts matches, selects the first after the caret, highlights all (drawn by the engine).
  find(query, caseSensitive = false, inSource = false) {
    const n = this.engine.find(query, caseSensitive, inSource)
    this._changed()
    return n
  }

  findNext(backwards = false) {
    const ok = this.engine.findNext(backwards)
    this._changed()
    return ok
  }

  get findStatus() {
    return this.engine.findStatus
  }

  replaceFound(text, all = false) {
    const n = this.engine.replaceFound(text, all)
    this._changed()
    return n
  }

  endFind() {
    this.engine.endFind()
    this._changed({ scroll: false })
  }

  undo() {
    if (this.editable && this.engine.undo()) this._changed()
  }

  redo() {
    if (this.editable && this.engine.redo()) this._changed()
  }

  /**
   * Fenced blocks of language `lang` (```anim …) are drawn by the host:
   *   provider.height(source, width) → number (CSS px), required
   *   provider.render(source, width, ctx) → HTMLElement, optional: placed over the block, scrolls with
   *     the text; ctx.replaceSource(text) rewrites the block (one undo step), ctx.editSource() puts the
   *     caret in its source.
   * Without render the block is an empty space of that height (draw nothing / something else there).
   */
  registerCustomBlock(lang, provider) {
    this._customProviders.set(lang.toLowerCase(), provider)
    this.engine.customRegister(lang)
    this._relayout(true)
  }

  /**
   * Attachments (as Joplin shows them): a link alone on its line, and <video> / <audio>, are offered
   * to this function: (target, text) where text is the link text or 'video' / 'audio'. Return null
   * for an ordinary link, or a provider — { height(width) → number | Promise, render(width, ctx) →
   * HTMLElement } — whose element (player, PDF viewer) is placed below the link (in place of a
   * <video> / <audio> element), scrolling with the text; ctx.setHeight(h) changes its height later.
   * Can return a Promise. Set it before setText.
   */
  get resolveAttachment() {
    return this._resolveAttachment
  }

  set resolveAttachment(f) {
    this._resolveAttachment = f
    this._attachProviders.clear()
    this._attachPending = new Set()
    // Elements the previous function gave go; the new one is asked (see _placeCustomBlocks).
    for (const [id, el] of this._customEls) {
      if (this.engine.customInfo(id)?.lang === ATTACHMENT) {
        el?.remove()
        this._customEls.delete(id)
      }
    }
    this.engine.setAttachments(!!f)
    this._relayout(true)
  }

  /** Asks the host about an attachment whose height the engine already has (the function changed). */
  _askAttachment(id, source, width) {
    this._attachPending ??= new Set()
    if (this._attachPending.has(id) || !this._resolveAttachment) return
    this._attachPending.add(id)
    const nl = source.indexOf('\n')
    const target = nl < 0 ? source : source.slice(0, nl)
    const text = nl < 0 ? '' : source.slice(nl + 1)
    const f = this._resolveAttachment
    const done = (p) => {
      this._attachPending.delete(id)
      if (this._destroyed || f !== this._resolveAttachment) return
      this._attachProviders.set(id, p ?? null)
      let h = 0
      try {
        h = p ? p.height(width) : 0
      } catch (err) {
        console.warn('[markdown-engine] attachment height:', err)
      }
      Promise.resolve(h).then((v) => {
        if (this._destroyed || f !== this._resolveAttachment) return
        this.engine.setCustomHeight(id, Number(v) || 0)
        this._relayout(true)
      })
    }
    try {
      const p = f(target, text)
      if (p && typeof p.then === 'function') p.then(done, () => done(null))
      else done(p)
    } catch (err) {
      console.warn('[markdown-engine] resolveAttachment:', err)
      done(null)
    }
  }

  /** Table operation at the caret (TABLE.*). */
  tableOp(op) {
    if (this.engine.tableOp(op)) this._changed()
  }

  /** Releases the engine; the view is unusable afterwards. */
  destroy() {
    if (this._destroyed) return
    this._destroyed = true
    cancelAnimationFrame(this._frame)
    clearInterval(this._blink)
    clearInterval(this._autoScroll)
    clearTimeout(this._coverTimer)
    this._resizeObserver.disconnect()
    this._offFonts()
    this._removeListeners()
    this.scroller.remove()
    this.engine.free()
  }

  // ------------------------------------------------------------------------------------------
  // DOM, layout, drawing
  // ------------------------------------------------------------------------------------------

  _buildDom() {
    const s = (this.scroller = document.createElement('div'))
    s.className = 'mde-scroller' + (this.editable ? '' : ' mde-readonly')
    this.canvas = document.createElement('canvas')
    this.ctx = this.canvas.getContext('2d')
    this.spacer = document.createElement('div')
    this.spacer.className = 'mde-spacer'
    this.blocks = document.createElement('div')
    this.blocks.className = 'mde-blocks'
    const t = (this.input = document.createElement('textarea'))
    t.className = 'mde-input'
    t.setAttribute('autocapitalize', 'off')
    t.setAttribute('autocomplete', 'off')
    t.setAttribute('autocorrect', 'off')
    t.spellcheck = false
    t.setAttribute('aria-multiline', 'true')
    t.setAttribute('aria-label', 'Markdown')
    t.readOnly = !this.editable
    s.append(this.canvas, this.spacer, this.blocks, t)
    this.container.appendChild(s)
    this._addListeners()
  }

  _applyPage(page) {
    const p = page ?? {}
    this.engine.setPage(p.top ?? -1, p.left ?? -1, p.bottom ?? -1, p.right ?? -1, p.maxWidth ?? 0)
  }

  _applyFonts() {
    this.engine.setThemeFamily(FAMILY.BODY, this.fonts.bodyFamily)
    this.engine.setThemeFamily(FAMILY.MONO, this.fonts.monoFamily)
  }

  /** Lays out at the current width (when it changed, or `force`). */
  _relayout(force = false) {
    if (this._destroyed) return
    const w = this.scroller.clientWidth
    if (w <= 0) return
    if (!force && Math.abs(w - this._width) < 0.5) {
      this._sizeCanvas()
      this.draw()
      return
    }
    this._width = w
    this.engine.layout(w)
    if (this._serve()) this.engine.layout(w)
    this._afterLayout()
    this.draw()
  }

  _afterLayout() {
    const h = this.engine.docHeight
    const viewH = this.scroller.clientHeight
    this.spacer.style.height = Math.max(0, Math.ceil(h) - viewH) + 'px'
    this._sizeCanvas()
    this._placeCustomBlocks()
  }

  /** Puts the host's custom block elements over their rectangles (new blocks get new elements). */
  _placeCustomBlocks() {
    if (!this._customProviders.size && !this._customEls.size && !this._resolveAttachment) return
    const e = this.engine
    const seen = new Set()
    for (const f of e.customFrames()) {
      seen.add(f.id)
      let el = this._customEls.get(f.id)
      if (el === undefined) {
        const info = e.customInfo(f.id)
        const attachment = info?.lang === ATTACHMENT
        // The host has not decided about this attachment yet (its answer is on the way): place
        // its element when it comes, do not remember "none".
        if (attachment && !this._attachProviders.has(f.id)) {
          this._askAttachment(f.id, info.source, f.w)
          continue
        }
        const p = attachment ? this._attachProviders.get(f.id) : info && this._customProviders.get(info.lang.toLowerCase())
        el = null
        if (p?.render) {
          const ctx = {
            replaceSource: (text) => {
              if (e.customReplaceSource(f.id, text)) this._changed({ scroll: false })
            },
            editSource: () => {
              const fr = e.customFrames().find((x) => x.id === f.id)
              if (fr) this.select(fr.sourceStart, 0)
              this.focus()
            },
            /** Changes the block's height (after drawing asynchronously). */
            setHeight: (h) => {
              if (this._destroyed) return
              e.setCustomHeight(f.id, Number(h) || 0)
              this._relayout(true)
            },
          }
          try {
            el = (attachment ? p.render(f.w, ctx) : p.render(info.source, f.w, ctx)) ?? null
          } catch (err) {
            console.warn('[markdown-engine] custom block render:', err)
          }
          if (el) {
            el.style.position = 'absolute'
            this.blocks.appendChild(el)
          }
        }
        this._customEls.set(f.id, el)
      }
      if (el) {
        el.style.left = f.x + 'px'
        el.style.top = f.y + 'px'
        el.style.width = f.w + 'px'
        el.style.height = f.h + 'px'
      }
    }
    for (const [id, el] of this._customEls) {
      if (!seen.has(id)) {
        el?.remove()
        this._customEls.delete(id)
      }
    }
  }

  _sizeCanvas() {
    const dpr = window.devicePixelRatio || 1
    const w = this.scroller.clientWidth
    const h = this.scroller.clientHeight
    const pw = Math.max(1, Math.round(w * dpr))
    const ph = Math.max(1, Math.round(h * dpr))
    if (this.canvas.width !== pw || this.canvas.height !== ph) {
      this.canvas.width = pw
      this.canvas.height = ph
      this.canvas.style.width = w + 'px'
      this.canvas.style.height = h + 'px'
      this.spacer.style.height = Math.max(0, Math.ceil(this.engine.docHeight) - h) + 'px'
    }
  }

  /** Redraws on the next frame. */
  draw() {
    if (this._frame || this._destroyed) return
    this._frame = requestAnimationFrame(() => {
      this._frame = 0
      this._drawNow()
    })
  }

  _drawNow() {
    if (this._destroyed) return
    const ctx = this.ctx
    const dpr = window.devicePixelRatio || 1
    const top = this.scroller.scrollTop
    const h = this.scroller.clientHeight
    ctx.setTransform(1, 0, 0, 1, 0, 0)
    if (this.drawsBackground) {
      ctx.fillStyle = css(this.engine.background)
      ctx.fillRect(0, 0, this.canvas.width, this.canvas.height)
    } else {
      ctx.clearRect(0, 0, this.canvas.width, this.canvas.height)
    }
    const list = this.engine.paint(top, top + h)
    this.painter.draw(ctx, list, dpr, 0, top)
    // Empty document: the host's hint where the text would start.
    if (this.placeholder && !this._hasText()) {
      const r = this.engine.caretRect ?? this.engine.firstRect(0, 0)
      if (r) {
        ctx.setTransform(dpr, 0, 0, dpr, 0, -top * dpr)
        ctx.fillStyle = this.engine.dark ? 'rgba(230,237,243,0.38)' : 'rgba(31,35,40,0.38)'
        ctx.font = `${this.engine.fontSize}px system-ui, -apple-system, "Segoe UI", sans-serif`
        ctx.textBaseline = 'middle'
        ctx.fillText(this.placeholder, r.x + 2, r.y + r.h / 2)
      }
    }
    // Caret: blinking, only with focus and no selection.
    if (this.editable && this.hasFocus && this._caretOn && this.engine.selection.length === 0 && !this.engine.asideActive) {
      const r = this.engine.caretRect
      if (r) {
        ctx.setTransform(dpr, 0, 0, dpr, 0, -top * dpr)
        ctx.fillStyle = this.engine.dark ? '#e6edf3' : '#1f2328'
        ctx.fillRect(r.x, r.y, Math.max(r.w, 1.5), r.h)
      }
    }
    this._placeInput()
  }

  _hasText() {
    const c = this.core
    this.engine.x.md_source(this.engine.e, c.out)
    return c.u32(c.out) > 0
  }

  /** Keeps the textarea at the caret (the input method's candidate window opens there). */
  _placeInput() {
    const r = this.engine.caretRect ?? this.engine.firstRect(this.engine.selection.start, 0)
    if (!r) return
    const s = this.input.style
    s.left = Math.max(0, Math.min(r.x, this.scroller.clientWidth - 2)) + 'px'
    s.top = Math.max(0, r.y) + 'px'
    s.height = Math.max(r.h, 10) + 'px'
  }

  // ------------------------------------------------------------------------------------------
  // After every change
  // ------------------------------------------------------------------------------------------

  /** Answers the engine's questions (pictures, [[links]], embedded notes). True when it answered any synchronously. */
  _serve() {
    let any = false
    const e = this.engine
    for (let r; (r = e.nextCustomRequest()); ) {
      const { id, width } = r
      const token = this._docToken()
      // A height now, or later (a Promise): then the block is laid out again when it comes.
      const answer = (h) => {
        if (h && typeof h.then === 'function') {
          h.then((v) => {
            if (this._destroyed || token !== this._docToken()) return
            e.setCustomHeight(id, Number(v) || 0)
            this._relayout(true)
          }, () => {
            e.setCustomHeight(id, 0)
            this._relayout(true)
          })
          return false
        }
        e.setCustomHeight(id, Number(h) || 0)
        return true
      }
      try {
        if (r.lang === ATTACHMENT) {
          const nl = r.source.indexOf('\n')
          const target = nl < 0 ? r.source : r.source.slice(0, nl)
          const text = nl < 0 ? '' : r.source.slice(nl + 1)
          if (this._attachProviders.has(id)) {
            const p = this._attachProviders.get(id)
            any = answer(p ? p.height(width) : 0) || any
          } else {
            const p = this._resolveAttachment ? this._resolveAttachment(target, text) : null
            if (p && typeof p.then === 'function') {
              answer(p.then((pp) => {
                this._attachProviders.set(id, pp ?? null)
                return pp ? pp.height(width) : 0
              }))
            } else {
              this._attachProviders.set(id, p ?? null)
              any = answer(p ? p.height(width) : 0) || any
            }
          }
        } else {
          const p = this._customProviders.get(r.lang.toLowerCase())
          any = answer(p ? p.height(r.source, width) : 0) || any
        }
      } catch (err) {
        console.warn('[markdown-engine] custom block height:', err)
        e.setCustomHeight(id, 0)
        any = true
      }
    }
    if (this.resolveWiki) {
      for (let r; (r = e.nextWikiRequest()); ) {
        const ans = this.resolveWiki(r.target)
        if (ans && typeof ans.then === 'function') {
          const { id } = r
          const rev = this._docToken()
          ans.then((a) => {
            if (this._destroyed || rev !== this._docToken()) return
            e.setWiki(id, !!a?.exists, a?.display ?? '', a?.tooltip ?? '')
            this._relayout(true)
          })
        } else {
          e.setWiki(r.id, !!ans?.exists, ans?.display ?? '', ans?.tooltip ?? '')
          any = true
        }
      }
    }
    for (let r; (r = e.nextEmbedRequest()); ) {
      const ans = this.resolveEmbed ? this.resolveEmbed(r.target) : null
      if (ans && typeof ans.then === 'function') {
        const { id } = r
        const rev = this._docToken()
        ans.then((md) => {
          if (this._destroyed || rev !== this._docToken()) return
          e.setEmbed(id, md != null, md ?? '')
          this._relayout(true)
        })
      } else {
        e.setEmbed(r.id, ans != null, ans ?? '')
        any = true
      }
    }
    for (let r; (r = e.nextImageRequest()); ) this._loadImage(r.id, r.url)
    return any
  }

  /** Changes when another document is set (async answers for the old one are dropped). */
  _docToken() {
    return this._images
  }

  async _loadImage(id, url) {
    const token = this._docToken()
    let img = null
    try {
      let src = this.resolveImage ? await this.resolveImage(url) : resolveUrl(url, this.baseUrl)
      if (src instanceof Blob) src = URL.createObjectURL(src)
      if (src && typeof src === 'object' && !(src instanceof URL)) {
        img = src // HTMLImageElement / ImageBitmap / canvas
        if (img instanceof HTMLImageElement && !img.complete) await img.decode()
      } else if (src) {
        img = new Image()
        img.decoding = 'async'
        img.src = String(src)
        await img.decode()
      }
    } catch {
      img = null
    }
    if (this._destroyed || token !== this._docToken()) return
    const w = img ? img.naturalWidth ?? img.width : 0
    const h = img ? img.naturalHeight ?? img.height : 0
    if (img && w > 0 && h > 0) {
      this._images.set(id, { img, url })
      this.engine.setImageSize(id, w, h)
    } else {
      this.engine.setImageSize(id, 0, 0)
    }
    this._relayout(true)
  }

  /** After an edit, a click, a command: notify the host, keep the caret in view, redraw. */
  _changed({ scroll = true } = {}) {
    const e = this.engine
    const rev = e.revision
    if (rev !== this._lastRevision) {
      this._lastRevision = rev
      if (this._serve()) e.layout(this._width)
      this._afterLayout()
      const text = e.text
      this.onTextChange?.(text)
      // Typed Arabic, Thai, Hindi…: read a font for it (a moment later, not on every key).
      clearTimeout(this._coverTimer)
      this._coverTimer = setTimeout(() => !this._destroyed && this.fonts.coverText(text), 250)
    } else {
      this._afterLayout()
    }
    const fr = e.foldRevision
    if (fr !== this._lastFoldRevision) {
      this._lastFoldRevision = fr
      this.onFoldChange?.(e.folds)
    }
    const s = e.selection
    const key = s.start + ':' + s.length
    if (key !== this._lastSel) {
      this._lastSel = key
      this.onSelectionChange?.()
    }
    if (scroll) this._scrollToCaret()
    this._caretOn = true
    this._restartBlink()
    this.draw()
  }

  _scrollToCaret() {
    const e = this.engine
    const s = e.selection
    const r = e.caretRect ?? e.firstRect(s.start + s.length, 0)
    if (!r) return
    const top = this.scroller.scrollTop
    const h = this.scroller.clientHeight
    const margin = 24
    if (r.y < top + margin) this.scroller.scrollTop = Math.max(0, r.y - margin)
    else if (r.y + r.h > top + h - margin) this.scroller.scrollTop = r.y + r.h - h + margin
  }

  _restartBlink() {
    clearInterval(this._blink)
    this._blink = 0
    if (!this.editable || !this.hasFocus) return
    this._blink = setInterval(() => {
      this._caretOn = !this._caretOn
      this.draw()
    }, 530)
  }

  // ------------------------------------------------------------------------------------------
  // Events
  // ------------------------------------------------------------------------------------------

  _addListeners() {
    const s = this.scroller
    const t = this.input
    const on = (el, type, f, opts) => {
      el.addEventListener(type, f, opts)
      ;(this._listeners ??= []).push(() => el.removeEventListener(type, f, opts))
    }
    on(s, 'scroll', () => this.draw())
    on(s, 'mousedown', (ev) => this._mouseDown(ev))
    on(s, 'mousemove', (ev) => this._mouseMove(ev))
    on(s, 'mouseleave', () => {
      if (this.engine.setHover(-1, -1)) this.draw()
    })
    on(window, 'mousemove', (ev) => this._drag(ev))
    on(window, 'mouseup', () => this._mouseUp())
    on(s, 'wheel', (ev) => this._wheel(ev), { passive: false })
    on(s, 'contextmenu', (ev) => this._contextMenu(ev))
    on(t, 'focus', () => {
      this._caretOn = true
      this._restartBlink()
      this.draw()
    })
    on(t, 'blur', () => {
      clearInterval(this._blink)
      this._blink = 0
      this.draw()
    })
    on(t, 'keydown', (ev) => this._keyDown(ev))
    on(t, 'beforeinput', (ev) => this._beforeInput(ev))
    on(t, 'input', (ev) => this._input(ev))
    on(t, 'compositionstart', () => this._compositionStart())
    on(t, 'compositionupdate', (ev) => this._compositionUpdate(ev))
    on(t, 'compositionend', (ev) => this._compositionEnd(ev))
    on(t, 'copy', (ev) => this._copy(ev, false))
    on(t, 'cut', (ev) => this._copy(ev, true))
    on(t, 'paste', (ev) => this._paste(ev))
    on(s, 'dragover', (ev) => {
      if (this.editable) ev.preventDefault()
    })
    on(s, 'drop', (ev) => this._drop(ev))
    on(window, 'resize', () => this._relayout())
  }

  _removeListeners() {
    for (const off of this._listeners ?? []) off()
    this._listeners = []
  }

  /** Document point of a mouse event. */
  _point(ev) {
    const r = this.scroller.getBoundingClientRect()
    return { x: ev.clientX - r.left, y: ev.clientY - r.top + this.scroller.scrollTop }
  }

  _onScrollbar(ev) {
    const r = this.scroller.getBoundingClientRect()
    return ev.clientX - r.left >= this.scroller.clientWidth || ev.clientY - r.top >= this.scroller.clientHeight
  }

  _mod(ev) {
    return IS_MAC ? ev.metaKey : ev.ctrlKey
  }

  _mouseDown(ev) {
    if (ev.button !== 0 || this._onScrollbar(ev)) return
    ev.preventDefault()
    this.focus()
    const p = this._point(ev)
    const e = this.engine
    const clicks = ev.detail || 1
    // Typora: Cmd/Ctrl-click opens a link, a plain click edits it. Read-only: a plain click opens it.
    const opens = this._mod(ev) || (!this.editable && !ev.shiftKey)
    if (opens && clicks === 1) {
      const note = e.footnoteAt(p.x, p.y)
      if (note) {
        this.scrollToPosition(note.jump)
        return
      }
      const link = e.linkAt(p.x, p.y)
      if (link) {
        this._openLink(link)
        return
      }
      if (this.onTagClick) {
        const tag = e.tagAt(p.x, p.y)
        if (tag) {
          this.onTagClick(tag)
          return
        }
      }
      const hit = e.imageAt(p.x, p.y)
      if (hit && this.onImageClick) {
        this.onImageClick({ id: hit.id, url: e.imageUrl(hit.id), rect: hit.rect })
        return
      }
    }
    const before = e.selection
    // Markers are revealed at the release, not at the press (nothing moves while selecting).
    e.holdReveal(true)
    e.mouse(0, p.x, p.y, clicks, ev.shiftKey)
    this._dragging = true
    const after = e.selection
    this._changed({ scroll: (after.start !== before.start || after.length !== before.length) && !e.asideActive })
  }

  _drag(ev) {
    if (!this._dragging) return
    if (!(ev.buttons & 1)) {
      this._mouseUp()
      return
    }
    this._lastDrag = { clientX: ev.clientX, clientY: ev.clientY }
    this._dragTo(ev)
    // Outside the view: keep scrolling while the button is held.
    const r = this.scroller.getBoundingClientRect()
    const out = ev.clientY < r.top || ev.clientY > r.bottom
    if (out && !this._autoScroll) {
      this._autoScroll = setInterval(() => {
        const d = this._lastDrag
        const rr = this.scroller.getBoundingClientRect()
        const dy = d.clientY < rr.top ? d.clientY - rr.top : d.clientY > rr.bottom ? d.clientY - rr.bottom : 0
        if (!dy) return
        this.scroller.scrollTop += Math.max(-40, Math.min(40, dy))
        this._dragTo(d)
      }, 30)
    } else if (!out && this._autoScroll) {
      clearInterval(this._autoScroll)
      this._autoScroll = 0
    }
  }

  _dragTo(ev) {
    const p = this._point(ev)
    this.engine.mouse(1, p.x, p.y, 0, false)
    this._changed({ scroll: false })
  }

  _mouseUp() {
    if (this._dragging) {
      this.engine.holdReveal(false)
      this._changed({ scroll: false })
    }
    this._dragging = false
    clearInterval(this._autoScroll)
    this._autoScroll = 0
  }

  _mouseMove(ev) {
    if (this._dragging) return
    const p = this._point(ev)
    const e = this.engine
    if (e.setHover(p.x, p.y)) this.draw()
    const link = e.linkAt(p.x, p.y)
    const note = link ? null : e.footnoteAt(p.x, p.y)
    const tag = link || note || !this.onTagClick ? null : e.tagAt(p.x, p.y)
    const clickable = (link || note || tag) && (this._mod(ev) || !this.editable)
    this.scroller.style.cursor = clickable ? 'pointer' : ''
    const tip = (link && link.kind === LINK.WIKI ? e.wikiTooltip(link.target) : null) ?? (note?.text || null)
    if ((this.scroller.title || null) !== tip) this.scroller.title = tip ?? ''
  }

  _openLink(link) {
    const l = { kind: link.kind === LINK.WIKI ? 'wiki' : 'url', target: link.target }
    if (this.onLinkClick?.(l)) return
    // A heading of this document ([x](#标题)): scroll to it.
    if (l.kind === 'url' && l.target.startsWith('#')) {
      const pos = this.engine.findHeading(l.target.slice(1))
      if (pos != null) this.scrollToPosition(pos)
      return
    }
    if (l.kind === 'url' && /^(https?:|mailto:)/i.test(l.target)) window.open(l.target, '_blank', 'noopener')
    // A bare domain (Joplin's linkify): pan.baidu.com/s/1
    else if (l.kind === 'url' && /^[a-z0-9-]+(\.[a-z0-9-]+)+([/?#:]|$)/i.test(l.target)) window.open('http://' + l.target, '_blank', 'noopener')
  }

  _wheel(ev) {
    // Sideways movement over a table / formula wider than the column scrolls it.
    if (Math.abs(ev.deltaX) > Math.abs(ev.deltaY) || (ev.shiftKey && ev.deltaY)) {
      const p = this._point(ev)
      const dx = ev.deltaX || ev.deltaY
      if (this.engine.scrollTable(p.x, p.y, dx)) {
        ev.preventDefault()
        this.draw()
      }
    }
  }

  _contextMenu(ev) {
    // Right-click outside the selection moves the caret there (the browser's menu still opens:
    // copy / paste work through the textarea).
    const p = this._point(ev)
    const e = this.engine
    const i = e.indexAt(p.x, p.y)
    const s = e.selection
    if (!(s.length > 0 && i >= s.start && i <= s.start + s.length)) {
      e.mouse(0, p.x, p.y, 1, false)
      this._changed({ scroll: false })
    }
    this.focus()
    // Put the textarea under the pointer so the browser's menu is about it.
    this.input.style.left = p.x - 2 + 'px'
    this.input.style.top = p.y - 2 + 'px'
  }

  // ---- keyboard ----

  _keyDown(ev) {
    if (this.keyInterceptor?.(ev)) {
      ev.preventDefault()
      return
    }
    if (ev.isComposing || ev.keyCode === 229) return
    const e = this.engine
    const mod = this._mod(ev)
    const k = ev.key
    const shift = ev.shiftKey
    const X = shift ? EDIT.EXTEND : 0
    let cmd = 0
    const ed = this.editable

    if (mod && !ev.altKey) {
      switch (k.toLowerCase()) {
        case 'z':
          if (ed) shift ? this.redo() : this.undo()
          ev.preventDefault()
          return
        case 'y':
          if (!IS_MAC && ed) {
            this.redo()
            ev.preventDefault()
          }
          return
        case 'a':
          e.command(EDIT.SELECT_ALL)
          this._changed({ scroll: false })
          ev.preventDefault()
          return
        case 'b':
        case 'i':
          if (ed && !shift) {
            this._wrapSelection(k.toLowerCase() === 'b' ? '**' : '*')
            ev.preventDefault()
          }
          return
        case 'f':
        case 'g':
        case 'e':
          if (this.onFind) {
            this.onFind(k.toLowerCase() === 'f' ? 'show' : k.toLowerCase() === 'e' ? 'useSelection' : shift ? 'previous' : 'next')
            ev.preventDefault()
          }
          return
        case 'c':
        case 'x':
        case 'v':
          return // copy / cut / paste events
      }
    }
    if (mod && ev.altKey && (k === '[' || k === ']' || ev.code === 'BracketLeft' || ev.code === 'BracketRight')) {
      if (e.foldAtCaret(k === '[' || ev.code === 'BracketLeft')) this._changed()
      ev.preventDefault()
      return
    }
    const word = IS_MAC ? ev.altKey : ev.ctrlKey
    switch (k) {
      case 'ArrowLeft':
        cmd = (IS_MAC && ev.metaKey ? EDIT.LINE_LEFT : word ? EDIT.WORD_LEFT : EDIT.LEFT) | X
        break
      case 'ArrowRight':
        cmd = (IS_MAC && ev.metaKey ? EDIT.LINE_RIGHT : word ? EDIT.WORD_RIGHT : EDIT.RIGHT) | X
        break
      case 'ArrowUp':
        cmd = (IS_MAC && ev.metaKey ? EDIT.DOC_START : EDIT.UP) | X
        break
      case 'ArrowDown':
        cmd = (IS_MAC && ev.metaKey ? EDIT.DOC_END : EDIT.DOWN) | X
        break
      case 'Home':
        cmd = (ev.ctrlKey || ev.metaKey ? EDIT.DOC_START : EDIT.LINE_START) | X
        break
      case 'End':
        cmd = (ev.ctrlKey || ev.metaKey ? EDIT.DOC_END : EDIT.LINE_END) | X
        break
      case 'PageUp':
      case 'PageDown': {
        const h = this.scroller.clientHeight * 0.9
        this.scroller.scrollTop += k === 'PageUp' ? -h : h
        ev.preventDefault()
        return
      }
      case 'Backspace':
        if (!ed) break
        cmd = IS_MAC && ev.metaKey ? EDIT.DELETE_TO_LINE_START : word ? EDIT.DELETE_WORD_BACK : EDIT.DELETE_BACK
        break
      case 'Delete':
        if (ed) cmd = EDIT.DELETE_FORWARD
        break
      case 'Enter':
        if (ed && !mod) cmd = shift ? EDIT.SOFT_NEWLINE : EDIT.NEWLINE
        break
      case 'Tab':
        if (ed && !mod && !ev.altKey) cmd = shift ? EDIT.BACKTAB : EDIT.TAB
        break
      case 'Escape':
        if (e.findStatus.count) {
          this.endFind()
          ev.preventDefault()
        }
        return
    }
    if (IS_MAC && ev.ctrlKey && !ev.metaKey && !ev.altKey) {
      // The usual Emacs-style keys of macOS text fields.
      const emacs = { a: EDIT.LINE_START | X, e: EDIT.LINE_END | X, b: EDIT.LEFT | X, f: EDIT.RIGHT | X, p: EDIT.UP | X, n: EDIT.DOWN | X, h: ed ? EDIT.DELETE_BACK : 0, d: ed ? EDIT.DELETE_FORWARD : 0 }
      cmd = emacs[k.toLowerCase()] ?? cmd
    }
    if (cmd) {
      ev.preventDefault()
      e.command(cmd)
      this._changed()
    }
  }

  /** ⌘B / ⌘I: the selection between `mark`s (still selected), or a pair with the caret inside. */
  _wrapSelection(mark) {
    const e = this.engine
    const s = e.selection
    const inner = s.length ? e.selectedText : ''
    e.replaceRange(s.start, s.length, mark + inner + mark)
    e.select(s.start + mark.length, inner.length)
    this._changed()
  }

  // ---- typing and the input method ----

  _beforeInput(ev) {
    if (!this.editable) {
      ev.preventDefault()
      return
    }
    // Soft keyboards (and some browsers) send deletions and line breaks only as input events.
    const map = {
      deleteContentBackward: EDIT.DELETE_BACK,
      deleteContentForward: EDIT.DELETE_FORWARD,
      deleteWordBackward: EDIT.DELETE_WORD_BACK,
      deleteSoftLineBackward: EDIT.DELETE_TO_LINE_START,
      deleteHardLineBackward: EDIT.DELETE_TO_LINE_START,
      insertParagraph: EDIT.NEWLINE,
      insertLineBreak: EDIT.SOFT_NEWLINE,
    }
    const cmd = map[ev.inputType]
    if (cmd && !this._composing) {
      ev.preventDefault()
      this.engine.command(cmd)
      this._changed()
      return
    }
    if (ev.inputType === 'historyUndo' || ev.inputType === 'historyRedo') {
      ev.preventDefault()
      ev.inputType === 'historyUndo' ? this.undo() : this.redo()
    }
  }

  _input(ev) {
    if (this._composing || ev.isComposing) return
    const v = this.input.value
    this.input.value = ''
    if (!v || !this.editable) return
    this.engine.insertText(v)
    this._changed()
  }

  _compositionStart() {
    this._composing = true
  }

  _compositionUpdate(ev) {
    if (!this.editable) return
    const d = ev.data ?? ''
    this.engine.setMarkedText(d, d.length, 0)
    this._changed()
  }

  _compositionEnd(ev) {
    this._composing = false
    this.input.value = ''
    if (!this.editable) return
    const d = ev.data ?? ''
    if (d) this.engine.insertText(d)
    else this.engine.unmarkText()
    this._changed()
  }

  // ---- clipboard and dropping ----

  _copy(ev, cut) {
    const e = this.engine
    const md = e.selection.length ? e.selectedText : e.asideSelection ? e.selectedText : ''
    if (!md) return
    ev.preventDefault()
    const d = ev.clipboardData
    d.setData('text/plain', md)
    d.setData(MARKDOWN_FLAVOUR, md)
    try {
      d.setData('text/html', this.core.toHtml(md))
    } catch {
      // HTML is a courtesy for other apps.
    }
    if (cut && this.editable && e.selection.length) {
      e.insertText('')
      this._changed()
    }
  }

  _paste(ev) {
    ev.preventDefault()
    if (!this.editable) return
    this._pasteFrom(ev.clipboardData, ev.shiftKey)
  }

  /** Pastes from a DataTransfer: own Markdown as is; pictures to the host; other apps' HTML as Markdown. */
  async _pasteFrom(d, plain = false) {
    const e = this.engine
    const own = d.getData(MARKDOWN_FLAVOUR)
    if (own) {
      e.insertText(own)
      this._changed()
      return
    }
    const files = [...(d.files ?? [])].filter((f) => f.type.startsWith('image/'))
    if (files.length && this.onPasteImage) {
      const parts = []
      for (const f of files) {
        const path = await this.onPasteImage(f)
        if (path) parts.push(`![](${/[\s()]/.test(path) ? `<${path}>` : path})`)
      }
      if (parts.length) {
        e.insertText(parts.join('\n'))
        this._changed()
      }
      return
    }
    const text = d.getData('text/plain')
    const html = d.getData('text/html')
    let md = text
    if (!plain && html && !e.caretInCode) md = this.core.htmlToMarkdown(html) ?? text
    if (md) {
      e.insertText(md)
      this._changed()
    }
  }

  _drop(ev) {
    if (!this.editable) return
    ev.preventDefault()
    const p = this._point(ev)
    this.engine.select(this.engine.indexAt(p.x, p.y), 0)
    this.focus()
    this._pasteFrom(ev.dataTransfer)
  }
}

/** A picture address as written → URL to load (relative to baseUrl / the page). */
export function resolveUrl(url, base) {
  try {
    return new URL(url, base ?? (typeof location !== 'undefined' ? location.href : undefined)).href
  } catch {
    return null
  }
}
