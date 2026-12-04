// Web tests: serves the repository on 127.0.0.1, starts headless Chrome and drives web/test/index.html
// through the DevTools protocol. No packages needed (Node 22+: fetch, WebSocket).
//
//   node web/test/run.mjs [--cases tests/editing] [--only <title part>] [--shots <dir>] [--headed] [--fonts local|bundled]
//
// Suites: browser unit checks (fonts, WOFF, HTML), the editing scenarios tests/editing/*.cases with
// real key events / input method events into the view's textarea (as the macOS --cases and Android
// runners do), and screenshots of samples/demo.md (light, dark, editing) into --shots.

import { createServer } from 'node:http'
import { readFile, mkdtemp, rm, mkdir, writeFile, readdir, stat } from 'node:fs/promises'
import { existsSync } from 'node:fs'
import { spawn } from 'node:child_process'
import { join, extname, resolve } from 'node:path'
import { tmpdir } from 'node:os'

const ROOT = resolve(new URL('../..', import.meta.url).pathname)
const args = process.argv.slice(2)
const opt = (name, def) => {
  const i = args.indexOf(name)
  return i >= 0 ? args[i + 1] : def
}
const CASES = opt('--cases', 'tests/editing')
const ONLY = opt('--only', null)
const SHOTS = opt('--shots', join(ROOT, 'target/web-test'))
const SUITES = (opt('--suites', 'units,api,cases,shots')).split(',')
const SHOT_FILE = opt('--file', '/samples/demo.md')
const SHOT_MODE = opt('--mode', undefined)
const CHROME = process.env.CHROME ?? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'

// ---- static server (127.0.0.1 only) ----

const MIME = { '.woff2': 'font/woff2', '.html': 'text/html; charset=utf-8', '.js': 'text/javascript; charset=utf-8', '.mjs': 'text/javascript; charset=utf-8', '.wasm': 'application/wasm', '.json': 'application/json', '.md': 'text/markdown; charset=utf-8', '.png': 'image/png', '.jpg': 'image/jpeg', '.gif': 'image/gif', '.svg': 'image/svg+xml', '.ttf': 'font/ttf', '.otf': 'font/otf', '.ttc': 'font/collection', '.woff': 'font/woff' }
const server = createServer(async (req, res) => {
  const path = decodeURIComponent(new URL(req.url, 'http://x').pathname)
  const file = join(ROOT, path)
  if (!file.startsWith(ROOT)) return res.writeHead(403).end()
  try {
    const data = await readFile(file)
    res.writeHead(200, { 'content-type': MIME[extname(file)] ?? 'application/octet-stream', 'cache-control': 'no-store' })
    res.end(data)
  } catch {
    res.writeHead(404).end()
  }
})
await new Promise((r) => server.listen(0, '127.0.0.1', r))
const BASE = `http://127.0.0.1:${server.address().port}`

// ---- Chrome ----

const profile = await mkdtemp(join(tmpdir(), 'mde-chrome-'))
const chrome = spawn(CHROME, [
  ...(args.includes('--headed') ? [] : ['--headless=new']),
  '--remote-debugging-port=0', `--user-data-dir=${profile}`, '--no-first-run', '--no-default-browser-check',
  '--disable-extensions', '--disable-background-networking', '--disable-sync', '--disable-component-update',
  '--window-size=1100,1000', 'about:blank',
], { stdio: 'ignore' })
let wsUrl = null
for (let i = 0; i < 200 && !wsUrl; i++) {
  await new Promise((r) => setTimeout(r, 50))
  try {
    const [port, path] = (await readFile(join(profile, 'DevToolsActivePort'), 'utf8')).split('\n')
    if (port && path) wsUrl = `ws://127.0.0.1:${port}${path}`
  } catch {}
}
if (!wsUrl) throw new Error('Chrome did not start')

class Cdp {
  constructor(url) {
    this.ws = new WebSocket(url)
    this.id = 0
    this.pending = new Map()
    this.events = []
    this.ws.onmessage = (m) => {
      const msg = JSON.parse(m.data)
      if (msg.id && this.pending.has(msg.id)) {
        const { ok, fail } = this.pending.get(msg.id)
        this.pending.delete(msg.id)
        msg.error ? fail(new Error(msg.error.message)) : ok(msg.result)
      } else if (msg.method) {
        this.events.push(msg)
        if (msg.method === 'Runtime.consoleAPICalled' || msg.method === 'Runtime.exceptionThrown') {
          const text = msg.params.args?.map((a) => a.value ?? a.description).join(' ') ?? msg.params.exceptionDetails?.exception?.description
          if (msg.params.type === 'error' || msg.method === 'Runtime.exceptionThrown') console.log('  [page]', text)
        }
      }
    }
    this.open = new Promise((r) => (this.ws.onopen = r))
  }
  send(method, params = {}, sessionId) {
    const id = ++this.id
    return new Promise((ok, fail) => {
      this.pending.set(id, { ok, fail })
      this.ws.send(JSON.stringify({ id, method, params, sessionId }))
    })
  }
}

