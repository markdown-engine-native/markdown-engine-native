import CMarkdownEngineNative
import CoreText
import Foundation

/// PingFang for the engine where the system only has it in Apple's `hvgl` outline format (iOS 18 and
/// later; a Mac that never downloaded the older file). The font library under the engine skips such
/// files, which left Chinese as empty boxes. The engine needs no outlines: it lays text out with a
/// copy of the font's other tables (about 0.7 of 61 MB), and drawing uses the system's own font.
enum MDSystemFonts {
    /// The table that names the system font to draw with (in the copies made here).
    private static let marker = tag("MDsy")
    private static let hvgl = tag("hvgl")

    /// Done once, before the first engine.
    static let install: Void = {
        let font = CTFontCreateWithName("PingFangSC-Regular" as CFString, 16, nil)
        guard let data = layoutCopy(of: font) else { return }
        data.withUnsafeBytes { p in
            _ = md_fonts_register(p.bindMemory(to: UInt8.self).baseAddress, p.count, nil, nil)
        }
    }()

    private static func tag(_ s: String) -> UInt32 { s.utf8.reduce(0) { $0 << 8 | UInt32($1) } }

    /// `font`'s file without its outlines, naming the font to draw with; nil when its outlines are in a
    /// format the engine's font library reads (nothing to do) or it is not PingFang at all.
    static func layoutCopy(of font: CTFont) -> Data? {
        let name = CTFontCopyPostScriptName(font) as String
        guard name.hasPrefix("PingFang"), let list = CTFontCopyAvailableTables(font, []) else { return nil }
        // (An array of bare numbers, not of objects.)
        let tags = (0..<CFArrayGetCount(list)).map { UInt32(truncatingIfNeeded: UInt(bitPattern: CFArrayGetValueAtIndex(list, $0))) }
        guard tags.contains(hvgl) else { return nil }
        var tables: [(tag: UInt32, data: Data)] = [(marker, Data(name.utf8))]
        for t in tags where t != hvgl {
            if let d = CTFontCopyTable(font, t, []) { tables.append((t, d as Data)) }
        }
        tables.sort { $0.tag < $1.tag }
        return file(tables)
    }

    /// A font file (sfnt) of these tables, sorted by tag.
    private static func file(_ tables: [(tag: UInt32, data: Data)]) -> Data {
        var out = Data()
        func put32(_ v: UInt32) { withUnsafeBytes(of: v.bigEndian) { out.append(contentsOf: $0) } }
        func put16(_ v: Int) { withUnsafeBytes(of: UInt16(v).bigEndian) { out.append(contentsOf: $0) } }
        let n = tables.count
        var log = 0
        while 2 << log <= n { log += 1 }
        put32(0x0001_0000)
        put16(n)
        put16(16 << log)
        put16(log)
        put16(n * 16 - (16 << log))
        var at = 12 + 16 * n
        for t in tables {
            put32(t.tag)
            put32(0) // (The checksum: not looked at.)
            put32(UInt32(at))
            put32(UInt32(t.data.count))
            at += (t.data.count + 3) & ~3
        }
        for t in tables {
            out.append(t.data)
            out.append(Data(count: (4 - t.data.count % 4) % 4))
        }
        return out
    }

    /// The system font to draw with for a font file made here; nil for any other font.
    static func drawnWith(_ bytes: UnsafePointer<UInt8>, _ len: Int) -> String? {
        let b = UnsafeBufferPointer(start: bytes, count: len)
        func u32(_ i: Int) -> Int { Int(b[i]) << 24 | Int(b[i + 1]) << 16 | Int(b[i + 2]) << 8 | Int(b[i + 3]) }
        guard len > 12, u32(0) == 0x0001_0000 else { return nil }
        let n = Int(b[4]) << 8 | Int(b[5])
        guard len >= 12 + 16 * n else { return nil }
        for k in 0..<n where u32(12 + 16 * k) == Int(marker) {
            let (at, count) = (u32(12 + 16 * k + 8), u32(12 + 16 * k + 12))
            guard at + count <= len else { return nil }
            return String(decoding: b[at..<at + count], as: UTF8.self)
        }
        return nil
    }
}
