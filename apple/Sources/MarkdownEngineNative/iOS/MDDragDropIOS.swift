#if os(iOS)
import UIKit
import UniformTypeIdentifiers

/// The text a drag from an editor holds (`UIDragItem.localObject`).
@MainActor
final class MDDraggedText {
    weak var from: MarkdownEditorView?
    let range: NSRange
    let revision: UInt64

    init(_ from: MarkdownEditorView, _ range: NSRange) {
        self.from = from
        self.range = range
        revision = from.engine.revision
    }
}

/// Dragging the selection out of an editor (a long press on it) and dropping into it: within the
/// editor the text moves; to other apps it goes as Markdown, HTML and plain text; what comes from
/// them goes in as a paste does (`onPasteImage` for pictures). The caret shows where it goes.
extension MarkdownEditorView: UIDragInteractionDelegate, UIDropInteractionDelegate {
    // MARK: Out

    /// What a drag that starts at `p` takes along: the selection, when it starts on it.
    func dragItems(at p: CGPoint) -> [UIDragItem] {
        let r = engine.selectedRange
        guard r.length > 0, engine.markedRange == nil, engine.rangeRects(r).contains(where: { $0.contains(p) }) else { return [] }
        let s = engine.selectedText
        let provider = NSItemProvider()
        for (type, text) in [(Self.markdownType, s), (UTType.html.identifier, MDEngine.html(s)), (UTType.utf8PlainText.identifier, s)] {
            // (The app's own kind is for these views.)
            provider.registerDataRepresentation(forTypeIdentifier: type, visibility: type == Self.markdownType ? .team : .all) { done in
                done(Data(text.utf8), nil)
                return nil
            }
        }
        let item = UIDragItem(itemProvider: provider)
        item.localObject = MDDraggedText(self, r)
        return [item]
    }

    public func dragInteraction(_ interaction: UIDragInteraction, itemsForBeginning session: UIDragSession) -> [UIDragItem] {
        dragItems(at: session.location(in: self))
    }

    /// The selected text is lifted, not the whole view.
    public func dragInteraction(_ interaction: UIDragInteraction, previewForLifting item: UIDragItem, session: UIDragSession) -> UITargetedDragPreview? {
        let seen = visiblePart
        let rects = engine.rangeRects(engine.selectedRange).map { $0.intersection(seen) }.filter { !$0.isNull && $0.height > 1 && $0.width > 1 }
        guard let first = rects.first else { return nil }
        let all = rects.dropFirst().reduce(first) { $0.union($1) }.integral
        let format = UIGraphicsImageRendererFormat()
        format.scale = window?.screen.scale ?? 2
        let picture = UIGraphicsImageRenderer(size: all.size, format: format).image { r in
            r.cgContext.translateBy(x: -all.minX, y: -all.minY)
            drawContent(in: r.cgContext, rect: all)
        }
        let view = UIImageView(image: picture)
        let parameters = UIDragPreviewParameters(textLineRects: rects.map { NSValue(cgRect: $0.offsetBy(dx: -all.midX, dy: -all.midY).offsetBy(dx: all.width / 2, dy: all.height / 2)) })
        parameters.backgroundColor = UIColor(cgColor: MDPainter.color(engine.background))
        return UITargetedDragPreview(view: view, parameters: parameters, target: UIDragPreviewTarget(container: self, center: CGPoint(x: all.midX, y: all.midY)))
    }

    // MARK: In

    private var takesImages: Bool { onPasteImage != nil || onPasteImageMarkdown != nil }

    func canDrop(_ providers: [NSItemProvider]) -> Bool {
        guard engine.isEditable else { return false }
        let types = [Self.markdownType, UTType.html.identifier, UTType.plainText.identifier, UTType.url.identifier] + (takesImages ? [UTType.image.identifier] : [])
        return providers.contains { p in types.contains { p.hasItemConformingToTypeIdentifier($0) } }
    }

    public func dropInteraction(_ interaction: UIDropInteraction, canHandle session: UIDropSession) -> Bool {
        canDrop(session.items.map(\.itemProvider))
    }

    public func dropInteraction(_ interaction: UIDropInteraction, sessionDidEnter session: UIDropSession) {
        dropping(true)
    }

    public func dropInteraction(_ interaction: UIDropInteraction, sessionDidUpdate session: UIDropSession) -> UIDropProposal {
        dropCaret(at: session.location(in: self))
        return UIDropProposal(operation: ownText(session) != nil ? .move : .copy)
    }

    public func dropInteraction(_ interaction: UIDropInteraction, sessionDidExit session: UIDropSession) {
        dropping(false)
    }

    public func dropInteraction(_ interaction: UIDropInteraction, sessionDidEnd session: UIDropSession) {
        dropping(false)
    }

    public func dropInteraction(_ interaction: UIDropInteraction, performDrop session: UIDropSession) {
        let p = session.location(in: self)
        if let own = ownText(session) {
            dropping(false)
            move(own.range, to: engine.index(at: p))
        } else {
            drop(session.items.map(\.itemProvider), at: p)
        }
        becomeFirstResponder()
    }

