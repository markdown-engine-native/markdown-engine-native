// Fonts for the engine in the browser.
//
// The engine shapes and lays out text itself, so it needs the font files' bytes; the browser does
// not hand out the bytes of system fonts or of CSS @font-face fonts. Three sources, in this order of
// preference (earlier families come first in the family lists):
//   1. web fonts the host configures (`fonts: [{ url }]`, or bytes);
//   2. fonts installed on this computer, through the Local Font Access API (`queryLocalFonts`,
//      Chrome / Edge only, the user grants it once);
//   3. the open fonts that come with this package (`fonts/`, see scripts/fetch-web-fonts.sh).
// TrueType / OpenType / collections, WOFF (unpacked here by the browser) and WOFF2 (unpacked by the
// engine) are accepted.

const GENERIC_BODY = 'sans-serif'
const GENERIC_MONO = 'monospace'

/** Installed families worth reading, best first (one Latin, one Chinese, one monospaced family is enough). */
const LOCAL_CANDIDATES = {
  latin: ['SF Pro Text', 'SF Pro', 'Helvetica Neue', 'Segoe UI', 'Inter', 'Roboto', 'Noto Sans', 'Arial'],
  cjk: ['Hiragino Sans GB', 'PingFang SC', 'Microsoft YaHei', 'Noto Sans CJK SC', 'Source Han Sans SC', 'Noto Sans SC', 'WenQuanYi Micro Hei'],
  mono: ['SF Mono', 'Menlo', 'Cascadia Mono', 'Consolas', 'JetBrains Mono', 'DejaVu Sans Mono', 'Noto Sans Mono'],
  // Last in every list: symbols the text fonts lack (▸ ✓ →); the browser has no font fallback here.
  symbols: ['Apple Symbols', 'STIX Two Math', 'Segoe UI Symbol', 'Cambria Math', 'Noto Sans Math', 'Noto Sans Symbols 2', 'DejaVu Sans'],
}

/**
 * Writing systems the Latin and Chinese fonts lack. Their fonts are read only once a document uses
 * them (`coverText`): installed ones first (when local fonts are allowed), else the bundled Noto font.
 * Arabic, Hebrew, Persian and Urdu read right to left (the engine mirrors those blocks).
 */
const SCRIPTS = {
  arabic: { test: /[\u0600-\u06FF\u0750-\u077F\u0870-\u08FF\uFB50-\uFDFF\uFE70-\uFEFF]/, local: ['SF Arabic', 'Geeza Pro', 'Segoe UI', 'Noto Sans Arabic', 'Noto Naskh Arabic', 'Tahoma'] },
  hebrew: { test: /[\u0590-\u05FF\uFB1D-\uFB4F]/, local: ['SF Hebrew', 'Arial Hebrew', 'Segoe UI', 'Noto Sans Hebrew', 'Arial'] },
  thai: { test: /[\u0E00-\u0E7F]/, local: ['Thonburi', 'Leelawadee UI', 'Noto Sans Thai', 'Tahoma'] },
  lao: { test: /[\u0E80-\u0EFF]/, local: ['Lao Sangam MN', 'Leelawadee UI', 'Lao UI', 'Noto Sans Lao'] },
  khmer: { test: /[\u1780-\u17FF\u19E0-\u19FF]/, local: ['Khmer Sangam MN', 'Leelawadee UI', 'Khmer UI', 'Noto Sans Khmer'] },
  myanmar: { test: /[\u1000-\u109F]/, local: ['Myanmar Sangam MN', 'Myanmar Text', 'Noto Sans Myanmar'] },
  devanagari: { test: /[\u0900-\u097F\uA8E0-\uA8FF]/, local: ['Kohinoor Devanagari', 'Devanagari Sangam MN', 'Nirmala UI', 'Noto Sans Devanagari'] },
  bengali: { test: /[\u0980-\u09FF]/, local: ['Kohinoor Bangla', 'Bangla Sangam MN', 'Nirmala UI', 'Noto Sans Bengali'] },
  tamil: { test: /[\u0B80-\u0BFF]/, local: ['Tamil Sangam MN', 'Nirmala UI', 'Noto Sans Tamil'] },
  georgian: { test: /[\u10A0-\u10FF\u1C90-\u1CBF]/, local: ['Noto Sans Georgian', 'Sylfaen'] },
  armenian: { test: /[\u0530-\u058F]/, local: ['Mshtakan', 'Noto Sans Armenian', 'Sylfaen'] },
  // Korean: installed fonts only (a bundled one would be several megabytes).
  hangul: { test: /[\u1100-\u11FF\u3130-\u318F\uAC00-\uD7AF]/, local: ['Apple SD Gothic Neo', 'Malgun Gothic', 'Noto Sans KR', 'Noto Sans CJK KR', 'Source Han Sans K'] },
}

