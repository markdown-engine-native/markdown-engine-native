import AppKit
import CMarkdownEngineNative
import MarkdownEngineNative
import SwiftUI
import UniformTypeIdentifiers

func L(_ key: String) -> String { NSLocalizedString(key, comment: "") }

@main
enum Launcher {
    @MainActor static func main() {
        // `MdDemo --snapshot out.png …` renders offscreen and exits (no window, no screen capture).
        if Snapshot.runIfRequested() { return }
        MdDemoApp.main()
    }
}

struct MdDemoApp: App {
    var body: some Scene {
        WindowGroup {
            ContentView()
        }
        .defaultSize(width: 860, height: 900)
    }
}

@MainActor
final class DemoModel: ObservableObject {
    let engine: MDEngine
    let images: MDImageLoader
    let customBlocks: MDCustomBlocks
    weak var documentView: MarkdownEditorView?

    @Published var stats = MdStats()
    @Published var drawMs: Double = 0
    @Published var paintMs: Double = 0
    @Published var title = ""
    @Published var dirty = false
    @Published var baseSize: Double = 15
    @Published var revealMarkers = true
    @Published var autoPair = true
    @Published var cjkSpacing = false
    @Published var spellCheck = true
    @Published var message = ""

    // Find bar
    @Published var findVisible = false
    @Published var findQuery = ""
    @Published var replaceText = ""
    @Published var findCase = false
    @Published var findCount = 0
    @Published var findCurrent: Int?
    @Published var findFocus = 0

    private var dark = false
    private var fileURL: URL?

    init() {
        engine = MDEngine(dark: false, baseSize: 15)
        engine.setEditable(true, revealMarkers: true)
        images = MDImageLoader(engine: engine)
        customBlocks = MDCustomBlocks(engine: engine)
        customBlocks.register("swatch", SwatchProvider())
        loadSample(repeating: 1)
    }

    func loadSample(repeating n: Int) {
        guard let url = Bundle.main.url(forResource: "demo", withExtension: "md"),
              let s = try? String(contentsOf: url, encoding: .utf8) else { return }
        // Each later copy gets its lines made unique, so the caches cannot share paragraphs
        // between copies (they never could in a real document). Its pictures are in the bundle.
        images.reset(baseURL: url.deletingLastPathComponent())
        engine.wikiReset()
        engine.setText(s, repeating: n)
        fileURL = nil
        didLoad(title: n == 1 ? "demo.md" : "demo.md ×\(n)")
    }

    func newDocument() {
        images.reset(baseURL: nil)
        images.vault = nil
        engine.wikiReset()
        engine.setText("")
        fileURL = nil
        didLoad(title: L("Untitled"))
    }

