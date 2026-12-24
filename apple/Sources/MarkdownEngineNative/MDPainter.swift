import CMarkdownEngineNative
import CoreGraphics
import CoreText
import Foundation

/// Native font objects for the engine's font ids. The font bytes belong to the Rust engine (it
/// keeps them alive as long as it lives), so they are wrapped without copying.
public final class MDFontCache {
    private let engine: MDEngine
    private var descriptors: [UInt32: CTFontDescriptor] = [:]
    private var fonts: [UInt64: CTFont] = [:]

    public init(engine: MDEngine) {
        self.engine = engine
    }

    public func font(_ id: UInt32, size: CGFloat) -> CTFont? {
        let key = UInt64(id) << 32 | UInt64(Float(size).bitPattern)
        if let f = fonts[key] { return f }
        guard let desc = descriptor(id) else { return nil }
        let f = CTFontCreateWithFontDescriptor(desc, size, nil)
        fonts[key] = f
        return f
    }

    private func descriptor(_ id: UInt32) -> CTFontDescriptor? {
        if let d = descriptors[id] { return d }
        guard let info = engine.font(id), let bytes = info.data else { return nil }
        var d: CTFontDescriptor
        if let name = MDSystemFonts.drawnWith(bytes, info.len) {
            // Laid out with a copy without outlines: the system's own font draws it.
            d = CTFontDescriptorCreateWithNameAndSize(name as CFString, 0)
        } else {
            guard let data = CFDataCreateWithBytesNoCopy(nil, bytes, info.len, kCFAllocatorNull) else { return nil }
            let all = CTFontManagerCreateFontDescriptorsFromData(data) as NSArray
            guard all.count > 0 else { return nil }
            d = all[min(Int(info.index), all.count - 1)] as! CTFontDescriptor
        }
        for k in 0..<Int(info.var_count) {
            d = CTFontDescriptorCreateCopyWithVariation(d, NSNumber(value: info.var_tags[k]) as CFNumber, CGFloat(info.var_values[k]))
        }
        descriptors[id] = d
        return d
    }
}

/// Draws the engine's flat command list with Core Graphics / Core Text.
public enum MDPainter {
    private enum Kind: UInt32 {
        case glyphs = 1, fillRect, strokeRect, line, fillPath, strokePath, image, custom, clip, unclip, icon
    }

    private static var colors: [UInt32: CGColor] = [:]

    public static func color(_ rgba: UInt32) -> CGColor {
        if let c = colors[rgba] { return c }
        let f = { (shift: UInt32) in CGFloat((rgba >> shift) & 0xFF) / 255 }
        let c = CGColor(srgbRed: f(24), green: f(16), blue: f(8), alpha: f(0))
        colors[rgba] = c
        return c
    }

    public static func draw(_ list: MdPaintList, in ctx: CGContext, fonts: MDFontCache, images: MDImageLoader? = nil) {
        draw(list, in: ctx, fonts: fonts, images: images, icons: nil)
    }

