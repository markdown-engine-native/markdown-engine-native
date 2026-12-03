//! `![[note]]` / `![[note#heading]]` alone on its line: the note's content shown in place, in a box
//! (Obsidian's embeds). The engine does not read files: it asks the host for each note's
//! Markdown, like `[[…]]` targets (wiki.rs):
//!
//! ```text
//! layout ──▶ next_request() → (id, "note#heading") ──▶ host ──▶ set(id, Some(markdown) | None) ──▶ layout
//! ```
//!
//! With `#heading` only that heading's section is shown (`#^id`: the block marked `^id`); the host
//! may hand the whole note. Embeds inside an embedded note stay links: a note that embeds itself
//! would never end. A ⌘-click on the box's title opens the note (a wiki link to the host); on a
//! link in the note, that link (layout.rs keeps where the note's links are drawn:
//! `LaidBlock::links`); elsewhere in the note's text a press selects text there (aside.rs).

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use crate::layout::Engine;
use crate::outline::{plain_text, slug};
use crate::parse::{BlockKind, Inline, InlineKind, Inlines, parse_document};

#[derive(Clone, Debug, PartialEq)]
pub enum EmbedState {
    Pending,
    Found(Arc<str>),
    Missing,
}

struct Entry {
    target: String,
    state: EmbedState,
    requested: bool,
    /// Increases with every answer (so a cached layout knows it is stale).
    version: u32,
}

#[derive(Default)]
pub struct EmbedStore {
    entries: Vec<Entry>,
    ids: HashMap<String, u32>,
}

impl EmbedStore {
    pub fn id(&mut self, target: &str) -> u32 {
        if let Some(&id) = self.ids.get(target) {
            return id;
        }
        let id = self.entries.len() as u32;
        self.entries.push(Entry { target: target.to_string(), state: EmbedState::Pending, requested: false, version: 0 });
        self.ids.insert(target.to_string(), id);
        id
    }

    pub fn state(&self, id: u32) -> Option<&EmbedState> {
        self.entries.get(id as usize).map(|e| &e.state)
    }

    pub fn next_request(&mut self) -> Option<(u32, &str)> {
        let i = self.entries.iter().position(|e| !e.requested && e.state == EmbedState::Pending)?;
        self.entries[i].requested = true;
        Some((i as u32, self.entries[i].target.as_str()))
    }

    /// The host's answer: the note's Markdown, or None when there is no such note.
    pub fn set(&mut self, id: u32, markdown: Option<&str>) {
        if let Some(e) = self.entries.get_mut(id as usize) {
            e.state = markdown.map_or(EmbedState::Missing, |m| EmbedState::Found(Arc::from(m)));
            e.requested = true;
            e.version += 1;
        }
    }

    /// Asks again for every note (one was edited, created or deleted).
    pub fn reset(&mut self) {
        self.entries.clear();
        self.ids.clear();
    }

    pub fn signature(&self, ids: &[u32]) -> u64 {
        let mut h = std::hash::DefaultHasher::new();
        for &id in ids {
            let e = self.entries.get(id as usize);
            (id, e.map(|e| (&e.target, e.version))).hash(&mut h);
        }
        h.finish()
    }
}

/// Where an embed box was drawn (block-relative) and what it shows.
#[derive(Clone, Debug)]
pub struct EmbedBox {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub target: String,
    /// The `![[…]]` paragraph, relative to its block.
    pub src: Range<usize>,
}

/// The note a paragraph embeds: its target (`note#heading`) when the paragraph is a single
/// `![[…]]` of a note (blanks around it allowed). Images are pictures; other files (`a.pdf`,
/// `b.mp3`) stay links: only names without an extension or ending in `.md` are notes.
pub(crate) fn embed_target<'a>(src: &'a str, inl: &Inlines) -> Option<&'a str> {
    let mut found = None;
    for n in &inl.nodes {
        match &n.kind {
            InlineKind::Text if src[n.range.clone()].trim().is_empty() => {}
            InlineKind::Wiki { .. } if found.is_none() && src[n.range.clone()].starts_with("![[") => found = Some(n),
            _ => return None,
        }
    }
    let n: &Inline = found?;
    let target = crate::wiki::wiki_target(&src[n.range.clone()]);
    let name = target.split('#').next().unwrap_or(target);
    let note = match name.rsplit_once('.') {
        Some((_, ext)) => ext.eq_ignore_ascii_case("md") || ext.contains([' ', '/']) || ext.chars().any(|c| !c.is_ascii_alphanumeric()),
        None => true,
    };
    (!target.is_empty() && note).then_some(target)
}