    func openFile() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [UTType(filenameExtension: "md") ?? .plainText, .plainText]
        panel.allowsMultipleSelection = false
        guard panel.runModal() == .OK, let url = panel.url else { return }
        load(url)
    }

    private func load(_ url: URL) {
        guard let s = try? String(contentsOf: url, encoding: .utf8) else {
            message = String(format: L("Cannot open %@"), url.lastPathComponent)
            return
        }
        images.reset(baseURL: url.deletingLastPathComponent())
        // The document's folder is the vault: `![[cat.png]]` is found in its subfolders too.
        images.vault = MDVault(root: url.deletingLastPathComponent())
        engine.wikiReset()
        engine.setText(s)
        fileURL = url
        didLoad(title: url.lastPathComponent)
    }

    /// `[[name#heading]]`: exists when `name.md` is next to the document (grey otherwise).
    func resolveWiki(_ target: String) -> MDWikiInfo {
        var name = target
        if let hash = name.firstIndex(of: "#") { name = String(name[..<hash]) }
        if name.isEmpty { return MDWikiInfo() } // [[#heading]] in this document
        if (name as NSString).pathExtension.isEmpty { name += ".md" }
        guard let folder = fileURL?.deletingLastPathComponent() ?? images.baseURL else { return MDWikiInfo(exists: false) }
        let url = URL(fileURLWithPath: name, relativeTo: folder).standardizedFileURL
        let exists = FileManager.default.fileExists(atPath: url.path)
        return MDWikiInfo(exists: exists, tooltip: exists ? url.path : String(format: L("Cannot find %@"), name))
    }

    /// ⌘-click on a link. `[[name]]` and relative paths open that note from the document's
    /// folder (Obsidian looks through the whole vault; this demo only looks next to the file).
    /// Web addresses are left to the view (browser).
    /// `![[name]]`: the note `name.md` next to the document (the engine picks out `#heading` itself).
    func resolveEmbed(_ target: String) -> String? {
        var name = target
        if let hash = name.firstIndex(of: "#") { name = String(name[..<hash]) }
        if (name as NSString).pathExtension.isEmpty { name += ".md" }
        guard let folder = fileURL?.deletingLastPathComponent() ?? images.baseURL else { return nil }
        let url = URL(fileURLWithPath: name, relativeTo: folder).standardizedFileURL
        return try? String(contentsOf: url, encoding: .utf8)
    }

    /// A pasted or dropped image: copied into `assets/` next to the document, written as a relative
    /// path. Untitled documents have nowhere to put it yet.
    func storePastedImage(_ image: MDPastedImage) -> String? {
        guard let folder = fileURL?.deletingLastPathComponent() else { NSSound.beep(); return nil }
        let assets = folder.appendingPathComponent("assets", isDirectory: true)
        let stamp = Int(Date().timeIntervalSince1970 * 1000)
        let name = image.fileURL.map { $0.deletingPathExtension().lastPathComponent + "-\(stamp)" } ?? "pasted-\(stamp)"
        let target = assets.appendingPathComponent("\(name).\(image.fileExtension)")
        do {
            try FileManager.default.createDirectory(at: assets, withIntermediateDirectories: true)
            if let data = image.data {
                try data.write(to: target)
            } else if let source = image.fileURL {
                try FileManager.default.copyItem(at: source, to: target)
            } else {
                return nil
            }
        } catch {
            NSSound.beep()
            return nil
        }
        return "assets/\(target.lastPathComponent)"
    }

    func openLink(_ link: MDEngine.Link) -> Bool {
        var path = link.target
        // `#heading` / `[[#heading]]`: a heading of this document.
        if path.hasPrefix("#") {
            guard let pos = engine.findHeading(String(path.dropFirst())) else {
                message = String(format: L("Cannot find %@"), path)
                return true
            }
            documentView?.scrollTo(position: pos)
            return true
        }
        if let hash = path.firstIndex(of: "#") { path = String(path[..<hash]) }
        path = path.removingPercentEncoding ?? path
        if link.kind == .url {
            if path.isEmpty || URL(string: link.target)?.scheme != nil { return false }
        }
        guard !path.isEmpty else { return false }
        if (path as NSString).pathExtension.isEmpty { path += ".md" }
        guard let folder = fileURL?.deletingLastPathComponent() ?? images.baseURL else { return false }
        let url = URL(fileURLWithPath: path, relativeTo: folder).standardizedFileURL
        guard FileManager.default.fileExists(atPath: url.path) else {
            message = String(format: L("Cannot find %@"), (path as NSString).lastPathComponent)
            return true
        }
        if dirty {
            message = L("Save the current document first")
            return true
        }
        load(url)
        return true
    }

    /// Saves to the opened file; a sample or new document asks where to save.
    func save() {
        var url = fileURL
        if url == nil {
            let panel = NSSavePanel()
            panel.allowedContentTypes = [UTType(filenameExtension: "md") ?? .plainText]
            panel.nameFieldStringValue = "note.md"
            guard panel.runModal() == .OK, let u = panel.url else { return }
            url = u
        }
        guard let url else { return }
        do {
            try engine.source.write(to: url, atomically: true, encoding: .utf8)
            let folder = url.deletingLastPathComponent()
            if images.baseURL?.standardizedFileURL != folder.standardizedFileURL {
                // Saved somewhere else: relative image paths now start from there.
                images.reset(baseURL: folder)
                documentView?.refresh()
            }
            fileURL = url
            title = url.lastPathComponent
            dirty = false
            message = ""
        } catch {
            message = error.localizedDescription
        }
    }

    private func didLoad(title: String) {
        self.title = title
        dirty = false
        message = ""
        documentView?.documentReplaced()
        refreshStats()
    }

    func textChanged() {
        if !dirty { dirty = true }
        if findVisible { refreshFindStatus() }
    }

    // MARK: Find

    func handleFind(_ action: MDFindAction) {
        switch action {
        case .show:
            findVisible = true
            findFocus += 1
            if !findQuery.isEmpty { updateFind() }
        case .useSelection:
            let s = engine.selectedShownText
            guard !s.isEmpty else { return }
            findVisible = true
            findQuery = s
            updateFind()
        case .next: findNext(back: false)
        case .previous: findNext(back: true)
        }
    }

    func updateFind() {
        engine.find(findQuery, caseSensitive: findCase)
        documentView?.engineDidChange()
        refreshFindStatus()
    }

    func findNext(back: Bool) {
        guard !findQuery.isEmpty else { return handleFind(.show) }
        engine.findNext(backwards: back)
        documentView?.engineDidChange()
        refreshFindStatus()
    }

    func replaceOne() {
        guard !findQuery.isEmpty else { return }
        engine.replace(with: replaceText, all: false)
        documentView?.engineDidChange()
        refreshFindStatus()
    }

    func replaceAll() {
        guard !findQuery.isEmpty else { return }
        let n = engine.replace(with: replaceText, all: true)
        documentView?.engineDidChange()
        refreshFindStatus()
        message = n > 0 ? String(format: L("Replaced %ld"), n) : ""
    }

    func closeFind() {
        findVisible = false
        engine.findClear()
        documentView?.engineDidChange()
        if let doc = documentView { doc.window?.makeFirstResponder(doc) }
    }

    private func refreshFindStatus() {
        let s = engine.findStatus
        findCount = s.count
        findCurrent = s.current
    }

    func applyOptions() {
        engine.setAutoPair(autoPair)
        engine.setCJKLatinSpacing(cjkSpacing)
        documentView?.spellCheck = spellCheck
        applyTheme()
    }

    func setDark(_ d: Bool) {
        dark = d
        applyTheme()
    }

    func applyTheme() {
        engine.setTheme(dark: dark, baseSize: Float(baseSize))
        engine.setEditable(true, revealMarkers: revealMarkers)
        documentView?.refresh()
    }

    /// Called from layout / draw, i.e. possibly inside a SwiftUI update: publish on the next turn.
    func refreshStats() {
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.stats = self.engine.stats
        }
    }

    func reportDraw(_ ms: Double) {
        let engineMs = engine.stats.paint_ms
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.drawMs = ms
            self.paintMs = engineMs
            self.stats = self.engine.stats
        }
    }
}

