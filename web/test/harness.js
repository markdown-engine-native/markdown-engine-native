// In-page side of the web tests (web/test/run.mjs drives it through the Chrome DevTools protocol).
// The driver sends real key / input method events to the focused textarea; this file sets up views
// and reports what the engine has.

import { loadCore, fontsOf, MarkdownView, MdEngine, FAMILY, toSfnt } from '../src/index.js'

const params = new URLSearchParams(location.search)
let core
let view
let original = ''

/** Splits marked text (‸ caret, ⟦…⟧ selection) into text + selection. */
function split(s) {
  let text = ''
  let caret = null
  let a = null
  let f = null
  for (const ch of s) {
    if (ch === '‸') caret = text.length
    else if (ch === '⟦') a = text.length
    else if (ch === '⟧') f = text.length
    else text += ch
  }
  if (caret != null) return { text, start: caret, length: 0 }
  if (a != null && f != null) return { text, start: Math.min(a, f), length: Math.abs(f - a) }
  return { text, start: text.length, length: 0 }
}

function marked(text, start, len) {
  const lo = Math.min(start, text.length)
  const hi = Math.min(start + len, text.length)
  return len === 0 ? text.slice(0, lo) + '‸' + text.slice(lo) : text.slice(0, lo) + '⟦' + text.slice(lo, hi) + '⟧' + text.slice(hi)
}

