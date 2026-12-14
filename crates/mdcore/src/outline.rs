//! Headings of the document (table of contents, `#heading` links) and where things are on screen.

use crate::layout::Engine;
use crate::parse::{Block, BlockKind, HtmlTag, Inline, InlineKind, R};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    pub level: u8,
    /// The heading as read: markers removed, links / formulas as their text or source.
    pub text: String,
    /// The heading's line in the source.
    pub range: R,
}

/// Plain text of inline nodes (what a reader sees, formulas as their TeX source).
pub fn plain_text(src: &str, nodes: &[Inline], out: &mut String) {
    for n in nodes {
        match &n.kind {
            InlineKind::Text => out.push_str(&src[n.range.clone()]),
            InlineKind::Escape => out.push_str(&src[n.range.start + 1..n.range.end]),
            InlineKind::SoftBreak | InlineKind::HardBreak => out.push(' '),
            InlineKind::Code { inner } | InlineKind::Math { inner } => out.push_str(&src[inner.clone()]),
            InlineKind::Delim { children, .. } | InlineKind::Link { children, .. } | InlineKind::Spoiler { children, .. } => plain_text(src, children, out),
            InlineKind::Wiki { display } => out.push_str(&src[display.clone()]),
            InlineKind::Image { alt, .. } => out.push_str(&src[alt.clone()]),
            InlineKind::AutoLink { url } => out.push_str(&src[url.clone()]),
            InlineKind::FootnoteRef { .. } | InlineKind::Comment => {}
            // A checkbox as written: heading links (`[[note#做完 [x]]]`) match the text so.
            InlineKind::Tag | InlineKind::Checkbox { .. } => out.push_str(&src[n.range.clone()]),
            InlineKind::Entity => out.push_str(&crate::parse::entity_text(&src[n.range.clone()]).unwrap_or_else(|| src[n.range.clone()].to_string())),
            InlineKind::Html { tag: HtmlTag::Br, .. } => out.push(' '),
            InlineKind::Html { children, .. } => plain_text(src, children, out),
        }
    }
}

fn collect(src: &str, blocks: &[Block], out: &mut Vec<Heading>) {
    for b in blocks {
        match &b.kind {
            BlockKind::Heading { level, content, .. } => {
                let mut text = String::new();
                plain_text(src, &content.nodes, &mut text);
                out.push(Heading { level: *level, text: text.trim().to_string(), range: b.range.clone() });
            }
            BlockKind::Quote { children } | BlockKind::Callout { children, .. } => collect(src, children, out),
            BlockKind::List { items, .. } => items.iter().for_each(|it| collect(src, &it.children, out)),
            _ => {}
        }
    }
}

/// GitHub-style anchor of a heading: lower case, blanks to `-`, punctuation dropped (letters of
/// any script and digits kept).
pub fn slug(text: &str) -> String {
    text.trim()
        .chars()
        .filter_map(|c| match c {
            c if c.is_alphanumeric() => Some(c.to_lowercase().next().unwrap_or(c)),
            ' ' | '-' => Some('-'),
            '_' => Some('_'),
            _ => None,
        })
        .collect()
}

impl Engine {
    pub fn outline(&self) -> Vec<Heading> {
        let mut out = Vec::new();
        self.with_markdown_doc(|doc| collect(&self.text, &doc.blocks, &mut out));
        out
    }

    /// The heading a `#fragment` (Obsidian: heading text; GitHub: its anchor) points to.
    ///
    /// Also Joplin's anchors (markdown-it-anchor with uslug: runs of `-` as one, a repeated heading
    /// `-1`, `-2` …) and percent-encoded fragments (`#%E7%AC%AC…`, from web clippings).
    pub fn find_heading(&self, fragment: &str) -> Option<Heading> {
        let raw = fragment.trim_start_matches('#').trim();
        let decoded = crate::parse::display_url(raw);
        let f = decoded.as_deref().unwrap_or(raw);
        let h = self.outline();
        let loose = |s: &str| slug(s).split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
        let found = h
            .iter()
            .find(|h| h.text == f)
            .or_else(|| h.iter().find(|h| h.text.eq_ignore_ascii_case(f)))
            .or_else(|| h.iter().find(|h| slug(&h.text) == slug(f)))
            .or_else(|| h.iter().find(|h| loose(&h.text) == loose(f)));
        if found.is_some() {
            return found.cloned();
        }
        // `name-2`: the third heading whose anchor is `name`.
        let (base, n) = f.rsplit_once('-')?;
        let n: usize = n.parse().ok()?;
        h.iter().filter(|h| loose(&h.text) == loose(base)).nth(n).cloned()
    }

    /// Top of source offset `p` in document coordinates: its line when it is laid out as text,
    /// else the top of the block holding it.
    pub fn y_of(&mut self, p: usize) -> f32 {
        let q = self.snap(p.min(self.text.len()), 1);
        if let Some(r) = self.caret_rect(q, parley::Affinity::Downstream) {
            return r.1;
        }
        self.block_index(p).map_or(0.0, |i| self.placed[i].y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outline_and_fragments() {
        let mut e = Engine::new(false, 15.0);
        let src = "# 第一章 **概述**\n\ntext\n\n> ## In `quote`\n\n- ### Item $x^2$\n\n## Hello, World!\n";
        e.set_text(src.into());
        e.layout(640.0);
        let o = e.outline();
        assert_eq!(
            o.iter().map(|h| (h.level, h.text.as_str())).collect::<Vec<_>>(),
            [(1, "第一章 概述"), (2, "In quote"), (3, "Item x^2"), (2, "Hello, World!")]
        );
        assert_eq!(e.find_heading("#hello-world").map(|h| h.level), Some(2));
        assert_eq!(e.find_heading("第一章 概述").map(|h| h.level), Some(1));
        assert!(e.find_heading("missing").is_none());
        let y1 = e.y_of(o[0].range.start);
        let y4 = e.y_of(o[3].range.start);
        assert!(y4 > y1 + 50.0, "{y1} {y4}");
    }
}
