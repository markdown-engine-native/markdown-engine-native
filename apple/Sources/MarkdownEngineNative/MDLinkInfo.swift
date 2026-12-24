#if os(macOS)
import AppKit
#else
import UIKit
#endif
import CMarkdownEngineNative

/// What the host says about an ordinary link `[text](address)` / `<address>` (`resolveLink`).
public struct MDLinkInfo {
    /// False: the link is drawn grey (as a missing `[[…]]`).
    public var exists: Bool
    /// Hover text over the link.
    public var tooltip: String?
    /// An SF Symbol drawn in front of the link's text (`checkmark.circle.fill`); nil = none.
    public var symbolName: String?
    /// The symbol's colour; nil = the link's colour.
    public var symbolColor: MDColor?

    public init(exists: Bool = true, tooltip: String? = nil, symbolName: String? = nil, symbolColor: MDColor? = nil) {
        self.exists = exists
        self.tooltip = tooltip
        self.symbolName = symbolName
        self.symbolColor = symbolColor
    }
}

/// A click on a link's address drawn as an icon (`MarkdownEditorView.collapseLinkURLs`).
public struct MDLinkURLClick {
    /// The whole `(address "title")` in the text, UTF-16.
    public let range: NSRange
    /// The address alone (no angle brackets, no title), UTF-16: write a new address back with
    /// `replace(urlRange, with:)` (the caret stays in the link, the address stays an icon).
    public let urlRange: NSRange
    /// The address as written (percent escapes kept).
    public let url: String
    /// The icon in the view's coordinates (anchor an `NSPopover` here).
    public let rect: CGRect

    public init(range: NSRange, urlRange: NSRange, url: String, rect: CGRect) {
        self.range = range
        self.urlRange = urlRange
        self.url = url
        self.rect = rect
    }
}

/// A collapsed long formula clicked, or Return pressed while it is selected
/// (`MarkdownEditorView.collapseLongMath`).
public struct MDMathClick {
    /// The TeX, without the `$` / `$$` (a block's lines without their `> ` / indent).
    public let tex: String
    /// The whole formula in the text (`$…$`, or the `$$` block's lines), UTF-16.
    public let range: NSRange
    /// The TeX between the delimiters as written, UTF-16. For an inline formula, or a block that
    /// is not in a quote or list, `replace(texRange, with:)` writes new TeX; `replaceMath(_:tex:)`
    /// works for every formula.
    public let texRange: NSRange
    /// A `$$` block (display style).
    public let isBlock: Bool
    /// The formula in the view's coordinates (anchor an `NSPopover` here).
    public let rect: CGRect

    public init(tex: String, range: NSRange, texRange: NSRange, isBlock: Bool, rect: CGRect) {
        self.tex = tex
        self.range = range
        self.texRange = texRange
        self.isBlock = isBlock
        self.rect = rect
    }
}

/// The host's answers about ordinary links, and their icons (shared by both views).
final class MDLinkIcons {
    private var infos: [UInt32: MDLinkInfo] = [:]
    private var symbols: [String: MDImage] = [:]

    /// Answers the engine's requests; true when it must lay out again.
    func serve(_ engine: MDEngine, _ resolve: ((String) -> MDLinkInfo?)?) -> Bool {
        guard let resolve else { return false }
        var any = false
        while let (id, target) = engine.nextLinkInfoRequest() {
            let info = resolve(target)
            infos[id] = info
            engine.setLinkInfo(id, exists: info?.exists ?? true, icon: info?.symbolName != nil, tooltip: info?.tooltip)
            any = true
        }
        return any
    }

    /// The engine forgot its answers (`linkInfoReset`): ids start over.
    func reset() {
        infos.removeAll()
    }

    /// Draws the icon for address `id` into `rect` (MD_CMD_ICON); `linkColor` is the link's colour.
    func draw(_ id: UInt32, in rect: CGRect, linkColor: UInt32, ctx: CGContext) {
        guard let info = infos[id], let name = info.symbolName else { return }
        #if os(macOS)
        let color = info.symbolColor ?? NSColor(cgColor: MDPainter.color(linkColor)) ?? .linkColor
        #else
        let color = info.symbolColor ?? UIColor(cgColor: MDPainter.color(linkColor))
        #endif
        guard let image = symbol(name, color: color, size: rect.height) else { return }
        // Fitted into the square, centred (symbols are not all square).
        let s = image.size
        let k = min(rect.width / max(s.width, 1), rect.height / max(s.height, 1))
        let fit = CGRect(x: rect.midX - s.width * k / 2, y: rect.midY - s.height * k / 2, width: s.width * k, height: s.height * k)
        drawPlatformImage(image, in: fit, ctx)
    }

    #if os(macOS)
    private func symbol(_ name: String, color: NSColor, size: CGFloat) -> NSImage? {
        let key = "\(name)|\(color.usingColorSpace(.sRGB)?.description ?? color.description)|\(size)"
        if let i = symbols[key] { return i }
        guard let base = NSImage(systemSymbolName: name, accessibilityDescription: nil) else { return nil }
        let shape = base.withSymbolConfiguration(NSImage.SymbolConfiguration(pointSize: size, weight: .regular)) ?? base
        // Drawn in one colour as a template: the inner mark of a filled symbol (the tick of
        // checkmark.circle.fill) stays a cut-out, readable on any background.
        let image = NSImage(size: shape.size, flipped: false) { r in
            shape.draw(in: r)
            color.set()
            r.fill(using: .sourceAtop)
            return true
        }
        symbols[key] = image
        return image
    }
    #else
    private func symbol(_ name: String, color: UIColor, size: CGFloat) -> UIImage? {
        let key = "\(name)|\(MDEngine.rgba(color))|\(size)"
        if let i = symbols[key] { return i }
        let config = UIImage.SymbolConfiguration(pointSize: size, weight: .regular)
        // One colour throughout, the inner mark of a filled symbol cut out (as on macOS).
        guard let image = UIImage(systemName: name, withConfiguration: config)?.withTintColor(color, renderingMode: .alwaysOriginal) else { return nil }
        symbols[key] = image
        return image
    }
    #endif
}

extension MDEngine {
    /// Hover text for what is under `p`: a link icon's whole address (percent escapes decoded),
    /// the host's text for a link or `[[…]]`, or a footnote's definition.
    func hoverText(at p: CGPoint, link: Link?, note: (position: Int, text: String)?) -> String? {
        if let u = linkURL(at: p) {
            let url = (source as NSString).substring(with: u.urlRange)
            return url.removingPercentEncoding ?? url
        }
        if let link {
            return link.kind == .wiki ? wikiTooltip(link.target) : linkInfoTooltip(link.target)
        }
        return note.flatMap { $0.text.isEmpty ? nil : $0.text }
    }
}
