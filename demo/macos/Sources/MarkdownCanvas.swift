import AppKit
import MarkdownEngineNative
import SwiftUI

/// The editor from the MarkdownEngineNative package, in SwiftUI.
struct MarkdownCanvas: NSViewRepresentable {
    @ObservedObject var model: DemoModel

    func makeNSView(context: Context) -> NSScrollView {
        let doc = MarkdownEditorView(engine: model.engine)
        doc.images = model.images
        doc.customBlocks = model.customBlocks
        doc.placeholder = L("Start writing…")
        doc.showsEmptyPropertiesBar = true
        doc.resolveWiki = { [weak model] target in model?.resolveWiki(target) ?? MDWikiInfo() }
        doc.resolveEmbed = { [weak model] target in model?.resolveEmbed(target) }
        doc.onLinkClick = { [weak model] link in model?.openLink(link) ?? false }
        doc.onLayout = { [weak model] in model?.refreshStats() }
        doc.onDraw = { [weak model] ms in model?.reportDraw(ms) }
        doc.onTextChange = { [weak model] _ in model?.textChanged() }
        doc.onFind = { [weak model] action in model?.handleFind(action) }
        doc.onPasteImage = { [weak model] image in model?.storePastedImage(image) }
        let scroll = doc.makeScrollView()
        model.documentView = doc
        DispatchQueue.main.async {
            doc.refresh()
            doc.window?.makeFirstResponder(doc)
        }
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {}
}