/** Faces read per local family: regular, bold, italic (a missing bold / italic is made by the engine). */
const LOCAL_STYLES = /^(regular|normal|roman|book|w3|bold|w6|semibold|italic|oblique|bold italic)$/i

function quote(name) {
  return /^[\w-]+$/.test(name) && !/^\d/.test(name) ? name : `"${name.replace(/"/g, '')}"`
}

function stack(names, generic) {
  const seen = new Set()
  const out = []
  for (const n of names) {
    if (n && !seen.has(n.toLowerCase())) {
      seen.add(n.toLowerCase())
      out.push(quote(n))
    }
  }
  out.push(generic)
  return out.join(', ')
}

function bytesOf(buf) {
  return buf instanceof Uint8Array ? buf : new Uint8Array(buf instanceof ArrayBuffer ? buf : buf.buffer)
}

/** WOFF 1.0 → plain sfnt (tables are zlib-compressed one by one; the browser inflates them). */
async function unwoff(src) {
  const dv = new DataView(src.buffer, src.byteOffset, src.byteLength)
  const flavor = dv.getUint32(4)
  const numTables = dv.getUint16(12)
  const tables = []
  for (let i = 0; i < numTables; i++) {
    const o = 44 + i * 20
    const t = { tag: dv.getUint32(o), offset: dv.getUint32(o + 4), compLength: dv.getUint32(o + 8), origLength: dv.getUint32(o + 12), checksum: dv.getUint32(o + 16) }
    const raw = src.subarray(t.offset, t.offset + t.compLength)
    t.data = t.compLength < t.origLength ? new Uint8Array(await new Response(new Blob([raw]).stream().pipeThrough(new DecompressionStream('deflate'))).arrayBuffer()) : raw
    tables.push(t)
  }
  tables.sort((a, b) => a.tag - b.tag)
  let size = 12 + 16 * numTables
  for (const t of tables) size += (t.data.length + 3) & ~3
  const out = new Uint8Array(size)
  const ov = new DataView(out.buffer)
  let p2 = 1
  let e = 0
  while (p2 * 2 <= numTables) { p2 *= 2; e++ }
  ov.setUint32(0, flavor)
  ov.setUint16(4, numTables)
  ov.setUint16(6, p2 * 16)
  ov.setUint16(8, e)
  ov.setUint16(10, numTables * 16 - p2 * 16)
  let off = 12 + 16 * numTables
  tables.forEach((t, i) => {
    const d = 12 + i * 16
    ov.setUint32(d, t.tag)
    ov.setUint32(d + 4, t.checksum)
    ov.setUint32(d + 8, off)
    ov.setUint32(d + 12, t.data.length)
    out.set(t.data, off)
    off += (t.data.length + 3) & ~3
  })
  return out
}

/** Font file bytes in a form the engine reads: WOFF unwrapped, everything else (sfnt, WOFF2) as is. */
export async function toSfnt(buf) {
  const b = bytesOf(buf)
  const sig = b.length >= 4 ? String.fromCharCode(b[0], b[1], b[2], b[3]) : ''
  return sig === 'wOFF' ? unwoff(b) : b
}

/**
 * The fonts of the page's engines. One per core (`core.fonts`, made by MarkdownView / `fontsOf`).
 * Views listen for changes and lay out again.
 */
export class MdFonts {
  constructor(core) {
    this.core = core
    /** Families by role and source: { host, local, bundled } × { body, mono, cjk }. */
    this.families = {
      host: { body: [], mono: [] },
      local: { latin: [], cjk: [], mono: [], symbols: [] },
      bundled: { latin: [], cjk: [], mono: [], symbols: [] },
      /** Fonts of other writing systems, read as documents need them (`coverText`). */
      scripts: [],
    }
    this._scriptLoads = new Map() // script → Promise
    this._localByFamily = null // family → FontData[], once local fonts were read
    this._bundledDir = null
    this._bundledList = null
    this._scriptsOn = true
    this.listeners = new Set()
    this._loaded = new Map() // url / key → Promise<string[]>
    this.localState = 'unknown' // 'unsupported' | 'prompt' | 'granted' | 'denied' | 'unknown'
    this.ready = Promise.resolve()
  }

  /** Called with no arguments whenever fonts or family lists change. Returns an unsubscribe function. */
  onChange(f) {
    this.listeners.add(f)
    return () => this.listeners.delete(f)
  }

  _changed() {
    for (const f of this.listeners) f()
  }

  /** CSS-style family list for body text. */
  get bodyFamily() {
    const f = this.families
    return stack([...f.host.body, ...f.local.latin, ...f.bundled.latin, ...f.scripts, ...f.local.cjk, ...f.bundled.cjk, ...f.local.symbols, ...f.bundled.symbols], GENERIC_BODY)
  }

