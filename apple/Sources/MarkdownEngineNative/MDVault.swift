import Foundation

/// The files of a notes folder (an Obsidian vault) by name: `![[cat.png]]` or `![](cat.png)`
/// written without its folder is found wherever it is in the vault, as Obsidian finds it.
/// A source with folders (`img/cat.png`) matches files whose path ends that way. When several
/// files match, the one in the document's own folder wins, then the one with the shortest path.
///
/// The vault is read once, on the first lookup (hidden folders such as `.obsidian` and `.git`
/// left out); `reload()` after files were added, moved or deleted. Main thread only.
public final class MDVault {
    public let root: URL
    /// Which files are indexed (lower-case extensions); nil: every file.
    public let extensions: Set<String>?
    private var byName: [String: [URL]]?

    public init(root: URL, extensions: Set<String>? = MDVault.imageExtensions) {
        self.root = root.standardizedFileURL
        self.extensions = extensions
    }

    /// Picture files (what `MDImageLoader` looks up).
    public static let imageExtensions: Set<String> = ["png", "jpg", "jpeg", "gif", "webp", "heic", "heif", "tif", "tiff", "bmp", "svg", "avif"]

    /// Reads the vault again on the next lookup.
    public func reload() {
        byName = nil
    }

    /// The file `source` names (`cat.png`, `img/cat.png`, percent-encoded or not), preferring
    /// the folder `near` (the document's); nil when there is none.
    public func find(_ source: String, near: URL? = nil) -> URL? {
        var s = source.trimmingCharacters(in: .whitespaces)
        if let d = s.removingPercentEncoding { s = d }
        while s.hasPrefix("./") { s.removeFirst(2) }
        let parts = s.split(separator: "/").map(String.init).filter { !$0.isEmpty && $0 != "." }
        guard let name = parts.last?.lowercased(), !parts.contains("..") else { return nil }
        var candidates = index()[name] ?? []
        if parts.count > 1 {
            let tail = "/" + parts.joined(separator: "/").lowercased()
            candidates = candidates.filter { $0.path.lowercased().hasSuffix(tail) }
        }
        guard !candidates.isEmpty else { return nil }
        let folder = near?.standardizedFileURL.path
        return candidates.min { a, b in
            let (ia, ib) = (a.deletingLastPathComponent().path == folder, b.deletingLastPathComponent().path == folder)
            if ia != ib { return ia }
            let (da, db) = (a.pathComponents.count, b.pathComponents.count)
            return da != db ? da < db : a.path < b.path
        }
    }

    private func index() -> [String: [URL]] {
        if let byName { return byName }
        var map: [String: [URL]] = [:]
        let keys: [URLResourceKey] = [.isRegularFileKey]
        if let e = FileManager.default.enumerator(at: root, includingPropertiesForKeys: keys, options: [.skipsHiddenFiles, .skipsPackageDescendants]) {
            for case let url as URL in e {
                guard (try? url.resourceValues(forKeys: Set(keys)))?.isRegularFile == true else { continue }
                if let ext = extensions, !ext.contains(url.pathExtension.lowercased()) { continue }
                map[url.lastPathComponent.lowercased(), default: []].append(url.standardizedFileURL)
            }
        }
        byName = map
        return map
    }
}
