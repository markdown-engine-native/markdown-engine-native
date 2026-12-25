#if os(iOS)
import UIKit

/// Underlines the misspelled words of an editor. The system's checker works on the main thread only,
/// so it gets a piece of prose at a time, a few milliseconds in one go; answers are kept by the
/// piece's text, so scrolling back and typing elsewhere check nothing again. Text without Latin (or
/// other non-Chinese, -Japanese, -Korean) letters is never sent.
@MainActor
final class MDSpeller {
    private weak var view: MarkdownEditorView?
    private lazy var checker = UITextChecker()
    /// Misspelled words of the pieces checked so far (UTF-16 ranges in each), by text.
    private var known: [String: [NSRange]] = [:]
    /// Pieces still to check.
    private var todo: [String] = []
    private var work: DispatchWorkItem?
    private var checking = false
    /// What is underlined.
    private(set) var marks: [NSRange] = []

    init(_ view: MarkdownEditorView) { self.view = view }

    /// The languages words are checked in: those of the user's keyboards and settings the checker
    /// has; English when it has none of them (Latin words in Chinese text). A word one of them knows is
    /// right. (Not Chinese, Japanese and Korean: for them every Latin word is right.)
    private(set) lazy var languages: [String] = {
        let has = UITextChecker.availableLanguages
        var out: [String] = []
        for l in UITextInputMode.activeInputModes.compactMap(\.primaryLanguage) + Locale.preferredLanguages {
            let id = l.replacingOccurrences(of: "-", with: "_")
            guard let base = id.split(separator: "_").first.map(String.init), !["zh", "yue", "ja", "ko"].contains(base),
                  let found = has.first(where: { $0 == id }) ?? has.first(where: { $0 == base || $0.hasPrefix(base + "_") }),
                  !out.contains(found) else { continue }
            out.append(found)
        }
        return out.isEmpty ? has.filter { $0.hasPrefix("en") }.prefix(1).map { $0 } : out
    }()

    /// The text, or what is seen of it, changed: known answers show at once, the rest is checked after
    /// a short rest.
    func changed() {
        guard let view, view.checksSpelling else {
            if !marks.isEmpty { set([]) }
            return
        }
        show()
        work?.cancel()
        let w = DispatchWorkItem { [weak self] in MainActor.assumeIsolated { self?.start() } }
        work = w
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.35, execute: w)
    }

    /// Languages or learned words changed.
    func forget() {
        known = [:]
        changed()
    }

    private func pieces() -> [(location: Int, text: String)] {
        guard let view else { return [] }
        let seen = view.visiblePart
        guard !seen.isNull, seen.height > 0 else { return [] }
        return view.engine.prose(y0: seen.minY - 300, y1: seen.maxY + 300)
    }

    private func start() {
        guard let view, view.checksSpelling, !languages.isEmpty else { return }
        var seen = Set<String>()
        todo = pieces().map(\.text).filter { known[$0] == nil && seen.insert($0).inserted }
        if known.count > 5000 { known = [:] }
        go()
    }

    private func go() {
        guard !checking, !todo.isEmpty else { return }
        checking = true
        let t0 = CACurrentMediaTime()
        while let s = todo.first, CACurrentMediaTime() - t0 < 0.004 {
            todo.removeFirst()
            known[s] = MDSpelling.needsChecking(s) ? misspelled(in: s as NSString) : []
        }
        checking = false
        if todo.isEmpty { return show() }
        DispatchQueue.main.async { [weak self] in self?.go() }
    }

    func misspelled(in s: NSString) -> [NSRange] {
        guard let first = languages.first else { return [] }
        var out: [NSRange] = []
        var at = 0
        while at < s.length {
            let r = checker.rangeOfMisspelledWord(in: s as String, range: NSRange(location: 0, length: s.length), startingAt: at, wrap: false, language: first)
            guard r.location != NSNotFound, r.length > 0, NSMaxRange(r) > at else { break }
            at = NSMaxRange(r)
            let word = s.substring(with: r)
            if MDSpelling.hasCJK(word) { continue }
            let all = NSRange(location: 0, length: r.length)
            if languages.dropFirst().contains(where: { checker.rangeOfMisspelledWord(in: word, range: all, startingAt: 0, wrap: false, language: $0).location == NSNotFound }) { continue }
            out.append(r)
        }
        return out
    }

    /// Underlines what is known. The word the caret is in is left alone while typing.
    private func show() {
        guard let view else { return }
        let sel = view.engine.selectedRange
        var found: [NSRange] = []
        for p in pieces() {
            for r in known[p.text] ?? [] {
                let d = NSRange(location: p.location + r.location, length: r.length)
                if sel.length == 0, sel.location >= d.location, sel.location <= NSMaxRange(d) { continue }
                found.append(d)
            }
        }
        set(found)
    }

    private func set(_ found: [NSRange]) {
        guard found != marks else { return }
        marks = found
        view?.setNeedsDisplay()
    }

    /// The misspelled word the selection is on or the caret in, and what may have been meant.
    func word(at sel: NSRange) -> (range: NSRange, word: String, guesses: [String])? {
        guard let view, view.checksSpelling else { return nil }
        for p in pieces() where sel.location >= p.location && NSMaxRange(sel) <= p.location + (p.text as NSString).length {
            guard let r = known[p.text]?.first(where: { sel.location >= p.location + $0.location && NSMaxRange(sel) <= p.location + NSMaxRange($0) }) else { continue }
            var guesses: [String] = []
            for l in languages {
                for g in checker.guesses(forWordRange: r, in: p.text, language: l) ?? [] where !guesses.contains(g) { guesses.append(g) }
            }
            return (NSRange(location: p.location + r.location, length: r.length), (p.text as NSString).substring(with: r), guesses)
        }
        return nil
    }

    func ignore(_ word: String) {
        checker.ignoreWord(word)
        forget()
    }

    func learn(_ word: String) {
        UITextChecker.learnWord(word)
        forget()
    }

    /// Red dots under the words (over the text; not part of a picture of the document).
    func draw(in ctx: CGContext, rect: CGRect) {
        guard let view, !marks.isEmpty else { return }
        ctx.saveGState()
        ctx.setStrokeColor(UIColor.systemRed.resolvedColor(with: view.traitCollection).cgColor)
        ctx.setLineWidth(2)
        ctx.setLineCap(.round)
        ctx.setLineDash(phase: 0, lengths: [0, 4])
        for r in marks.flatMap({ view.engine.rangeRects($0) }) where r.insetBy(dx: 0, dy: -4).intersects(rect) {
            let y = r.minY + r.height * 0.86
            ctx.move(to: CGPoint(x: r.minX + 1, y: y))
            ctx.addLine(to: CGPoint(x: r.maxX - 1, y: y))
        }
        ctx.strokePath()
        ctx.restoreGState()
    }
}
#endif
