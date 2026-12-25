import Foundation

/// What both editors' spelling checks share: which text the system's checker is asked about.
enum MDSpelling {
    /// Whether the checker could flag anything in `s`: letters other than Chinese, Japanese or
    /// Korean ones.
    static func needsChecking(_ s: String) -> Bool {
        s.unicodeScalars.contains { $0.properties.isAlphabetic && !isCJK($0) }
    }

    /// The checker can split mixed Chinese / Latin text into "words" (`排版：parley`) and flag them;
    /// Chinese is never flagged.
    static func hasCJK(_ s: String) -> Bool { s.unicodeScalars.contains { isCJK($0) } }

    private static func isCJK(_ u: Unicode.Scalar) -> Bool {
        switch u.value {
        case 0x2E80...0x9FFF, 0xAC00...0xD7AF, 0xF900...0xFAFF, 0xFE30...0xFE4F, 0xFF00...0xFFEF, 0x20000...0x2FA1F: return true
        default: return false
        }
    }
}

extension MDEngine {
    /// The prose pieces between two heights: UTF-16 location in the document and text (code, formulas,
    /// link targets and folded content are left out).
    func prose(y0: CGFloat, y1: CGFloat) -> [(location: Int, text: String)] {
        let ranges = proseRanges(y0: y0, y1: y1)
        guard let lo = ranges.map(\.location).min(), let hi = ranges.map({ NSMaxRange($0) }).max() else { return [] }
        // One substring for all of them (each call finds its position from the document's start).
        let (s, got) = substring(NSRange(location: lo, length: hi - lo))
        let span = s as NSString
        return ranges.compactMap { r in
            let a = r.location - got.location
            guard a >= 0, a + r.length <= span.length else { return nil }
            return (r.location, span.substring(with: NSRange(location: a, length: r.length)))
        }
    }
}
