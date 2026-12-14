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
            InlineKind::Delim { children, .. } | InlineKind::Link { children, .. } | InlineKind::Spoiler { children, .. } | InlineKind::Html { children, .. } => collect_tags(src, children, out),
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
            InlineKind::Delim { children, .. } | InlineKind::Link { children, .. } | InlineKind::Spoiler { children, .. } | InlineKind::Html { children, .. } => {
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
        InlineKind::Delim { children, .. } | InlineKind::Link { children, .. } | InlineKind::Spoiler { children, .. } | InlineKind::Html { children, .. } => first_ref(src, children, label),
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

/// A link's address drawn as an icon while editing (`Engine::collapse_link_urls`).
#[derive(Clone, Debug, PartialEq)]
pub struct LinkUrlHit {
    /// The whole `(address "title")` in the source (the icon stands for it).
    pub range: R,
    /// The address alone (no angle brackets, no title).
    pub url: R,
    /// The icon in document coordinates: x, y, width, height.
    pub rect: (f32, f32, f32, f32),
}

/// The collapsible `(…)` of a link in `nodes` with `p` in it (inclusive ends).
fn url_part_at(src: &str, nodes: &[Inline], p: usize) -> Option<(R, R)> {
    for n in nodes {
        if p < n.range.start || p > n.range.end {
            continue;
        }
        match &n.kind {
            InlineKind::Link { text, .. } => {
                if let Some(part) = crate::layout::collapsible_url(src, &n.range, text)
                    && part.start <= p
                {
                    return Some((part, link_destination(src, text.end + 2, n.range.end - 1)));
                }
            }
            InlineKind::Delim { children, .. } | InlineKind::Html { children, .. } => {
                if let Some(h) = url_part_at(src, children, p) {
                    return Some(h);
                }
            }
            _ => {}
        }
    }
    None
}

impl Engine {
    /// The `(address "title")` drawn as one icon that contains source offset `p` (inclusive
    /// ends), and the address in it. None while addresses are not collapsed.
    pub(crate) fn collapsed_url_at(&self, p: usize) -> Option<(R, R)> {
        if !self.collapsing_urls() {
            return None;
        }
        let blocks = &self.doc.blocks;
        let i = blocks.partition_point(|b| b.range.end < p);
        let b = blocks.get(i).filter(|b| b.range.start <= p)?;
        let mut found = None;
        visit_inlines(std::slice::from_ref(b), &mut |nodes| {
            if found.is_none() {
                found = url_part_at(&self.text, nodes, p);
            }
        });
        // The one a find opened shows as text.
        found.filter(|(part, _)| self.ed.expanded.as_ref() != Some(part))
    }

    /// The link icon (a collapsed address) under document point (x, y).
    pub fn link_url_at(&mut self, x: f32, y: f32) -> Option<LinkUrlHit> {
        let (p, _, _) = self.hit(x, y);
        let (range, url) = self.collapsed_url_at(p)?;
        let rect = self.range_rects(range.start, range.end, y - 1.0, y + 1.0).into_iter().find(|q| x >= q.0 - 1.0 && x <= q.0 + q.2 + 1.0 && y >= q.1 && y <= q.1 + q.3)?;
        Some(LinkUrlHit { range, url, rect })
    }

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

    /// The host describes ordinary links: asked once per address, an icon square before the
    /// link (MD_CMD_ICON with the address's id), grey when missing, asked again after a reset.
    #[test]
    fn the_host_describes_ordinary_links() {
        use crate::linkinfo::LinkInfoState;
        let src = "a [做题](unireader://open?ex=1) b <https://e.com/x> c https://bare.org d [again](unireader://open?ex=1)\n\n| [t](unireader://open?ex=2) |\n|---|\n";
        let mut e = Engine::new(false, 15.0);
        e.set_text(src.into());
        e.layout(640.0);
        // Off by default: nothing is asked.
        assert_eq!(e.link_infos.next_request(), None);
        e.set_link_info(true);
        e.layout(640.0);
        let mut asked = Vec::new();
        while let Some((id, t)) = e.link_infos.next_request() {
            asked.push((id, t.to_string()));
        }
        let targets: Vec<&str> = asked.iter().map(|(_, t)| t.as_str()).collect();
        assert_eq!(targets, ["unireader://open?ex=1", "https://e.com/x", "unireader://open?ex=2"]);
        let icons = |e: &mut Engine| {
            e.layout(640.0);
            e.placed.iter().flat_map(|p| p.block.items.iter()).filter_map(|it| match it {
                crate::paint::Item::Icon { id, w, h, color, .. } => Some((*id, *w, *h, *color)),
                _ => None,
            }).collect::<Vec<_>>()
        };
        let before_w = e.range_rects(src.find("b <").unwrap(), src.find("b <").unwrap() + 1, 0.0, 1e6)[0].0;
        assert!(icons(&mut e).is_empty());
        e.link_infos.set(asked[0].0, true, true, "做对了");
        e.link_infos.set(asked[1].0, false, false, "");
        e.link_infos.set(asked[2].0, true, true, "");
        let got = icons(&mut e);
        // Both links to ex=1 and the one in the table.
        assert_eq!(got.iter().filter(|g| g.0 == asked[0].0).count(), 2);
        assert_eq!(got.iter().filter(|g| g.0 == asked[2].0).count(), 1);
        assert!(got.iter().all(|g| g.1 == g.2 && g.1 > 8.0 && g.3 == e.theme.link));
        // The icon takes room before the link.
        let after_w = e.range_rects(src.find("b <").unwrap(), src.find("b <").unwrap() + 1, 0.0, 1e6)[0].0;
        assert!(after_w > before_w + 8.0, "{before_w} → {after_w}");
        // A missing target is grey: no link-coloured glyphs for `e.com/x`.
        assert_eq!(e.link_infos.by_target("https://e.com/x"), Some(&LinkInfoState::Resolved { exists: false, icon: false, tooltip: None }));
        // Draw commands carry the id.
        let mut buf = crate::paint::PaintBuffer::default();
        for p in &e.placed {
            for it in &p.block.items {
                buf.push(it, 0.0, p.y);
            }
        }
        assert_eq!(buf.cmds.iter().filter(|c| c.kind == crate::paint::CMD_ICON).count(), 3);
        // The host's state changed: asked again.
        e.link_infos.reset();
        e.layout(640.0);
        assert!(e.link_infos.next_request().is_some());
        assert!(icons(&mut e).is_empty());
    }

    /// While editing, a link's `(address)` is one icon: found under the pointer with its ranges,
    /// and the address written back through `replace_range` keeps the caret in the link.
    #[test]
    fn collapsed_addresses_are_hit_and_written_back() {
        let src = "see [docs](https://e.com/a \"t\") end";
        let mut e = Engine::new(false, 15.0);
        e.editable = true;
        e.set_text(src.into());
        e.set_collapse_link_urls(true);
        let at = src.find("docs").unwrap() + 2;
        e.set_selection(at, at);
        e.layout(640.0);
        let paths = |e: &Engine| e.placed.iter().flat_map(|p| p.block.items.iter()).filter(|it| matches!(it, crate::paint::Item::Path { fill: false, .. })).count();
        assert_eq!(paths(&e), 2, "the two chain links");
        let part = src.find('(').unwrap()..src.len() - " end".len();
        let r = e.range_rects(part.start, part.end, 0.0, 1e6);
        assert_eq!(r.len(), 1);
        let hit = e.link_url_at(r[0].0 + r[0].2 / 2.0, r[0].1 + r[0].3 / 2.0).expect("the icon");
        assert_eq!(hit.range, part);
        assert_eq!(&src[hit.url.clone()], "https://e.com/a");
        // Not drawn as text: the icon is narrower than the address would be.
        assert!(r[0].2 < 30.0, "{:?}", r[0]);
        // On the text: not the icon.
        let t = e.range_rects(at, at + 1, 0.0, 1e6)[0];
        assert!(e.link_url_at(t.0 + 1.0, t.1 + t.3 / 2.0).is_none());
        // Written back: the caret after the icon, the address still an icon.
        e.replace_range(hit.url.clone(), "https://e.com/changed");
        let now = e.text.clone();
        assert_eq!(now, "see [docs](https://e.com/changed \"t\") end");
        let end = now.find(") end").unwrap() + 1;
        assert_eq!(e.ed.range(), (end, end));
        e.layout(640.0);
        assert_eq!(paths(&e), 2);
        // Caret elsewhere: the link shows only its text.
        e.set_selection(now.len(), now.len());
        e.layout(640.0);
        assert_eq!(paths(&e), 0);
        // Off: the address is text again.
        e.set_selection(at, at);
        e.set_collapse_link_urls(false);
        e.layout(640.0);
        assert_eq!(paths(&e), 0);
    }

    /// A find going to a match in a collapsed address or a folded section: the address shows as
    /// text (until the selection moves), the section opens.
    #[test]
    fn a_find_reveals_what_it_selects() {
        let src = "# A\n\nsee [docs](https://e.com/needle) end\n\n# B\n\nfolded needle here\n";
        let mut e = Engine::new(false, 15.0);
        e.editable = true;
        e.set_text(src.into());
        e.set_collapse_link_urls(true);
        e.layout(640.0);
        let n = src.find("needle").unwrap();
        e.select_revealing(n, n + 6);
        assert_eq!(e.ed.range(), (n, n + 6), "selected inside the address, not snapped out");
        e.layout(640.0);
        let r = e.range_rects(n, n + 6, 0.0, 1e6);
        assert!(r.len() == 1 && r[0].2 > 25.0, "the address is drawn as text: {r:?}");
        // Moving on collapses it again, the caret out of it.
        e.command(crate::edit::cmd::RIGHT);
        e.layout(640.0);
        let part = src.find("(https").unwrap()..src.find(" end").unwrap();
        let c = e.ed.focus;
        assert!(c <= part.start || c >= part.end, "caret {c} left {part:?}");
        assert!(e.range_rects(part.start, part.end, 0.0, 1e6)[0].2 < 30.0, "an icon again");
        // A match in a folded section opens it.
        let b = src.find("# B").unwrap();
        e.set_folds(&[b]);
        e.layout(640.0);
        let m = src.rfind("needle").unwrap();
        assert!(e.range_rects(m, m + 6, 0.0, 1e6).is_empty(), "hidden while folded");
        e.select_revealing(m, m + 6);
        e.layout(640.0);
        assert!(!e.folds().contains(&b));
        assert!(!e.range_rects(m, m + 6, 0.0, 1e6).is_empty(), "shown");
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
