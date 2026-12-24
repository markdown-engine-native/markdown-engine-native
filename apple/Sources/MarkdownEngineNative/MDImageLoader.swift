#if os(macOS)
import AppKit
#else
import UIKit
#endif
import ImageIO

/// The host half of image support (see `crates/mdcore/src/image.rs`): after each layout the
/// engine lists the image sources it met; this resolves them (relative to the document, absolute
/// paths, `file:` and `http(s):` URLs), reports each natural size, and decodes the pictures the
/// engine's image commands then ask for.
///
/// Local files are measured right away (only the header is read), so the first frame already has
/// the right layout; they are decoded on first draw. Web images load in the background and the
/// view lays out again when they arrive. Animated pictures (GIF, animated PNG / WebP / HEIC) play
/// while they are on screen, frame by frame at their own pace, unless the system asks for reduced
/// motion. SVG is read by the system (`NSImage`) and drawn as vectors (sharp at any size); where the
/// system cannot read it, it shows as a placeholder (iOS cannot: give it a `decodeSVG`). With a `vault`, a picture not found next to the
/// document is looked up there by name (Obsidian's attachments). Main thread only.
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
    /// The notes folder: a picture not found where the document says (`![[cat.png]]` written
    /// without its folder, a note embedded from elsewhere) is looked up there by name.
    public var vault: MDVault?

    /// Called on the main thread when animated pictures on screen show their next frame: the
    /// rectangles (in the coordinates they were drawn in) to draw again.
    public var onFrame: (([CGRect]) -> Void)?
    /// Animated pictures play (off: their first frame). Starts off when the system asks for reduced motion.
    public var animates = !MDImageLoader.reduceMotion

    private static var reduceMotion: Bool {
        #if os(macOS)
        return NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        #else
        return UIAccessibility.isReduceMotionEnabled
        #endif
    }

    #if !os(macOS)
    /// Reads an SVG file's data as a picture (its `size` is the natural size), e.g. with a library of
    /// the host's: UIKit has no public way to. Without it SVG shows as a placeholder.
    public var decodeSVG: ((Data) -> UIImage?)?
    #endif

    private var files: [UInt32: URL] = [:]
    private var pictures: [UInt32: CGImage] = [:]
    private var failedDecode: Set<UInt32> = []
    private var generation = 0
    /// Web pictures' bytes (for the picture viewer).
    private var webData: [UInt32: Data] = [:]
    /// SVG pictures, drawn as vectors.
    private var vectors: [UInt32: MDImage] = [:]

    private struct Animation {
        let source: CGImageSource
        /// Each frame's delay (seconds) and their sum.
        let delays: [Double]
        let total: Double
        let start: CFTimeInterval
        var frames: [Int: CGImage] = [:]
        /// Frames are kept once decoded unless that would take too much memory.
        let keep: Bool
    }
    private var animations: [UInt32: Animation] = [:]
    /// Animated pictures drawn since the last frame: where.
    private var drawnAnimated: [CGRect] = []
    private var frameTimer: Timer?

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
        webData = [:]
        vectors = [:]
        animations = [:]
        drawnAnimated = []
        frameTimer?.invalidate()
        frameTimer = nil
        generation += 1
    }

    /// Asks again for these sources (their pictures changed or arrived late), forgetting what was
    /// loaded for them; the other pictures stay. Then lay out again (the views' `refresh()`).
    public func reload(_ sources: [String]) {
        for source in sources {
            guard let id = engine.imageReload(source) else { continue }
            files[id] = nil
            pictures[id] = nil
            failedDecode.remove(id)
            webData[id] = nil
            vectors[id] = nil
            animations[id] = nil
        }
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
                guard let url = locate(source) else {
                    engine.setImageSize(id, .zero)
                    changed = true
                    continue
                }
                if url.isFileURL {
                    files[id] = url
                    if let size = Self.pixelSize(of: url) {
                        engine.setImageSize(id, size)
                    } else if let svg = svg(url: url) {
                        vectors[id] = svg
                        engine.setImageSize(id, Self.naturalSize(svg))
                    } else {
                        engine.setImageSize(id, .zero)
                    }
                    changed = true
                } else {
                    fetch(id, url)
                }
            }
        }
        return changed
    }

    /// The picture for an image command, decoded on first use (an animated one: its frame now).
    public func picture(_ id: UInt32) -> CGImage? {
        if animates, animations[id] != nil { return frame(id) }
        if let p = pictures[id] { return p }
        guard !failedDecode.contains(id), let url = files[id],
              let src = CGImageSourceCreateWithURL(url as CFURL, nil),
              let img = decode(src)
        else {
            failedDecode.insert(id)
            return nil
        }
        pictures[id] = img
        watchAnimation(id, src)
        return img
    }

    /// Where the picture `source` is: the host's `resolve`, else the built-in rule; a file that is
    /// not there is looked up in the `vault` by name.
    private func locate(_ source: String) -> URL? {
        let url = resolve.map { $0(source, baseURL) } ?? builtInResolve(source)
        if let url, !url.isFileURL || FileManager.default.fileExists(atPath: url.path) {
            return url
        }
        return vault?.find(source, near: baseURL) ?? url
    }

    /// An SVG picture, drawn as vectors (nil for anything else, or when the system cannot read it).
    public func vector(_ id: UInt32) -> MDImage? {
        vectors[id]
    }

    #if os(macOS)
    private func svg(url: URL) -> NSImage? {
        guard ["svg", "svgz"].contains(url.pathExtension.lowercased()), let img = NSImage(contentsOf: url), img.isValid else { return nil }
        return img
    }

    private func svg(data: Data, url: URL) -> NSImage? {
        let head = String(decoding: data.prefix(512), as: UTF8.self)
        guard url.pathExtension.lowercased() == "svg" || head.contains("<svg"), let img = NSImage(data: data), img.isValid else { return nil }
        return img
    }
    #else
    private func svg(url: URL) -> UIImage? {
        guard ["svg", "svgz"].contains(url.pathExtension.lowercased()), let data = try? Data(contentsOf: url) else { return nil }
        return decodeSVG?(data)
    }

    private func svg(data: Data, url: URL) -> UIImage? {
        let head = String(decoding: data.prefix(512), as: UTF8.self)
        guard url.pathExtension.lowercased() == "svg" || head.contains("<svg") else { return nil }
        return decodeSVG?(data)
    }
    #endif

    /// An SVG's own size (its width and height, else its viewBox); 300 × 150 without either, as browsers.
    private static func naturalSize(_ img: MDImage) -> CGSize {
        img.size.width > 0 && img.size.height > 0 ? img.size : CGSize(width: 300, height: 150)
    }

    /// The painter drew picture `id` into `rect`: an animated one is drawn again at its next frame.
    public func drew(_ id: UInt32, in rect: CGRect) {
        guard animates, let a = animations[id] else { return }
        drawnAnimated.append(rect)
        guard frameTimer == nil else { return }
        let t = (CACurrentMediaTime() - a.start).truncatingRemainder(dividingBy: a.total)
        var acc = 0.0
        var next = a.delays[0]
        for d in a.delays {
            acc += d
            if acc > t { next = acc - t; break }
        }
        frameTimer = Timer.scheduledTimer(withTimeInterval: max(0.016, next), repeats: false) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.frameTimer = nil
                let rects = self.drawnAnimated
                self.drawnAnimated = []
                if !rects.isEmpty { self.onFrame?(rects) }
            }
        }
    }

    /// A full-size copy of picture `id` for the picture viewer (animated ones play there too).
    public func viewerImage(_ id: UInt32) -> MDImage? {
        #if os(macOS)
        if let url = files[id] { return NSImage(contentsOf: url) }
        if let data = webData[id] { return NSImage(data: data) }
        return pictures[id].map { NSImage(cgImage: $0, size: .zero) }
        #else
        if let svg = vectors[id] { return svg }
        if animates, let a = animations[id] {
            // All frames for the viewer, each repeated in proportion to its delay (UIKit shows
            // every frame equally long).
            let step = max(0.02, a.delays.min() ?? 0.1)
            var frames: [UIImage] = []
            for (i, d) in a.delays.enumerated() {
                guard let f = a.frames[i] ?? decode(a.source, index: i) else { continue }
                frames += Array(repeating: UIImage(cgImage: f), count: min(100, max(1, Int((d / step).rounded()))))
            }
            return UIImage.animatedImage(with: frames, duration: Double(frames.count) * step)
        }
        if let url = files[id], let img = UIImage(contentsOfFile: url.path) { return img }
        if let data = webData[id], let img = UIImage(data: data) { return img }
        return pictures[id].map { UIImage(cgImage: $0) }
        #endif
    }

    /// Remembers `src` as an animation when it has several frames.
    private func watchAnimation(_ id: UInt32, _ src: CGImageSource) {
        let n = CGImageSourceGetCount(src)
        guard n > 1 else { return }
        let delays = (0..<n).map { Self.delay(src, $0) }
        let size = Self.pixelSize(src) ?? CGSize(width: 1000, height: 1000)
        let px = min(size.width, CGFloat(maxPixels)) * min(size.height, CGFloat(maxPixels))
        animations[id] = Animation(source: src, delays: delays, total: delays.reduce(0, +), start: CACurrentMediaTime(), keep: px * CGFloat(n) < 40_000_000)
    }

    /// Frame `i`'s delay, as browsers read it (under 20 ms counts as 100 ms).
    private static func delay(_ src: CGImageSource, _ i: Int) -> Double {
        let props = CGImageSourceCopyPropertiesAtIndex(src, i, nil) as? [CFString: Any]
        let keys: [(CFString, CFString, CFString)] = [
            (kCGImagePropertyGIFDictionary, kCGImagePropertyGIFUnclampedDelayTime, kCGImagePropertyGIFDelayTime),
            (kCGImagePropertyPNGDictionary, kCGImagePropertyAPNGUnclampedDelayTime, kCGImagePropertyAPNGDelayTime),
            (kCGImagePropertyWebPDictionary, kCGImagePropertyWebPUnclampedDelayTime, kCGImagePropertyWebPDelayTime),
            (kCGImagePropertyHEICSDictionary, kCGImagePropertyHEICSUnclampedDelayTime, kCGImagePropertyHEICSDelayTime),
        ]
        for (dict, unclamped, clamped) in keys {
            if let d = props?[dict] as? [CFString: Any], let v = (d[unclamped] as? Double) ?? (d[clamped] as? Double) {
                return v < 0.02 ? 0.1 : v
            }
        }
        return 0.1
    }

    /// The frame animation `id` shows now.
    private func frame(_ id: UInt32) -> CGImage? {
        guard var a = animations[id] else { return nil }
        let t = (CACurrentMediaTime() - a.start).truncatingRemainder(dividingBy: a.total)
        var acc = 0.0
        var i = a.delays.count - 1
        for (k, d) in a.delays.enumerated() {
            acc += d
            if acc > t { i = k; break }
        }
        if let f = a.frames[i] { return f }
        guard let img = decode(a.source, index: i) else { return pictures[id] }
        if a.keep {
            a.frames[i] = img
            animations[id] = a
        }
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

    private func decode(_ src: CGImageSource, index: Int = 0) -> CGImage? {
        let opts: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true,
            kCGImageSourceThumbnailMaxPixelSize: maxPixels,
        ]
        return CGImageSourceCreateThumbnailAtIndex(src, index, opts as CFDictionary)
    }

    private func fetch(_ id: UInt32, _ url: URL) {
        let gen = generation
        URLSession.shared.dataTask(with: url) { [weak self] data, _, _ in
            let src = data.flatMap { CGImageSourceCreateWithData($0 as CFData, nil) }
            DispatchQueue.main.async {
                guard let self, self.generation == gen else { return }
                if let src, let size = Self.pixelSize(src), let img = self.decode(src) {
                    self.pictures[id] = img
                    self.webData[id] = data
                    self.watchAnimation(id, src)
                    self.engine.setImageSize(id, size)
                } else if let data, let svg = self.svg(data: data, url: url) {
                    self.vectors[id] = svg
                    self.webData[id] = data
                    self.engine.setImageSize(id, Self.naturalSize(svg))
                } else {
                    self.engine.setImageSize(id, .zero)
                }
                self.onChange?()
            }
        }.resume()
    }
}
