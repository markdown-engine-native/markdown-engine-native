// Types for markdown-engine-native (web). The library is plain ES modules in src/.

/** A collapsed long formula (`setCollapseLongMath`); positions are UTF-16. */
export interface MdCollapsedMath {
  /** The whole formula (`$…$`, or the `$$` block's lines). */
  start: number
  length: number
  /** The TeX between the delimiters as written. */
  texStart: number
  texLength: number
  /** A `$$` block. */
  block: boolean
  /** The TeX (a block's lines without their `> ` / indent). */
  tex: string
  /** The formula drawn, document coordinates. */
  rect: { x: number; y: number; w: number; h: number }
}

export declare const CMD: { GLYPHS: 1; FILL_RECT: 2; STROKE_RECT: 3; LINE: 4; FILL_PATH: 5; STROKE_PATH: 6; IMAGE: 7; CUSTOM: 8; CLIP: 9; UNCLIP: 10 }
export declare const EDIT: {
  LEFT: 1; RIGHT: 2; UP: 3; DOWN: 4; WORD_LEFT: 5; WORD_RIGHT: 6; LINE_START: 7; LINE_END: 8; DOC_START: 9; DOC_END: 10; LINE_LEFT: 11; LINE_RIGHT: 12
  DELETE_BACK: 20; DELETE_FORWARD: 21; DELETE_WORD_BACK: 22; DELETE_TO_LINE_START: 23
  NEWLINE: 30; TAB: 31; BACKTAB: 32; SOFT_NEWLINE: 33; SELECT_ALL: 40; EXTEND: 0x100
}
export declare const THEME: {
  TEXT: 1; MUTED: 2; LINK: 3; MARKER: 4; CODE_BLOCK_BG: 5; CODE_BG: 6; QUOTE_BAR: 7; TABLE_BORDER: 8
  TABLE_HEADER_BG: 9; BACKGROUND: 10; ACCENT: 11; HIGHLIGHT_BG: 12; RULE: 13; ERROR: 14; FIND_BG: 15
  TABLE_STRIPE: 16; CURRENT_LINE: 17; HEADING_SCALE_1: 101; HEADING_GAP_1: 111; LIST_INDENT: 120
}
export declare const FAMILY: { BODY: 1; MONO: 2 }
export declare const DIALECT: { OBSIDIAN: 0; JOPLIN: 1; HTML: 2 }
/** Language under which attachments come as custom blocks. */
export declare const ATTACHMENT: ' attachment'
export declare const LINK: { URL: 1; WIKI: 2 }
export declare const TABLE: {
  ROW_ABOVE: 1; ROW_BELOW: 2; COL_LEFT: 3; COL_RIGHT: 4; DELETE_ROW: 5; DELETE_COL: 6
  ALIGN_LEFT: 7; ALIGN_CENTER: 8; ALIGN_RIGHT: 9; ALIGN_NONE: 10
  MOVE_ROW_UP: 11; MOVE_ROW_DOWN: 12; MOVE_COL_LEFT: 13; MOVE_COL_RIGHT: 14
  MERGE_RIGHT: 15; MERGE_DOWN: 16; UNMERGE: 17
}
export declare const MARKDOWN_FLAVOUR: 'text/x-markdown-engine'

export interface Rect { x: number; y: number; w: number; h: number }
export interface Range { start: number; length: number }

/** The loaded WebAssembly module (one per page). */
export declare class MdCore {
  /** Font manager, made by fontsOf / createMarkdownView. */
  fonts?: MdFonts
  /** True in mdcore-full.wasm: Thai, Lao, Khmer and Burmese break lines between words. */
  readonly complexScripts: boolean
  /** Markdown → HTML (formulas keep their TeX source); dialect: DIALECT.* (default Obsidian). */
  toHtml(markdown: string, dialect?: number): string
  /** Clipboard HTML (web page, Word, Google Docs) → Markdown; null for code editors' HTML. */
  htmlToMarkdown(html: string): string | null
  /** null when the formula is fine, otherwise the error message. */
  mathCheck(tex: string, display?: boolean): string | null
  /** Registers a font file (TrueType / OpenType / collection / WOFF2) for every engine; returns its family names. */
  registerFont(bytes: Uint8Array): string[]
}