struct ContentView: View {
    @StateObject private var model = DemoModel()
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        VStack(spacing: 0) {
            if model.findVisible {
                FindBar(model: model)
                Divider()
            }
            MarkdownCanvas(model: model)
            Divider()
            StatsBar(model: model)
        }
        .navigationTitle(model.dirty ? "\(model.title) — \(L("Edited"))" : model.title)
        .frame(minWidth: 420, minHeight: 360)
        .toolbar {
            ToolbarItemGroup {
                Button(L("New")) { model.newDocument() }
                Button(L("Open…")) { model.openFile() }
                Button(L("Save")) { model.save() }
                    .keyboardShortcut("s", modifiers: .command)
                Menu(L("Samples")) {
                    Button(L("Demo document")) { model.loadSample(repeating: 1) }
                    Button(L("Large document (×20)")) { model.loadSample(repeating: 20) }
                    Button(L("Huge document (×100)")) { model.loadSample(repeating: 100) }
                }
                Button(L("Find")) { model.handleFind(.show) }
                Menu(L("Outline")) {
                    let headings = model.engine.outline()
                    if headings.isEmpty {
                        Text(L("No headings"))
                    }
                    ForEach(headings) { h in
                        Button(String(repeating: "    ", count: max(0, h.level - 1)) + h.text) {
                            model.documentView?.scrollTo(position: h.position)
                        }
                    }
                }
                Menu(L("Options")) {
                    Toggle(L("Show markers at the caret"), isOn: $model.revealMarkers)
                    Toggle(L("Close brackets and quotes automatically"), isOn: $model.autoPair)
                    Toggle(L("Check spelling while typing"), isOn: $model.spellCheck)
                    Toggle(L("Space between Chinese and Latin text"), isOn: $model.cjkSpacing)
                }
                Stepper(value: $model.baseSize, in: 11...28, step: 1) {
                    Text(String(format: L("Text size %.0f"), model.baseSize))
                }
            }
        }
        .onAppear { model.setDark(scheme == .dark) }
        .onChange(of: scheme) { _, s in model.setDark(s == .dark) }
        .onChange(of: model.baseSize) { _, _ in model.applyTheme() }
        .onChange(of: model.revealMarkers) { _, _ in model.applyTheme() }
        .onChange(of: model.autoPair) { _, _ in model.applyOptions() }
        .onChange(of: model.spellCheck) { _, _ in model.applyOptions() }
        .onChange(of: model.cjkSpacing) { _, _ in model.applyOptions() }
    }
}

