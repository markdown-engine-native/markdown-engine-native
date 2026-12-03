//! Links under the pointer. The engine only says what was clicked; opening it is the host's
//! business (a web address in the browser, `[[note]]` or a relative path in the host's own
//! document list).

use crate::layout::Engine;
use crate::parse::{Block, BlockKind, Doc, HtmlTag, Inline, InlineKind, R, link_destination, visit_inlines};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    /// `[text](dest)`, a bare address or `<scheme:…>`: `target` is the destination as written
    /// (`www.` addresses get `http://`, `<a@b.c>` gets `mailto:`). May be relative (`other.md`,
    /// `#heading`).
    Url = 1,
    /// `[[name#heading|alias]]`: `target` is `name#heading`.
    Wiki = 2,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkHit {
    pub kind: LinkKind,
    pub target: String,
    /// The whole construct in the source.
    pub range: R,
}

/// A link drawn from text that is not the document's own (an embedded note, an HTML block shown
/// from its Markdown): where it is (block-relative) and where it goes. A click there opens it
/// (`Engine::link_at`), not the box.
#[derive(Clone, Debug, PartialEq)]
pub struct HotLink {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub kind: LinkKind,
    pub target: String,
}

/// Where a link node `[t](dest)`, `[t][label]`, `[t][]` or `[label]` points: the destination's
/// range in the source (in the definition for a reference). `r` is the node, `t` its text.
pub fn link_dest(src: &str, doc: &Doc, r: &R, t: &R) -> Option<R> {
    if r.end == t.end + 1 {
        return doc.link_def(&src[t.clone()]);
    }
    match src.as_bytes().get(t.end + 1) {
        Some(b'(') => Some(link_destination(src, t.end + 2, r.end - 1)),
        Some(b'[') => {
            let label = &src[t.end + 2..r.end - 1];
            doc.link_def(if label.trim().is_empty() { &src[t.clone()] } else { label })
        }
        _ => None,
    }
}

/// The link node `n` is, if it is one: `[text](dest)`, `<a href>`, a bare address, `[[…]]`.
fn link_node(text: &str, doc: &Doc, n: &Inline) -> Option<Option<LinkHit>> {
    let r = n.range.clone();
    Some(match &n.kind {
        InlineKind::Link { text: t, .. } => link_dest(text, doc, &r, t).map(|dest| LinkHit { kind: LinkKind::Url, target: text[dest].to_string(), range: r }),
        InlineKind::Html { tag: HtmlTag::Link, open, .. } => crate::html_in::scan_tag(text, open.start).and_then(|t| t.attr(text, "href")).and_then(|href| {
            let target = crate::html_in::decode_entities(text[href].trim());
            (!target.is_empty()).then_some(LinkHit { kind: LinkKind::Url, target, range: r })
        }),
        InlineKind::AutoLink { url } => {
            let u = &text[url.clone()];
            let target = if u.len() > 4 && u[..4].eq_ignore_ascii_case("www.") {
                format!("http://{u}")
            } else if url.start > r.start && !u.contains(':') && u.contains('@') {
                format!("mailto:{u}")
            } else {
                u.to_string()
            };
            Some(LinkHit { kind: LinkKind::Url, target, range: r })
        }
        InlineKind::Wiki { .. } => {
            let target = crate::wiki::wiki_target(&text[r.clone()]);
            Some(LinkHit { kind: LinkKind::Wiki, target: target.to_string(), range: r })
        }
        _ => return None,
    })
}

/// The outermost link containing source offset `p` (inclusive ends).
pub fn link_at_offset(text: &str, doc: &Doc, nodes: &[Inline], p: usize) -> Option<LinkHit> {
    for n in nodes {
        if p < n.range.start || p > n.range.end {
            continue;
        }
        if let Some(hit) = link_node(text, doc, n) {
            return hit;
        }
        if let InlineKind::Delim { children, .. } | InlineKind::Html { children, .. } = &n.kind
            && let Some(h) = link_at_offset(text, doc, children, p)
        {
            return Some(h);
        }
    }
    None
}