/** Loads mdcore.wasm once (default URL: ../dist/mdcore.wasm next to src/). */
/**
 * Loads the engine (once per page). `wasm`: the file (URL, response, bytes); default dist/mdcore.wasm.
 * The full build, which also breaks Thai, Lao, Khmer and Burmese lines between words (~1.8 MB more):
 * `import { fullWasmUrl } from 'markdown-engine-native/full'` (a module of its own, so that builds not
 * importing it do not carry the file). Right-to-left text works in both.
 */
export declare function loadCore(wasm?: string | URL | Response | ArrayBuffer | Uint8Array): Promise<MdCore>

export interface FontSource { url?: string | URL; data?: ArrayBuffer | Uint8Array }
export interface FontsConfig {
  /** The host's web fonts: TTF / OTF / TTC / WOFF / WOFF2. Their families come first. */
  fonts?: FontSource[]
  /** Family names for body text, best first (default: the families of `fonts` not in `mono`). */
  body?: string[]
  /** Family names for code. */
  mono?: string[]
  /**
   * Fonts installed on the computer (Chrome / Edge, Local Font Access): 'granted' (default) uses them
   * when the user allowed it before, without asking; 'prompt' asks now (call from a click handler);
   * 'never'.
   */
  local?: 'granted' | 'prompt' | 'never'
  /**
   * The open fonts bundled in fonts/ (scripts/fetch-web-fonts.sh): base URL (default: this package's
   * fonts/), false for none, or { url, roles, cjkFull }. Each role is loaded only when host / local
   * fonts do not cover it. cjkFull: the whole Chinese font (~17 MB) instead of common characters.
   */
  bundled?: false | string | URL | { url?: string | URL; roles?: Array<'latin' | 'cjk' | 'mono' | 'symbols'>; cjkFull?: boolean }
  /**
   * Fonts for other writing systems (Arabic, Hebrew, Thai, Lao, Khmer, Burmese, Devanagari, Bengali,
   * Tamil, Georgian, Armenian; Korean from installed fonts only), read when a document uses them:
   * installed ones first (if local fonts are allowed), else the bundled Noto font. Default true.
   */
  scripts?: boolean
}

export declare class MdFonts {
  /** Set by createMarkdownView after the first configure. */
  configured?: boolean
  /** Resolves when the last configure finished. */
  ready: Promise<void>
  localState: 'unknown' | 'unsupported' | 'prompt' | 'granted' | 'denied'
  readonly bodyFamily: string
  readonly monoFamily: string
  families: {
    host: { body: string[]; mono: string[] }
    local: { latin: string[]; cjk: string[]; mono: string[]; symbols: string[] }
    bundled: { latin: string[]; cjk: string[]; mono: string[]; symbols: string[] }
    /** Fonts of other writing systems, read as documents need them. */
    scripts: string[]
  }
  configure(config?: FontsConfig): Promise<void>
  addUrl(url: string | URL): Promise<string[]>
  addData(data: ArrayBuffer | Uint8Array): Promise<string[]>
  localPermission(): Promise<'unsupported' | 'prompt' | 'granted' | 'denied'>
  /** Reads installed fonts; with prompt the browser asks (call from a click handler). */
  useLocalFonts(opts?: { prompt?: boolean }): Promise<string[]>
  useBundledFonts(base?: string | URL, roles?: Array<'latin' | 'cjk' | 'mono' | 'symbols'>, cjkFull?: boolean): Promise<void>
  onChange(listener: () => void): () => void
  /** Reads fonts for the writing systems `text` uses that nothing covers yet (views call it). True when `text` uses one and a font covers it. */
  coverText(text: string): Promise<boolean>
}
export declare function fontsOf(core: MdCore): MdFonts
/** Font file bytes in a form registerFont takes (unwraps WOFF; WOFF2 is unpacked by the engine). */
export declare function toSfnt(data: ArrayBuffer | Uint8Array): Promise<Uint8Array>

