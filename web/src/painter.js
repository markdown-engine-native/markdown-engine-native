// Draws the engine's draw commands on a 2D canvas.
//
// The canvas cannot draw a glyph by its id, so each glyph is drawn from its outline (the very face
// the engine shaped with), built once as a Path2D in ems and scaled to the run's size. Positions
// and line breaks are therefore exactly the engine's, in every browser.

import { CMD, CMD_SIZE, PATH_OP_SIZE } from './core.js'

const colorCache = new Map()

/** 0xRRGGBBAA → CSS colour. */
export function css(rgba) {
  rgba >>>= 0
  let s = colorCache.get(rgba)
  if (!s) {
    s = `rgba(${rgba >>> 24},${(rgba >>> 16) & 255},${(rgba >>> 8) & 255},${((rgba & 255) / 255).toFixed(3)})`
    if (colorCache.size > 512) colorCache.clear()
    colorCache.set(rgba, s)
  }
  return s
}

export class MdPainter {
  /** @param {import('./core.js').MdEngine} engine */
  constructor(engine) {
    this.engine = engine
    this.core = engine.core
    /** (font << 16 | glyph) → Path2D | null */
    this.glyphs = new Map()
    /** Pictures for image commands: id → CanvasImageSource | null (a placeholder is drawn). */
    this.image = null
    /** Image ids drawn by the last `draw`. */
    this.drawnImages = new Set()
    this.placeholder = 'rgba(128,128,128,0.12)'
  }

  /** Forget glyph paths (the engine's fonts changed). */
  clear() {
    this.glyphs.clear()
  }

  glyphPath(font, gid) {
    const key = font * 65536 + gid
    let p = this.glyphs.get(key)
    if (p === undefined) {
      const o = this.engine.glyphOutline(font, gid)
      p = o ? buildPath(this.core, o.ptr, o.count) : null
      this.glyphs.set(key, p)
    }
    return p
  }

  /**
   * Draws `list` (from engine.paint) on ctx. Document point (x, y) lands on device pixel
   * ((x - ox) * scale, (y - oy) * scale).
   */
  draw(ctx, list, scale, ox, oy) {
    const c = this.core
    const base = () => ctx.setTransform(scale, 0, 0, scale, -ox * scale, -oy * scale)
    base()
    this.drawnImages.clear()
    // Read everything first: building a glyph path calls into the engine, which may move memory.
    const cmds = []
    for (let i = 0; i < list.count; i++) {
      const o = list.cmds + i * CMD_SIZE
      cmds.push({
        kind: c.u32(o), color: c.u32(o + 4), font: c.u32(o + 8), start: c.u32(o + 12), count: c.u32(o + 16), flags: c.u32(o + 20),
        x: c.f32(o + 24), y: c.f32(o + 28), w: c.f32(o + 32), h: c.f32(o + 36), size: c.f32(o + 40), radius: c.f32(o + 44),
      })
    }
    const ids = new Uint16Array(list.glyphCount)
    const pos = new Float32Array(list.glyphCount * 2)
    if (list.glyphCount) {
      const dv = c.dv
      for (let k = 0; k < list.glyphCount; k++) {
        ids[k] = dv.getUint16(list.glyphIds + k * 2, true)
        pos[2 * k] = dv.getFloat32(list.glyphPos + k * 8, true)
        pos[2 * k + 1] = dv.getFloat32(list.glyphPos + k * 8 + 4, true)
      }
    }
    const paths = new Map()
    for (const m of cmds) {
      if (m.kind === CMD.FILL_PATH || m.kind === CMD.STROKE_PATH) paths.set(m.start, buildPath(c, list.pathOps + m.start * PATH_OP_SIZE, m.count))
    }

    for (const m of cmds) {
      switch (m.kind) {
        case CMD.GLYPHS: {
          ctx.fillStyle = css(m.color)
          const bold = (m.flags & 1) !== 0
          if (bold) {
            ctx.strokeStyle = ctx.fillStyle
            ctx.lineJoin = 'round'
            ctx.lineWidth = 1 / 24
          }
          const k = scale * m.size
          const skew = m.radius ? -Math.tan((m.radius * Math.PI) / 180) : 0
          for (let g = m.start; g < m.start + m.count; g++) {
            const p = this.glyphPath(m.font, ids[g])
            if (!p) continue
            ctx.setTransform(k, 0, skew * k, k, (pos[2 * g] - ox) * scale, (pos[2 * g + 1] - oy) * scale)
            ctx.fill(p)
            if (bold) ctx.stroke(p)
          }
          base()
          break
        }
        case CMD.FILL_RECT:
          ctx.fillStyle = css(m.color)
          if (m.radius > 0) {
            ctx.beginPath()
            ctx.roundRect(m.x, m.y, m.w, m.h, m.radius)
            ctx.fill()
          } else {
            ctx.fillRect(m.x, m.y, m.w, m.h)
          }
          break
        case CMD.STROKE_RECT:
          ctx.strokeStyle = css(m.color)
          ctx.lineWidth = m.size
          ctx.beginPath()
          if (m.radius > 0) ctx.roundRect(m.x, m.y, m.w, m.h, m.radius)
          else ctx.rect(m.x, m.y, m.w, m.h)
          ctx.stroke()
          break
        case CMD.LINE:
          ctx.strokeStyle = css(m.color)
          ctx.lineWidth = m.size
          ctx.lineCap = 'butt'
          ctx.beginPath()
          ctx.moveTo(m.x, m.y)
          ctx.lineTo(m.w, m.h)
          ctx.stroke()
          break
        case CMD.FILL_PATH:
          ctx.fillStyle = css(m.color)
          ctx.fill(paths.get(m.start))
          break
        case CMD.STROKE_PATH:
          ctx.strokeStyle = css(m.color)
          ctx.lineWidth = m.size
          ctx.lineCap = 'round'
          ctx.lineJoin = 'round'
          ctx.stroke(paths.get(m.start))
          break
        case CMD.IMAGE: {
          const img = this.image ? this.image(m.font) : null
          if (img) {
            ctx.drawImage(img, m.x, m.y, m.w, m.h)
            this.drawnImages.add(m.font)
          } else {
            ctx.fillStyle = this.placeholder
            ctx.fillRect(m.x, m.y, m.w, m.h)
          }
          break
        }
        case CMD.CLIP:
          ctx.save()
          ctx.beginPath()
          ctx.rect(m.x, m.y, m.w, m.h)
          ctx.clip()
          break
        case CMD.UNCLIP:
          ctx.restore()
          base()
          break
        // CMD.CUSTOM: the host's own elements are placed there by the view.
      }
    }
  }
}

function buildPath(c, ptr, count) {
  const p = new Path2D()
  const dv = c.dv
  for (let k = 0; k < count; k++) {
    const o = ptr + k * PATH_OP_SIZE
    const x = dv.getFloat32(o + 4, true)
    const y = dv.getFloat32(o + 8, true)
    switch (dv.getUint32(o, true)) {
      case 0: p.moveTo(x, y); break
      case 1: p.lineTo(x, y); break
      case 2: p.quadraticCurveTo(dv.getFloat32(o + 12, true), dv.getFloat32(o + 16, true), x, y); break
      case 3: p.bezierCurveTo(dv.getFloat32(o + 12, true), dv.getFloat32(o + 16, true), dv.getFloat32(o + 20, true), dv.getFloat32(o + 24, true), x, y); break
      case 4: p.closePath(); break
    }
  }
  return p
}