/// Every link of `doc` (source `text`), outermost ones, in document order.
pub(crate) fn all_links(text: &str, doc: &Doc) -> Vec<LinkHit> {
    fn walk(text: &str, doc: &Doc, nodes: &[Inline], out: &mut Vec<LinkHit>) {
        for n in nodes {
            match link_node(text, doc, n) {
                Some(hit) => out.extend(hit),
                None => {
                    if let InlineKind::Delim { children, .. } | InlineKind::Html { children, .. } = &n.kind {
                        walk(text, doc, children, out);
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    visit_inlines(&doc.blocks, &mut |nodes| walk(text, doc, nodes, &mut out));
    out
}

/// The tag (`#tag`) containing `p`: its range.
fn tag_at_offset(nodes: &[Inline], p: usize) -> Option<R> {
    for n in nodes {
        if p < n.range.start || p > n.range.end {
            continue;
        }
        match &n.kind {
            InlineKind::Tag => return Some(n.range.clone()),
            InlineKind::Delim { children, .. } | InlineKind::Html { children, .. } => {
                if let Some(r) = tag_at_offset(children, p) {
                    return Some(r);
                }
            }
            _ => {}
        }
    }
    None
}

fn collect_tags(src: &str, nodes: &[Inline], out: &mut Vec<String>) {
    for n in nodes {
        match &n.kind {
            InlineKind::Tag => {
                let t = src[n.range.start + 1..n.range.end].to_string();
                if !out.contains(&t) {
                    out.push(t);
                }
            }
            InlineKind::Delim { children, .. } | InlineKind::Link { children, .. } | InlineKind::Html { children, .. } => collect_tags(src, children, out),
            _ => {}
        }
    }
}

/// A footnote under the pointer: where clicking it goes, and what hovering it shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FootnoteHit {
    /// A reference goes to its definition's text; a definition's label back to the first reference.
    pub jump: usize,
    /// For a reference: the definition as plain text (hover text). Empty for a definition.
    pub text: String,
    /// What was hit, in the source.
    pub range: R,
}

/// The footnote reference containing `p`: (its range, its label's range).
fn footnote_ref_at(nodes: &[Inline], p: usize) -> Option<(R, R)> {
    for n in nodes {
        if p < n.range.start || p > n.range.end {
            continue;
        }
        match &n.kind {
            InlineKind::FootnoteRef { label } => return Some((n.range.clone(), label.clone())),
            InlineKind::Delim { children, .. } | InlineKind::Link { children, .. } | InlineKind::Html { children, .. } => {
                if let Some(h) = footnote_ref_at(children, p) {
                    return Some(h);
                }
            }
            _ => {}
        }
    }
    None
}

/// The first reference to footnote `label` in `nodes`.
fn first_ref(src: &str, nodes: &[Inline], label: &str) -> Option<usize> {
    nodes.iter().find_map(|n| match &n.kind {
        InlineKind::FootnoteRef { label: l } if &src[l.clone()] == label => Some(n.range.start),
        InlineKind::Delim { children, .. } | InlineKind::Link { children, .. } | InlineKind::Html { children, .. } => first_ref(src, children, label),
        _ => None,
    })
}

/// The footnote definition whose label (`[^1]: `) contains `p`: (label range, marker range).
fn definition_marker_at(blocks: &[Block], p: usize) -> Option<(R, R)> {
    for b in blocks {
        if p < b.range.start || p > b.range.end {
            continue;
        }
        match &b.kind {
            BlockKind::Footnote { label, marker, children } => {
                // The label is drawn as one piece: a click on it lands at either end.
                if marker.start <= p && p <= marker.end {
                    return Some((label.clone(), marker.clone()));
                }
                return definition_marker_at(children, p);
            }
            BlockKind::Quote { children } | BlockKind::Callout { children, .. } => return definition_marker_at(children, p),
            BlockKind::List { items, .. } => return items.iter().find_map(|it| definition_marker_at(&it.children, p)),
            _ => return None,
        }
    }
    None
}

/// A footnote definition (its blocks) as plain text, paragraphs on their own lines.
fn definition_text(src: &str, blocks: &[Block], at: usize) -> Option<String> {
    for b in blocks {
        if at < b.range.start || at > b.range.end {
            continue;
        }
        match &b.kind {
            BlockKind::Footnote { children, .. } if b.range.start == at => {
                let mut parts = Vec::new();
                visit_inlines(children, &mut |nodes| {
                    let mut t = String::new();
                    crate::outline::plain_text(src, nodes, &mut t);
                    if !t.trim().is_empty() {
                        parts.push(t.trim().to_string());
                    }
                });
                let mut text = parts.join("\n");
                if text.chars().count() > 600 {
                    text = text.chars().take(600).collect::<String>() + "…";
                }
                return Some(text);
            }
            BlockKind::Quote { children } | BlockKind::Callout { children, .. } | BlockKind::Footnote { children, .. } => {
                return definition_text(src, children, at);
            }
            BlockKind::List { items, .. } => return items.iter().find_map(|it| definition_text(src, &it.children, at)),
            _ => return None,
        }
    }
    None
}

impl Engine {
    /// The link drawn under document point (x, y), if any: the point must be on the link's own
    /// text, not just on its line.
    pub fn link_at(&mut self, x: f32, y: f32) -> Option<LinkHit> {
        // A link in an embedded note or an HTML block.
        let i = self.placed.partition_point(|p| p.y + p.block.height < y);
        if let Some(p) = self.placed.get(i) {
            let (bx, by) = (x - self.content_x, y - p.y);
            if let Some(l) = p.block.links.iter().find(|l| bx >= l.x && bx <= l.x + l.w && by >= l.y && by <= l.y + l.h) {
                return Some(LinkHit { kind: l.kind, target: l.target.clone(), range: p.src.clone() });
            }
        }
        // An embedded note's box opens the note.
        if let Some((target, range)) = self.embed_at(x, y) {
            return Some(LinkHit { kind: LinkKind::Wiki, target, range });
        }
        let (p, _, _) = self.hit(x, y);
        let mut found = None;
        visit_inlines(&self.doc.blocks, &mut |nodes| {
            if found.is_none() {
                found = link_at_offset(&self.text, &self.doc, nodes, p);
            }
        });
        let hit = found?;
        self.drawn_at(&hit.range, x, y).then_some(hit)
    }

    /// Whether source range `r` is drawn under document point (x, y).
    fn drawn_at(&mut self, r: &R, x: f32, y: f32) -> bool {
        self.range_rects(r.start, r.end, y - 1.0, y + 1.0).iter().any(|q| x >= q.0 - 1.0 && x <= q.0 + q.2 + 1.0 && y >= q.1 && y <= q.1 + q.3)
    }

    /// The tag drawn under document point (x, y): its name without `#`.
    pub fn tag_at(&mut self, x: f32, y: f32) -> Option<String> {
        let (p, _, _) = self.hit(x, y);
        let mut found = None;
        visit_inlines(&self.doc.blocks, &mut |nodes| {
            if found.is_none() {
                found = tag_at_offset(nodes, p);
            }
        });
        let r = found?;
        self.drawn_at(&r, x, y).then(|| self.text[r.start + 1..r.end].to_string())
    }

    /// The document's tags without `#`, in order of first use: the `tags` (or `tag`) property,
    /// then the `#tags` in the text.
    pub fn tags(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some((_, _, _, rows)) = self.front_matter_rows() {
            for r in rows.iter().filter(|r| r.key.eq_ignore_ascii_case("tags") || r.key.eq_ignore_ascii_case("tag")) {
                for t in r.value.split([',', ' ']).map(|t| t.trim().trim_start_matches('#')).filter(|t| !t.is_empty()) {
                    if !out.iter().any(|o| o == t) {
                        out.push(t.to_string());
                    }
                }
            }
        }
        visit_inlines(&self.doc.blocks, &mut |nodes| collect_tags(&self.text, nodes, &mut out));
        out
    }

    /// The footnote reference or definition label drawn under document point (x, y).
    pub fn footnote_at(&mut self, x: f32, y: f32) -> Option<FootnoteHit> {
        let (p, _, _) = self.hit(x, y);
        let mut found = None;
        visit_inlines(&self.doc.blocks, &mut |nodes| {
            if found.is_none() {
                found = footnote_ref_at(nodes, p);
            }
        });
        let hit = if let Some((range, label)) = found {
            let (def, content) = self.doc.note(&self.text[label])?;
            let text = definition_text(&self.text, &self.doc.blocks, def.start).unwrap_or_default();
            FootnoteHit { jump: content, text, range }
        } else {
            let (label, marker) = definition_marker_at(&self.doc.blocks, p)?;
            let label = &self.text[label];
            let mut jump = None;
            visit_inlines(&self.doc.blocks, &mut |nodes| {
                if jump.is_none() {
                    jump = first_ref(&self.text, nodes, label);
                }
            });
            FootnoteHit { jump: jump?, text: String::new(), range: marker }
        };
        self.drawn_at(&hit.range, x, y).then_some(hit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine(src: &str) -> Engine {
        let mut e = Engine::new(false, 15.0);
        e.set_text(src.into());
        e.layout(640.0);
        e
    }

    /// Middle of the first rectangle of `needle`'s source range.
    fn point_of(e: &mut Engine, needle: &str) -> (f32, f32) {
        let at = e.text.find(needle).unwrap();
        let r = e.range_rects(at, at + needle.len(), 0.0, 1e6)[0];
        (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0)
    }

    #[test]
    fn clicks_find_the_link_under_the_pointer() {
        let src = "see [the **docs**](https://e.com/d \"t\") and [[Note#Part|alias]] or www.x.org/p.\n\nplain text";
        let mut e = engine(src);
        let (x, y) = point_of(&mut e, "docs");
        assert_eq!(e.link_at(x, y).map(|h| (h.kind, h.target)), Some((LinkKind::Url, "https://e.com/d".into())));
        let (x, y) = point_of(&mut e, "alias");
        assert_eq!(e.link_at(x, y).map(|h| (h.kind, h.target)), Some((LinkKind::Wiki, "Note#Part".into())));
        let (x, y) = point_of(&mut e, "x.org");
        assert_eq!(e.link_at(x, y).map(|h| h.target), Some("http://www.x.org/p".into()));
        let (x, y) = point_of(&mut e, "plain");
        assert_eq!(e.link_at(x, y), None);
        // Far to the right of the line's end is not on the link.
        let (_, y) = point_of(&mut e, "alias");
        assert_eq!(e.link_at(630.0, y), None);
    }

    #[test]
    fn reference_and_html_links() {
        let src = "a [docs][d] b [d] c <a href=\"https://h.org/?a=1&amp;b=2\">html</a>\n\n[d]: https://e.com/d\n";
        let mut e = engine(src);
        let (x, y) = point_of(&mut e, "docs");
        assert_eq!(e.link_at(x, y).map(|h| h.target), Some("https://e.com/d".into()));
        let at = src.find("[d] c").unwrap() + 1;
        let r = e.range_rects(at, at + 1, 0.0, 1e6)[0];
        let (x, y) = (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0);
        assert_eq!(e.link_at(x, y).map(|h| h.target), Some("https://e.com/d".into()));
        let (x, y) = point_of(&mut e, "html<");
        assert_eq!(e.link_at(x, y).map(|h| h.target), Some("https://h.org/?a=1&b=2".into()));
    }

    #[test]
    fn tags_are_listed_and_clicked() {
        let src = "---\ntags: [a, b]\n---\n\ntext #b and #c/d\n";
        let mut e = engine(src);
        assert_eq!(e.tags(), ["a", "b", "c/d"]);
        let (x, y) = point_of(&mut e, "#c/d");
        assert_eq!(e.tag_at(x, y).as_deref(), Some("c/d"));
        let (x, y) = point_of(&mut e, "text");
        assert_eq!(e.tag_at(x, y), None);
    }

    #[test]
    fn footnotes_jump_both_ways() {
        let src = "text[^n] more\n\n[^n]: the **note**\n    second line\n";
        let mut e = engine(src);
        let def = src.find("[^n]:").unwrap();
        // The reference (drawn as a raised "n"): to the definition's text, hover text = the note.
        let (x, y) = point_of(&mut e, "n]");
        let hit = e.footnote_at(x, y).expect("reference");
        assert_eq!(hit.jump, def + "[^n]: ".len());
        assert_eq!(hit.text, "the note second line");
        // The definition's label: back to the reference.
        let (x, y) = point_of(&mut e, "[^n]: ");
        let hit = e.footnote_at(x, y).expect("label");
        assert_eq!((hit.jump, hit.text.as_str()), (src.find("[^n]").unwrap(), ""));
        // Plain text is neither.
        let (x, y) = point_of(&mut e, "more");
        assert!(e.footnote_at(x, y).is_none());
    }

    #[test]
    fn read_only_views_hide_definitions_and_empty_html() {
        let height = |src: &str| {
            let mut e = Engine::new(false, 15.0);
            e.set_text(src.into());
            e.layout(640.0)
        };
        // One gap where a hidden block was, not two.
        assert_eq!(height("a\n\n<!-- note -->\n\nb"), height("a\n\nb"));
        assert_eq!(height("a\n\n</details>\n\nb"), height("a\n\nb"));
        assert_eq!(height("a\n\n[x]: https://e.com\n[y]: https://f.com\n\nb"), height("a\n\nb"));
        // A hidden block before a heading: the heading keeps its own (larger) gap.
        assert_eq!(height("a\n\n%% note %%\n\n# H"), height("a\n\n# H"));
        assert_eq!(height("a\n\n[x]: https://e.com\n\n## H"), height("a\n\n## H"));
        // HTML right after a paragraph keeps the gap below it.
        assert_eq!(height("a\n<!-- note -->\n\nb"), height("a\n\nb"));
        // While editing they are shown (muted source), so the caret can reach them.
        let mut e = Engine::new(false, 15.0);
        e.editable = true;
        e.set_text("a\n\n<!-- note -->\n\nb".into());
        let editing = e.layout(640.0);
        assert!(editing > height("a\n\nb") + 10.0);
    }
}
