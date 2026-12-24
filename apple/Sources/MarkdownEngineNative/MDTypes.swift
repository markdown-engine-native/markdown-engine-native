import CoreGraphics
import Foundation

// Types both the macOS and the iOS views use.

public enum MDFindAction {
    case show, next, previous, useSelection
}

/// What the host says about a `[[target]]`.
public struct MDWikiInfo {
    /// Missing targets are drawn grey.
    public var exists: Bool
    /// Shown instead of the target when no alias is written (`[[书名#page=152]]` → `p.152`).
    public var display: String?
    /// Hover text.
    public var tooltip: String?

    public init(exists: Bool = true, display: String? = nil, tooltip: String? = nil) {
        self.exists = exists
        self.display = display
        self.tooltip = tooltip
    }
}

/// An image pasted or dropped into the editor (see `MarkdownEditorView.onPasteImage`).
public struct MDPastedImage {
    /// The picture's bytes when it came as data (a screenshot, Copy Image in a browser).
    public let data: Data?
    /// The file when an image file was copied or dropped from Finder.
    public let fileURL: URL?
    /// Extension for a file name: "png", "jpg", "gif" … (screenshots: "png").
    public let fileExtension: String
}

/// Where a context menu was asked for (passed to `menuCustomizer`).
public struct MDMenuContext {
    /// The point in the view (= document) coordinates.
    public let point: CGPoint
    /// UTF-16 position of the text under the point; nil when the point is not on text.
    public let position: Int?
    /// The link under the point, if any.
    public let link: MDEngine.Link?
}

extension MDEngine {
    /// What a right-click (iOS: the edit menu) at `p` is on (shared by both views).
    func menuContext(at p: CGPoint) -> MDMenuContext {
        let i = index(at: p)
        let around = [NSRange(location: i, length: 1), NSRange(location: max(i - 1, 0), length: 1)]
        let onText = around.contains { r in rangeRects(r).contains { $0.insetBy(dx: -1, dy: -1).contains(p) } }
        return MDMenuContext(point: p, position: onText ? i : nil, link: link(at: p))
    }
}

/// A picture that was clicked (see `onImageClick` on the views).
public struct MDImageClick {
    /// The engine's image id (`MDImageLoader.viewerImage(_:)` gives a full-size copy).
    public let id: UInt32
    /// The source as written in the document (`img/cat.png`, a web address …).
    public let source: String
    /// Where the picture is drawn, in the view's coordinates.
    public let rect: CGRect
}
