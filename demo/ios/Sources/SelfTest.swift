@testable import MarkdownEngineNative
import UIKit

/// Checks of the iOS views, run in the app itself (scripts/test-ios.sh: on the Mac through Catalyst;
/// on a device with the same environment variable). Writes report.txt and pictures into the folder.
@MainActor
enum SelfTest {
    private static var out: [String] = []
    private static var failures = 0
    private static var folder = URL(fileURLWithPath: NSTemporaryDirectory())

    static func check(_ ok: Bool, _ what: String) {
        out.append((ok ? "✓ " : "✗ ") + what)
        if !ok { failures += 1 }
        write()
    }

    private static func write(done: Bool = false) {
        var s = out.joined(separator: "\n") + "\n"
        if done { s += failures == 0 ? "ios api: all passed\n" : "ios api: \(failures) failed\n" }
        try? s.write(to: folder.appendingPathComponent("report.txt"), atomically: true, encoding: .utf8)
    }

    static func start(in window: UIWindow, folder path: String) {
        folder = path.hasPrefix("/") ? URL(fileURLWithPath: path) : URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("selftest")
        // On a device the last run's report is still there: not to be taken for this one's.
        if !path.hasPrefix("/") { try? FileManager.default.removeItem(at: folder) }
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        // Which run this is: the script takes no older report for it.
        out.append("  run \(ProcessInfo.processInfo.environment["MDDEMO_RUN"] ?? "-")")
        MDImageViewer.showsWindows = false
        MDTextSurface.pasteboard = UIPasteboard.withUniqueName()
        Task { @MainActor in
            try? await Task.sleep(nanoseconds: 300_000_000)
            await run(window)
            await EditorTest.run(window)
            UIPasteboard.remove(withName: MDTextSurface.pasteboard.name)
            write(done: true)
            exit(failures == 0 ? 0 : 1)
        }
    }

    static func note(_ s: String) {
        out.append("  " + s)
        write()
    }

    static func settle() async { try? await Task.sleep(nanoseconds: 120_000_000) }

    static func save(_ image: UIImage, _ name: String) {
        try? image.pngData()?.write(to: folder.appendingPathComponent(name))
    }

    /// The document drawn directly (no layers).
    static func picture(_ v: MDTextSurface, _ rect: CGRect, scale: CGFloat = 2) -> UIImage {
        let f = UIGraphicsImageRendererFormat()
        f.scale = scale
        return UIGraphicsImageRenderer(size: rect.size, format: f).image { r in
            (v.engine.dark ? UIColor.black : UIColor.white).setFill()
            r.fill(CGRect(origin: .zero, size: rect.size))
            r.cgContext.translateBy(x: -rect.minX, y: -rect.minY)
            v.drawContent(in: r.cgContext, rect: rect)
        }
    }

    /// What is on screen: the view hierarchy as shown.
    private static func screen(_ v: UIView, scale: CGFloat = 2) -> UIImage {
        let f = UIGraphicsImageRendererFormat()
        f.scale = scale
        return UIGraphicsImageRenderer(size: v.bounds.size, format: f).image { r in v.layer.render(in: r.cgContext) }
    }