export interface Link { kind: 'url' | 'wiki'; target: string }
export interface WikiInfo { exists: boolean; display?: string; tooltip?: string }
export interface ImageClick { id: number; url: string | null; rect: Rect }
export interface CustomBlockContext {
  /** Rewrites the block's source (one undo step). */
  replaceSource(text: string): void
  /** Puts the caret in the block's source. */
  editSource(): void
  /** Changes the block's height (after drawing asynchronously, e.g. mermaid). */
  setHeight(height: number): void
}
export interface AttachmentProvider {
  /** Height in CSS pixels at this width (or a Promise of it). */
  height(width: number): number | Promise<number>
  /** The element (player, PDF viewer) placed below the link / in place of <video> / <audio>. */
  render?(width: number, ctx: CustomBlockContext): HTMLElement | null
}
export interface CustomBlockProvider {
  /** Height in CSS pixels for the block at this width (or a Promise of it). */
  height(source: string, width: number): number | Promise<number>
  /** An element placed over the block (absolutely positioned, scrolls with the text). */
  render?(source: string, width: number, ctx: CustomBlockContext): HTMLElement | null
}
type MaybePromise<T> = T | Promise<T>
export type ImageSource = string | URL | Blob | HTMLImageElement | ImageBitmap | HTMLCanvasElement | null | undefined

export interface MarkdownViewOptions {
  editable?: boolean
  dark?: boolean
  /** Body text size in CSS pixels (default 16). */
  fontSize?: number
  text?: string
  /** Relative picture addresses resolve against it (default: the page). */
  baseUrl?: string
  /** false: transparent, the container's background shows. */
  drawsBackground?: boolean
  /** Margins in CSS pixels (negative = automatic), widest text column (0 = no limit). */
  page?: { top?: number; left?: number; bottom?: number; right?: number; maxWidth?: number }
  /**
   * Which Markdown: 'obsidian' (default: #tags, %%comments%%, [[links]], callouts, table merges,
   * ![a|300] sizes) or 'joplin' (markdown-it with Joplin's defaults: none of those, task boxes only
   * in bullet lists, bare domains are links). Fixed for the view's life.
   */
  dialect?: 'obsidian' | 'joplin' | 'html'
  /** Title of the properties panel (default: 属性 / Properties by the browser's language). */
  propertiesLabel?: string
  /** 'live' (default) or 'source': the Markdown as written, coloured. setMode switches in place. */
  mode?: 'live' | 'source'
  /** Source mode's font (default 'mono'). */
  sourceFont?: 'mono' | 'body'
  /** Source mode: a faint background on the caret's line (default true). */
  highlightCurrentLine?: boolean
  /** Shown while the document is empty. */
  placeholder?: string
  /** Full-width brackets / quotes pair as you type (default true); with a selection they always wrap. */
  autoPairFullWidth?: boolean
  /**
   * The document's own direction (default 'ltr'): that of empty lines and lines without letters.
   * Paragraphs, list items, quotes and tables read in the direction of their first letter anyway
   * (Arabic, Hebrew, Persian, Urdu: right to left, markers and the first table column on the right).
   */
  direction?: 'ltr' | 'rtl'
}

/** Loads the engine and fonts the first time, then makes a view filling `container`. */
export declare function createMarkdownView(
  container: HTMLElement,
  options?: MarkdownViewOptions & { wasm?: string | URL; fonts?: FontsConfig },
): Promise<MarkdownView>

