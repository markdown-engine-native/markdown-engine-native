import AppKit
import MarkdownEngineNative

/// Tests: every block of the language measures `height` and shows an empty view.
final class FixedHeightProvider: MDCustomBlockProvider {
    let fixed: CGFloat
    init(height: CGFloat) { fixed = height }
    func height(source: String, width: CGFloat) -> CGFloat { fixed }
    func makeView(source: String, width: CGFloat, context: MDCustomBlockContext) -> NSView { NSView() }
}

/// Demo language ```swatch: one colour per line, `#RRGGBB name`, drawn as chips.
final class SwatchProvider: MDCustomBlockProvider {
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

    func makeView(source: String, width: CGFloat, context: MDCustomBlockContext) -> NSView {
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