    /// The text of this editor that `session` drags (still where it was).
    private func ownText(_ session: UIDropSession) -> MDDraggedText? {
        guard let d = session.localDragSession?.items.first?.localObject as? MDDraggedText, d.from === self, d.revision == engine.revision else { return nil }
        return d
    }

    /// The caret follows the finger to show where the drop goes; near an edge the text scrolls.
    func dropCaret(at p: CGPoint) {
        engine.selectedRange = NSRange(location: engine.index(at: p), length: 0)
        engineDidChange(scroll: false)
        if let r = engine.caretRect { revealRect(r.insetBy(dx: 0, dy: -40)) }
    }

    /// Moves text within the document (one undo step); it is selected where it went.
    func move(_ r: NSRange, to at: Int) {
        guard engine.isEditable else { return }
        let r = clamp(r)
        guard at < r.location || at > NSMaxRange(r) else { return select(r, scrollToVisible: false) }
        let source = sourceText
        let moved = source.substring(with: r)
        if at < r.location {
            replace(NSRange(location: at, length: NSMaxRange(r) - at), with: moved + source.substring(with: NSRange(location: at, length: r.location - at)))
            select(NSRange(location: at, length: r.length))
        } else {
            replace(NSRange(location: r.location, length: at - r.location), with: source.substring(with: NSRange(location: NSMaxRange(r), length: at - NSMaxRange(r))) + moved)
            select(NSRange(location: at - r.length, length: r.length))
        }
    }

    /// Puts what `providers` hold in at `p`, once it is there (another app may take a moment).
    func drop(_ providers: [NSItemProvider], at p: CGPoint, done: (() -> Void)? = nil) {
        dropping(false)
        engine.selectedRange = NSRange(location: engine.index(at: p), length: 0)
        engineDidChange(scroll: false)
        let at = engine.selectedRange.location, revision = engine.revision
        let inCode = engine.caretInCode
        var parts = [String?](repeating: nil, count: providers.count)
        let all = DispatchGroup()
        for (k, provider) in providers.enumerated() {
            all.enter()
            markdown(of: provider, inCode: inCode) { s in
                parts[k] = s
                all.leave()
            }
        }
        all.notify(queue: .main) { [weak self] in
            MainActor.assumeIsolated {
                defer { done?() }
                let s = parts.compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: "\n")
                guard let self, self.engine.isEditable, !s.isEmpty else { return }
                self.unmarkText()
                // Typed meanwhile: where the caret is now.
                let r = self.engine.revision == revision ? NSRange(location: at, length: 0) : self.engine.selectedRange
                self.engine.insert(s, replacing: self.clamp(r))
                self.engineDidChange()
            }
        }
    }

    /// What one thing dropped is as Markdown (the order as for a paste). `got` on the main thread.
    private func markdown(of provider: NSItemProvider, inCode: Bool, got: @escaping @MainActor (String?) -> Void) {
        func load(_ type: String, _ use: @escaping @MainActor (Data?) -> Void) {
            provider.loadDataRepresentation(forTypeIdentifier: type) { data, _ in
                DispatchQueue.main.async { MainActor.assumeIsolated { use(data) } }
            }
        }
        func string(_ d: Data?) -> String? { d.flatMap { String(data: $0, encoding: .utf8) } }
        let has = provider.hasItemConformingToTypeIdentifier
        func plain() {
            if provider.canLoadObject(ofClass: NSString.self), has(UTType.plainText.identifier) {
                provider.loadObject(ofClass: NSString.self) { s, _ in
                    let s = s as? String
                    DispatchQueue.main.async { MainActor.assumeIsolated { got(s) } }
                }
            } else if provider.canLoadObject(ofClass: NSURL.self) {
                provider.loadObject(ofClass: NSURL.self) { u, _ in
                    let s = (u as? URL).flatMap { $0.isFileURL ? nil : $0.absoluteString }
                    DispatchQueue.main.async { MainActor.assumeIsolated { got(s) } }
                }
            } else {
                got(nil)
            }
        }
        if has(Self.markdownType) { return load(Self.markdownType) { got(string($0)) } }
        if inCode { return plain() }
        if takesImages, has(UTType.image.identifier), !has(UTType.html.identifier), !has(UTType.plainText.identifier) {
            for type in provider.registeredTypeIdentifiers {
                guard let ext = Self.imageKinds.first(where: { $0.0.identifier == type })?.1 else { continue }
                return load(type) { [weak self] data in
                    got(data.flatMap { self?.stored(MDPastedImage(data: $0, fileURL: nil, fileExtension: ext)) })
                }
            }
            provider.loadObject(ofClass: UIImage.self) { [weak self] image, _ in
                let data = (image as? UIImage)?.pngData()
                DispatchQueue.main.async {
                    MainActor.assumeIsolated { got(data.flatMap { self?.stored(MDPastedImage(data: $0, fileURL: nil, fileExtension: "png")) }) }
                }
            }
            return
        }
        if has(UTType.html.identifier) {
            return load(UTType.html.identifier) { data in
                if let html = string(data), let md = MDEngine.markdown(fromHTML: html) { got(md) } else { plain() }
            }
        }
        plain()
    }
}
#endif
