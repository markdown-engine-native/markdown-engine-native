//! Find as shown: the text a reader sees (markers, link addresses, `[[target|` … hidden), each
//! character mapped back to the source, so that a search matches what is on the screen — also
//! across formatting (`**粗体**English` is found as 粗体English) — and every match found is one
//! that can be highlighted. Built from the parse tree as the layout shows a block without the
//! caret in it, so the matches do not change as the caret moves.
//!
//! Left out: block formulas (drawn as formulas), pictures, HTML blocks (shown from their
//! Markdown equivalent), the properties panel, custom blocks; in a reader also link definitions
//! and comments (an editor shows them).

use std::ops::Range;

use crate::layout::Engine;
use crate::parse::{Block, BlockKind, HtmlTag, Inline, InlineKind};

/// One stretch of text as shown (a paragraph, a heading, a table cell, a code line …): its
/// characters and, for each, the source it stands for.
pub(crate) struct Unit {
    chars: Vec<char>,
    map: Vec<Range<usize>>,
}

struct Builder<'a> {
    src: &'a str,
    units: Vec<Unit>,
    cur: Unit,
    engine: &'a Engine,
}

impl Builder<'_> {
    /// Source text shown as written.
    fn src(&mut self, r: Range<usize>) {
        for (i, c) in self.src[r.clone()].char_indices() {
            let a = r.start + i;
            self.cur.chars.push(c);
            self.cur.map.push(a..a + c.len_utf8());
        }
    }

    /// Text shown for a whole source range (each character stands for all of it).
    fn atomic(&mut self, text: &str, r: Range<usize>) {
        for c in text.chars() {
            self.cur.chars.push(c);
            self.cur.map.push(r.clone());
        }
    }

    fn end(&mut self) {
        if !self.cur.chars.is_empty() {
            let u = std::mem::replace(&mut self.cur, Unit { chars: Vec::new(), map: Vec::new() });
            self.units.push(u);
        }
    }

    fn inlines(&mut self, nodes: &[Inline]) {
        for n in nodes {
            let r = n.range.clone();
            match &n.kind {
                InlineKind::Text => self.src(r),
                InlineKind::Escape => self.src(r.start + 1..r.end),
                InlineKind::SoftBreak | InlineKind::HardBreak => self.atomic("\n", r),
                InlineKind::Code { inner } | InlineKind::Math { inner } => self.src(inner.clone()),
                InlineKind::Delim { children, .. } | InlineKind::Link { children, .. } | InlineKind::Spoiler { children, .. } => self.inlines(children),
                InlineKind::Wiki { display } => {
                    // What the host said to show (no alias written), else the text as written.
                    let shown = if self.src[r.clone()].contains('|') {
                        None
                    } else {
                        match self.engine.wikis.by_target(crate::wiki::wiki_target(&self.src[r.clone()])) {
                            Some(crate::wiki::WikiState::Resolved { display: Some(d), .. }) => Some(d.clone()),
                            _ => None,
                        }
                    };
                    match shown {
                        Some(t) => self.atomic(&t, display.clone()),
                        None => self.src(display.clone()),
                    }
                }
                InlineKind::AutoLink { url } => match crate::parse::display_url(&self.src[url.clone()]) {
                    Some(t) => self.atomic(&t, url.clone()),
                    None => self.src(url.clone()),
                },
                InlineKind::Entity => match crate::parse::entity_text(&self.src[r.clone()]) {
                    Some(t) => self.atomic(&t, r),
                    None => self.src(r),
                },
                InlineKind::FootnoteRef { label } => match self.engine.doc.note_number(&self.src[label.clone()]) {
                    Some(k) => self.atomic(&k.to_string(), label.clone()),
                    None => self.src(label.clone()),
                },
                // Found as written (`[x]`), which a search for open tasks types.
                InlineKind::Tag | InlineKind::Checkbox { .. } => self.src(r),
                InlineKind::Html { tag: HtmlTag::Br, .. } => self.atomic("\n", r),
                InlineKind::Html { tag: HtmlTag::Img, .. } => {}
                InlineKind::Html { children, .. } => self.inlines(children),
                InlineKind::Image { .. } | InlineKind::Comment => {}
            }
        }
    }

    fn blocks(&mut self, list: &[Block]) {
        for b in list {
            match &b.kind {
                BlockKind::Paragraph(inl) => {
                    self.inlines(&inl.nodes);
                    self.end();
                }
                BlockKind::Heading { content, .. } => {
                    self.inlines(&content.nodes);
                    self.end();
                }
                BlockKind::Code { lang, body, .. } => {
                    // A custom block is drawn by the host.
                    if self.engine.customs.handles(lang) {
                        continue;
                    }
                    for l in body {
                        self.src(l.clone());
                        self.end();
                    }
                }
                BlockKind::Quote { children } => self.blocks(children),
                BlockKind::Callout { title, children, .. } => {
                    self.inlines(&title.nodes);
                    self.end();
                    self.blocks(children);
                }
                BlockKind::List { items, .. } => {
                    for it in items {
                        self.blocks(&it.children);
                    }
                }
                BlockKind::Table { aligns, rows, .. } => {
                    // Cells inside a merged one are not shown.
                    let spans = crate::parse::table_spans(rows, aligns.len(), None);
                    for (row, sp) in rows.iter().zip(&spans) {
                        for (c, _) in row.cells.iter().zip(sp).filter(|(_, s)| s.0 > 0) {
                            self.inlines(&c.inlines.nodes);
                            self.end();
                        }
                    }
                }
                BlockKind::Footnote { label, children, .. } => {
                    match self.engine.doc.note_number(&self.src[label.clone()]) {
                        Some(k) => self.atomic(&k.to_string(), label.clone()),
                        None => self.src(label.clone()),
                    }
                    self.end();
                    self.blocks(children);
                }
                // An editor shows them (muted); a reader hides them.
                BlockKind::LinkDef { .. } | BlockKind::Comment { .. } if self.engine.editable => {
                    self.src(b.range.clone());
                    self.end();
                }
                _ => {}
            }
        }
    }
}

