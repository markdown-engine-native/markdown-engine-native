import AppKit

/// A picture that was clicked (see `onImageClick` on the views).
public struct MDImageClick {
    /// The engine's image id (`MDImageLoader.viewerImage(_:)` gives a full-size copy).
    public let id: UInt32
    /// The source as written in the document (`img/cat.png`, a web address …).
    public let source: String
    /// Where the picture is drawn, in the view's coordinates.
    public let rect: CGRect
}

/// The built-in picture viewer: the picture in a window of its own, fitted to the screen, zoomed
/// with a pinch, ⌘+ / ⌘− or ⌘0 (actual size), moved by scrolling; animated pictures play. Esc
/// or the close button closes it.
@MainActor
public enum MDImageViewer {
    private static var open: [NSWindow] = []
    /// Off: the viewer's windows are made but not put on screen (automated tests).
    public static var showsWindows = true

    /// Shows `image` (titled `title`) over `view`'s window.
    public static func show(_ image: NSImage, title: String, from view: NSView?) {
        let size = image.size.width > 0 && image.size.height > 0 ? image.size : CGSize(width: 400, height: 300)
        let screen = (view?.window?.screen ?? NSScreen.main)?.visibleFrame ?? CGRect(x: 0, y: 0, width: 1200, height: 800)
        let fit = min(1, screen.width * 0.85 / size.width, screen.height * 0.85 / size.height)
        let content = CGSize(width: max(240, size.width * fit), height: max(160, size.height * fit))

        let imageView = NSImageView(frame: CGRect(origin: .zero, size: size))
        imageView.image = image
        imageView.imageScaling = .scaleProportionallyUpOrDown
        imageView.animates = true
        let scroll = ZoomView(frame: CGRect(origin: .zero, size: content))
        scroll.documentView = imageView
        scroll.allowsMagnification = true
        scroll.minMagnification = 0.05
        scroll.maxMagnification = 8
        scroll.hasVerticalScroller = true
        scroll.hasHorizontalScroller = true
        scroll.autohidesScrollers = true
        scroll.drawsBackground = true
        scroll.backgroundColor = .windowBackgroundColor
        scroll.magnification = fit

        let w = ViewerWindow(contentRect: CGRect(origin: .zero, size: content), styleMask: [.titled, .closable, .resizable, .miniaturizable], backing: .buffered, defer: false)
        w.title = title
        w.contentView = scroll
        w.isReleasedWhenClosed = false
        if let parent = view?.window {
            let f = parent.frame
            w.setFrameOrigin(CGPoint(x: f.midX - w.frame.width / 2, y: f.midY - w.frame.height / 2))
        } else {
            w.center()
        }
        open.append(w)
        NotificationCenter.default.addObserver(forName: NSWindow.willCloseNotification, object: w, queue: .main) { note in
            MainActor.assumeIsolated {
                open.removeAll { $0 === note.object as? NSWindow }
            }
        }
        if showsWindows {
            w.makeKeyAndOrderFront(nil)
        }
    }

    /// What the views do with a click on picture `id` at `rect`: the host's `handler` first, then
    /// the built-in viewer (with the loader's full-size copy).
    static func clicked(_ id: UInt32, rect: CGRect, engine: MDEngine, images: MDImageLoader?, handler: ((MDImageClick) -> Bool)?, from view: NSView) {
        let source = engine.imageSource(id) ?? ""
        if handler?(MDImageClick(id: id, source: source, rect: rect)) == true { return }
        guard let image = images?.viewerImage(id) else { return }
        let name = (source as NSString).lastPathComponent
        show(image, title: name.isEmpty ? source : name, from: view)
    }

    /// The viewer windows open now (e.g. to close them when the document goes away).
    public static var windows: [NSWindow] { open }
}

/// Esc closes the viewer.
private final class ViewerWindow: NSWindow {
    override func cancelOperation(_ sender: Any?) {
        close()
    }
}

/// ⌘+ / ⌘− / ⌘0 zoom.
private final class ZoomView: NSScrollView {
    override var acceptsFirstResponder: Bool { true }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        guard event.modifierFlags.contains(.command) else { return super.performKeyEquivalent(with: event) }
        switch event.charactersIgnoringModifiers {
        case "=", "+": magnification = min(maxMagnification, magnification * 1.25)
        case "-": magnification = max(minMagnification, magnification / 1.25)
        case "0": magnification = 1
        default: return super.performKeyEquivalent(with: event)
        }
        return true
    }
}
