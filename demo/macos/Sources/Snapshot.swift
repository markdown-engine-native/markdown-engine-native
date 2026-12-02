import AppKit
import CMarkdownEngineNative
import MarkdownEngineNative
import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

/// Offscreen rendering for checking the output without a window:
///
///     MdDemo --snapshot out.png [--file doc.md] [--width 820] [--from 0] [--height 2400]
///            [--dark] [--size 15] [--repeat 1] [--caret <utf16 offset> | --find <text>]
///     MdDemo --compare out.png [--size 15]
///
/// Draws with exactly the same code path as the window (engine → PaintRenderer → Core Text),
/// at 2× scale, then prints the engine's timings.
@MainActor
enum Snapshot {
    static func runIfRequested() -> Bool {
        let args = CommandLine.arguments
        if let path = value(args, "--cases") {
            exit(CaseRunner.run(path: path))
        }
        if args.contains("--api-test") {
            exit(ApiTest.run())
        }
        if let script = value(args, "--keytest") {
            keyTest(script: script, file: value(args, "--file"))
            return true
        }
        if let out = value(args, "--compare") {
            compare(out: out, size: CGFloat(Double(value(args, "--size") ?? "") ?? 15))
            return true
        }
        guard let out = value(args, "--snapshot") else { return false }
        let width = CGFloat(Double(value(args, "--width") ?? "") ?? 820)
        let fromArg = CGFloat(Double(value(args, "--from") ?? "") ?? 0)
        let maxHeight = CGFloat(Double(value(args, "--height") ?? "") ?? 2400)
        let size = Float(value(args, "--size") ?? "") ?? 15
        let repeatN = Int(value(args, "--repeat") ?? "") ?? 1
        let dark = args.contains("--dark")

        let text: String
        if let file = value(args, "--file") {
            guard let s = try? String(contentsOfFile: file, encoding: .utf8) else {
                print("cannot read \(file)")
                exit(1)
            }
            text = s
        } else {
            guard let url = Bundle.main.url(forResource: "demo", withExtension: "md"),
                  let s = try? String(contentsOf: url, encoding: .utf8) else {
                print("demo.md missing from the bundle")
                exit(1)
            }
            text = s
        }

        let engine = MDEngine(dark: dark, baseSize: size)
        let images = MDImageLoader(engine: engine)
        images.baseURL = value(args, "--file").map { URL(fileURLWithPath: $0).deletingLastPathComponent() }
            ?? Bundle.main.resourceURL
        let customs = MDCustomBlocks(engine: engine)
        customs.register("swatch", SwatchProvider())
        engine.propertiesCollapsed = args.contains("--collapsed")
        engine.setCJKLatinSpacing(args.contains("--cjk-spacing"))
        engine.setShowsEmptyPropertiesBar(args.contains("--properties-bar"))
        engine.setPropertiesLabel(MDStrings.localize("Properties"))
        engine.setText(text, repeating: repeatN)
        _ = engine.layout(width: width)
        images.serve()
        customs.serve()
        // Editing mode with the caret somewhere: shows what gets revealed around it.
        var caret: Int? = Int(value(args, "--caret") ?? "")
        if let needle = value(args, "--find"), let r = engine.source.range(of: needle) {
            caret = engine.source.utf16.distance(from: engine.source.startIndex, to: r.lowerBound)
        }
        if let caret {
            engine.setEditable(true, revealMarkers: !args.contains("--hide-markers"))
            _ = engine.layout(width: width)
            engine.selectedRange = NSRange(location: caret, length: 0)
        }
        // --fold <text>: fold the heading whose line holds this text; --hover <text>: the arrow of that heading.
        func utf16(_ needle: String) -> Int? {
            engine.source.range(of: needle).map { engine.source.utf16.distance(from: engine.source.startIndex, to: $0.lowerBound) }
        }
        if let needle = value(args, "--fold"), let p = utf16(needle) {
            engine.folds = [p]
        }
        if args.contains("--fold-all") { engine.foldAll(true) }
        _ = engine.layout(width: width)
        if let needle = value(args, "--hover"), let p = utf16(needle) {
            _ = engine.setHover(CGPoint(x: width / 2, y: engine.y(of: p) + 4))
        }
        // --search <text>: find it (the matches highlighted, the first selected).
        if let q = value(args, "--search") {
            engine.find(q, caseSensitive: false)
            _ = engine.layout(width: width)
        }
        // --hscroll <points> --hscroll-at <text>: scroll the wide table holding that text sideways.
        if let dx = Double(value(args, "--hscroll") ?? ""), let needle = value(args, "--hscroll-at"), let p = utf16(needle) {
            _ = engine.scrollTable(at: CGPoint(x: width / 2, y: engine.y(of: p) + 4), by: CGFloat(dx))
        }
        // ![[note]]: the note next to the document.
        engine.setEmbedsEnabled(true)
        func serveEmbeds() -> Bool {
            var any = false
            while let (id, target) = engine.nextEmbedRequest() {
                var name = target
                if let hash = name.firstIndex(of: "#") { name = String(name[..<hash]) }
                if (name as NSString).pathExtension.isEmpty { name += ".md" }
                let url = URL(fileURLWithPath: name, relativeTo: images.baseURL).standardizedFileURL
                engine.setEmbed(id, markdown: try? String(contentsOf: url, encoding: .utf8))
                any = true
            }
            return any
        }
        var docHeight = engine.layout(width: width)
        if images.serve() || customs.serve() || serveEmbeds() { docHeight = engine.layout(width: width) }
        if images.serve() { docHeight = engine.layout(width: width) }
        var from = fromArg
        if args.contains("--around-caret"), let r = engine.caretRect {
            from = max(0, r.minY - maxHeight / 2)
        }
        let height = max(1, min(maxHeight, docHeight - from))
        let scale: CGFloat = 2
        guard let space = CGColorSpace(name: CGColorSpace.sRGB),
              let ctx = CGContext(data: nil, width: Int(width * scale), height: Int(height * scale),
                                  bitsPerComponent: 8, bytesPerRow: 0, space: space,
                                  bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { exit(1) }
        // Same orientation as the flipped document view: origin top-left, y down.
        ctx.translateBy(x: 0, y: height * scale)
        ctx.scaleBy(x: scale, y: -scale)
        ctx.translateBy(x: 0, y: -from)
        ctx.setFillColor(MDPainter.color(engine.background))
        ctx.fill(CGRect(x: 0, y: from, width: width, height: height))
        let fonts = MDFontCache(engine: engine)
        let t0 = CFAbsoluteTimeGetCurrent()
        let list = engine.paint(y0: from, y1: from + height)
        MDPainter.draw(list, in: ctx, fonts: fonts, images: images)
        customs.drawSnapshots(in: ctx, visible: CGRect(x: 0, y: from, width: width, height: height),
                              appearance: NSAppearance(named: dark ? .darkAqua : .aqua) ?? NSAppearance.currentDrawing())
        let drawMs = (CFAbsoluteTimeGetCurrent() - t0) * 1000
        if caret != nil, let r = engine.caretRect {
            ctx.setFillColor(CGColor(red: 0.04, green: 0.41, blue: 0.85, alpha: 1))
            ctx.fill(CGRect(x: r.minX, y: r.minY, width: 2, height: r.height))
        }

        guard let image = ctx.makeImage(),
              let dest = CGImageDestinationCreateWithURL(URL(fileURLWithPath: out) as CFURL,
                                                         UTType.png.identifier as CFString, 1, nil)
        else { exit(1) }
        CGImageDestinationAddImage(dest, image, nil)
        CGImageDestinationFinalize(dest)

        let s = engine.stats
        print(String(format: "doc %.0f pt · layout %.2f ms (shaped %d, formulas %d) · draw %.2f ms (engine %.2f ms, %d commands, %d glyphs) · fonts found in %.0f ms",
                     docHeight, s.layout_ms, s.paras_shaped, s.maths_typeset, drawMs, s.paint_ms, s.cmds, s.glyphs, s.init_ms))
        return true
    }

    /// The same sentence drawn by native Core Text (system font, automatic fallback) and by the
    /// engine (parley shaping, glyphs drawn with Core Text), one above the other.
    static func compare(out: String, size: CGFloat) {
        let sample = "The quick brown fox jumps over the lazy dog — Typography, kerning & spacing 0123456789. "
            + "英文与中文之间的间距、标点挤压、行高都在这里看：「引号」（括号）。最后一行。"
        let width: CGFloat = 520
        let scale: CGFloat = 2

        // Native.
        let para = NSMutableParagraphStyle()
        para.minimumLineHeight = size * 1.65
        para.maximumLineHeight = size * 1.65
        let attr = NSAttributedString(string: sample, attributes: [
            .font: NSFont.systemFont(ofSize: size), .paragraphStyle: para, .foregroundColor: NSColor.black,
        ])
        let setter = CTFramesetterCreateWithAttributedString(attr)
        let fit = CTFramesetterSuggestFrameSizeWithConstraints(
            setter, CFRange(), nil, CGSize(width: width, height: .greatestFiniteMagnitude), nil)
        let nativeH = ceil(fit.height)

        // Engine: pick the total width whose content column is `width` (padding is 6 % per side).
        let engine = MDEngine(dark: false, baseSize: Float(size))
        engine.setText(sample)
        let total = width / 0.88
        let pad = (total - width) / 2
        let docH = engine.layout(width: total)
        let topPad = CGFloat(size) * 1.6

        let margin: CGFloat = 24, label: CGFloat = 22
        let W = width + 2 * margin
        let H = margin + label + nativeH + margin + label + (docH - topPad) + margin
        guard let space = CGColorSpace(name: CGColorSpace.sRGB),
              let ctx = CGContext(data: nil, width: Int(W * scale), height: Int(H * scale), bitsPerComponent: 8,
                                  bytesPerRow: 0, space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { exit(1) }
        ctx.translateBy(x: 0, y: H * scale)
        ctx.scaleBy(x: scale, y: -scale)
        ctx.setFillColor(CGColor(gray: 1, alpha: 1))
        ctx.fill(CGRect(x: 0, y: 0, width: W, height: H))

        func drawLabel(_ text: String, y: CGFloat) {
            let line = CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: [
                .font: NSFont.systemFont(ofSize: 11), .foregroundColor: NSColor.systemRed,
            ]))
            ctx.saveGState()
            ctx.translateBy(x: margin, y: y + 14)
            ctx.scaleBy(x: 1, y: -1)
            ctx.textPosition = .zero
            CTLineDraw(line, ctx)
            ctx.restoreGState()
        }

        var y = margin
        drawLabel("Core Text (native, NSFont.systemFont + automatic fallback)", y: y)
        y += label
        ctx.saveGState()
        ctx.translateBy(x: margin, y: y + nativeH)
        ctx.scaleBy(x: 1, y: -1)
        ctx.textMatrix = .identity
        let frame = CTFramesetterCreateFrame(setter, CFRange(), CGPath(rect: CGRect(x: 0, y: 0, width: width, height: nativeH), transform: nil), nil)
        CTFrameDraw(frame, ctx)
        ctx.restoreGState()
        ctx.setStrokeColor(CGColor(gray: 0.85, alpha: 1))
        ctx.stroke(CGRect(x: margin, y: y, width: width, height: nativeH))
        y += nativeH + margin

        drawLabel("mdcore (parley + harfrust shaping, glyphs drawn with Core Text)", y: y)
        y += label
        ctx.saveGState()
        ctx.translateBy(x: margin - pad, y: y - topPad)
        let fonts = MDFontCache(engine: engine)
        MDPainter.draw(engine.paint(y0: 0, y1: docH), in: ctx, fonts: fonts)
        ctx.restoreGState()
        ctx.setStrokeColor(CGColor(gray: 0.85, alpha: 1))
        ctx.stroke(CGRect(x: margin, y: y, width: width, height: docH - topPad * 2))

        guard let image = ctx.makeImage(),
              let dest = CGImageDestinationCreateWithURL(URL(fileURLWithPath: out) as CFURL,
                                                         UTType.png.identifier as CFString, 1, nil)
        else { exit(1) }
        CGImageDestinationAddImage(dest, image, nil)
        CGImageDestinationFinalize(dest)
    }

