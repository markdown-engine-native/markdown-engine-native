import AppKit
import ImageIO

/// The host half of image support (see `crates/mdcore/src/image.rs`): after each layout the
/// engine lists the image sources it met; this resolves them (relative to the document, absolute
/// paths, `file:` and `http(s):` URLs), reports each natural size, and decodes the pictures the
/// engine's image commands then ask for.
///
/// Local files are measured right away (only the header is read), so the first frame already has
/// the right layout; they are decoded on first draw. Web images load in the background and the
/// view lays out again when they arrive. Main thread only.
public final class MDImageLoader {
    public enum Mode {
        /// Load for real.
        case load
        /// Tests: every image has this natural size and is drawn as a grey box.
        case fixed(CGSize)
        /// Tests: nothing can be loaded.
        case missing
        /// Tests: never answer (placeholders stay).
        case none
    }

    private let engine: MDEngine
    public var mode: Mode
    /// Folder that relative sources are resolved against (the document's folder).
    public var baseURL: URL?
    /// Called on the main thread after a web image arrived (lay out again and redraw).
    public var onChange: (() -> Void)?
    /// Finds the file (or web address) for an image source, taking over from the built-in rule
    /// (relative to `baseURL`, absolute paths, `file:` / `http(s):`). Gets the source as written and
    /// `baseURL`; return nil when it cannot be found (drawn as a placeholder).
    public var resolve: ((String, URL?) -> URL?)?

    private var files: [UInt32: URL] = [:]
    private var pictures: [UInt32: CGImage] = [:]
    private var failedDecode: Set<UInt32> = []
    private var generation = 0

    /// Pictures are decoded at most this many pixels on the long side (enough for a Retina
    /// column; a 6000 px photo would otherwise take ~100 MB).
    private let maxPixels = 3000

    public init(engine: MDEngine, mode: Mode = .load) {
        self.engine = engine
        self.mode = mode
    }

    /// Another document: forget every source and picture.
    public func reset(baseURL: URL?) {
        self.baseURL = baseURL
        engine.imageReset()
        files = [:]
        pictures = [:]
        failedDecode = []
        generation += 1
    }

    /// Answers the engine's new requests. Returns true when a size was reported, i.e. the
    /// document must be laid out again before drawing.
    @discardableResult
    public func serve() -> Bool {
        var changed = false
        while let (id, source) = engine.nextImageRequest() {
            switch mode {
            case .none:
                continue
            case .missing:
                engine.setImageSize(id, .zero)
                changed = true
            case .fixed(let size):
                engine.setImageSize(id, size)
                changed = true
            case .load:
                guard let url = resolve.map({ $0(source, baseURL) }) ?? builtInResolve(source) else {
                    engine.setImageSize(id, .zero)
                    changed = true
                    continue
                }
                if url.isFileURL {
                    files[id] = url
                    engine.setImageSize(id, Self.pixelSize(of: url) ?? .zero)
                    changed = true
                } else {
                    fetch(id, url)
                }
            }
        }
        return changed
    }

    /// The picture for an image command, decoded on first use.
    public func picture(_ id: UInt32) -> CGImage? {
        if let p = pictures[id] { return p }
        guard !failedDecode.contains(id), let url = files[id],
              let src = CGImageSourceCreateWithURL(url as CFURL, nil),
              let img = decode(src)
        else {
            failedDecode.insert(id)
            return nil
        }
        pictures[id] = img
        return img
    }

    public var isFixed: Bool {
        if case .fixed = mode { return true }
        return false
    }

    // MARK: Resolving and loading

    /// The built-in rule: relative to `baseURL`, absolute / `~` paths, `file:` and `http(s):` addresses.
    public func builtInResolve(_ source: String) -> URL? {
        let s = source.trimmingCharacters(in: .whitespaces)
        guard !s.isEmpty else { return nil }
        if let u = URL(string: s), let scheme = u.scheme?.lowercased(), scheme.count > 1 {
            return ["http", "https", "file"].contains(scheme) ? u : nil
        }
        let path = s.removingPercentEncoding ?? s
        if path.hasPrefix("/") { return URL(fileURLWithPath: path) }
        if path.hasPrefix("~") { return URL(fileURLWithPath: (path as NSString).expandingTildeInPath) }
        guard let base = baseURL else { return nil }
        return URL(fileURLWithPath: path, relativeTo: base).standardizedFileURL
    }

    /// Natural size in pixels from the file header (no decoding), turned by the EXIF orientation.
    public static func pixelSize(of url: URL) -> CGSize? {
        guard let src = CGImageSourceCreateWithURL(url as CFURL, nil) else { return nil }
        return pixelSize(src)
    }

    private static func pixelSize(_ src: CGImageSource) -> CGSize? {
        guard CGImageSourceGetCount(src) > 0,
              let props = CGImageSourceCopyPropertiesAtIndex(src, 0, nil) as? [CFString: Any],
              let w = props[kCGImagePropertyPixelWidth] as? Int, let h = props[kCGImagePropertyPixelHeight] as? Int,
              w > 0, h > 0
        else { return nil }
        let orientation = props[kCGImagePropertyOrientation] as? Int ?? 1
        return orientation >= 5 ? CGSize(width: h, height: w) : CGSize(width: w, height: h)
    }

    private func decode(_ src: CGImageSource) -> CGImage? {
        let opts: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: maxPixels,
        ]
        return CGImageSourceCreateThumbnailAtIndex(src, 0, opts as CFDictionary)
    }

    private func fetch(_ id: UInt32, _ url: URL) {
        let gen = generation
        URLSession.shared.dataTask(with: url) { [weak self] data, _, _ in
            let src = data.flatMap { CGImageSourceCreateWithData($0 as CFData, nil) }
            DispatchQueue.main.async {
                guard let self, self.generation == gen else { return }
                if let src, let size = Self.pixelSize(src), let img = self.decode(src) {
                    self.pictures[id] = img
                    self.engine.setImageSize(id, size)
                } else {
                    self.engine.setImageSize(id, .zero)
                }
                self.onChange?()
            }
        }.resume()
    }
}
