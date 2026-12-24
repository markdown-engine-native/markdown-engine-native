#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// What a custom block's view may do with its block.
public struct MDCustomBlockContext {
    public let id: UInt32
    /// Writes new source for the block (one undo step). The block is measured again and gets a new view.
    public let replaceSource: (String) -> Void
    /// Puts the caret in the block's source (the source is then shown above the result).
    public let editSource: () -> Void
    /// The block's drawing changed size while its source did not (folded, expanded): the editor
    /// asks `height(source:width:)` again and lays out again; the content below moves. The view
    /// stays (only its frame changes), so state kept in it survives. Does nothing in read-only views.
    public let remeasure: () -> Void

    public init(id: UInt32, replaceSource: @escaping (String) -> Void, editSource: @escaping () -> Void,
                remeasure: @escaping () -> Void = {}) {
        self.id = id
        self.replaceSource = replaceSource
        self.editSource = editSource
        self.remeasure = remeasure
    }
}

/// Draws one custom block language (```anim, ```grapher …; see crates/mdcore/src/custom.rs). The
/// engine asks for the height at a width; editors place `makeView` over the reserved rectangle,
/// read-only views draw `snapshot`. A new source (an edit) always comes with a new view.
@MainActor
public protocol MDCustomBlockProvider: AnyObject {
    func height(source: String, width: CGFloat) -> CGFloat
    /// The interactive view shown over the block in an editor. Clicks it does not handle reach the
    /// editor, which then puts the caret in the block's source.
    func makeView(source: String, width: CGFloat, context: MDCustomBlockContext) -> MDView
    /// A still picture for read-only views. The default draws `makeView` offscreen.
    func snapshot(source: String, size: CGSize, appearance: MDAppearance) -> CGImage?
}

public extension MDCustomBlockProvider {
    func snapshot(source: String, size: CGSize, appearance: MDAppearance) -> CGImage? {
        let view = makeView(source: source, width: size.width, context: MDCustomBlockContext(id: 0, replaceSource: { _ in }, editSource: {}))
        return MDCustomBlocks.render(view, size: size, appearance: appearance)
    }
}

/// The host half of custom blocks: answers the engine's measurements, keeps one view per block
/// inside an editor view (so they scroll with it) or draws snapshots in a read-only view.
/// Main thread only.
@MainActor
public final class MDCustomBlocks {
    private let engine: MDEngine
    private var providers: [String: MDCustomBlockProvider] = [:]
    private var views: [UInt32: MDView] = [:]
    private var snapshots: [String: CGImage] = [:]
    /// Set by the view showing the blocks.
    var replaceSource: ((UInt32, String) -> Void)?
    var editSource: ((UInt32) -> Void)?
    var remeasure: ((UInt32) -> Void)?

    public init(engine: MDEngine) {
        self.engine = engine
    }

    public func register(_ lang: String, _ provider: MDCustomBlockProvider) {
        providers[lang.lowercased()] = provider
        engine.registerCustom(lang)
    }

    /// Answers new measurement requests. True when a height was reported (lay out again).
    @discardableResult
    public func serve() -> Bool {
        var changed = false
        while let r = engine.nextCustomRequest() {
            let h = providers[r.lang.lowercased()]?.height(source: r.source, width: r.width) ?? 0
            engine.setCustomHeight(r.id, h)
            changed = true
        }
        return changed
    }

    /// Puts a view on every custom block (in `container`'s coordinates = document coordinates),
    /// reusing the views of blocks still there and removing the others.
    public func sync(in container: MDView) {
        var keep = Set<UInt32>()
        for f in engine.customFrames() {
            keep.insert(f.id)
            let view: MDView
            if let v = views[f.id] {
                view = v
            } else {
                guard let info = engine.customInfo(f.id), let p = providers[info.lang.lowercased()] else { continue }
                let id = f.id
                let ctx = MDCustomBlockContext(
                    id: id,
                    replaceSource: { [weak self] s in self?.replaceSource?(id, s) },
                    editSource: { [weak self] in self?.editSource?(id) },
                    remeasure: { [weak self] in self?.remeasure?(id) })
                view = p.makeView(source: info.source, width: f.rect.width, context: ctx)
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

    /// Removes every view (the editor is going away or the document was replaced).
    public func removeViews() {
        views.values.forEach { $0.removeFromSuperview() }
        views = [:]
    }

    /// Draws snapshots of the blocks intersecting `visible` (document coordinates, y down) —
    /// what read-only views and offscreen pictures use.
    public func drawSnapshots(in ctx: CGContext, visible: CGRect, appearance: MDAppearance) {
        #if os(macOS)
        let look = appearance.name.rawValue
        #else
        let look = appearance.userInterfaceStyle == .dark ? "dark" : "light"
        #endif
        for f in engine.customFrames() where f.rect.intersects(visible) {
            guard let info = engine.customInfo(f.id), let p = providers[info.lang.lowercased()] else { continue }
            let key = "\(f.id)/\(Int(f.rect.width))x\(Int(f.rect.height))/\(look)"
            let image: CGImage
            if let cached = snapshots[key] {
                image = cached
            } else {
                guard let made = p.snapshot(source: info.source, size: f.rect.size, appearance: appearance) else { continue }
                snapshots[key] = made
                image = made
            }
            ctx.saveGState()
            ctx.translateBy(x: f.rect.minX, y: f.rect.maxY)
            ctx.scaleBy(x: 1, y: -1)
            ctx.draw(image, in: CGRect(origin: .zero, size: f.rect.size))
            ctx.restoreGState()
        }
    }

    func dropSnapshots() { snapshots = [:] }

    /// A view drawn offscreen at `size` (Retina scale) under `appearance`.
    /// Drawn into its own bitmap (not through the window's display machinery), so it also works
    /// while another view is drawing.
    public static func render(_ view: MDView, size: CGSize, appearance: MDAppearance, scale: CGFloat = 2) -> CGImage? {
        guard size.width >= 1, size.height >= 1,
              let space = CGColorSpace(name: CGColorSpace.sRGB),
              let ctx = CGContext(data: nil, width: Int((size.width * scale).rounded(.up)), height: Int((size.height * scale).rounded(.up)),
                                  bitsPerComponent: 8, bytesPerRow: 0, space: space,
                                  bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { return nil }
        view.frame = CGRect(origin: .zero, size: size)
        #if os(macOS)
        view.appearance = appearance
        view.layoutSubtreeIfNeeded()
        ctx.scaleBy(x: scale, y: scale)
        let ns = NSGraphicsContext(cgContext: ctx, flipped: false)
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = ns
        appearance.performAsCurrentDrawingAppearance { view.displayIgnoringOpacity(view.bounds, in: ns) }
        NSGraphicsContext.restoreGraphicsState()
        #else
        view.overrideUserInterfaceStyle = appearance.userInterfaceStyle
        view.setNeedsLayout()
        view.layoutIfNeeded()
        // UIKit draws with y pointing down.
        ctx.translateBy(x: 0, y: CGFloat(ctx.height))
        ctx.scaleBy(x: scale, y: -scale)
        view.traitCollection.performAsCurrent { view.layer.render(in: ctx) }
        #endif
        return ctx.makeImage()
    }
}