    /// Drives the real editor view (keyDown → input context / key bindings → doCommand /
    /// insertText → engine) with synthesized key events, then prints the source around the caret.
    ///
    ///     MdDemo --keytest "find:RaTeX 负责公式|key:return|type:等等" [--file doc.md]
    ///
    /// Steps: `find:<text>` (caret after it), `key:<return|shift-return|tab|shift-tab|backspace|
    /// left|right|up|down>`, `type:<text>` (one key event per character), `marked:<text>` /
    /// `commit:<text>` (input-method calls), `show` (print the source around the caret).
    static func keyTest(script: String, file: String?) {
        _ = NSApplication.shared
        let text: String
        if let file, let s = try? String(contentsOfFile: file, encoding: .utf8) {
            text = s
        } else if let url = Bundle.main.url(forResource: "demo", withExtension: "md"),
                  let s = try? String(contentsOf: url, encoding: .utf8) {
            text = s
        } else {
            print("no document")
            exit(1)
        }
        let engine = MDEngine(dark: false, baseSize: 15)
        engine.setEditable(true, revealMarkers: true)
        engine.setText(text)
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 820, height: 700),
                              styleMask: [.titled], backing: .buffered, defer: false)
        let scroll = NSScrollView(frame: window.contentLayoutRect)
        let view = MarkdownEditorView(engine: engine)
        view.images = MDImageLoader(engine: engine)
        view.images?.baseURL = file.map { URL(fileURLWithPath: $0).deletingLastPathComponent() } ?? Bundle.main.resourceURL
        scroll.documentView = view
        window.contentView = scroll
        view.refresh()
        window.makeFirstResponder(view)

        func show(_ label: String) {
            let src = engine.source as NSString
            let caret = engine.selectedRange.location
            let lo = max(0, caret - 60), hi = min(src.length, caret + 40)
            let before = src.substring(with: NSRange(location: lo, length: caret - lo))
            let after = src.substring(with: NSRange(location: caret, length: hi - caret))
            let rect = engine.caretRect.map { "caret at (\(Int($0.minX)), \(Int($0.minY)))" } ?? "no caret rect"
            print("\(label): \((before + "‸" + after).debugDescription)  [\(rect)]")
        }
        func key(_ chars: String, _ code: UInt16, _ flags: NSEvent.ModifierFlags = []) {
            guard let ev = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0,
                                            windowNumber: window.windowNumber, context: nil, characters: chars,
                                            charactersIgnoringModifiers: chars, isARepeat: false, keyCode: code)
            else { return }
            view.keyDown(with: ev)
        }
        for step in script.components(separatedBy: "|") {
            let (cmd, arg) = step.firstIndex(of: ":").map { (String(step[..<$0]), String(step[step.index(after: $0)...])) } ?? (step, "")
            switch cmd {
            case "find":
                let src = engine.source as NSString
                let r = src.range(of: arg)
                guard r.location != NSNotFound else { print("not found: \(arg)"); exit(1) }
                engine.selectedRange = NSRange(location: NSMaxRange(r), length: 0)
            case "key":
                switch arg {
                case "return": key("\r", 36)
                case "shift-return": key("\r", 36, .shift)
                case "tab": key("\t", 48)
                case "shift-tab": key("\u{19}", 48, .shift)
                case "backspace": key("\u{7f}", 51)
                case "left": key("\u{F702}", 123, [.numericPad, .function])
                case "right": key("\u{F703}", 124, [.numericPad, .function])
                case "up": key("\u{F700}", 126, [.numericPad, .function])
                case "down": key("\u{F701}", 125, [.numericPad, .function])
                default: print("unknown key \(arg)")
                }
            case "type":
                for ch in arg { key(String(ch), 0) }
            case "marked":
                view.setMarkedText(arg, selectedRange: NSRange(location: (arg as NSString).length, length: 0),
                                   replacementRange: NSRange(location: NSNotFound, length: 0))
            case "commit":
                view.insertText(arg, replacementRange: NSRange(location: NSNotFound, length: 0))
            case "show":
                show("  ")
            default:
                print("unknown step \(step)")
            }
        }
        show("result")
        if let out = value(CommandLine.arguments, "--out"), let r = engine.caretRect {
            // The editor view's own drawing, cropped around the caret.
            let crop = NSRect(x: 0, y: max(0, r.minY - 160), width: view.bounds.width, height: 320)
            if let rep = view.bitmapImageRepForCachingDisplay(in: crop) {
                view.cacheDisplay(in: crop, to: rep)
                try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: out))
            }
        }
    }

    private static func value(_ args: [String], _ key: String) -> String? {
        guard let i = args.firstIndex(of: key), i + 1 < args.count else { return nil }
        return args[i + 1]
    }
}