    /// `ink`: only the text, formulas, pictures and icons, every glyph and line in that colour (RGBA)
    /// and no backgrounds, rules or underlines (the system's find indicator: dark text on its light
    /// yellow, in light and dark mode alike).
    static func draw(_ list: MdPaintList, in ctx: CGContext, fonts: MDFontCache, images: MDImageLoader?, icons: MDLinkIcons?, ink: UInt32? = nil) {
        guard let cmds = list.cmds else { return }
        var positions: [CGPoint] = []
        for i in 0..<list.cmd_count {
            var c = cmds[i]
            if let ink {
                switch Kind(rawValue: c.kind) {
                case .fillRect, .strokeRect, .line: continue
                default: c.color = ink
                }
            }
            switch Kind(rawValue: c.kind) {
            case .glyphs:
                drawGlyphs(c, list, ctx, fonts, &positions)
            case .fillRect:
                ctx.setFillColor(color(c.color))
                ctx.addPath(rectPath(c))
                ctx.fillPath()
            case .strokeRect:
                ctx.setStrokeColor(color(c.color))
                ctx.setLineWidth(CGFloat(c.size))
                ctx.addPath(rectPath(c))
                ctx.strokePath()
            case .line:
                ctx.setStrokeColor(color(c.color))
                ctx.setLineWidth(CGFloat(c.size))
                ctx.move(to: CGPoint(x: CGFloat(c.x), y: CGFloat(c.y)))
                ctx.addLine(to: CGPoint(x: CGFloat(c.w), y: CGFloat(c.h)))
                ctx.strokePath()
            case .fillPath, .strokePath:
                guard let ops = list.path_ops else { continue }
                let path = CGMutablePath()
                for k in Int(c.start)..<Int(c.start + c.count) {
                    let o = ops[k]
                    let p = CGPoint(x: CGFloat(o.x), y: CGFloat(o.y))
                    switch o.op {
                    case 0: path.move(to: p)
                    case 1: path.addLine(to: p)
                    case 2: path.addQuadCurve(to: p, control: CGPoint(x: CGFloat(o.x1), y: CGFloat(o.y1)))
                    case 3: path.addCurve(to: p, control1: CGPoint(x: CGFloat(o.x1), y: CGFloat(o.y1)),
                                          control2: CGPoint(x: CGFloat(o.x2), y: CGFloat(o.y2)))
                    case 4: path.closeSubpath()
                    default: break
                    }
                }
                ctx.addPath(path)
                if c.kind == Kind.fillPath.rawValue {
                    ctx.setFillColor(color(c.color))
                    ctx.fillPath()
                } else {
                    ctx.setStrokeColor(color(c.color))
                    ctx.setLineWidth(CGFloat(c.size))
                    ctx.setLineCap(.round)
                    ctx.setLineJoin(.round)
                    ctx.strokePath()
                }
            case .image:
                let rect = CGRect(x: CGFloat(c.x), y: CGFloat(c.y), width: CGFloat(c.w), height: CGFloat(c.h))
                if let svg = images?.vector(c.font) {
                    // Vectors: drawn at whatever size and scale (the context is flipped).
                    drawPlatformImage(svg, in: rect, ctx)
                } else if let img = images?.picture(c.font) {
                    // The view is flipped; images are drawn y-up.
                    ctx.saveGState()
                    ctx.interpolationQuality = .high
                    ctx.translateBy(x: rect.minX, y: rect.maxY)
                    ctx.scaleBy(x: 1, y: -1)
                    ctx.draw(img, in: CGRect(origin: .zero, size: rect.size))
                    ctx.restoreGState()
                    images?.drew(c.font, in: rect)
                } else {
                    // Sized but not drawable (test sizes, a file that changed since): a frame.
                    ctx.setFillColor(CGColor(gray: 0.5, alpha: 0.12))
                    ctx.fill(rect)
                    ctx.setStrokeColor(CGColor(gray: 0.5, alpha: 0.4))
                    ctx.setLineWidth(1)
                    ctx.stroke(rect.insetBy(dx: 0.5, dy: 0.5))
                }
            case .custom:
                continue // drawn by the custom block's own view or snapshot (MDCustomBlocks)
            case .icon:
                let rect = CGRect(x: CGFloat(c.x), y: CGFloat(c.y), width: CGFloat(c.w), height: CGFloat(c.h))
                icons?.draw(c.font, in: rect, linkColor: c.color, ctx: ctx)
            case .clip:
                // A table or block formula wider than the text column: only its part inside the column.
                ctx.saveGState()
                ctx.clip(to: CGRect(x: CGFloat(c.x), y: CGFloat(c.y), width: CGFloat(c.w), height: CGFloat(c.h)))
            case .unclip:
                ctx.restoreGState()
            case nil:
                continue
            }
        }
    }

    private static func rectPath(_ c: MdCmd) -> CGPath {
        let rect = CGRect(x: CGFloat(c.x), y: CGFloat(c.y), width: CGFloat(c.w), height: CGFloat(c.h))
        let r = min(CGFloat(c.radius), rect.width / 2, rect.height / 2)
        if r <= 0 { return CGPath(rect: rect, transform: nil) }
        return CGPath(roundedRect: rect, cornerWidth: r, cornerHeight: r, transform: nil)
    }

    private static func drawGlyphs(_ c: MdCmd, _ list: MdPaintList, _ ctx: CGContext, _ fonts: MDFontCache,
                                   _ positions: inout [CGPoint]) {
        guard let font = fonts.font(c.font, size: CGFloat(c.size)),
              let ids = list.glyph_ids, let pos = list.glyph_pos else { return }
        let n = Int(c.count), s = Int(c.start)
        ctx.saveGState()
        // The view is flipped (y down). Flip back so glyph outlines (y up) come out upright and
        // the text matrix can stay identity; positions are given as (x, -y) in this space.
        ctx.scaleBy(x: 1, y: -1)
        ctx.textMatrix = .identity
        ctx.setFillColor(color(c.color))
        if c.flags & 1 != 0 {
            ctx.setTextDrawingMode(.fillStroke)
            ctx.setStrokeColor(color(c.color))
            ctx.setLineWidth(CGFloat(c.size) / 28)
        }
        if c.radius != 0 {
            // Synthetic oblique: shear each glyph around its own origin.
            let shear = tan(CGFloat(c.radius) * .pi / 180)
            ctx.textMatrix = CGAffineTransform(a: 1, b: 0, c: shear, d: 1, tx: 0, ty: 0)
            var origin = CGPoint.zero
            for k in 0..<n {
                ctx.saveGState()
                ctx.translateBy(x: CGFloat(pos[2 * (s + k)]), y: -CGFloat(pos[2 * (s + k) + 1]))
                var g = ids[s + k]
                CTFontDrawGlyphs(font, &g, &origin, 1, ctx)
                ctx.restoreGState()
            }
        } else {
            positions.removeAll(keepingCapacity: true)
            for k in 0..<n {
                positions.append(CGPoint(x: CGFloat(pos[2 * (s + k)]), y: -CGFloat(pos[2 * (s + k) + 1])))
            }
            CTFontDrawGlyphs(font, ids + s, positions, n, ctx)
        }
        ctx.restoreGState()
    }
}
