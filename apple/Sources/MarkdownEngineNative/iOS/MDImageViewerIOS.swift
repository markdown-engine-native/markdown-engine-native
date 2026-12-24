#if os(iOS)
import UIKit

/// The built-in picture viewer: the picture over the whole screen, fitted, zoomed with a pinch or a
/// double tap, moved with a finger; animated pictures play. A tap on the close button or a swipe
/// down closes it.
@MainActor
public enum MDImageViewer {
    private static weak var shown: UIViewController?
    /// Off: the viewer is not put on screen (automated tests); `lastShown` says what it would show.
    public static var showsWindows = true
    /// The title of the last picture shown.
    public private(set) static var lastShown: String?

    /// Shows `image` (titled `title`) over the view controller `view` is in.
    public static func show(_ image: UIImage, title: String, from view: UIView?) {
        lastShown = title
        guard showsWindows, var top = view?.window?.rootViewController else { return }
        while let next = top.presentedViewController, !next.isBeingDismissed { top = next }
        let page = MDImagePage(image: image, title: title)
        let nav = UINavigationController(rootViewController: page)
        nav.modalPresentationStyle = .fullScreen
        nav.modalTransitionStyle = .crossDissolve
        top.present(nav, animated: true)
        shown = nav
    }

    /// Closes the viewer (the document goes away).
    public static func close() {
        shown?.dismiss(animated: false)
        shown = nil
    }

    /// What the views do with a tap on picture `id` at `rect`: the host's `handler` first, then
    /// the built-in viewer (with the loader's full-size copy).
    static func clicked(_ id: UInt32, rect: CGRect, engine: MDEngine, images: MDImageLoader?, handler: ((MDImageClick) -> Bool)?, from view: UIView) {
        let source = engine.imageSource(id) ?? ""
        if handler?(MDImageClick(id: id, source: source, rect: rect)) == true { return }
        guard let image = images?.viewerImage(id) else { return }
        let name = (source as NSString).lastPathComponent
        show(image, title: name.isEmpty ? source : name, from: view)
    }
}

private final class MDImagePage: UIViewController, UIScrollViewDelegate {
    private let image: UIImage
    private let scroll = UIScrollView()
    private let picture: UIImageView
    private var laidFor = CGSize.zero

    init(image: UIImage, title: String) {
        self.image = image
        picture = UIImageView(image: image)
        super.init(nibName: nil, bundle: nil)
        self.title = title
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .systemBackground
        navigationItem.rightBarButtonItem = UIBarButtonItem(systemItem: .close, primaryAction: UIAction { [weak self] _ in self?.dismiss(animated: true) })
        scroll.frame = view.bounds
        scroll.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        scroll.contentInsetAdjustmentBehavior = .never
        scroll.showsVerticalScrollIndicator = false
        scroll.showsHorizontalScrollIndicator = false
        scroll.delegate = self
        view.addSubview(scroll)
        picture.frame = CGRect(origin: .zero, size: image.size)
        scroll.addSubview(picture)
        scroll.contentSize = image.size
        let twice = UITapGestureRecognizer(target: self, action: #selector(doubleTapped(_:)))
        twice.numberOfTapsRequired = 2
        scroll.addGestureRecognizer(twice)
        let down = UISwipeGestureRecognizer(target: self, action: #selector(swipedDown))
        down.direction = .down
        scroll.addGestureRecognizer(down)
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        let room = view.bounds.inset(by: view.safeAreaInsets).size
        guard room != laidFor, image.size.width > 0, image.size.height > 0 else { return }
        laidFor = room
        let fit = min(room.width / image.size.width, room.height / image.size.height)
        scroll.minimumZoomScale = min(fit, 1)
        scroll.maximumZoomScale = max(4, fit * 4)
        // Small pictures (icons) at their own size, large ones fitted.
        scroll.zoomScale = min(fit, 1)
        center()
    }

    private func center() {
        let (b, c, s) = (scroll.bounds.size, scroll.contentSize, view.safeAreaInsets)
        let x = max(s.left, (b.width - c.width) / 2), y = max(s.top, (b.height - c.height) / 2)
        scroll.contentInset = UIEdgeInsets(top: y, left: x, bottom: max(s.bottom, (b.height - c.height) / 2), right: x)
    }

    func viewForZooming(in scrollView: UIScrollView) -> UIView? { picture }
    func scrollViewDidZoom(_ scrollView: UIScrollView) { center() }

    @objc private func doubleTapped(_ g: UITapGestureRecognizer) {
        if scroll.zoomScale > scroll.minimumZoomScale * 1.05 {
            scroll.setZoomScale(scroll.minimumZoomScale, animated: true)
        } else {
            let p = g.location(in: picture), k = min(scroll.maximumZoomScale, scroll.minimumZoomScale * 3)
            let size = CGSize(width: scroll.bounds.width / k, height: scroll.bounds.height / k)
            scroll.zoom(to: CGRect(x: p.x - size.width / 2, y: p.y - size.height / 2, width: size.width, height: size.height), animated: true)
        }
    }

    @objc private func swipedDown() {
        if scroll.zoomScale <= scroll.minimumZoomScale * 1.05 { dismiss(animated: true) }
    }
}
#endif