const T = {
  async init(fontsConfig, wasm) {
    core = await loadCore(wasm === 'full' ? (await import('../src/full.js')).fullWasmUrl : undefined)
    const fonts = fontsOf(core)
    fonts.configured = true
    await fonts.configure(fontsConfig ?? { local: 'granted', bundled: false })
    return { body: fonts.bodyFamily, mono: fonts.monoFamily, local: fonts.localState }
  },

  /** A fresh 700 × 600 editor with 15 px text, as the other platforms' scenario runners use. */
  setupCase(c) {
    view?.destroy()
    const box = document.getElementById('box')
    // `cards=320`: 320 wide, wide tables as cards (as mdcore::testkit has it).
    box.style.width = `${c.options.cards ?? 700}px`
    box.style.height = '600px'
    view = new MarkdownView(box, core, { fontSize: 15 })
    const e = view.engine
    e.setTableCards(c.options.cards ? 1 : 0)
    e.setEditable(true, c.options.reveal !== 'off')
    e.setAutoPair(c.options.auto_pair !== 'off')
    e.setCjkSpacing(c.options.cjk === 'on')
    e.setCollapseLinkUrls(c.options.link_urls === 'collapse')
    if (c.options.long_math) e.setCollapseLongMath(true, Number(c.options.long_math))
    e.setHide(c.options.hide === 'on')
    view.resolveEmbed = () => null
    const img = c.options.images
    if (img) {
      const m = /^(\d+)x(\d+)$/.exec(img)
      view.resolveImage = () => {
        if (!m) return null
        const cv = document.createElement('canvas')
        cv.width = +m[1]
        cv.height = +m[2]
        return cv
      }
    }
    if (c.options.custom) {
      const [lang, h] = c.options.custom.split(':')
      view.registerCustomBlock(lang, { height: () => Number(h) || 60 })
    }
    const b = split(c.before)
    view.setText(b.text)
    if (img) {
      // Pictures load asynchronously: answer now so the layout is final before the keys.
      for (let r; (r = e.nextImageRequest()); ) {
        const m = /^(\d+)x(\d+)$/.exec(img)
        e.setImageSize(r.id, m ? +m[1] : 0, m ? +m[2] : 0)
      }
      view._relayout(true)
    }
    if (c.options.fold) {
      if (c.options.fold === 'all') e.foldAll(true)
      else {
        const h = e.outline[Number(c.options.fold) - 1]
        if (h) e.setFolds([h.start])
      }
      view._relayout(true)
    }
    original = b.text
    e.select(b.start, b.length)
    view.focus()
    const s = e.selection
    return s.start === b.start && s.length === b.length ? null : `\`before\` puts the caret where it cannot be: wanted ${marked(b.text, b.start, b.length)}, got ${marked(b.text, s.start, s.length)}`
  },

  caretOk() {
    const e = view.engine
    return !!e.caretRect || e.selection.length > 0 ? null : `no caret rectangle at ${e.selection.start}`
  },

  focused() {
    return document.activeElement === view.input
  },

  paste(text) {
    const dt = new DataTransfer()
    dt.setData('text/plain', text)
    view.input.dispatchEvent(new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true }))
  },

  tableOp(op) {
    view.tableOp(op)
  },

  fold(fold) {
    if (view.engine.foldAtCaret(fold)) view._changed()
  },

  result(after) {
    const e = view.engine
    const w = split(after)
    const s = e.selection
    const got = marked(e.text, s.start, s.length)
    const want = marked(w.text, w.start, w.length)
    const problems = []
    if (got !== want) problems.push(`result differs\n    want: ${JSON.stringify(want)}\n    got:  ${JSON.stringify(got)}`)
    let guard = 0
    while (e.canUndo && guard++ < 10000) e.undo()
    if (e.text !== original) problems.push(`undoing everything gives ${JSON.stringify(e.text)}, not the original`)
    return problems
  },

  /** A view showing `url` (a Markdown file) at width × height, for screenshots. */
  async show(url, { width = 860, height = 900, dark = false, editable = true, find, scrollTo, mode, sourceFont, dialect } = {}) {
    view?.destroy()
    const box = document.getElementById('box')
    box.style.width = width + 'px'
    box.style.height = height + 'px'
    document.body.style.background = dark ? '#0d1117' : '#fff'
    const text = await (await fetch(url)).text()
    view = new MarkdownView(box, core, { dark, editable, mode, sourceFont, dialect, baseUrl: new URL(url, location.href).href })
    view.setText(text)
    if (find) {
      const i = text.indexOf(find)
      if (i >= 0) view.select(i, 0)
      view.focus()
    }
    if (scrollTo != null) view.scroller.scrollTop = scrollTo
    await new Promise((r) => setTimeout(r, 400)) // pictures
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))
    const st = view.engine.stats()
    return { height: view.engine.docHeight, layoutMs: st.layoutMs, glyphs: st.glyphs, fonts: st.fonts }
  },

  /** Times drawing the visible part (ms per frame) with the current view. */
  timeDraw(frames = 20) {
    const t0 = performance.now()
    for (let i = 0; i < frames; i++) {
      view.scroller.scrollTop = (i * 137) % Math.max(1, view.engine.docHeight - 600)
      view._drawNow()
    }
    return (performance.now() - t0) / frames
  },

  /** Unit checks that need a browser (fonts, WOFF). Returns problems. */
  async units() {
    const problems = []
    // WOFF: a TTF wrapped in WOFF (zlib per table) must come back as the same tables.
    const ttf = new Uint8Array(await (await fetch(params.get('ttf') ?? '/target/web-test/test.ttf')).arrayBuffer())
    const woff = await makeWoff(ttf)
    const back = await toSfnt(woff)
    const names1 = core.registerFont(ttf)
    const names2 = core.registerFont(back)
    if (!names1.length || names1.join() !== names2.join()) problems.push(`WOFF round trip: ${names1} vs ${names2}`)
    // WOFF2: unpacked by the engine (wuff); a broken one is refused.
    const fonts = fontsOf(core)
    const woff2Names = await fonts.addUrl('/tests/fonts/inter-latin-400.woff2').catch((err) => problems.push('WOFF2: ' + err.message))
    if (!Array.isArray(woff2Names) || woff2Names[0] !== 'Inter') problems.push('WOFF2 families: ' + JSON.stringify(woff2Names))
    else {
      const w = new MdEngine(core, { fontSize: 16 })
      w.setThemeFamily(FAMILY.BODY, 'Inter')
      w.setText('Woff two')
      w.layout(400)
      const l = w.paint(0, 100)
      const f = core.u32(l.cmds + 8)
      const g = core.dv.getUint16(l.glyphIds, true)
      const o = l.glyphCount ? w.glyphOutline(f, g) : null
      if (!o || o.count < 2) problems.push('WOFF2 font: no outline drawn')
      w.free()
    }
    if (core.registerFont(new Uint8Array([0x77, 0x4f, 0x46, 0x32, 0, 0, 0, 0])).length) problems.push('a broken WOFF2 was registered')
    if (core.registerFont(new Uint8Array([1, 2, 3, 4])).length) problems.push('garbage registered as a font')
    // Family lists reach the engine: a document in that family uses its glyphs.
    const e = new MdEngine(core, { fontSize: 16 })
    e.setThemeFamily(FAMILY.BODY, `"${names1[0]}"`)
    e.setText('Hello')
    e.layout(400)
    if (e.stats().fonts < 1) problems.push('no font used for Hello')
    const list = e.paint(0, 100)
    const font = core.u32(list.cmds + 8)
    const gid = core.dv.getUint16(list.glyphIds, true)
    const o = list.glyphCount ? e.glyphOutline(font, gid) : null
    if (!o || o.count < 2) problems.push(`no outline for glyph ${gid} of font ${font}`)
    e.free()
    // Markdown → HTML and back.
    if (!core.toHtml('**a**').includes('<strong>a</strong>')) problems.push('toHtml')
    if (core.htmlToMarkdown('<p><b>x</b></p>')?.trim() !== '**x**') problems.push('htmlToMarkdown: ' + core.htmlToMarkdown('<p><b>x</b></p>'))
    if (core.mathCheck('x^2') !== null || core.mathCheck('\\frac{') === null) problems.push('mathCheck')
    return problems
  },

  /** Host interface checks on a real view (events synthesised in the page). Returns problems. */
  async api() {
    const problems = []
    const ok = (cond, msg) => {
      if (!cond) problems.push(msg)
    }
    const box = document.getElementById('box')
    box.style.width = '700px'
    box.style.height = '500px'
    view?.destroy()
    view = new MarkdownView(box, core, { fontSize: 16 })
    const v = view
    const e = v.engine
    const frame = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))
    const click = (x, y, o = {}) => {
      const r = v.scroller.getBoundingClientRect()
      const init = { clientX: r.left + x, clientY: r.top + y - v.scroller.scrollTop, button: 0, buttons: 1, detail: o.detail ?? 1, bubbles: true, cancelable: true, metaKey: !!o.meta, ctrlKey: !!o.ctrl, shiftKey: !!o.shift }
      v.scroller.dispatchEvent(new MouseEvent('mousedown', init))
      window.dispatchEvent(new MouseEvent('mouseup', { ...init, buttons: 0 }))
    }
    const at = (needle) => {
      const i = e.text.indexOf(needle)
      const rr = e.firstRect(i, needle.length)
      return { x: rr.x + Math.min(rr.w, 8) / 2 + 1, y: rr.y + rr.h / 2 }
    }

    // Selecting with the mouse: markers are revealed at the release, not while the button is down.
    {
      v.setText('start\n\nsee **bold** and [link](https://e.com/x) end\n')
      v.focus()
      v.select(0)
      await frame()
      const endX = () => e.firstRect(e.text.indexOf(' end'), 1).x
      const x0 = endX()
      const r = v.scroller.getBoundingClientRect()
      const ev = (p, buttons) => ({ clientX: r.left + p.x, clientY: r.top + p.y - v.scroller.scrollTop, button: 0, buttons, detail: 1, bubbles: true, cancelable: true })
      const b = at('old')
      const l = at('ink')
      v.scroller.dispatchEvent(new MouseEvent('mousedown', ev(b, 1)))
      ok(endX() === x0, 'mouse down revealed markers before the release')
      window.dispatchEvent(new MouseEvent('mousemove', ev(l, 1)))
      ok(endX() === x0, 'dragging into a link revealed markers before the release')
      const sel = e.selection
      ok(sel.start === e.text.indexOf('old') && sel.length > 5, `the drag did not select (${JSON.stringify(sel)})`)
      window.dispatchEvent(new MouseEvent('mouseup', ev(l, 0)))
      ok(endX() > x0 + 20, `the release did not reveal the link's markers (${x0} → ${endX()})`)
    }

    // setText is not a user change; typing is.
    let changes = []
    v.onTextChange = (t) => changes.push(t)
    v.setText('Hello [link](https://example.com) and [[Note A]] #tag\n\nSecond **bold** line.\n')
    ok(changes.length === 0, 'setText called onTextChange')
    v.focus()
    v.select(5)
    v.insert('!')
    ok(changes.length === 1 && changes[0].startsWith('Hello!'), 'insert did not report the change: ' + JSON.stringify(changes))
    v.undo()
    ok(v.text.startsWith('Hello ['), 'undo')
    v.redo()
    ok(v.text.startsWith('Hello!'), 'redo')
    v.replace(0, 6, 'Hi')
    ok(v.text.startsWith('Hi ['), 'replace: ' + v.text.slice(0, 10))

    // Copy: Markdown, the own flavour and HTML.
    v.select(v.text.indexOf('**bold**'), 8)
    let dt = new DataTransfer()
    v.input.dispatchEvent(new ClipboardEvent('copy', { clipboardData: dt, bubbles: true, cancelable: true }))
    ok(dt.getData('text/plain') === '**bold**', 'copy text: ' + dt.getData('text/plain'))
    ok(dt.getData('text/x-markdown-engine') === '**bold**', 'copy flavour')
    ok(dt.getData('text/html').includes('<strong>bold</strong>'), 'copy html: ' + dt.getData('text/html'))
    // Cut removes it.
    dt = new DataTransfer()
    v.input.dispatchEvent(new ClipboardEvent('cut', { clipboardData: dt, bubbles: true, cancelable: true }))
    ok(!v.text.includes('**bold**'), 'cut')
    // Paste: HTML from another app becomes Markdown; own flavour pastes as is.
    dt = new DataTransfer()
    dt.setData('text/plain', 'X')
    dt.setData('text/html', '<p><i>it</i> and <b>b</b></p>')
    v.input.dispatchEvent(new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true }))
    await frame()
    ok(v.text.includes('*it* and **b**'), 'paste html: ' + JSON.stringify(v.text))
    dt = new DataTransfer()
    dt.setData('text/plain', 'plain')
    dt.setData('text/x-markdown-engine', '~~own~~')
    v.input.dispatchEvent(new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true }))
    await frame()
    ok(v.text.includes('~~own~~'), 'paste own flavour')
    // Pasting a picture asks the host for its path.
    v.onPasteImage = async (f) => 'assets/' + f.name
    dt = new DataTransfer()
    dt.items.add(new File([new Uint8Array([137, 80, 78, 71])], 'shot.png', { type: 'image/png' }))
    v.input.dispatchEvent(new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true }))
    await new Promise((r) => setTimeout(r, 20))
    ok(v.text.includes('![](assets/shot.png)'), 'paste image: ' + JSON.stringify(v.text))

    // Links: Cmd/Ctrl-click opens (host callback), a plain click edits.
    v.setText('Hello [link](https://example.com) and [[Note A]] #tag\n')
    await frame()
    const links = []
    v.onLinkClick = (l) => (links.push(l), true)
    const IS_MAC = /Mac/.test(navigator.platform)
    click(at('link').x, at('link').y, { meta: IS_MAC, ctrl: !IS_MAC })
    ok(links.length === 1 && links[0].kind === 'url' && links[0].target === 'https://example.com', 'link click: ' + JSON.stringify(links))
    // (the plain click below puts the caret in the link and reveals its markers)
    click(at('link').x, at('link').y)
    ok(links.length === 1, 'plain click opened the link')
    v.select(0)
    await frame()
    click(at('Note A').x, at('Note A').y, { meta: IS_MAC, ctrl: !IS_MAC })
    ok(links.length === 2 && links[1].kind === 'wiki' && links[1].target === 'Note A', 'wiki click: ' + JSON.stringify(links[1]))
    const tags = []
    v.onTagClick = (t) => tags.push(t)
    v.select(0)
    await frame()
    click(at('#tag').x + 4, at('#tag').y, { meta: IS_MAC, ctrl: !IS_MAC })
    ok(tags[0] === 'tag', 'tag click: ' + JSON.stringify(tags))

    // [[…]] answers: asked once, display text used.
    const asked = []
    v.resolveWiki = (t) => (asked.push(t), t === 'Note A' ? { exists: true, display: 'Shown A', tooltip: 'tip' } : { exists: false })
    v.reloadWiki()
    ok(asked.length === 1 && asked[0] === 'Note A', 'wiki asked: ' + JSON.stringify(asked))
    ok(e.wikiTooltip('Note A') === 'tip', 'wiki tooltip')
    ok(e.find('Shown A') === 1, 'wiki display text not shown')
    e.endFind()

    // Read-only: a plain click opens; typing does nothing.
    v.setEditable(false)
    v.select(0)
    await frame()
    click(at('link').x, at('link').y)
    ok(links.length === 3, 'read-only plain click did not open the link')
    const before = v.text
    v.input.value = 'zz'
    v.input.dispatchEvent(new InputEvent('input', { inputType: 'insertText', data: 'zz', bubbles: true }))
    ok(v.text === before, 'read-only view took typing')
    v.setEditable(true)

    // Embedded notes (set before setText), pictures, custom blocks.
    const embedAsked = []
    v.resolveEmbed = (t) => (embedAsked.push(t), t === 'Inner' ? '# Inner\n\nInner text\n\nmore\n\nlines' : null)
    const svg = 'data:image/svg+xml;utf8,' + encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="120" height="60"><rect width="120" height="60" fill="red"/></svg>')
    v.resolveImage = (u) => (u === 'red.svg' ? svg : null)
    v.registerCustomBlock('anim', { height: () => 77, render: (src, w, ctx) => {
      const d = document.createElement('div')
      d.className = 'anim-test'
      d.textContent = src
      d.onclick = () => ctx.replaceSource('changed')
      return d
    } })
    v.setText('Top\n\n![[Inner]]\n\n![pic](red.svg)\n\n```anim\nframes\n```\n\nEnd\n')
    await new Promise((r) => setTimeout(r, 100))
    await frame()
    const withEmbed = e.docHeight
    ok(embedAsked.join() === 'Inner', 'embed asked: ' + JSON.stringify(embedAsked))
    const el = v.blocks.querySelector('.anim-test')
    ok(el && el.textContent === 'frames' && parseFloat(el.style.height) === 77, 'custom block element: ' + (el && el.style.cssText))
    ok(v._images.size === 1, 'picture not loaded: ' + v._images.size)
    el?.click()
    ok(v.text.includes('```anim\nchanged\n```'), 'custom block replaceSource: ' + JSON.stringify(v.text))

    // Find.
    v.resolveEmbed = () => null
    v.reloadEmbeds()
    v.setText('Top\n\n![[Inner]]\n\n![pic](red.svg)\n\n```anim\nframes\n```\n\nEnd\n')
    await new Promise((r) => setTimeout(r, 50))
    ok(e.docHeight < withEmbed - 40, `embedded note not shown (${withEmbed} vs ${e.docHeight})`)
    v.setText('one two one three one')
    ok(v.find('one') === 3, 'find count')
    v.findNext()
    ok(v.findStatus.count === 3, 'find status')
    ok(v.replaceFound('1', true) === 3 && v.text === '1 two 1 three 1', 'replace all: ' + v.text)
    v.endFind()

    // Custom block drawn asynchronously: setHeight lays out again.
    let setH = null
    v.registerCustomBlock('mermaid', { height: () => 40, render: (src, w, ctx) => {
      setH = ctx.setHeight
      const d = document.createElement('div')
      d.className = 'mermaid-test'
      return d
    } })
    v.setText('```mermaid\ngraph TD\n```\n\nafter\n')
    await frame()
    const hm0 = e.docHeight
    setH?.(240)
    await frame()
    ok(setH && e.docHeight > hm0 + 150 && parseFloat(v.blocks.querySelector('.mermaid-test')?.style.height) === 240, `setHeight: ${hm0} → ${e.docHeight}`)

    // Attachments: a link alone on its line and <video>, answered asynchronously.
    const offered = []
    v.resolveAttachment = async (target, text) => {
      offered.push(target + '|' + text)
      if (!target.endsWith('.pdf') && text !== 'video') return null
      return { height: () => 120, render: () => { const d = document.createElement('div'); d.className = 'att-test'; d.dataset.t = target; return d } }
    }
    v.setText('[报告](:/r1.pdf)\n\n<video src="v.mp4"></video>\n\n[note](:/n1)\n\ntext [x](:/r2.pdf) inline\n')
    await new Promise((r) => setTimeout(r, 50))
    await frame()
    ok(offered.join() === ':/r1.pdf|报告,v.mp4|video,:/n1|note', 'attachments offered: ' + JSON.stringify(offered))
    const atts = [...v.blocks.querySelectorAll('.att-test')].map((d) => d.dataset.t)
    ok(atts.join() === ':/r1.pdf,v.mp4', 'attachment elements: ' + JSON.stringify(atts))
    // Set again (a component re-rendering): the heights stay known, the elements must come back.
    let mime = 0
    const slow = async (target, text) => {
      await new Promise((r) => setTimeout(r, 30)) // the resource's type is still loading
      mime++
      if (!target.endsWith('.pdf') && text !== 'video') return null
      return { height: () => 120, render: () => { const d = document.createElement('div'); d.className = 'att-test'; d.dataset.t = target; d.dataset.by = 'slow'; return d } }
    }
    v.resolveAttachment = slow
    await new Promise((r) => setTimeout(r, 120))
    await frame()
    const again = [...v.blocks.querySelectorAll('.att-test')].map((d) => d.dataset.t)
    ok(again.join() === ':/r1.pdf,v.mp4', 'attachments after setting resolveAttachment again: ' + JSON.stringify(again))
    ok([...v.blocks.querySelectorAll('.att-test')].every((d) => d.dataset.by === 'slow'), 'the new function\'s elements replace the old ones')
    // Set before the text, the text opened right away (async answers on the first layout).
    v.resolveAttachment = null
    v.setText('')
    v.resolveAttachment = slow
    v.setText('[报告](:/r9.pdf)\n')
    await new Promise((r) => setTimeout(r, 120))
    await frame()
    ok(v.blocks.querySelectorAll('.att-test').length === 1, 'attachment answered asynchronously on opening')
    v.resolveAttachment = null
    // As jasper opens a note: a fresh view, the resolver set first, a note of one attachment line.
    {
      const ab = document.createElement('div')
      ab.style.cssText = 'position:absolute;left:0;top:0;width:700px;height:500px'
      box.appendChild(ab)
      const a = new MarkdownView(ab, core, { fontSize: 16, dialect: 'joplin' })
      a.resolveAttachment = slow
      a.setText('[BV1H52pYREyr.mp4](:/54a337730ee740d0a74ed172082bf235.pdf)')
      a.focus()
      await new Promise((r) => setTimeout(r, 150))
      await frame()
      const n = a.blocks.querySelectorAll('.att-test').length
      ok(n === 1, `fresh view, async attachment: ${n} elements, frames ${JSON.stringify(a.engine.customFrames())}`)
      a.destroy()
      ab.remove()
    }

    // Joplin's Markdown: #tags and %%comments%% are text; entities, page anchors, the panel label.
    {
      const jb = document.createElement('div')
      jb.style.cssText = 'position:absolute;left:0;top:0;width:700px;height:400px'
      box.appendChild(jb)
      const j = new MarkdownView(jb, core, { fontSize: 16, dialect: 'joplin', propertiesLabel: '属性' })
      j.setText('# 第一章 概述\n\ntext #chatgpt %%shown%% a&nbsp;b &lt;x&gt; pan.baidu.com/s/1\n\n' + 'x\n\n'.repeat(60) + '## end\n\n[回到开头](#%E7%AC%AC%E4%B8%80%E7%AB%A0-%E6%A6%82%E8%BF%B0)\n')
      await frame()
      ok(j.engine.find('%%shown%%') === 1, 'Joplin: %%…%% should show')
      ok(j.engine.find('<x>') === 1, 'Joplin: &lt;x&gt; shows as <x>')
      j.engine.endFind()
      ok(j.engine.findHeading('第一章-概述') === 0 && j.engine.findHeading('%E7%AC%AC%E4%B8%80%E7%AB%A0-%E6%A6%82%E8%BF%B0') === 0, 'anchors: ' + j.engine.findHeading('第一章-概述'))
      const back = j.text.indexOf('回到开头')
      j.scroller.scrollTop = 1e6
      await frame()
      const br = j.engine.firstRect(back, 2)
      const jr = j.scroller.getBoundingClientRect()
      const init = { clientX: jr.left + br.x + 4, clientY: jr.top + br.y + br.h / 2 - j.scroller.scrollTop, button: 0, buttons: 1, detail: 1, bubbles: true, cancelable: true, metaKey: IS_MAC, ctrlKey: !IS_MAC }
      j.scroller.dispatchEvent(new MouseEvent('mousedown', init))
      window.dispatchEvent(new MouseEvent('mouseup', { ...init, buttons: 0 }))
      ok(j.scroller.scrollTop < 50, 'page anchor click did not scroll to the heading: ' + j.scroller.scrollTop)
      j.destroy()
      jb.remove()
    }
    ok(core.toHtml('x #t %%c%%', 1).includes('%%c%%') && !core.toHtml('x #t %%c%%', 0).includes('%%c%%'), 'toHtml dialect')

    // Source mode: switched in place, not a change; history and selection stay; lines same height.
    {
      const sb = document.createElement('div')
      sb.style.cssText = 'position:absolute;left:0;top:0;width:700px;height:400px'
      box.appendChild(sb)
      const sv = new MarkdownView(sb, core, { fontSize: 16, placeholder: '开始写点什么…' })
      let changed = 0
      sv.onTextChange = () => changed++
      const md = '# 标题\n\n正文 **粗体** ![图](a.png)\n\n' + 'line\n'.repeat(40) + '```js\nlet x = 1\n```\n'
      sv.setText(md)
      sv.focus()
      sv.select(md.indexOf('line') + 20 * 5)
      sv.insert('Q')
      changed = 0
      await frame()
      const live = sv.engine.docHeight
      const sel = sv.selection
      sv.setMode('source')
      await frame()
      ok(sv.mode === 'source' && sv.engine.docHeight !== live, 'source mode laid out: ' + live + ' → ' + sv.engine.docHeight)
      ok(changed === 0 && sv.text.includes('Q') && sv.selection.start === sel.start, 'switching is not a change and keeps the selection')
      const cr = sv.engine.caretRect
      ok(cr && cr.y - sv.scroller.scrollTop > -1 && cr.y - sv.scroller.scrollTop < 400, 'the caret line stays in view')
      // ⌘B / Ctrl+B and ⌘I wrap the selection; without one they insert a pair.
      const IS_MAC2 = /Mac/.test(navigator.platform)
      const keyB = (k) => sv.input.dispatchEvent(new KeyboardEvent('keydown', { key: k, metaKey: IS_MAC2, ctrlKey: !IS_MAC2, bubbles: true, cancelable: true }))
      const w = md.indexOf('正文')
      sv.select(w, 2)
      keyB('b')
      ok(sv.text.includes('**正文**') && sv.selectedText === '正文', 'Cmd+B wraps: ' + sv.text.slice(0, 30))
      keyB('i')
      ok(sv.text.includes('***正文***'), 'Cmd+I wraps')
      sv.select(0)
      keyB('i')
      ok(sv.text.startsWith('**#') && sv.selection.start === 1, 'Cmd+I without a selection: a pair, caret inside')
      sv.undo(); sv.undo(); sv.undo()
      sv.setMode('live')
      ok(sv.mode === 'live' && Math.abs(sv.engine.docHeight - live) < 1, 'back to live: ' + sv.engine.docHeight + ' vs ' + live)
      ok(sv.engine.undo() && !sv.text.includes('Q'), 'history kept across modes')
      // Empty document with a placeholder: drawn without errors.
      sv.setText('')
      await frame()
      sv.destroy()
      // An HTML note: source only.
      const hv = new MarkdownView(sb, core, { fontSize: 16, dialect: 'html' })
      hv.setText('<p>**x**</p>')
      hv.setMode('live')
      ok(hv.mode === 'source' && hv.engine.outline.length === 0, 'an HTML note stays in source mode')
      hv.destroy()
      // Full-width pairing can be turned off; wrapping a selection still works.
      const pv = new MarkdownView(sb, core, { fontSize: 16, autoPairFullWidth: false })
      pv.setText('ab')
      pv.focus()
      pv.select(2)
      pv.insert('（')
      ok(pv.text === 'ab（', 'no full-width pairing when off: ' + pv.text)
      pv.select(0, 2)
      pv.insert('“')
      ok(pv.text.startsWith('“ab”'), 'a selection is still wrapped: ' + pv.text)
      pv.destroy()
      sb.remove()
    }

    // Right to left: Arabic blocks start on the right, ← moves forward in them, its font is read.
    {
      const rb = document.createElement('div')
      rb.style.cssText = 'position:absolute;left:0;top:0;width:700px;height:400px'
      box.appendChild(rb)
      const rv = new MarkdownView(rb, core, { fontSize: 16, page: { left: 0, right: 0, top: 0, bottom: 0 } })
      const md = 'مرحبا بالعالم\n\n- عنصر\n\nhello\n'
      rv.setText(md)
      await core.fonts.ready
      const covered = await core.fonts.coverText(md).then(() => core.fonts.families.scripts)
      const bundled = core.fonts.families.bundled.latin.length > 0
      ok(!bundled || covered.length > 0, 'no font read for Arabic: ' + JSON.stringify(core.fonts.families))
      await frame()
      const x = (s) => rv.engine.firstRect(md.indexOf(s), 1).x
      ok(x('مرحبا') > 600 && x('عنصر') > 600 && x('hello') < 50, 'directions: ' + [x('مرحبا'), x('عنصر'), x('hello')])
      rv.focus()
      rv.select(0)
      rv.input.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowLeft', bubbles: true, cancelable: true }))
      ok(rv.selection.start === 'م'.length, '← in Arabic moves forward: ' + rv.selection.start)
      rv.direction = 'rtl'
      ok(rv.direction === 'rtl', 'direction option')
      // Thai wraps between words only in the full build (the standard one: at spaces only).
      const thai = 'ภาษาไทยไม่มีการเว้นวรรคระหว่างคำดังนั้นการตัดบรรทัดต้องใช้พจนานุกรมเพื่อหาขอบเขตของคำที่ถูกต้องในประโยคยาวๆแบบนี้'
      rv.setText(thai)
      await frame()
      const lines = new Set(rv.engine.rangeRects(0, thai.length).map((r) => Math.round(r.y))).size
      ok(core.complexScripts ? lines > 1 : lines === 1, `Thai lines: ${lines} (full build: ${core.complexScripts})`)
      rv.destroy()
      rb.remove()
    }

    // Fonts: another family list lays out again.
    const h1 = e.docHeight
    v.setFontSize(24)
    ok(e.docHeight > h1, 'font size change did not lay out again')
    v.destroy()
    view = null
    return problems.filter(Boolean)
  },

  view: () => view,
}

