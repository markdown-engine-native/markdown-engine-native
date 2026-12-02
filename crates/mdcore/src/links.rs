//! Links under the pointer. The engine only says what was clicked; opening it is the host's
//! business (a web address in the browser, `[[note]]` or a relative path in the host's own
//! document list).

use crate::layout::Engine;
use crate::parse::{Inline, InlineKind, R, link_destination, visit_inlines};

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

/// The outermost link containing source offset `p` (inclusive ends).
pub fn link_at_offset(text: &str, nodes: &[Inline], p: usize) -> Option<LinkHit> {
    for n in nodes {
        if p < n.range.start || p > n.range.end {
            continue;
        }
        let r = n.range.clone();
        match &n.kind {
            InlineKind::Link { text: t, .. } => {
                let dest = link_destination(text, t.end + 2, r.end - 1);
                return Some(LinkHit { kind: LinkKind::Url, target: text[dest].to_string(), range: r });
            }
            InlineKind::AutoLink { url } => {
                let u = &text[url.clone()];
                let target = if u.len() > 4 && u[..4].eq_ignore_ascii_case("www.") {
                    format!("http://{u}")
                } else if url.start > r.start && !u.contains(':') && u.contains('@') {
                    format!("mailto:{u}")
                } else {
                    u.to_string()
                };
                return Some(LinkHit { kind: LinkKind::Url, target, range: r });
            }
            InlineKind::Wiki { .. } => {
                let s = &text[r.clone()];
                let inner = s.trim_start_matches('!').trim_start_matches("[[").trim_end_matches("]]");
                let target = inner.split('|').next().unwrap_or(inner).trim();
                return Some(LinkHit { kind: LinkKind::Wiki, target: target.to_string(), range: r });
            }
            InlineKind::Delim { children, .. } => {
                if let Some(h) = link_at_offset(text, children, p) {
                    return Some(h);
                }
            }
            _ => {}
        }
    }
    None
}

impl Engine {
    /// The link drawn under document point (x, y), if any: the point must be on the link's own
    /// text, not just on its line.
    pub fn link_at(&mut self, x: f32, y: f32) -> Option<LinkHit> {
        let (p, _, _) = self.hit(x, y);
        let mut found = None;
        visit_inlines(&self.doc.blocks, &mut |nodes| {
            if found.is_none() {
                found = link_at_offset(&self.text, nodes, p);
            }
        });
        let hit = found?;
        let on_text = self
            .range_rects(hit.range.start, hit.range.end, y - 1.0, y + 1.0)
            .iter()
            .any(|r| x >= r.0 - 1.0 && x <= r.0 + r.2 + 1.0 && y >= r.1 && y <= r.1 + r.3);
        on_text.then_some(hit)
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
}