const cdp = new Cdp(wsUrl)
await cdp.open
await cdp.send('Browser.grantPermissions', { permissions: ['localFonts', 'clipboardReadWrite', 'clipboardSanitizedWrite'], origin: BASE }).catch(() => {})
const { targetId } = await cdp.send('Target.createTarget', { url: 'about:blank' })
const { sessionId } = await cdp.send('Target.attachToTarget', { targetId, flatten: true })
const S = (m, p) => cdp.send(m, p, sessionId)
await S('Runtime.enable')
await S('Page.enable')
await S('Emulation.setDeviceMetricsOverride', { width: 1000, height: 960, deviceScaleFactor: 2, mobile: false })
await S('Page.navigate', { url: `${BASE}/web/test/index.html` })

async function evaluate(expr) {
  const r = await S('Runtime.evaluate', { expression: expr, awaitPromise: true, returnByValue: true })
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text)
  return r.result.value
}

for (let i = 0; i < 100; i++) {
  if (await evaluate('!!window.harnessReady').catch(() => false)) break
  await new Promise((r) => setTimeout(r, 50))
}

// A TrueType file served as a "web font" for the unit checks (the test machine's Arial).
await mkdir(join(ROOT, 'target/web-test'), { recursive: true })
const testTtf = ['/System/Library/Fonts/Supplemental/Arial.ttf', '/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf'].find(existsSync)
if (testTtf) await writeFile(join(ROOT, 'target/web-test/test.ttf'), await readFile(testTtf))

// --fonts bundled: only the fonts that come with the package (what a browser without local font access gets).
const FONTS = opt('--fonts', 'local')
const fontsConfig = FONTS === 'bundled' ? { local: 'never' } : { local: 'granted', bundled: existsSync(join(ROOT, 'web/fonts/fonts.json')) ? undefined : false }
// --wasm full: the build with the Thai / Lao / Khmer / Burmese dictionaries (default: the standard one).
const WASM = opt('--wasm', 'standard')
const fonts = await evaluate(`T.init(${JSON.stringify(fontsConfig)}, ${JSON.stringify(WASM)})`)
console.log('wasm:', WASM, 'fonts:', JSON.stringify(fonts))

let failed = 0

// ---- unit checks ----

if (SUITES.includes('units')) {
  const problems = await evaluate('T.units()')
  if (problems.length) {
    failed += problems.length
    console.log('✗ browser unit checks\n' + problems.map((p) => '  - ' + p).join('\n'))
  } else console.log('✓ browser unit checks')
}

if (SUITES.includes('api')) {
  const problems = await evaluate('T.api()')
  if (problems.length) {
    failed += problems.length
    console.log('✗ host interface checks\n' + problems.map((p) => '  - ' + p).join('\n'))
  } else console.log('✓ host interface checks')
}

// ---- editing scenarios ----

const MOD = { alt: 1, ctrl: 2, meta: 4, shift: 8 }
const KEYS = {
  Enter: ['Enter', 'Enter', 13], Tab: ['Tab', 'Tab', 9], BS: ['Backspace', 'Backspace', 8], Del: ['Delete', 'Delete', 46],
  Left: ['ArrowLeft', 'ArrowLeft', 37], Right: ['ArrowRight', 'ArrowRight', 39], Up: ['ArrowUp', 'ArrowUp', 38], Down: ['ArrowDown', 'ArrowDown', 40],
  Home: ['Home', 'Home', 36], End: ['End', 'End', 35],
}

async function key(name, mods = 0) {
  const [k, code, vk] = KEYS[name] ?? [name, `Key${name.toUpperCase()}`, name.toUpperCase().charCodeAt(0)]
  await S('Input.dispatchKeyEvent', { type: 'rawKeyDown', key: k, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, modifiers: mods })
  await S('Input.dispatchKeyEvent', { type: 'keyUp', key: k, code, windowsVirtualKeyCode: vk, nativeVirtualKeyCode: vk, modifiers: mods })
}