/** The editor / viewer. Fills its container (give the container a height). */
export declare class MarkdownView {
  constructor(container: HTMLElement, core: MdCore, options?: MarkdownViewOptions)
  readonly engine: MdEngine
  readonly scroller: HTMLDivElement
  readonly canvas: HTMLCanvasElement
  /** The invisible textarea that receives typing and the input method. */
  readonly input: HTMLTextAreaElement
  editable: boolean

  /** The Markdown source. */
  readonly text: string
  /** Replaces the document (not a user change; history starts over). */
  setText(text: string): void
  readonly selection: Range
  select(start: number, length?: number, scrollIntoView?: boolean): void
  /** Replaces a source range as one undo step (toolbar buttons). */
  replace(start: number, length: number, text: string): void
  /** Types text at the selection. */
  insert(text: string): void
  readonly selectedText: string
  focus(): void
  readonly hasFocus: boolean
  undo(): void
  redo(): void
  setEditable(editable: boolean): void
  /** 'live' or 'source' (an HTML note is always 'source'). */
  readonly mode: 'live' | 'source'
  /** Switches in place: text, history, selection stay; the caret's line stays on screen; not a change. */
  setMode(mode: 'live' | 'source'): void
  setSourceOptions(options: { font?: 'mono' | 'body'; highlightCurrentLine?: boolean }): void
  /** Shown while the document is empty. */
  placeholder: string
  /** The document's own direction: that of empty lines and lines without letters. */
  direction: 'ltr' | 'rtl'
  setDark(dark: boolean): void
  setFontSize(size: number): void
  setThemeColor(key: number, rgba: number): void
  setPage(page: MarkdownViewOptions['page']): void
  scrollToPosition(pos: number): void
  registerCustomBlock(lang: string, provider: CustomBlockProvider): void
  tableOp(op: number): void
  find(query: string, caseSensitive?: boolean, inSource?: boolean): number
  findNext(backwards?: boolean): boolean
  readonly findStatus: { count: number; current: number }
  replaceFound(text: string, all?: boolean): number
  endFind(): void
  reloadWiki(): void
  reloadEmbeds(): void
  reloadImages(urls: string[]): void
  /** Redraws on the next frame. */
  draw(): void
  destroy(): void

  onTextChange: ((text: string) => void) | null
  onSelectionChange: (() => void) | null
  /** Return true when handled; unhandled http(s) / mailto links open in a new tab. */
  onLinkClick: ((link: Link) => boolean | void) | null
  onTagClick: ((tag: string) => void) | null
  onImageClick: ((click: ImageClick) => void) | null
  onFoldChange: ((positions: number[]) => void) | null
  onFind: ((what: 'show' | 'next' | 'previous' | 'useSelection') => void) | null
  /** Where to load a picture from (default: the address resolved against baseUrl). */
  resolveImage: ((url: string) => MaybePromise<ImageSource>) | null
  resolveWiki: ((target: string) => MaybePromise<WikiInfo | null>) | null
  /** Set before setText: the Markdown of a ![[note]] on its own line, null = no such note. */
  resolveEmbed: ((target: string) => MaybePromise<string | null>) | null
  /**
   * Attachments (as Joplin shows them): a link alone on its line and <video> / <audio> are offered
   * here — text is the link text, or 'video' / 'audio'. Return null for an ordinary link, or a
   * provider whose element shows below the link. Set before setText.
   */
  resolveAttachment: ((target: string, text: string) => MaybePromise<AttachmentProvider | null>) | null
  /** A pasted / dropped picture: store it, return the path written into ![](path). */
  onPasteImage: ((file: File) => MaybePromise<string | null>) | null
  /** Keys go here first; return true when the host handled the key. */
  keyInterceptor: ((ev: KeyboardEvent) => boolean) | null
}

