//! Custom blocks: fenced blocks whose language the host registered (```anim, ```grapher …).
//! The host draws them — usually with a native view placed over the rectangle the engine
//! reserves — and the engine treats them like any block: they scroll, reflow and are edited as
//! source like code blocks.
//!
//! ```text
//! register("anim")
//! layout ──▶ next_request() → (id, "anim", source, width) ──▶ host measures ──▶ set_height(id, h) ──▶ layout
//! frames() → [(id, rect, source position)] ──▶ host places / moves its views
//! ```
//!
//! An id stands for one (language, source) pair: editing the source makes a new id, so the host
//! never shows a stale result. A width change asks again for the same id.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use crate::parse::{Inline, InlineKind, Inlines, R};

/// The language under which attachments (a link alone on its line, `<video>` / `<audio>`) are
/// handed to the host as custom blocks; no fence can name it (an info string has no leading blank).
/// Their source is the target, a newline, then the link text (or `video` / `audio`).
pub const ATTACHMENT: &str = " attachment";

/// The link a paragraph consists of (blanks around it allowed): (target as written, link text).
pub(crate) fn lone_link<'a>(src: &'a str, doc: &crate::parse::Doc, inl: &Inlines) -> Option<(&'a str, &'a str)> {
    let mut found: Option<&Inline> = None;
    for n in &inl.nodes {
        match &n.kind {
            InlineKind::Text if src[n.range.clone()].trim().is_empty() => {}
            InlineKind::Link { .. } | InlineKind::AutoLink { .. } if found.is_none() => found = Some(n),
            _ => return None,
        }
    }
    let n = found?;
    match &n.kind {
        InlineKind::Link { text, .. } => {
            let dest = crate::links::link_dest(src, doc, &n.range, text)?;
            Some((&src[dest], &src[text.clone()]))
        }
        InlineKind::AutoLink { url } => Some((&src[url.clone()], &src[url.clone()])),
        _ => None,
    }
}

/// An HTML block that is one `<video>` or `<audio>` element: (its address — `src`, or the first
/// `<source src>` — and the tag name).
pub(crate) fn media_element(html: &str) -> Option<(String, &'static str)> {
    let t = html.trim();
    let open = crate::html_in::scan_tag(t, 0)?;
    let name = t[open.name.clone()].to_ascii_lowercase();
    let kind = match name.as_str() {
        "video" => "video",
        "audio" => "audio",
        _ => return None,
    };
    if let Some(v) = open.attr(t, "src") {
        return Some((t[v].to_string(), kind));
    }
    let mut at = open.end;
    while let Some(off) = t[at..].find('<') {
        let p = at + off;
        match crate::html_in::scan_tag(t, p) {
            Some(tag) if t[tag.name.clone()].eq_ignore_ascii_case("source") => {
                return tag.attr(t, "src").map(|v| (t[v].to_string(), kind));
            }
            Some(tag) => at = tag.end,
            None => at = p + 1,
        }
    }
    None
}

pub struct CustomEntry {
    pub lang: String,
    pub source: String,
    /// Width the height was asked for.
    pub width: f32,
    /// Answered height for `width`; None while asked / not asked yet.
    pub height: Option<f32>,
    requested: bool,
    /// The host asked to measure again (same source and width); the old height stays until it answers.
    stale: bool,
}

/// Where a custom block is, for the host to place its view (block-relative while laid out,
/// document coordinates in `frames`).
#[derive(Clone, Debug, PartialEq)]
pub struct CustomFrame {
    pub id: u32,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Start of the block's first source line (put the caret there to edit it).
    pub src: usize,
}

#[derive(Default)]
pub struct CustomStore {
    langs: HashSet<String>,
    /// Changes when the registered languages change (part of the block cache key).
    pub version: u64,
    entries: Vec<CustomEntry>,
    ids: HashMap<(String, String), u32>,
}

impl CustomStore {
    pub fn register(&mut self, lang: &str) {
        if self.langs.insert(lang.to_ascii_lowercase()) {
            self.version += 1;
        }
    }

    pub fn unregister_all(&mut self) {
        if !self.langs.is_empty() {
            self.langs.clear();
            self.version += 1;
        }
    }

    pub fn handles(&self, lang: &str) -> bool {
        !lang.is_empty() && self.langs.contains(&lang.to_ascii_lowercase())
    }

    /// The id for this block at `width`; a new width makes the host measure again.
    pub fn id(&mut self, lang: &str, source: &str, width: f32) -> u32 {
        let key = (lang.to_string(), source.to_string());
        let id = match self.ids.get(&key) {
            Some(&id) => id,
            None => {
                let id = self.entries.len() as u32;
                self.entries.push(CustomEntry { lang: key.0.clone(), source: key.1.clone(), width, height: None, requested: false, stale: false });
                self.ids.insert(key, id);
                id
            }
        };
        let e = &mut self.entries[id as usize];
        if (e.width - width).abs() > 0.5 {
            e.width = width;
            e.height = None;
            e.requested = false;
            e.stale = false;
        }
        id
    }

    pub fn get(&self, id: u32) -> Option<&CustomEntry> {
        self.entries.get(id as usize)
    }