/** Types one character as a key press (keydown with text → beforeinput / input). */
async function typeChar(ch) {
  await S('Input.dispatchKeyEvent', { type: 'keyDown', key: ch, text: ch, unmodifiedText: ch })
  await S('Input.dispatchKeyEvent', { type: 'keyUp', key: ch })
}

function unescape(s) {
  return s.replace(/\\(.)/g, (_, c) => (c === 'n' ? '\n' : c === 't' ? '\t' : c))
}

function parseKeys(s) {
  const keys = []
  let i = 0
  const chars = [...s]
  while (i < chars.length) {
    const c = chars[i]
    if (c === '\\' && i + 1 < chars.length) {
      const n = chars[i + 1]
      keys.push({ t: 'type', v: n === 'n' ? '\n' : n === 't' ? '\t' : n })
      i += 2
      continue
    }
    if (c !== '<') {
      keys.push({ t: 'type', v: c })
      i++
      continue
    }
    let j = i + 1
    let raw = ''
    while (j < chars.length && chars[j] !== '>') {
      if (chars[j] === '\\' && j + 1 < chars.length) {
        raw += chars[j] + chars[j + 1]
        j += 2
        continue
      }
      raw += chars[j++]
    }
    if (j >= chars.length) throw new Error(`unterminated <${raw}`)
    i = j + 1
    const colon = raw.indexOf(':')
    const name = colon >= 0 ? raw.slice(0, colon) : raw
    const arg = colon >= 0 ? unescape(raw.slice(colon + 1)) : null
    const shift = name.startsWith('S-')
    const base = shift ? name.slice(2) : name
    const sh = shift ? MOD.shift : 0
    if (KEYS[base]) keys.push({ t: 'key', v: base, m: sh })
    else if (base === 'M-BS') keys.push({ t: 'key', v: 'BS', m: MOD.alt })
    else if (base === 'M-Left') keys.push({ t: 'key', v: 'Left', m: MOD.alt | sh })
    else if (base === 'M-Right') keys.push({ t: 'key', v: 'Right', m: MOD.alt | sh })
    else if (base === 'DocStart') keys.push({ t: 'key', v: 'Up', m: MOD.meta | sh })
    else if (base === 'DocEnd') keys.push({ t: 'key', v: 'Down', m: MOD.meta | sh })
    else if (base === 'Marked') keys.push({ t: 'marked', v: arg })
    else if (base === 'Commit') keys.push({ t: 'commit', v: arg })
    else if (base === 'Paste') keys.push({ t: 'paste', v: arg })
    else if (base === 'Undo') keys.push({ t: 'key', v: 'z', m: MOD.meta })
    else if (base === 'Redo') keys.push({ t: 'key', v: 'z', m: MOD.meta | MOD.shift })
    else if (base === 'SelectAll') keys.push({ t: 'key', v: 'a', m: MOD.meta })
    else if (base === 'TableOp') keys.push({ t: 'table', v: Number(arg) })
    else if (base === 'Fold') keys.push({ t: 'fold', v: true })
    else if (base === 'Unfold') keys.push({ t: 'fold', v: false })
    else throw new Error(`unknown key <${raw}>`)
  }
  return keys
}

const isDirective = (l) => l.startsWith('===') || l === 'before:' || l === 'after:' || l.startsWith('keys:') || l.startsWith('ref:') || l.startsWith('options:')

function blockText(lines) {
  const l = [...lines]
  while (l.length && l[l.length - 1] === '') l.pop()
  const nl = l[l.length - 1] === '⏎'
  if (nl) l.pop()
  return l.join('\n') + (nl ? '\n' : '')
}

function parseCases(src) {
  const lines = src.split('\n')
  const cases = []
  let i = 0
  while (i < lines.length) {
    if (!lines[i].startsWith('===')) {
      i++
      continue
    }
    const c = { line: i + 1, title: lines[i].replace(/^=+/, '').trim(), options: {}, before: '', after: '', keys: [] }
    i++
    while (i < lines.length && !lines[i].startsWith('===')) {
      const l = lines[i]
      if (l.startsWith('options:')) {
        for (const kv of l.slice(8).split(' ').filter(Boolean)) {
          const [k, v] = kv.split('=')
          c.options[k] = v ?? 'on'
        }
        i++
      } else if (l.startsWith('keys:')) {
        c.keysRaw = l.slice(5).replace(/^ +| +$/g, '')
        i++
      } else if (l === 'before:' || l === 'after:') {
        i++
        const start = i
        while (i < lines.length && !isDirective(lines[i])) i++
        c[l === 'before:' ? 'before' : 'after'] = blockText(lines.slice(start, i))
      } else i++
    }
    cases.push(c)
  }
  return cases
}

