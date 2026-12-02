import AppKit

/// Draws one custom block language (see `crates/mdcore/src/custom.rs`): the engine asks for
/// the height at a width, then the host places the view over the reserved rectangle. A new
/// source (an edit) comes as a new view, so views can treat their source as fixed.
protocol CustomBlockProvider: AnyObject {
    func height(source: String, width: CGFloat) -> CGFloat
    func makeView(source: String, width: CGFloat) -> NSView
}

/// The host half of custom blocks: answers the engine's measurements and keeps one view per
/// visible block inside the document view (so they scroll with it). Views that do not handle
/// mouse clicks pass them on to the document view, which then puts the caret in the block's
/// source. Main thread only.
final class CustomBlockHost {
    private let engine: MdEngineRef
    private var providers: [String: CustomBlockProvider] = [:]
    private var views: [UInt32: NSView] = [:]

    init(engine: MdEngineRef) {
        self.engine = engine
    }

    func register(_ lang: String, _ provider: CustomBlockProvider) {
        providers[lang.lowercased()] = provider
        engine.registerCustom(lang)
    }

    /// Answers new measurement requests. True when a height was reported (lay out again).
    @discardableResult
    func serve() -> Bool {
        var changed = false
        while let r = engine.nextCustomRequest() {
            let h = providers[r.lang.lowercased()]?.height(source: r.source, width: r.width) ?? 0
            engine.setCustomHeight(r.id, h)
            changed = true
        }
        return changed
    }

    /// Puts a view on every custom block (in document coordinates of `container`), reusing the
    /// views of blocks that are still there and removing the others.
    func sync(in container: NSView) {
        let frames = engine.customFrames()
        var keep = Set<UInt32>()
        for f in frames {
            keep.insert(f.id)
            let view: NSView
            if let v = views[f.id] {
                view = v
            } else {
                guard let info = engine.customInfo(f.id), let p = providers[info.lang.lowercased()] else { continue }
                view = p.makeView(source: info.source, width: f.rect.width)
                views[f.id] = view
                container.addSubview(view)
            }
            if view.frame != f.rect { view.frame = f.rect }
        }
        for (id, v) in views where !keep.contains(id) {
            v.removeFromSuperview()
            views[id] = nil
        }
    }

    /// Draws the blocks' views into an offscreen context (snapshots); `ctx` in document coordinates, y down.
    func drawStatic(in ctx: CGContext, visible: CGRect, dark: Bool) {
        // Offscreen there is no window appearance: system colours (labelColor …) need one.
        let appearance = NSAppearance(named: dark ? .darkAqua : .aqua) ?? NSAppearance.currentDrawing()
        for f in engine.customFrames() where f.rect.intersects(visible) {
            guard let info = engine.customInfo(f.id), let p = providers[info.lang.lowercased()] else { continue }
            let view = p.makeView(source: info.source, width: f.rect.width)
            view.frame = CGRect(origin: .zero, size: f.rect.size)
            ctx.saveGState()
            ctx.translateBy(x: f.rect.minX, y: f.rect.minY)
            if !view.isFlipped {
                ctx.translateBy(x: 0, y: f.rect.height)
                ctx.scaleBy(x: 1, y: -1)
            }
            let ns = NSGraphicsContext(cgContext: ctx, flipped: view.isFlipped)
            NSGraphicsContext.saveGraphicsState()
            NSGraphicsContext.current = ns
            appearance.performAsCurrentDrawingAppearance { view.draw(view.bounds) }
            NSGraphicsContext.restoreGraphicsState()
            ctx.restoreGState()
        }
    }
}

/// Tests: every block of the language measures `height` and shows an empty view.
final class FixedHeightProvider: CustomBlockProvider {
    let fixed: CGFloat
    init(height: CGFloat) { fixed = height }
    func height(source: String, width: CGFloat) -> CGFloat { fixed }
    func makeView(source: String, width: CGFloat) -> NSView { NSView() }
}

/// Demo language ```swatch: one colour per line, `#RRGGBB name`, drawn as chips.
final class SwatchProvider: CustomBlockProvider {
    static let rowHeight: CGFloat = 30, pad: CGFloat = 10

    static func parse(_ source: String) -> [(NSColor, String)] {
        source.split(separator: "\n").compactMap { line in
            let parts = line.trimmingCharacters(in: .whitespaces).split(separator: " ", maxSplits: 1).map(String.init)
            guard let hex = parts.first, hex.hasPrefix("#"), hex.count == 7, let v = UInt32(hex.dropFirst(), radix: 16) else { return nil }
            let c = NSColor(srgbRed: CGFloat(v >> 16 & 0xFF) / 255, green: CGFloat(v >> 8 & 0xFF) / 255, blue: CGFloat(v & 0xFF) / 255, alpha: 1)
            return (c, parts.count > 1 ? parts[1] : hex)
        }
    }

    func height(source: String, width: CGFloat) -> CGFloat {
        let n = Self.parse(source).count
        return n == 0 ? Self.rowHeight : CGFloat(n) * Self.rowHeight + 2 * Self.pad
    }

    func makeView(source: String, width: CGFloat) -> NSView {
        SwatchView(rows: Self.parse(source))
    }

    final class SwatchView: NSView {
        let rows: [(NSColor, String)]
        init(rows: [(NSColor, String)]) {
            self.rows = rows
            super.init(frame: .zero)
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError() }

        override var isFlipped: Bool { true }

        override func draw(_ dirtyRect: NSRect) {
            NSColor.quaternaryLabelColor.setStroke()
            let border = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: 6, yRadius: 6)
            border.stroke()
            let attrs: [NSAttributedString.Key: Any] = [.font: NSFont.systemFont(ofSize: 13), .foregroundColor: NSColor.labelColor]
            for (k, (color, name)) in rows.enumerated() {
                let y = SwatchProvider.pad + CGFloat(k) * SwatchProvider.rowHeight
                color.setFill()
                NSBezierPath(roundedRect: CGRect(x: SwatchProvider.pad, y: y + 4, width: 44, height: 22), xRadius: 5, yRadius: 5).fill()
                (name as NSString).draw(at: CGPoint(x: SwatchProvider.pad + 56, y: y + 6), withAttributes: attrs)
            }
        }
    }
}