  /** Family list for code: monospaced first, then Chinese for Chinese in code. */
  get monoFamily() {
    const f = this.families
    return stack([...f.host.mono, ...f.local.mono, ...f.bundled.mono, ...f.local.cjk, ...f.bundled.cjk, ...f.scripts, ...f.local.symbols, ...f.bundled.symbols], GENERIC_MONO)
  }

  /** Registers font bytes; returns the family names in them. */
  async addData(buf) {
    const sfnt = await toSfnt(buf)
    const names = this.core.registerFont(sfnt)
    if (!names.length) throw new Error('not a font file (TTF / OTF / TTC / WOFF / WOFF2), or a damaged one')
    return names
  }

  /** Loads a font from a URL (once per URL); returns the family names in it. */
  addUrl(url) {
    const key = String(url)
    if (!this._loaded.has(key)) {
      const p = (async () => {
        const r = await fetch(url)
        if (!r.ok) throw new Error(`font ${url}: ${r.status}`)
        return this.addData(await r.arrayBuffer())
      })()
      p.catch(() => this._loaded.delete(key))
      this._loaded.set(key, p)
    }
    return this._loaded.get(key)
  }

  /**
   * Sets everything up. All parts are optional:
   *   fonts:   web fonts of the host, [{ url } | { data: ArrayBuffer }, ...] (TTF / OTF / TTC / WOFF / WOFF2)
   *   body:    family names for body text, best first (default: the families of `fonts` not in `mono`)
   *   mono:    family names for code
   *   local:   'granted' (default: use this computer's fonts if the user allowed it before, without
   *            asking), 'never', or 'prompt' (ask now: call from a click handler)
   *   bundled: base URL of the bundled fonts (default: this package's fonts/), false for none, or
   *            { url, roles, cjkFull } — roles: load only some ('latin', 'cjk', 'mono', 'symbols'; e.g. without
   *            'cjk' when the host's body font has Chinese); cjkFull: the whole Chinese font (~17 MB)
   *            instead of the common-characters one (~4–5 MB, GB 2312). Each role is loaded only when
   *            the host's and local fonts do not cover it
   *   scripts: true (default): fonts for Arabic, Hebrew, Thai, Devanagari… are read when a document
   *            uses them (installed first, else bundled); false: never
   * Resolves when the fonts are registered; views lay out again by themselves.
   */
  configure(opts = {}) {
    this.ready = this._configure(opts)
    return this.ready
  }

  async _configure({ fonts = [], body, mono, local = 'granted', bundled, scripts = true } = {}) {
    this._scriptsOn = scripts !== false
    const hostNames = []
    for (const f of fonts) {
      try {
        const names = f.url ? await this.addUrl(f.url) : await this.addData(f.data)
        hostNames.push(...names)
      } catch (err) {
        console.warn('[markdown-engine] web font not used:', f.url ?? '(data)', err.message)
      }
    }
    const monoNames = mono ?? []
    this.families.host = { body: body ?? hostNames.filter((n) => !monoNames.includes(n)), mono: monoNames }

    if (local !== 'never') {
      await this.useLocalFonts({ prompt: local === 'prompt' }).catch((err) => console.warn('[markdown-engine] local fonts:', err.message))
    }
    if (bundled !== false) {
      const b = typeof bundled === 'object' && bundled !== null && !(bundled instanceof URL) ? bundled : { url: bundled }
      await this.useBundledFonts(b.url, b.roles, b.cjkFull).catch((err) => console.warn('[markdown-engine] bundled fonts:', err.message))
    }
    this._changed()
  }

  /** Whether the user already allowed reading local fonts ('granted' / 'prompt' / 'denied' / 'unsupported'). */
  async localPermission() {
    if (typeof window === 'undefined' || !('queryLocalFonts' in window)) return (this.localState = 'unsupported')
    try {
      const s = await navigator.permissions.query({ name: 'local-fonts' })
      return (this.localState = s.state)
    } catch {
      return (this.localState = 'prompt')
    }
  }