/// The part of note `md` that `fragment` (after `#`) points to: a heading's section, heading
/// included, up to the next heading of the same or a higher level (heading text as written, any
/// case, or its GitHub anchor); `^id` the block whose last line ends with ` ^id` (without it).
/// The whole note without a fragment, or when nothing matches.
pub(crate) fn section(md: &str, fragment: &str) -> String {
    let f = fragment.trim();
    if f.is_empty() {
        return md.to_string();
    }
    let doc = parse_document(md);
    let blocks = &doc.blocks;
    if let Some(id) = f.strip_prefix('^') {
        let mark = format!(" ^{id}");
        for b in blocks {
            let t = &md[b.range.clone()];
            if t.lines().any(|l| l.trim_end().ends_with(&mark)) {
                return t.lines().map(|l| l.trim_end().strip_suffix(&mark).unwrap_or(l)).collect::<Vec<_>>().join("\n");
            }
        }
        return md.to_string();
    }
    let heading = |k: usize| match &blocks[k].kind {
        BlockKind::Heading { level, content, .. } => {
            let mut t = String::new();
            plain_text(md, &content.nodes, &mut t);
            Some((*level, t.trim().to_string()))
        }
        _ => None,
    };
    let matches = |t: &str| t == f || t.eq_ignore_ascii_case(f) || slug(t) == slug(f);
    let Some((k, level)) = (0..blocks.len()).find_map(|k| heading(k).filter(|(_, t)| matches(t)).map(|(l, _)| (k, l))) else {
        return md.to_string();
    };
    let end = (k + 1..blocks.len()).find(|&j| heading(j).is_some_and(|(l, _)| l <= level)).map_or(md.len(), |j| blocks[j].range.start);
    md[blocks[k].range.start..end].trim_end().to_string()
}

