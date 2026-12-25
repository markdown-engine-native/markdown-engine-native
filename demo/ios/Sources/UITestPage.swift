import MarkdownEngineNative
import UIKit

/// The page the touch tests work on: one editor or reader, and labels the tests read (the selection,
/// the text, where words are on screen).
final class UITestPage: UIViewController {
    private let kind: String
    private let text = ProcessInfo.processInfo.environment["MDDEMO_TEXT"] ?? ""
    private var scroll: UIScrollView!
    private var surface: MDTextSurface!
    private let state = UILabel(), places = UILabel(), caret = UILabel()
    private var event = "-"
    private var findButton: UIButton?
    private var timer: Timer?

    init(kind: String) {
        self.kind = kind
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .systemBackground
        overrideUserInterfaceStyle = .light
        if kind == "editor" {
            let (s, v) = Samples.editor(text, dark: false)
            (scroll, surface) = (s, v)
            // (The tests type words the dictionary would change.)
            v.autocorrectionType = .no
            v.autocapitalizationType = .none
            v.usesFindBar = true
            v.spellCheck = ProcessInfo.processInfo.environment["MDDEMO_SPELLING"] == "1"
            let find = UIButton(type: .system, primaryAction: UIAction(title: "find") { [weak v] _ in v?.showFindBar() })
            find.accessibilityIdentifier = "find"
            findButton = find
        } else {
            let v = Samples.reader(text, dark: false)
            scroll = UIScrollView()
            scroll.addSubview(v)
            surface = v
        }
        surface.tableCards = ProcessInfo.processInfo.environment["MDDEMO_CARDS"] == "1" ? 1 : 0
        surface.onLinkClick = { [weak self] in self?.event = "link \($0.target)"; return true }
        surface.onTagClick = { [weak self] in self?.event = "tag \($0)" }
        view.addSubview(scroll)
        if let findButton { view.addSubview(findButton) }
        for (label, name) in [(state, "state"), (places, "places"), (caret, "caret")] {
            label.accessibilityIdentifier = name
            label.font = .systemFont(ofSize: 4)
            label.textColor = .tertiaryLabel
            view.addSubview(label)
        }
        timer = Timer.scheduledTimer(withTimeInterval: 0.1, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.report() }
        }
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        let top = view.safeAreaInsets.top
        for (i, l) in [state, places, caret].enumerated() { l.frame = CGRect(x: 0, y: top + CGFloat(i) * 6, width: view.bounds.width, height: 6) }
        scroll.frame = CGRect(x: 0, y: top + 24, width: view.bounds.width, height: view.bounds.height - top - 24)
        findButton?.frame = CGRect(x: view.bounds.width - 60, y: top + 24, width: 56, height: 32)
        if let v = surface as? MarkdownStaticView {
            let w = scroll.bounds.width - 32
            v.frame = CGRect(x: 16, y: 16, width: w, height: v.height(forWidth: w))
            scroll.contentSize = CGSize(width: w, height: v.frame.height + 60)
        }
    }

    /// Words the tests touch: each word's middle; with ">" the end of the word at the foot of the line
    /// (where the selection's end handle is).
    private func report() {
        let engine = surface.engine
        let source = engine.source as NSString
        let sel = engine.selectedRange
        let x = engine.firstRect(NSRange(location: source.range(of: "第1列").location == NSNotFound ? 0 : source.range(of: "第1列").location, length: 0))?.minX ?? 0
        state.text = "\(sel.location)|\(sel.length)|\(Int(scroll.contentOffset.y))|\(Int(-x))|\(surface.isFirstResponder ? 1 : 0)|\(event)|" + (source as String).replacingOccurrences(of: "\n", with: "⏎")
        var out: [String] = []
        func screen(_ p: CGPoint) -> String {
            let q = surface.convert(p, to: nil)
            return "\(Int(q.x)),\(Int(q.y))"
        }
        for w in ["hello", "world", "one", "正文", "第二段", "这个链接", "#读书", "第1列", "边际效用", "杰文斯", "wrnog", "末尾", "搬走", "middle"] {
            let r = source.range(of: w)
            guard r.location != NSNotFound, let box = engine.rangeRects(r).first else { continue }
            out.append("\(w)=\(screen(CGPoint(x: box.midX, y: box.midY)))")
            out.append("\(w)>=\(screen(CGPoint(x: box.maxX, y: box.maxY + 6)))")
        }
        if source.hasPrefix("- ["), let r = engine.firstRect(NSRange(location: 6, length: 0)) { out.append("checkbox=\(screen(CGPoint(x: r.minX - 14, y: r.midY)))") }
        places.text = out.joined(separator: ";")
        if let r = engine.caretRect { caret.text = screen(CGPoint(x: r.minX, y: r.maxY)) }
    }
}