  /**
   * Reads fonts installed on this computer (Chrome / Edge). Without `prompt` only when the user
   * allowed it before; with it, the browser asks (must run inside a click / key handler).
   * Returns the families now used.
   */
  async useLocalFonts({ prompt = false } = {}) {
    const state = await this.localPermission()
    if (state === 'unsupported' || state === 'denied' || (state !== 'granted' && !prompt)) return []
    const all = await window.queryLocalFonts()
    this.localState = 'granted'
    const byFamily = new Map()
    for (const fd of all) {
      if (!byFamily.has(fd.family)) byFamily.set(fd.family, [])
      byFamily.get(fd.family).push(fd)
    }
    this._localByFamily = byFamily
    const used = { latin: [], cjk: [], mono: [], symbols: [] }
    const files = new Map() // postscriptName → FontData (a collection may hold several faces: read once)
    for (const role of ['latin', 'cjk', 'mono', 'symbols']) {
      const family = LOCAL_CANDIDATES[role].find((f) => byFamily.has(f))
      if (!family) continue
      for (const fd of byFamily.get(family)) {
        if (LOCAL_STYLES.test(fd.style)) files.set(fd.postscriptName, fd)
      }
      used[role].push(family)
    }
    const seen = new Set()
    for (const fd of files.values()) {
      const blob = await fd.blob()
      // Faces of one collection come as the same file: register it once.
      const key = `${blob.size}:${fd.family}`
      if (seen.has(key)) continue
      seen.add(key)
      try {
        this.core.registerFont(new Uint8Array(await blob.arrayBuffer()))
      } catch (err) {
        console.warn('[markdown-engine] local font not used:', fd.fullName, err.message)
      }
    }
    this.families.local = used
    this._changed()
    return [...used.latin, ...used.cjk, ...used.mono, ...used.symbols]
  }

  /**
   * Loads the fonts bundled with the package (fonts/fonts.json lists them), each role only when the
   * host's and local fonts have none for it.
   */
  async useBundledFonts(base, roles = ['latin', 'cjk', 'mono', 'symbols'], cjkFull = false) {
    const root = new URL(base ?? new URL('../fonts/', import.meta.url), typeof location !== 'undefined' ? location.href : undefined)
    const dir = root.href.endsWith('/') ? root : new URL(root.href + '/')
    const r = await fetch(new URL('fonts.json', dir))
    if (!r.ok) throw new Error(`fonts.json: ${r.status} (run scripts/fetch-web-fonts.sh)`)
    const list = await r.json()
    this._bundledDir = dir
    this._bundledList = list
    const f = this.families
    const have = {
      latin: f.host.body.length > 0 || f.local.latin.length > 0,
      cjk: f.local.cjk.length > 0,
      mono: f.host.mono.length > 0 || f.local.mono.length > 0,
      symbols: f.local.symbols.length > 0,
    }
    const used = { latin: [], cjk: [], mono: [], symbols: [] }
    await Promise.all(list.fonts.filter((e) => roles.includes(e.role) && !have[e.role]).map(async (e) => {
      const names = await this.addUrl(new URL(cjkFull && e.full ? e.full : e.file, dir))
      for (const n of names) if (!used[e.role].includes(n)) used[e.role].push(n)
    }))
    this.families.bundled = used
    this._changed()
  }

  /**
   * Reads fonts for the writing systems `text` uses that no font covers yet (Arabic, Hebrew, Thai,
   * Devanagari…). Views call it with their text. Resolves when they are read: true when `text` uses
   * such a writing system and a font covers it (views lay out again by themselves).
   */
  coverText(text) {
    if (!this._scriptsOn || !text) return Promise.resolve(false)
    const used = Object.keys(SCRIPTS).filter((k) => SCRIPTS[k].test.test(text))
    for (const k of used) {
      if (this._scriptLoads.has(k)) continue
      this._scriptLoads.set(k, this._loadScript(k).then(
        (names) => {
          const added = names.filter((n) => !this.families.scripts.includes(n))
          if (added.length) {
            this.families.scripts.push(...added)
            this._changed()
          }
          return names
        },
        (err) => {
          console.warn(`[markdown-engine] no font for ${k}:`, err.message)
          return []
        },
      ))
    }
    // Loads already under way (an earlier call) are waited for too.
    return Promise.all(used.map((k) => this._scriptLoads.get(k))).then((lists) => lists.some((l) => l.length > 0))
  }

  /** Family names now covering script `k`: an installed font if allowed and present, else the bundled one. */
  async _loadScript(k) {
    await this.ready
    const used = new Set([...this.families.host.body, ...this.families.local.latin, ...this.families.local.cjk])
    const byFamily = this._localByFamily
    if (byFamily) {
      const family = SCRIPTS[k].local.find((f) => byFamily.has(f))
      if (family) {
        if (used.has(family)) return [family]
        const seen = new Set()
        for (const fd of byFamily.get(family)) {
          if (!LOCAL_STYLES.test(fd.style)) continue
          const blob = await fd.blob()
          if (seen.has(blob.size)) continue
          seen.add(blob.size)
          this.core.registerFont(new Uint8Array(await blob.arrayBuffer()))
        }
        return [family]
      }
    }
    const entry = this._bundledList?.fonts.find((e) => e.role === 'script' && e.script === k)
    if (!entry) return []
    return this.addUrl(new URL(entry.file, this._bundledDir))
  }
}

/** The font manager of a core (made on first use). */
export function fontsOf(core) {
  if (!core.fonts) core.fonts = new MdFonts(core)
  return core.fonts
}