    /// Asks the host to measure block `id` again at its width (its drawing changed size while the
    /// source did not, e.g. folded). The old height stays until the answer, so the block keeps its
    /// id, frame and view. False for an unknown id.
    pub fn remeasure(&mut self, id: u32) -> bool {
        let Some(e) = self.entries.get_mut(id as usize) else { return false };
        e.stale = true;
        e.requested = false;
        true
    }

    /// The next block the host has not been asked to measure.
    pub fn next_request(&mut self) -> Option<(u32, &CustomEntry)> {
        let i = self.entries.iter().position(|e| !e.requested && (e.height.is_none() || e.stale))?;
        self.entries[i].requested = true;
        Some((i as u32, &self.entries[i]))
    }

    /// The host's answer: height at the width it was asked for (0 = draw nothing).
    pub fn set_height(&mut self, id: u32, height: f32) {
        if let Some(e) = self.entries.get_mut(id as usize) {
            e.height = Some(height.max(0.0));
            e.requested = true;
            e.stale = false;
        }
    }

    /// Forgets the blocks (another document); registered languages stay.
    pub fn reset(&mut self) {
        self.entries.clear();
        self.ids.clear();
    }

    pub fn signature(&self, ids: &[u32]) -> u64 {
        let mut h = std::hash::DefaultHasher::new();
        for &id in ids {
            let e = self.entries.get(id as usize);
            (id, e.map(|e| (e.width.to_bits(), e.height.map(f32::to_bits)))).hash(&mut h);
        }
        h.finish()
    }
}

/// A custom block's source as the host gets it: its body lines joined with newlines.
pub fn block_source(src: &str, body: &[R]) -> String {
    body.iter().map(|l| &src[l.clone()]).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_requests_and_widths() {
        let mut s = CustomStore::default();
        s.register("Anim");
        assert!(s.handles("anim") && !s.handles("rust") && !s.handles(""));
        let a = s.id("anim", "step 1", 600.0);
        assert_eq!(s.id("anim", "step 1", 600.0), a);
        let b = s.id("anim", "step 2", 600.0);
        assert_ne!(a, b);
        let (id, e) = s.next_request().map(|(i, e)| (i, (e.lang.clone(), e.source.clone(), e.width))).unwrap();
        assert_eq!((id, e), (a, ("anim".into(), "step 1".into(), 600.0)));
        s.set_height(a, 120.0);
        let sig = s.signature(&[a]);
        // Another width: measured again.
        assert_eq!(s.id("anim", "step 1", 400.0), a);
        assert_ne!(s.signature(&[a]), sig);
        let mut asked = vec![s.next_request().map(|(i, e)| (i, e.width)).unwrap(), s.next_request().map(|(i, e)| (i, e.width)).unwrap()];
        asked.sort_by_key(|x| x.0);
        assert_eq!(asked, [(a, 400.0), (b, 600.0)]);
        assert!(s.next_request().is_none());
        // Measured again on request: same id and width, the old height kept until the answer.
        s.set_height(a, 120.0);
        s.set_height(b, 90.0);
        assert!(s.remeasure(b) && !s.remeasure(99));
        assert_eq!(s.get(b).unwrap().height, Some(90.0));
        assert_eq!(s.next_request().map(|(i, e)| (i, e.width)), Some((b, 600.0)));
        assert!(s.next_request().is_none());
        s.set_height(b, 20.0);
        assert_eq!(s.get(b).unwrap().height, Some(20.0));
        assert!(s.next_request().is_none());
    }

    #[test]
    fn a_press_that_opens_a_custom_block_selects_nothing() {
        use crate::layout::Engine;
        let src = "intro text\n\n```grapher\nplane\nparam a = 1.5 [0.5, 3]\n```\n\nafter\n";
        let mut e = Engine::new(false, 15.0);
        e.editable = true;
        e.customs.register("grapher");
        e.set_text(src.into());
        e.layout(600.0);
        while let Some((id, _)) = e.customs.next_request() {
            e.customs.set_height(id, 200.0);
        }
        e.layout(600.0);
        let f = e.custom_frames()[0].clone();
        // Lower in the drawing: where the source's first line ends up shorter than the point.
        let (x, y) = (f.x + f.w * 0.6, f.y + 20.0);
        e.set_selection(3, 3);
        e.mouse_down(x, y, 1, false);
        // The source opens above the drawing, the caret at the start of its body.
        let block = src.find("plane").unwrap();
        assert_eq!((e.ed.anchor, e.ed.focus), (block, block));
        assert!(e.custom_frames()[0].y > f.y + 30.0, "the source is laid out above the drawing");
        // A trackpad click moves a few pixels before it lets go.
        e.mouse_drag(x + 2.0, y + 1.0);
        e.mouse_drag(x + 30.0, y + 25.0);
        assert_eq!((e.ed.anchor, e.ed.focus), (block, block));
        // Pressing in the source now drags a selection as usual.
        let r = e.caret_rect(block, parley::Affinity::Downstream).unwrap();
        e.mouse_down(r.0 + 1.0, r.1 + r.3 / 2.0, 1, false);
        let end = e.caret_rect(block + 3, parley::Affinity::Upstream).unwrap();
        e.mouse_drag(end.0, end.1 + end.3 / 2.0);
        assert_eq!((e.ed.anchor, e.ed.focus), (block, block + 3));
    }
}