/// The document's text as shown, in stretches.
pub(crate) fn shown_text(engine: &Engine) -> Vec<Unit> {
    let mut b = Builder { src: &engine.text, units: Vec::new(), cur: Unit { chars: Vec::new(), map: Vec::new() }, engine };
    b.blocks(&engine.doc.blocks);
    b.end();
    b.units
}

fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// A match: its source range and the pieces of source it shows (more than one when it runs
/// across hidden markers).
pub(crate) struct Found {
    pub range: Range<usize>,
    pub pieces: Vec<Range<usize>>,
}

/// Non-overlapping matches of `q` in the text as shown, in document order.
pub(crate) fn find_shown(engine: &Engine, q: &str, case: bool) -> Vec<Found> {
    let needle: Vec<char> = if case { q.chars().collect() } else { q.chars().map(fold).collect() };
    if needle.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for u in shown_text(engine) {
        let hay: Vec<char> = if case { u.chars.clone() } else { u.chars.iter().map(|&c| fold(c)).collect() };
        let mut i = 0;
        while i + needle.len() <= hay.len() {
            if hay[i..i + needle.len()] == needle[..] {
                let j = i + needle.len();
                let mut pieces: Vec<Range<usize>> = Vec::new();
                for r in &u.map[i..j] {
                    match pieces.last_mut() {
                        Some(p) if p.end == r.start || (p.start <= r.start && r.end <= p.end) => p.end = p.end.max(r.end),
                        _ => pieces.push(r.clone()),
                    }
                }
                let range = pieces[0].start..pieces[pieces.len() - 1].end;
                out.push(Found { range, pieces });
                i = j;
            } else {
                i += 1;
            }
        }
    }
    out.sort_by_key(|f| f.range.start);
    out.dedup_by(|a, b| a.range == b.range);
    out
}

/// The text shown for source range `lo..hi` (a selection): the characters whose source lies
/// inside it, a newline between stretches. What "use the selection for find" should search for:
/// selecting 粗体English gives 粗体English, not `粗体**English`. Empty when nothing shown is in it.
pub(crate) fn shown_between(engine: &Engine, lo: usize, hi: usize) -> String {
    let mut parts: Vec<String> = Vec::new();
    if lo < hi {
        for u in shown_text(engine) {
            let s: String = u.chars.iter().zip(&u.map).filter(|(_, r)| lo <= r.start && r.end <= hi).map(|(c, _)| *c).collect();
            if !s.is_empty() {
                parts.push(s);
            }
        }
    }
    parts.join("\n")
}