if (SUITES.includes('cases')) {
  let pass = 0
  let fail = 0
  const dir = join(ROOT, CASES)
  const files = (await stat(dir)).isDirectory() ? (await readdir(dir)).filter((f) => f.endsWith('.cases')).sort().map((f) => join(dir, f)) : [dir]
  for (const file of files) {
    const name = file.split('/').pop()
    for (const c of parseCases(await readFile(file, 'utf8'))) {
      if (ONLY && !c.title.includes(ONLY)) continue
      const problems = []
      try {
        const keys = parseKeys(c.keysRaw ?? '')
        const p0 = await evaluate(`T.setupCase(${JSON.stringify(c)})`)
        if (p0) problems.push(p0)
        if (!(await evaluate('T.focused()'))) problems.push('the view does not have focus')
        let composing = false
        for (const [n, k] of keys.entries()) {
          switch (k.t) {
            case 'key':
              await key(k.v, k.m)
              break
            case 'type':
              if (k.v === '\t') await key('Tab')
              else if (k.v === '\n') await key('Enter')
              else if (composing) {
                await S('Input.insertText', { text: k.v })
                composing = false
              } else await typeChar(k.v)
              break
            case 'commit':
              if (k.v === '\t') await key('Tab')
              else await S('Input.insertText', { text: k.v })
              composing = false
              break
            case 'marked':
              await S('Input.imeSetComposition', { text: k.v, selectionStart: k.v.length, selectionEnd: k.v.length })
              composing = k.v.length > 0
              if (composing) {
                const m = await evaluate('T.view().engine.markedRange')
                if (!m || m.length !== k.v.length) problems.push(`after key ${n + 1}: the input method's text is not marked (${JSON.stringify(m)})`)
              }
              break
            case 'paste':
              await evaluate(`T.paste(${JSON.stringify(k.v)})`)
              break
            case 'table':
              await evaluate(`T.tableOp(${k.v})`)
              break
            case 'fold':
              await evaluate(`T.fold(${k.v})`)
              break
          }
          const bad = await evaluate('T.caretOk()')
          if (bad) problems.push(`after key ${n + 1}: ${bad}`)
        }
        problems.push(...(await evaluate(`T.result(${JSON.stringify(c.after)})`)))
      } catch (err) {
        problems.push('crashed: ' + err.message)
      }
      if (problems.length) {
        fail++
        console.log(`✗ ${name}: ${c.title} (line ${c.line})\n` + problems.map((p) => '  - ' + p).join('\n'))
      } else {
        pass++
        if (args.includes('--verbose')) console.log(`✓ ${name}: ${c.title}`)
      }
    }
  }
  failed += fail
  console.log(`web key-path scenarios: ${pass} passed, ${fail} failed`)
}

// ---- screenshots ----

async function shot(file, opts) {
  const info = await evaluate(`T.show(${JSON.stringify(SHOT_FILE)}, ${JSON.stringify({ mode: SHOT_MODE, ...opts })})`)
  const { data } = await S('Page.captureScreenshot', { format: 'png', clip: { x: 0, y: 0, width: opts.width, height: opts.height, scale: 1 } })
  await writeFile(join(SHOTS, file), Buffer.from(data, 'base64'))
  return info
}

if (SUITES.includes('shots')) {
  await mkdir(SHOTS, { recursive: true })
  const light = await shot('web-light.png', { width: 860, height: 900 })
  console.log('web-light.png', JSON.stringify(light))
  console.log('web-dark.png', JSON.stringify(await shot('web-dark.png', { width: 860, height: 900, dark: true, scrollTo: 900 })))
  console.log('web-editing.png', JSON.stringify(await shot('web-editing.png', { width: 860, height: 400, find: '中英文混排' })))
  const ms = await evaluate('T.timeDraw(30)')
  console.log(`draw: ${ms.toFixed(2)} ms per frame (860 × 400, scrolling through samples/demo.md)`)
  console.log('screenshots in', SHOTS)
}

chrome.kill()
server.close()
await rm(profile, { recursive: true, force: true }).catch(() => {})
process.exit(failed ? 1 : 0)