impl Engine {
    /// The embed box under document point (x, y): the note it shows and its `![[…]]` source.
    pub fn embed_at(&self, x: f32, y: f32) -> Option<(String, Range<usize>)> {
        let i = self.placed.partition_point(|p| p.y + p.block.height < y);
        let p = self.placed.get(i)?;
        let (bx, by) = (x - self.content_x, y - p.y);
        // The note's text is for selecting (aside.rs); the rest of the box (its title) opens it.
        if p.block.foreign.iter().any(|f| bx >= f.x && bx <= f.x + f.w && by >= f.y && by <= f.y + f.h) {
            return None;
        }
        p.block
            .embed_boxes
            .iter()
            .find(|e| bx >= e.x && bx <= e.x + e.w && by >= e.y && by <= e.y + e.h)
            .map(|e| (e.target.clone(), p.src.start + e.src.start..p.src.start + e.src.end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTE: &str = "# 读书\n\nintro\n\n## 第一章\n\none\n\n### 小节\n\ndeep\n\n## 第二章\n\ntwo ^b2\n";

    #[test]
    fn sections_of_a_note() {
        assert_eq!(section(NOTE, ""), NOTE);
        assert_eq!(section(NOTE, "第一章"), "## 第一章\n\none\n\n### 小节\n\ndeep");
        assert_eq!(section(NOTE, "小节"), "### 小节\n\ndeep");
        assert_eq!(section(NOTE, "^b2"), "two");
        assert_eq!(section(NOTE, "没有"), NOTE);
    }

    #[test]
    fn links_in_an_embedded_note_open_themselves() {
        use crate::links::LinkKind;
        for editable in [false, true] {
            let mut e = Engine::new(false, 15.0);
            e.embeds_on = true;
            e.editable = editable;
            e.set_text("前\n\n![[读书]]\n\n后\n".into());
            e.layout(600.0);
            let (id, _) = e.embeds.next_request().unwrap();
            e.embeds.set(id, Some("看 [官网](https://e.com/a) 和 [[另一篇#第二章|另一篇]]，还有 [引用][d]。\n\n- 列表里 <https://e.com/list>\n\n[d]: https://e.com/ref\n"));
            e.layout(600.0);
            let p = e.placed.iter().find(|p| !p.block.embed_boxes.is_empty()).unwrap();
            let (py, links) = (p.y, p.block.links.clone());
            let targets: Vec<(LinkKind, &str)> = links.iter().map(|l| (l.kind, l.target.as_str())).collect();
            for want in [(LinkKind::Url, "https://e.com/a"), (LinkKind::Wiki, "另一篇#第二章"), (LinkKind::Url, "https://e.com/ref"), (LinkKind::Url, "https://e.com/list")] {
                assert!(targets.contains(&want), "{want:?} in {targets:?}");
            }
            // A click on each opens it; elsewhere in the box, the note.
            for l in &links {
                let (x, y) = (e.content_x + l.x + l.w / 2.0, py + l.y + l.h / 2.0);
                assert_eq!(e.link_at(x, y).map(|h| (h.kind, h.target)), Some((l.kind, l.target.clone())), "editable {editable}");
            }
            let title_y = py + 12.0;
            assert_eq!(e.link_at(e.content_x + 30.0, title_y).map(|h| h.target), Some("读书".to_string()));
        }
    }

    #[test]
    fn links_in_an_html_block_open_themselves() {
        let mut e = Engine::new(false, 15.0);
        e.set_text("前\n\n<div>看 <a href=\"https://e.com/x\">这里</a> 的说明</div>\n\n后\n".into());
        e.layout(600.0);
        let p = e.placed.iter().find(|p| !p.block.links.is_empty()).expect("the HTML block's link");
        let l = &p.block.links[0];
        let (x, y) = (e.content_x + l.x + l.w / 2.0, p.y + l.y + l.h / 2.0);
        assert_eq!(e.link_at(x, y).map(|h| h.target), Some("https://e.com/x".to_string()));
        assert_eq!(e.link_at(e.content_x + 2.0, y), None, "the text around it is not the link");
    }

    #[test]
    fn embeds_are_asked_for_and_laid_out() {
        let mut e = Engine::new(false, 15.0);
        e.embeds_on = true;
        e.set_text("前\n\n![[读书#第二章]]\n\n后 ![[不展开]] 文字\n\n![[资料.pdf]]\n".into());
        let before = e.layout(600.0);
        let (id, target) = e.embeds.next_request().map(|(i, t)| (i, t.to_string())).expect("asked");
        assert_eq!(target, "读书#第二章");
        assert!(e.embeds.next_request().is_none(), "a link in text is not an embed");
        e.embeds.set(id, Some(NOTE));
        let after = e.layout(600.0);
        assert!(after > before + 30.0, "the section is laid out: {before} → {after}");
        // ⌘-click on the box's title: the note as a wiki link.
        let p = &e.placed[2];
        let (x, y) = (e.content_x + 20.0, p.y + 12.0);
        assert_eq!(e.embed_at(x, y).map(|(t, _)| t), Some("读书#第二章".to_string()));
        assert_eq!(e.link_at(x, y).map(|h| (h.kind, h.target)), Some((crate::links::LinkKind::Wiki, "读书#第二章".to_string())));
        // A missing note: the box keeps only its title.
        e.embeds.set(id, None);
        assert!(e.layout(600.0) < after);
        // The caret in it: the source.
        e.editable = true;
        let at = e.source().find("![[").unwrap() + 3;
        e.set_selection(at, at);
        assert!(e.caret().is_some());
    }

    #[test]
    fn embeds_of_embeds_stay_links() {
        let mut e = Engine::new(false, 15.0);
        e.embeds_on = true;
        e.set_text("![[a]]\n".into());
        e.layout(600.0);
        let (id, _) = e.embeds.next_request().unwrap();
        e.embeds.set(id, Some("text\n\n![[a]]\n"));
        e.layout(600.0);
        assert!(e.embeds.next_request().is_none(), "the note embedding itself is not asked for again");
        // Off (the host gives no notes): `![[a]]` stays a link.
        let mut e = Engine::new(false, 15.0);
        e.set_text("![[a]]\n".into());
        e.layout(600.0);
        assert!(e.embeds.next_request().is_none());
    }
}