/// The source that replaces match `f` by `with`: its first piece becomes `with`, the other pieces
/// go, and the markers between them stay (`**粗体**English` → `**X**`).
pub(crate) fn replacement(src: &str, f: &Found, with: &str) -> String {
    let mut out = String::from(with);
    for w in f.pieces.windows(2) {
        out.push_str(&src[w[0].end..w[1].start]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine(src: &str, editable: bool) -> Engine {
        let mut e = Engine::new(false, 15.0);
        e.editable = editable;
        e.set_text(format!("{src}\n\n尾段\n"));
        e.layout(600.0);
        e
    }

    /// (matches, find-highlight rectangles drawn) for `q` in `src`.
    fn found(src: &str, q: &str, editable: bool) -> (usize, usize) {
        let mut e = engine(src, editable);
        if editable {
            let end = e.source().len();
            e.set_selection(end, end);
        }
        let n = e.find(q, false);
        e.paint(0.0, 1e6);
        let bg = e.theme.find_bg;
        (n, e.paint_buf.cmds.iter().filter(|c| c.kind == crate::paint::CMD_FILL_RECT && c.color == bg).count())
    }

    #[test]
    fn what_is_shown_is_found_and_highlighted() {
        for editable in [false, true] {
            // Visible: found, every match highlighted.
            for (src, q, n) in [
                ("**粗体**English", "粗体English", 1),
                ("a\\*b", "a*b", 1),
                ("[苹果文档](https://e.com/x)", "苹果", 1),
                ("[[笔记|苹果别名]]", "苹果", 1),
                ("| 苹果 | 香蕉 |\n|---|---|\n| 1 | 2 |", "苹果", 1),
                ("```\nlet apple = 1\n```", "apple", 1),
                ("- 苹果\n- [x] 苹果", "苹果", 2),
                ("文字[^1]\n\n[^1]: 脚注苹果", "苹果", 1),
                ("读书 #苹果 ==苹果== <u>苹果</u>", "苹果", 3),
                ("# APPLE 标题", "apple", 1),
            ] {
                assert_eq!(found(src, q, editable), (n, n), "{src:?} / {q:?} (editable {editable})");
            }
            // Hidden: not found (nothing on the screen to highlight).
            for (src, q) in [("[文档](https://e.com/apple)", "apple"), ("[[苹果笔记|别名]]", "苹果"), ("$$\nx_{apple}\n$$", "apple"), ("**粗体**", "**")] {
                assert_eq!(found(src, q, editable).0, 0, "{src:?} / {q:?} (editable {editable})");
            }
        }
    }

    #[test]
    fn footnotes_are_numbered_in_the_order_of_reference() {
        let src = "先说[^note]，再说[^7]，又说[^note]。\n\n[^7]: 第二个\n[^note]: 第一个\n[^unused]: 没人引用";
        let e = engine(src, false);
        assert_eq!(e.doc.note_order, vec!["note".to_string(), "7".to_string()]);
        // What is shown: 1 and 2 (also at the definitions); an unused one keeps its label.
        let shown: Vec<String> = shown_text(&e).iter().map(|u| u.chars.iter().collect()).collect();
        assert_eq!(shown[0], "先说1，再说2，又说1。");
        assert!(shown.contains(&"2".to_string()) && shown.contains(&"1".to_string()) && shown.contains(&"unused".to_string()), "{shown:?}");
    }

    #[test]
    fn the_host_display_text_is_found() {
        let mut e = engine("见 [[书名#page=152]]", false);
        while let Some((id, _)) = e.wikis.next_request() {
            e.wikis.set(id, true, "p.152", "");
        }
        e.layout(600.0);
        assert_eq!(e.find("p.152", false), 1);
        assert_eq!(e.find("page", false), 0);
    }

    #[test]
    fn the_selection_as_shown_finds_itself() {
        for editable in [false, true] {
            let mut e = engine("**粗体**English 和 [苹果](https://e.com) 再 **粗体**English", editable);
            let src = e.source().to_string();
            let lo = src.find("粗体").unwrap();
            let hi = src.find("English").unwrap() + "English".len();
            e.set_selection(lo, hi);
            assert_eq!(e.selected_text(), "粗体**English");
            assert_eq!(e.selected_shown_text(), "粗体English");
            assert_eq!(e.find(&e.selected_shown_text(), false), 2);
            // Link text without its address; a selection of hidden source only gives that source.
            let lo = src.find("[苹果").unwrap();
            let hi = src.find(") 再").unwrap() + 1;
            e.set_selection(lo, hi);
            assert_eq!(e.selected_shown_text(), "苹果", "editable {editable}");
            let lo = src.find("https").unwrap();
            e.set_selection(lo, lo + 5);
            assert_eq!(e.selected_shown_text(), "https");
        }
    }

    #[test]
    fn replacing_across_markers_keeps_them() {
        let mut e = engine("**粗体**English 和 **粗体**English", true);
        assert_eq!(e.find("粗体English", false), 2);
        assert_eq!(e.replace_found("X", false), 1);
        assert!(e.source().starts_with("**X** 和 **粗体**English"), "{:?}", e.source());
        assert_eq!(e.replace_found("Y", true), 1);
        assert!(e.source().starts_with("**X** 和 **Y**"), "{:?}", e.source());
        // In the source: markers and addresses too.
        let mut e = engine("**粗体** [文档](https://e.com/apple)", true);
        assert_eq!(e.find_in("**", false, true), 2);
        assert_eq!(e.find_in("apple", false, true), 1);
    }
}