    private static func pixels(_ image: UIImage) -> (w: Int, h: Int, data: [UInt8]) {
        guard let cg = image.cgImage else { return (0, 0, []) }
        var data = [UInt8](repeating: 0, count: cg.width * cg.height * 4)
        let ctx = CGContext(data: &data, width: cg.width, height: cg.height, bitsPerComponent: 8, bytesPerRow: cg.width * 4,
                            space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        ctx?.draw(cg, in: CGRect(x: 0, y: 0, width: cg.width, height: cg.height))
        return (cg.width, cg.height, data)
    }

    /// The share of pixels that differ clearly between two pictures of one size.
    static func difference(_ a: UIImage, _ b: UIImage) -> Double {
        let (x, y) = (pixels(a), pixels(b))
        guard x.w == y.w, x.h == y.h, x.w > 0 else { return 1 }
        var n = 0
        for i in stride(from: 0, to: x.data.count, by: 4) where abs(Int(x.data[i]) - Int(y.data[i])) + abs(Int(x.data[i + 1]) - Int(y.data[i + 1])) + abs(Int(x.data[i + 2]) - Int(y.data[i + 2])) > 90 { n += 1 }
        return Double(n) / Double(x.w * x.h)
    }

    /// The share of dark pixels in the top half and the bottom half.
    private static func ink(_ image: UIImage) -> (top: Double, bottom: Double) {
        let p = pixels(image)
        var (t, b) = (0, 0)
        for y in 0..<p.h { for x in 0..<p.w where p.data[(y * p.w + x) * 4] < 110 { if y < p.h / 2 { t += 1 } else { b += 1 } } }
        let half = Double(max(1, p.w * p.h / 2))
        return (Double(t) / half, Double(b) / half)
    }

    /// Which font files the system uses for Chinese here, and whether the engine can read them.
    private static func fontReport() {
        func describe(_ label: String, _ f: CTFont) {
            let url = CTFontCopyAttribute(f, kCTFontURLAttribute) as? URL
            let path = url?.path ?? "-"
            let size = (try? FileManager.default.attributesOfItem(atPath: path))?[.size] as? Int
            let head = FileHandle(forReadingAtPath: path).flatMap { try? $0.read(upToCount: 4) }.map { $0.map { String(format: "%02x", $0) }.joined() } ?? "unreadable"
            // (An array of bare numbers, not of objects.)
            var names: [String] = []
            if let list = CTFontCopyAvailableTables(f, []) {
                for i in 0..<CFArrayGetCount(list) {
                    let t = UInt32(truncatingIfNeeded: UInt(bitPattern: CFArrayGetValueAtIndex(list, i)))
                    names.append(String(bytes: [24, 16, 8, 0].map { UInt8(t >> $0 & 255) }, encoding: .ascii) ?? "?")
                }
            }
            out.append("  \(label): \(CTFontCopyPostScriptName(f)) / \(CTFontCopyFamilyName(f)) — \(path) size \(size ?? -1) exists \(FileManager.default.fileExists(atPath: path)) head \(head) tables \(names.joined(separator: " "))")
        }
        for name in ["PingFang SC", "PingFangSC-Regular", "PingFangSC-Semibold", "Heiti SC", "Menlo", "Apple Color Emoji"] { describe(name, CTFontCreateWithName(name as CFString, 16, nil)) }
        let ui = CTFontCreateUIFontForLanguage(.system, 16, nil)!
        describe("system", ui)
        for t in ["中", "繁體", "あ", "한"] { describe("for \(t)", CTFontCreateForString(ui, t as CFString, CFRange(location: 0, length: (t as NSString).length))) }
        let all = (CTFontCollectionCreateMatchingFontDescriptors(CTFontCollectionCreateFromAvailableFonts(nil)) as? [CTFontDescriptor]) ?? []
        var files = Set<String>()
        for d in all { if let u = CTFontDescriptorCopyAttribute(d, kCTFontURLAttribute) as? URL { files.insert(u.path) } }
        out.append("  \(all.count) faces in \(files.count) files; readable: \(files.filter { FileManager.default.isReadableFile(atPath: $0) }.count)")
        out.append("  Chinese-looking files: \(files.filter { $0.localizedCaseInsensitiveContains("ping") || $0.localizedCaseInsensitiveContains("heiti") || $0.localizedCaseInsensitiveContains("hiragino") }.sorted())")
        out.append("  Library folders: \(NSSearchPathForDirectoriesInDomains(.libraryDirectory, .allDomainsMask, true).map { "\($0.suffix(30))/Fonts \(FileManager.default.fileExists(atPath: $0 + "/Fonts"))" })")
        write()
    }

    private static func run(_ window: UIWindow) async {
        if ProcessInfo.processInfo.environment["MDDEMO_FONTS"] != nil { fontReport() }
        let root = window.rootViewController!.view!
        root.backgroundColor = .white
        window.overrideUserInterfaceStyle = .light

        // Heights and fonts.
        do {
            let v = MarkdownStaticView(dark: false, baseSize: 16)
            v.markdown = "一行"
            let one = v.height(forWidth: 300)
            v.markdown = String(repeating: "很长的回复内容，", count: 40)
            let many = v.height(forWidth: 300)
            check(one > 16 && one < 40 && many > one * 8, "height(forWidth:) follows the text (\(one) → \(many))")
            check(v.height(forWidth: 600) < many * 0.6, "a wider view is lower")
            check(v.sizeThatFits(CGSize(width: 300, height: 0)).height == many, "sizeThatFits is the same height")
            v.preferredMaxLayoutWidth = 300
            check(v.intrinsicContentSize.height == many, "so is the intrinsic height")
            // Letters stand upright: the bar of 丄 is at the bottom, of 丅 at the top.
            v.preferredMaxLayoutWidth = 0
            v.markdown = "丄丄丄丄"
            _ = v.height(forWidth: 80)
            let i = ink(picture(v, CGRect(x: 0, y: 0, width: 64, height: v.engine.docHeight)))
            check(i.bottom > i.top * 1.3 && i.bottom > 0.02, "glyphs are drawn, upright (\(i))")
            // Chinese in its own font (boxes: the system font was not found), regular and bold.
            v.markdown = "中文**重点**"
            _ = v.height(forWidth: 300)
            var chinese: [String] = []
            for id in 0..<UInt32(8) { if let f = v.fonts.font(id, size: 16), (CTFontCopyFamilyName(f) as String).contains("PingFang") { chinese.append("\(CTFontCopyPostScriptName(f)) \(CTFontCopyVariation(f) as? [Int: Double] ?? [:])") } }
            check(chinese.count >= 2, "Chinese is drawn with PingFang, regular and bold (\(chinese))")
            // The same characters drawn by the system: as much ink, in the same place.
            v.markdown = "永和九年"
            _ = v.height(forWidth: 300)
            let ours = picture(v, CGRect(x: 0, y: 0, width: 64, height: v.engine.docHeight))
            let f = UIGraphicsImageRendererFormat()
            f.scale = 2
            let system = UIGraphicsImageRenderer(size: CGSize(width: 64, height: 26), format: f).image { r in
                UIColor.white.setFill()
                r.fill(CGRect(x: 0, y: 0, width: 64, height: 26))
                ("永和九年" as NSString).draw(at: CGPoint(x: 0, y: 2), withAttributes: [.font: UIFont(name: "PingFangSC-Regular", size: 16)!])
            }
            let (a, b) = (ink(ours), ink(system))
            check(abs((a.top + a.bottom) / (b.top + b.bottom) - 1) < 0.25, "the characters are the system's (ink \(a), \(b))")
            save(ours, "chinese.png")
            let copy = MDSystemFonts.layoutCopy(of: CTFontCreateWithName("PingFang SC" as CFString, 16, nil))
            let drawn = copy.flatMap { c in c.withUnsafeBytes { MDSystemFonts.drawnWith($0.bindMemory(to: UInt8.self).baseAddress!, c.count) } }
            check(copy == nil || (copy!.count < 3_000_000 && drawn?.hasPrefix("PingFang") == true), "PingFang without its outlines is small and names its font (\(copy?.count ?? 0) bytes, \(drawn ?? "-"))")
            v.markdown = "Text 中文"
            _ = v.height(forWidth: 300)
            var named: [String] = []
            for id in 0..<UInt32(8) { if let f = v.fonts.font(id, size: 16) { named.append(CTFontCopyPostScriptName(f) as String) } }
            out.append("  fonts: \(named)")
        }

        // On screen in a scroll view: the strips show what drawing directly gives.
        let scroll = UIScrollView(frame: CGRect(x: 0, y: 0, width: 390, height: 700))
        root.addSubview(scroll)
        let doc = Samples.reader(Samples.text("demo.md"), dark: false)
        let h = doc.height(forWidth: 358)
        doc.frame = CGRect(x: 16, y: 0, width: 358, height: h)
        scroll.contentSize = CGSize(width: 390, height: h)
        scroll.addSubview(doc)
        await settle()
        scroll.layoutIfNeeded()
        check(h > 1500, "the sample is tall (\(h))")
        let shown = CGRect(x: 0, y: 0, width: 358, height: 700)
        // (At the screen's own scale: the strips have its pixels.)
        let scale = window.screen.scale
        let direct = picture(doc, shown, scale: scale)
        let f = UIGraphicsImageRendererFormat()
        f.scale = scale
        let layers = UIGraphicsImageRenderer(size: shown.size, format: f).image { r in
            UIColor.white.setFill()
            r.fill(shown)
            doc.layer.render(in: r.cgContext)
        }
        save(direct, "demo-direct.png")
        save(layers, "demo-layers.png")
        let d = difference(direct, layers)
        check(d < 0.005, "the strips on screen are the document (\(d) of the pixels differ)")
        save(picture(doc, CGRect(x: 0, y: 0, width: 358, height: h)), "demo.png")

        // A very long reply: few strips, following the scrolling.
        do {
            let long = MarkdownStaticView(dark: false, baseSize: 16)
            long.markdown = String(repeating: Samples.text("demo.md") + "\n\n", count: 20)
            let t0 = CACurrentMediaTime()
            let lh = long.height(forWidth: 358)
            out.append("  long reply: \(Int(lh)) pt, laid out in \(Int((CACurrentMediaTime() - t0) * 1000)) ms")
            doc.isHidden = true
            long.frame = CGRect(x: 16, y: 0, width: 358, height: lh)
            scroll.contentSize.height = lh
            scroll.addSubview(long)
            await settle()
            let first = long.stripCount
            check(lh > 20_000 && first >= 2 && first <= 8, "a \(Int(lh)) pt reply takes \(first) strips")
            // (Whole points: between pixels, a strip is smoothed where direct drawing is not.)
            for y in [(lh * 0.5).rounded(), (lh - 700).rounded(.down)] {
                scroll.contentOffset.y = y
                await settle()
                let got = UIGraphicsImageRenderer(size: shown.size, format: f).image { r in
                    UIColor.white.setFill()
                    r.fill(shown)
                    r.cgContext.translateBy(x: 0, y: -y)
                    long.layer.render(in: r.cgContext)
                }
                let want = picture(long, CGRect(x: 0, y: y, width: 358, height: 700), scale: scale)
                let diff = difference(want, got)
                if diff >= 0.005 {
                    save(want, "long-\(Int(y))-direct.png")
                    save(got, "long-\(Int(y))-layers.png")
                }
                check(diff < 0.005 && long.stripCount <= 10, "scrolled to \(Int(y)): drawn there (\(diff) differ, \(long.stripCount) strips)")
            }
            long.removeFromSuperview()
            doc.isHidden = false
            scroll.contentOffset = .zero
            scroll.contentSize.height = h
        }

        // Selection through the system's text input interface.
        do {
            let v = MarkdownStaticView(dark: false, baseSize: 16)
            let text = "第一段 **重点** 文字 hello world 😀 完\n\n社会主义初级阶段\n"
            v.markdown = text
            v.frame = CGRect(x: 0, y: 0, width: 358, height: v.height(forWidth: 358))
            root.addSubview(v)
            await settle()
            let ns = text as NSString
            func range(_ s: String) -> NSRange { ns.range(of: s) }
            let hello = range("hello")
            let r = v.firstRect(for: MDTextRange(hello))
            let p = v.closestPosition(to: CGPoint(x: r.midX, y: r.midY)) as! MDTextPosition
            check(hello.location < p.offset && p.offset < NSMaxRange(hello), "a point on a word is a position in it (\(p.offset), \(hello))")
            let word = v.tokenizer.rangeEnclosingPosition(p, with: .word, inDirection: .storage(.forward)) as? MDTextRange
            check(word?.range == hello, "the system's word there is the word (\(String(describing: word?.range)))")
            let zh = v.tokenizer.rangeEnclosingPosition(MDTextPosition(range("主义").location + 1), with: .word, inDirection: .storage(.forward)) as? MDTextRange
            check((zh?.range.length ?? 0) > 0 && (zh?.range.length ?? 99) < 8, "a Chinese word is not the whole line (\(zh.map { ns.substring(with: $0.range) } ?? "nil"))")
            v.selectedTextRange = MDTextRange(hello)
            check(v.selectedText == "hello", "selecting through UITextInput (\(v.selectedText))")
            let rects = v.selectionRects(for: MDTextRange(hello))
            check(rects.count == 3 && rects.first!.containsStart && rects.last!.containsEnd && rects.last!.rect.minX > rects.first!.rect.minX,
                  "the selection's rectangles, with both ends (\(rects.map(\.rect)))")
            let all = v.selectionRects(for: MDTextRange(NSRange(location: 0, length: ns.length)))
            check(all.count >= 4 && all.last!.rect.minY > all.first!.rect.minY, "a selection over two paragraphs (\(all.count) rectangles)")
            let e = range("😀")
            let past = v.position(from: MDTextPosition(e.location), offset: 1) as? MDTextPosition
            check(past?.offset == NSMaxRange(e), "a position is never inside an emoji (\(String(describing: past?.offset)))")
            check(v.position(from: v.endOfDocument, offset: 1) == nil && v.position(from: v.beginningOfDocument, offset: -1) == nil, "no position outside the text")
            check(v.canPerformAction(#selector(UIResponderStandardEditActions.copy(_:)), withSender: nil)
                  && !v.canPerformAction(#selector(UIResponderStandardEditActions.paste(_:)), withSender: nil), "Copy, no Paste")
            let bold = NSRange(location: range("**重点**").location, length: 6)
            v.selectedTextRange = MDTextRange(bold)
            v.copy(nil)
            let pb = MDTextSurface.pasteboard
            check(pb.string?.contains("重点") == true && (pb.value(forPasteboardType: "public.html") != nil), "Copy puts Markdown and HTML on the pasteboard (\(pb.string ?? "nil"))")
            check(v.becomeFirstResponder() && v.isFirstResponder, "the view takes the focus to select")
            check(v.inputView?.frame.height == 0, "and brings no keyboard")
            if #available(iOS 18.0, *) { check(!v.isEditable, "it says it is not editable") }
            v.insertText("x")
            v.deleteBackward()
            check(v.markdown == text, "typing changes nothing in a reader")
            v.selectAll(nil)
            check(v.selectedText.hasPrefix("第一段") && v.selectedText.contains("初级阶段"), "Select All")
            // How the system shows a selection: its highlight and handles over the text.
            scroll.isHidden = true
            v.frame.origin = CGPoint(x: 16, y: 120)
            v.setSelection(NSRange(location: range("重点").location, length: NSMaxRange(hello) - range("重点").location))
            try? await Task.sleep(nanoseconds: 400_000_000)
            let shot = UIGraphicsImageRenderer(size: CGSize(width: 390, height: 300)).image { _ in root.drawHierarchy(in: root.bounds, afterScreenUpdates: true) }
            save(shot, "selection.png")
            let display = v.interactions.compactMap { $0 as? UITextSelectionDisplayInteraction }.first
            check(display?.isActivated == true && (display?.highlightView.superview != nil), "the system shows its highlight for a selection made by the program")
            scroll.isHidden = false
            var asked: MDMenuContext?
            v.menuCustomizer = { menu, ctx in asked = ctx; return menu }
            let menu = v.editMenu(for: MDTextRange(hello), suggestedActions: [UIAction(title: "x") { _ in }])
            check(menu?.children.count == 1 && asked?.position != nil, "menuCustomizer gets the system's edit menu and the place")
            v.clearSelection()
            check(v.selectedText.isEmpty && display?.isActivated == false, "clearSelection, the highlight goes")
            v.removeFromSuperview()
        }

        // Taps.
        do {
            let v = MarkdownStaticView(dark: false, baseSize: 16)
            let images = MDImageLoader(engine: v.engine)
            images.baseURL = Samples.root
            v.images = images
            v.hideContent = true
            let text = "看 [这个链接](https://example.com/a) 和 #读书 与 ||答案||。脚注[^1]\n\n![图](images/badge.png)\n\n> [!note]- 收起的\n> 一\n>\n> 二\n\n## 标题\n\n正文\n\n[^1]: 脚注内容\n"
            v.markdown = text
            var heights: [CGFloat] = []
            v.onHeightChange = { heights.append($0) }
            let page = UIScrollView(frame: CGRect(x: 0, y: 0, width: 358, height: 200))
            root.addSubview(page)
            let h0 = v.height(forWidth: 358)
            v.frame = CGRect(x: 0, y: 0, width: 358, height: h0)
            page.contentSize = v.frame.size
            page.addSubview(v)
            await settle()
            func center(_ s: String) -> CGPoint {
                let r = v.engine.rangeRects((text as NSString).range(of: s)).first ?? .zero
                return CGPoint(x: r.midX, y: r.midY)
            }
            var link: MDEngine.Link?
            var tag: String?
            var image: MDImageClick?
            check(!v.tap(at: center("正文")), "a tap on plain text is left to the view around")
            v.onLinkClick = { link = $0; return true }
            check(v.tap(at: center("这个链接")) && link?.target == "https://example.com/a", "a tap on a link (\(link?.target ?? "nil"))")
            check(!v.tap(at: center("#读书")), "tags are not tappable without onTagClick")
            v.onTagClick = { tag = $0 }
            check(v.tap(at: center("#读书")) && tag == "读书", "a tap on a tag (\(tag ?? "nil"))")
            // The eye stands where the answer is.
            let at = v.engine.firstRect(NSRange(location: (text as NSString).range(of: "答案").location, length: 0)) ?? .zero
            let before = picture(v, v.bounds)
            check(v.tap(at: CGPoint(x: at.minX + 6, y: at.midY)) && difference(before, picture(v, v.bounds)) > 0.0002, "a tap on the eye shows the answer")
            // The foldable callout opens: higher, and the row hears of it.
            heights = []
            check(v.tap(at: center("收起的")) || v.tap(at: CGPoint(x: center("收起的").x - 34, y: center("收起的").y)), "a tap on a folded callout's title")
            check((heights.last ?? 0) > h0 + 20, "it opens and onHeightChange says the new height (\(h0) → \(heights.last ?? 0))")
            v.frame.size.height = heights.last ?? h0
            page.contentSize = v.frame.size
            v.onImageClick = { image = $0; return true }
            var spot: CGPoint?
            for y in stride(from: 4.0, to: Double(v.bounds.height), by: 6) where spot == nil { if v.engine.image(at: CGPoint(x: 6, y: y)) != nil { spot = CGPoint(x: 6, y: y) } }
            check(spot.map { v.tap(at: $0) } == true && image?.source == "images/badge.png", "a tap on a picture (\(image?.source ?? "nil"))")
            v.onImageClick = nil
            if let spot { v.tap(at: spot) }
            check(MDImageViewer.lastShown == "badge.png", "without a handler the viewer opens (\(MDImageViewer.lastShown ?? "nil"))")
            let note = center("[^1]")
            check(v.tap(at: note), "a tap on a footnote")
            try? await Task.sleep(nanoseconds: 500_000_000)
            check(page.contentOffset.y > 50, "scrolls the page to its text (\(page.contentOffset.y))")
            page.removeFromSuperview()
        }

        // Wide tables: cards on a narrow view; without them, sideways swipes.
        do {
            let v = MarkdownStaticView(dark: false, baseSize: 16)
            v.markdown = Samples.text("phone-tables.md")
            let cards = v.height(forWidth: 358)
            save(picture(v, CGRect(x: 0, y: 0, width: 358, height: cards)), "cards.png")
            check(!v.engine.scrollTable(at: CGPoint(x: 100, y: cards / 2), by: 50), "wide tables are cards on a phone")
            v.tableCards = 0
            let table = v.height(forWidth: 358)
            let y = (0..<Int(table)).first { v.engine.scrollTable(at: CGPoint(x: 100, y: CGFloat($0)), by: 40) }
            check(y != nil && table < cards, "tableCards = 0: they scroll sideways")
            v.frame = CGRect(x: 0, y: 0, width: 358, height: table)
            save(picture(v, v.bounds), "scrolled-table.png")
        }

        // A web picture that arrives later, an SVG with a host decoder, light and dark.
        do {
            let v = MarkdownStaticView(dark: false, baseSize: 16)
            let images = MDImageLoader(engine: v.engine)
            images.baseURL = folder
            images.decodeSVG = { _ in UIGraphicsImageRenderer(size: CGSize(width: 120, height: 60)).image { UIColor.red.setFill(); $0.fill(CGRect(x: 0, y: 0, width: 120, height: 60)) } }
            v.images = images
            try? "<svg xmlns='http://www.w3.org/2000/svg' width='120' height='60'/>".write(to: folder.appendingPathComponent("a.svg"), atomically: true, encoding: .utf8)
            v.markdown = "![](a.svg)"
            let sh = v.height(forWidth: 300)
            let p = pixels(picture(v, CGRect(x: 0, y: 0, width: 120, height: 60), scale: 1))
            let mid = (30 * p.w + 60) * 4
            check(sh >= 60 && p.data[mid] > 200 && p.data[mid + 1] < 60, "decodeSVG's picture is drawn")
            var asked = 0
            v.onAppearanceChange = { _ in asked += 1 }
            root.addSubview(v)
            v.frame = CGRect(x: 0, y: 0, width: 300, height: sh)
            await settle()
            v.overrideUserInterfaceStyle = .dark
            await settle()
            check(asked >= 1, "onAppearanceChange hears of dark mode (\(asked))")
            v.removeFromSuperview()
            let dark = Samples.reader(Samples.text("demo.md"), dark: true)
            let dh = dark.height(forWidth: 358)
            save(picture(dark, CGRect(x: 0, y: 0, width: 358, height: min(dh, 2400))), "dark.png")
        }

        // Rows that size themselves; reading aloud; touches turned off.
        do {
            let list = ReplyList()
            list.view.frame = CGRect(x: 0, y: 0, width: 390, height: 700)
            root.addSubview(list.view)
            await settle()
            await settle()
            let cells = list.tableView.visibleCells
            let off = cells.flatMap { c in c.contentView.subviews.compactMap { $0 as? MarkdownStaticView }.map { ($0.bounds.height, $0.height(forWidth: $0.bounds.width)) } }.filter { abs($0.0 - $0.1) >= 1.5 }
            check(cells.count >= 3 && off.isEmpty, "self-sizing rows are as tall as their replies (\(cells.map { Int($0.bounds.height) }), off: \(off))")
            save(screen(list.view), "list.png")
            list.view.removeFromSuperview()
            let v = MarkdownStaticView(dark: false, baseSize: 16)
            v.markdown = "# 标题\n\n**重点** 和 [链接](https://e.com)\n"
            v.frame = CGRect(x: 0, y: 0, width: 300, height: v.height(forWidth: 300))
            check(v.accessibilityLabel == "标题\n重点 和 链接", "VoiceOver reads what is shown (\(v.accessibilityLabel ?? "nil"))")
            check(v.hitTest(CGPoint(x: 5, y: 5), with: nil) === v, "the view takes touches")
            v.acceptsMouse = false
            check(v.hitTest(CGPoint(x: 5, y: 5), with: nil) == nil, "acceptsMouse = false: it does not")
        }

        // What making many small readers costs.
        do {
            let t0 = CACurrentMediaTime()
            for i in 0..<50 {
                let v = MarkdownStaticView(dark: false, baseSize: 16)
                v.markdown = "第 \(i) 条：公式 $x^2$ 和 **重点**。"
                _ = v.height(forWidth: 300)
            }
            out.append(String(format: "  a small reader: %.2f ms", (CACurrentMediaTime() - t0) * 1000 / 50))
        }
    }
}