/** One document's engine (view.engine): everything the view does not wrap. */
export declare class MdEngine {
  constructor(core: MdCore, options?: { dark?: boolean; fontSize?: number })
  readonly text: string
  readonly revision: number
  readonly docHeight: number
  readonly selection: Range
  readonly markedRange: Range | null
  readonly selectedText: string
  /** The selection as shown (hidden markers left out): what "find the selection" should look for. */
  readonly selectedShownText: string
  readonly caretRect: Rect | null
  readonly canUndo: boolean
  readonly canRedo: boolean
  readonly caretInCode: boolean
  readonly outline: Array<{ level: number; text: string; start: number }>
  readonly tags: string[]
  readonly readableText: string
  readonly folds: number[]
  readonly tableState: { row: number; col: number; rows: number; cols: number } | null
  readonly tableAlign: number
  setText(text: string): void
  layout(width: number): number
  select(start: number, length?: number): void
  insertText(text: string, replStart?: number, replLength?: number): void
  replaceRange(start: number, length: number, text: string): void
  command(cmd: number): void
  undo(): boolean
  redo(): boolean
  firstRect(start: number, length: number): Rect | null
  rangeRects(start: number, length: number): Rect[]
  indexAt(x: number, y: number): number
  yOf(pos: number): number
  linkAt(x: number, y: number): { kind: number; target: string; start: number; length: number } | null
  tagAt(x: number, y: number): string | null
  /** Source position of the heading a #fragment points to (heading text, GitHub / Joplin anchor, percent-encoded or not). */
  findHeading(fragment: string): number | null
  setDialect(dialect: number): void
  setSourceMode(on: boolean): void
  setSourceOptions(mono: boolean, currentLine: boolean): void
  setAutoPairWide(on: boolean): void
  setAttachments(on: boolean): void
  setPropertiesLabel(label: string): void
  setFolds(positions: number[]): void
  foldAll(fold: boolean): void
  foldAtCaret(fold: boolean): boolean
  unfoldAt(pos: number): boolean
  tableOp(op: number): boolean
  setTheme(dark: boolean, fontSize: number): void
  setThemeColor(key: number, rgba: number): void
  setThemeValue(key: number, value: number): void
  setThemeFamily(key: number, families: string): void
  resetTheme(): void
  setCjkSpacing(on: boolean): void
  /** While editing, a link's `(address "title")` is drawn as one link icon the caret steps over (off by default). */
  setCollapseLinkUrls(on: boolean): void
  /**
   * While editing, formulas with more than `len` (default 40) characters of TeX stay drawn with the caret
   * at them instead of opening into their source (a table keeps its shape). The caret steps over one;
   * ←/→ arriving at it selects it (Return then does nothing: edit it with `selectedMath` / `replaceMath`).
   */
  setCollapseLongMath(on: boolean, len?: number): void
  /**
   * Hidden content for studying (off by default; parses again): `||answer||` shows as a small eye, a
   * `> [!hide] title` callout as its title line with an eye; clicking the eye shows it. View state only.
   */
  setHide(on: boolean): void
  /** Shows (true) or hides (false) all hidden content, forgetting the eyes clicked. */
  setHideAll(shown: boolean): void
  /** The collapsed long formula drawn at document point (x, y). */
  mathAt(x: number, y: number): MdCollapsedMath | null
  /** The collapsed long formula the selection covers exactly. */
  selectedMath(): MdCollapsedMath | null
  /** Replaces the TeX of the formula at UTF-16 offset `at` (one undo step). False when there is none. */
  replaceMath(at: number, tex: string): boolean
  /** Keeps what is revealed as it is while the mouse button is down (true before mouse(0, …), false at the release; draw again after). */
  holdReveal(on: boolean): void
  setDefaultRtl(rtl: boolean): void
  setWikiImages(on: boolean): void
  setAutoPair(on: boolean): void
  setHighlights(ranges: Array<{ start: number; length: number; color: number }>): void
  stats(): { initMs: number; parseMs: number; layoutMs: number; paintMs: number; blocks: number; glyphs: number; fonts: number }
  free(): void
}

export declare function resolveUrl(url: string, base?: string): string | null
