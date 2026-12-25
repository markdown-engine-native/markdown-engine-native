import MarkdownEngineNative
import UIKit

func L(_ key: String) -> String { NSLocalizedString(key, comment: "") }

@main
final class AppDelegate: UIResponder, UIApplicationDelegate {}

final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        let w = UIWindow(windowScene: scene)
        window = w
        // MDDEMO_SELFTEST=<folder>: the checks run, write report.txt and pictures there, and the app quits.
        if let folder = ProcessInfo.processInfo.environment["MDDEMO_SELFTEST"] {
            w.rootViewController = UIViewController()
            w.makeKeyAndVisible()
            SelfTest.start(in: w, folder: folder)
            return
        }
        // MDDEMO_UITEST: the page the touch tests work on (UITests/TouchTests.swift).
        if let kind = ProcessInfo.processInfo.environment["MDDEMO_UITEST"] {
            w.rootViewController = UITestPage(kind: kind)
            w.makeKeyAndVisible()
            return
        }
        w.rootViewController = UINavigationController(rootViewController: SampleList())
        w.makeKeyAndVisible()
    }
}

enum Samples {
    static let folder = Bundle.main.bundleURL.appendingPathComponent(Bundle.main.url(forResource: "samples", withExtension: nil) == nil ? "Contents/Resources/samples" : "samples")

    static var root: URL { Bundle.main.url(forResource: "samples", withExtension: nil) ?? folder }

    static var names: [String] {
        ((try? FileManager.default.contentsOfDirectory(atPath: root.path)) ?? []).filter { $0.hasSuffix(".md") }.sorted()
    }

    static func text(_ name: String) -> String {
        (try? String(contentsOf: root.appendingPathComponent(name), encoding: .utf8)) ?? ""
    }

    /// A reader set up as an app would: pictures from the samples folder, a custom block, dark mode.
    @MainActor static func reader(_ text: String, dark: Bool, fontSize: CGFloat = 16) -> MarkdownStaticView {
        let v = MarkdownStaticView(dark: dark, baseSize: Float(fontSize))
        connect(v)
        v.onAppearanceChange = { v in
            v.engine.setTheme(dark: v.traitCollection.userInterfaceStyle == .dark, baseSize: v.engine.baseSize)
            v.refresh()
        }
        v.markdown = text
        return v
    }

    /// An editor set up the same way.
    @MainActor static func editor(_ text: String, dark: Bool, fontSize: CGFloat = 16) -> (scroll: UIScrollView, view: MarkdownEditorView) {
        let v = MarkdownEditorView(engine: MDEngine(dark: dark, baseSize: Float(fontSize)))
        connect(v)
        v.onAppearanceChange = { v in
            v.engine.setTheme(dark: v.traitCollection.userInterfaceStyle == .dark, baseSize: v.engine.baseSize)
            v.refresh()
        }
        let scroll = v.makeScrollView()
        v.setText(text)
        return (scroll, v)
    }

    @MainActor private static func connect(_ v: MDTextSurface) {
        let images = MDImageLoader(engine: v.engine)
        images.baseURL = root
        v.images = images
        let blocks = MDCustomBlocks(engine: v.engine)
        blocks.register("swatch", SwatchProvider())
        v.customBlocks = blocks
        v.hideContent = true
        v.resolveWiki = { MDWikiInfo(exists: names.contains($0 + ".md")) }
        v.resolveEmbed = { name in names.contains(name + ".md") ? Samples.text(name + ".md") : nil }
    }
}

/// The sample documents, a very long reply, and a list of replies.
final class SampleList: UITableViewController {
    private let names = Samples.names

    override func viewDidLoad() {
        super.viewDidLoad()
        title = L("Samples")
        tableView.register(UITableViewCell.self, forCellReuseIdentifier: "c")
    }

    override func tableView(_ tableView: UITableView, numberOfRowsInSection section: Int) -> Int { names.count + 3 }

    override func tableView(_ tableView: UITableView, cellForRowAt indexPath: IndexPath) -> UITableViewCell {
        let c = tableView.dequeueReusableCell(withIdentifier: "c", for: indexPath)
        var content = c.defaultContentConfiguration()
        content.text = indexPath.row < names.count ? names[indexPath.row] : L(["Long Reply", "Replies", "New Note"][indexPath.row - names.count])
        c.contentConfiguration = content
        c.accessoryType = .disclosureIndicator
        return c
    }

    override func tableView(_ tableView: UITableView, didSelectRowAt indexPath: IndexPath) {
        let i = indexPath.row
        let page: UIViewController
        if i < names.count {
            page = ReaderPage(title: names[i], text: Samples.text(names[i]))
        } else if i == names.count {
            page = ReaderPage(title: L("Long Reply"), text: String(repeating: Samples.text("demo.md") + "\n\n", count: 20))
        } else if i == names.count + 1 {
            page = ReplyList()
        } else {
            page = EditorPage(title: L("New Note"), text: "")
        }
        navigationController?.pushViewController(page, animated: true)
    }
}

/// One document in a scroll view.
final class ReaderPage: UIViewController {
    private let text: String
    private let scroll = UIScrollView()
    private(set) var reader: MarkdownStaticView!