/** Wraps an sfnt in WOFF 1.0 (each table zlib-compressed), to test the unwrapping. */
async function makeWoff(sfnt) {
  const dv = new DataView(sfnt.buffer, sfnt.byteOffset, sfnt.byteLength)
  const n = dv.getUint16(4)
  const tables = []
  for (let i = 0; i < n; i++) {
    const o = 12 + i * 16
    const t = { tag: dv.getUint32(o), checksum: dv.getUint32(o + 4), offset: dv.getUint32(o + 8), length: dv.getUint32(o + 12) }
    const raw = sfnt.subarray(t.offset, t.offset + t.length)
    const z = new Uint8Array(await new Response(new Blob([raw]).stream().pipeThrough(new CompressionStream('deflate'))).arrayBuffer())
    t.data = z.length < raw.length ? z : raw
    tables.push(t)
  }
  let size = 44 + 20 * n
  for (const t of tables) size += (t.data.length + 3) & ~3
  const out = new Uint8Array(size)
  const ov = new DataView(out.buffer)
  ov.setUint32(0, 0x774f4646)
  ov.setUint32(4, dv.getUint32(0))
  ov.setUint32(8, size)
  ov.setUint16(12, n)
  let off = 44 + 20 * n
  tables.forEach((t, i) => {
    const d = 44 + i * 20
    ov.setUint32(d, t.tag)
    ov.setUint32(d + 4, off)
    ov.setUint32(d + 8, t.data.length)
    ov.setUint32(d + 12, t.length)
    ov.setUint32(d + 16, t.checksum)
    out.set(t.data, off)
    off += (t.data.length + 3) & ~3
  })
  return out
}

window.T = T
window.harnessReady = true