struct FindBar: View {
    @ObservedObject var model: DemoModel
    @FocusState private var focused: Bool

    var body: some View {
        HStack(spacing: 8) {
            TextField(L("Find"), text: $model.findQuery)
                .textFieldStyle(.roundedBorder)
                .frame(minWidth: 140, maxWidth: 240)
                .focused($focused)
                .onSubmit { model.findNext(back: false) }
            Text(status)
                .foregroundStyle(.secondary)
                .monospacedDigit()
                .frame(minWidth: 60, alignment: .leading)
            Button { model.findNext(back: true) } label: { Image(systemName: "chevron.up") }
                .help(L("Previous"))
            Button { model.findNext(back: false) } label: { Image(systemName: "chevron.down") }
                .help(L("Next"))
            Toggle("Aa", isOn: $model.findCase)
                .toggleStyle(.button)
                .help(L("Match Case"))
            Divider().frame(height: 18)
            TextField(L("Replace with"), text: $model.replaceText)
                .textFieldStyle(.roundedBorder)
                .frame(minWidth: 120, maxWidth: 200)
                .onSubmit { model.replaceOne() }
            Button(L("Replace")) { model.replaceOne() }
            Button(L("Replace All")) { model.replaceAll() }
            Spacer()
            Button(L("Done")) { model.closeFind() }
                .keyboardShortcut(.cancelAction)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
        .onAppear { focused = true }
        .onChange(of: model.findFocus) { _, _ in focused = true }
        .onChange(of: model.findQuery) { _, _ in model.updateFind() }
        .onChange(of: model.findCase) { _, _ in model.updateFind() }
    }

    private var status: String {
        if model.findQuery.isEmpty { return "" }
        if model.findCount == 0 { return L("Not found") }
        let cur = model.findCurrent.map { String($0 + 1) } ?? "–"
        return String(format: L("%@ of %ld"), cur, model.findCount)
    }
}

struct StatsBar: View {
    @ObservedObject var model: DemoModel

    var body: some View {
        let s = model.stats
        VStack(alignment: .leading, spacing: 2) {
            Text(String(format: L("Layout %.2f ms · shaped %d paragraphs, re-broken %d, blocks reused %d/%d"),
                        s.layout_ms, s.paras_shaped, s.paras_rebroken, s.blocks_reused, s.blocks))
            Text(String(format: L("Draw %.2f ms (engine %.2f ms, %d glyphs) · parse %.2f ms · fonts found in %.0f ms · %d fonts · %d characters"),
                        model.drawMs, model.paintMs, s.glyphs, s.parse_ms, s.init_ms, s.fonts, s.chars))
            if !model.message.isEmpty {
                Text(model.message).foregroundStyle(.red).lineLimit(1)
            }
        }
        .font(.system(size: 11).monospacedDigit())
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
    }
}