    init(title: String, text: String) {
        self.text = text
        super.init(nibName: nil, bundle: nil)
        self.title = title
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .systemBackground
        scroll.frame = view.bounds
        scroll.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(scroll)
        reader = Samples.reader(text, dark: traitCollection.userInterfaceStyle == .dark)
        reader.onHeightChange = { [weak self] _ in self?.view.setNeedsLayout() }
        reader.onTagClick = { [weak self] tag in self?.say(L("Tag"), tag) }
        reader.onLinkClick = { [weak self] link in
            guard link.kind == .wiki else { return false }
            self?.say(L("Link"), link.target)
            return true
        }
        scroll.addSubview(reader)
        navigationItem.rightBarButtonItem = UIBarButtonItem(systemItem: .edit, primaryAction: UIAction { [weak self] _ in
            guard let self else { return }
            self.navigationController?.pushViewController(EditorPage(title: self.title ?? "", text: self.text), animated: true)
        })
    }

    private func say(_ title: String, _ text: String) {
        let a = UIAlertController(title: title, message: text, preferredStyle: .alert)
        a.addAction(UIAlertAction(title: L("OK"), style: .default))
        present(a, animated: true)
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        let w = scroll.bounds.inset(by: scroll.safeAreaInsets).width - 32
        guard w > 0 else { return }
        let h = reader.height(forWidth: w)
        reader.frame = CGRect(x: 16, y: 16, width: w, height: h)
        scroll.contentSize = CGSize(width: w, height: h + 48)
    }
}

/// One document in the editor. Undo, redo, and Done (puts the keyboard away).
final class EditorPage: UIViewController {
    private let text: String
    private(set) var editor: MarkdownEditorView!

    init(title: String, text: String) {
        self.text = text
        super.init(nibName: nil, bundle: nil)
        self.title = title
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError() }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .systemBackground
        let (scroll, editor) = Samples.editor(text, dark: traitCollection.userInterfaceStyle == .dark)
        self.editor = editor
        editor.placeholder = L("Write something")
        editor.usesFindBar = true
        scroll.frame = view.bounds
        scroll.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(scroll)
        navigationItem.rightBarButtonItems = [
            UIBarButtonItem(systemItem: .done, primaryAction: UIAction { [weak editor] _ in editor?.resignFirstResponder() }),
            UIBarButtonItem(systemItem: .redo, primaryAction: UIAction { [weak editor] _ in editor?.redo(nil) }),
            UIBarButtonItem(systemItem: .undo, primaryAction: UIAction { [weak editor] _ in editor?.undo(nil) }),
            UIBarButtonItem(systemItem: .search, primaryAction: UIAction { [weak editor] _ in editor?.showFindBar(replace: true) }),
        ]
    }
}

/// Replies in self-sizing rows (Auto Layout).
final class ReplyList: UITableViewController {
    private let replies: [String] = (0..<40).map { i in
        ["短的一条。", "这一条带公式 $E = mc^2$ 和 **重点**，再长一点，看看折行以后的行高对不对。",
         "| 方案 | 窗口大小 | 丢包后的处理 | 复杂度 |\n|---|---|---|---|\n| 停止等待 | $1$ | 超时重发这一帧 | 低 |\n| 回退 N 步 | $2^n-1$ | 从丢失的那一帧起全部重发 | 中 |",
         "```swift\nlet x = 1\nprint(x)\n```\n\n看 [链接](https://example.com)。"][i % 4]
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        title = L("Replies")
        tableView.rowHeight = UITableView.automaticDimension
        tableView.estimatedRowHeight = 80
    }

    override func tableView(_ tableView: UITableView, numberOfRowsInSection section: Int) -> Int { replies.count }

    override func tableView(_ tableView: UITableView, cellForRowAt indexPath: IndexPath) -> UITableViewCell {
        let c = UITableViewCell(style: .default, reuseIdentifier: nil)
        c.selectionStyle = .none
        let v = Samples.reader(replies[indexPath.row], dark: traitCollection.userInterfaceStyle == .dark)
        v.translatesAutoresizingMaskIntoConstraints = false
        v.preferredMaxLayoutWidth = tableView.bounds.width - 32
        c.contentView.addSubview(v)
        NSLayoutConstraint.activate([
            v.leadingAnchor.constraint(equalTo: c.contentView.leadingAnchor, constant: 16),
            v.trailingAnchor.constraint(equalTo: c.contentView.trailingAnchor, constant: -16),
            v.topAnchor.constraint(equalTo: c.contentView.topAnchor, constant: 10),
            v.bottomAnchor.constraint(equalTo: c.contentView.bottomAnchor, constant: -10),
        ])
        return c
    }
}

/// ```swatch: one colour per line (`#rrggbb name`), as the other demos have it.
final class SwatchProvider: MDCustomBlockProvider {
    private func rows(_ source: String) -> [(UIColor, String)] {
        source.split(separator: "\n").map { line in
            let p = line.split(separator: " ", maxSplits: 1).map(String.init)
            let v = UInt32((p.first ?? "").trimmingCharacters(in: CharacterSet(charactersIn: "#")), radix: 16) ?? 0x888888
            let c = UIColor(red: CGFloat(v >> 16 & 255) / 255, green: CGFloat(v >> 8 & 255) / 255, blue: CGFloat(v & 255) / 255, alpha: 1)
            return (c, p.count > 1 ? p[1] : String(line))
        }
    }

    func height(source: String, width: CGFloat) -> CGFloat { CGFloat(max(1, rows(source).count)) * 34 }

    func makeView(source: String, width: CGFloat, context: MDCustomBlockContext) -> UIView {
        let stack = UIStackView()
        stack.axis = .vertical
        stack.distribution = .fillEqually
        stack.spacing = 4
        for (color, name) in rows(source) {
            let l = UILabel()
            l.text = "  " + name
            l.font = .systemFont(ofSize: 14, weight: .medium)
            l.textColor = .white
            l.backgroundColor = color
            stack.addArrangedSubview(l)
        }
        return stack
    }
}
