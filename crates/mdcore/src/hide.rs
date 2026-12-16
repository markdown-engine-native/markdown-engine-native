//! Hidden content for studying (`Engine::set_hide`, off by default): `||answer||` in a line, and
//! a callout `> [!hide] title` for whole blocks. While on, hidden text shows as a small eye and a
//! hidden callout as its title line with an eye (its content folded away, the caret skips it, as a
//! folded heading's section). Clicking the eye shows the content; the eye of shown content hides it
//! again. What is shown is the view's own state, kept by position across edits but not written
//! into the text: a note opens with everything hidden (or everything shown, `set_hide_all`).
//! While editing, the caret at `||…||` shows its source as markers do; the selection moving into a
//! hidden callout (find, undo) shows it. Off, `||…||` is plain text and `[!hide]` an ordinary
//! callout.

use std::hash::{Hash, Hasher};
use std::ops::Range;

use parley::Affinity;

use crate::fasthash::FastHasher;
use crate::layout::{Engine, TargetKind};
use crate::parse::{Block, BlockKind};

/// A callout of this type hides its content.
pub(crate) fn is_hide(kind: &str) -> bool {
    kind.eq_ignore_ascii_case("hide")
}

/// A `> [!hide]` callout: its start (its state is kept by it) and its content.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HideBlock {
    pub start: usize,
    pub body: Range<usize>,
}

fn walk(blocks: &[Block], out: &mut Vec<HideBlock>) {
    for b in blocks {
        match &b.kind {
            BlockKind::Callout { kind, children, .. } => {
                let mut content = children.iter().filter(|c| !matches!(c.kind, BlockKind::Blank { .. }));
                let (first, last) = (content.next(), content.next_back());
                if is_hide(kind)
                    && let Some(f) = first
                {
                    out.push(HideBlock { start: b.range.start, body: f.range.start..last.unwrap_or(f).range.end });
                }
                walk(children, out);
            }
            BlockKind::Quote { children } | BlockKind::Footnote { children, .. } => walk(children, out),
            BlockKind::List { items, .. } => items.iter().for_each(|it| walk(&it.children, out)),
            _ => {}
        }
    }
}

impl Engine {
    /// Turns hidden content on or off (see the module). Parses again.
    pub fn set_hide(&mut self, on: bool) {
        if self.hide_on != on {
            self.hide_on = on;
            self.reparse();
            self.relayout();
        }
    }

    /// Shows (true) or hides (false) everything hidden; forgets the eyes clicked.
    pub fn set_hide_all(&mut self, shown: bool) {
        self.hide_show_all = shown;
        self.hide_toggled.clear();
        self.apply_folds();
        self.caret_out_of_hidden();
        self.relayout();
    }

    /// Whether the hidden content starting at `start` (`||` or the callout) is shown now.
    pub(crate) fn hide_shown(&self, start: usize) -> bool {
        self.hide_show_all != self.hide_toggled.contains(&start)
    }

    /// The document's `> [!hide]` callouts with content (none while off).
    pub(crate) fn hide_blocks(&self) -> Vec<HideBlock> {
        let mut out = Vec::new();
        if self.hide_on && !self.joplin {
            walk(&self.doc.blocks, &mut out);
        }
        out
    }

    /// The content of the hidden callouts (folded away like a folded heading's section).
    pub(crate) fn hidden_by_hide(&self) -> Vec<Range<usize>> {
        self.hide_blocks().into_iter().filter(|h| !self.hide_shown(h.start)).map(|h| h.body).collect()
    }

    /// Shows or hides the content starting at `start` (the eye clicked). True when there is some.
    pub fn toggle_hide(&mut self, start: usize) -> bool {
        if !self.hide_on {
            return false;
        }
        if let Some(i) = self.hide_toggled.iter().position(|s| *s == start) {
            self.hide_toggled.remove(i);
        } else {
            self.hide_toggled.push(start);
        }
        // As a `<details>` click: hosts see a fold change (a tap on the eye leaves the keyboard).
        self.fold_revision += 1;
        self.apply_folds();
        self.caret_out_of_hidden();
        self.relayout();
        true
    }

    /// A caret in content just folded away goes to the end of its callout's title line.
    fn caret_out_of_hidden(&mut self) {
        let f = self.ed.focus;
        if let Some(h) = self.hide_blocks().into_iter().find(|h| !self.hide_shown(h.start) && h.body.start <= f && f <= h.body.end) {
            let p = self.snap(h.body.start.saturating_sub(1), -1);
            self.ed.anchor = p;
            self.ed.focus = p;
            self.ed.affinity = Affinity::Downstream;
        }
    }

    /// Shows the hidden callouts holding `lo` or `hi` (the selection moved there). True when one opened.
    pub(crate) fn open_hides_holding(&mut self, lo: usize, hi: usize) -> bool {
        let inside = |p: usize, h: &Range<usize>| h.start <= p && p <= h.end;
        let mut opened = false;
        for h in self.hide_blocks() {
            if !self.hide_shown(h.start) && (inside(lo, &h.body) || inside(hi, &h.body)) {
                if let Some(i) = self.hide_toggled.iter().position(|s| *s == h.start) {
                    self.hide_toggled.remove(i);
                } else {
                    self.hide_toggled.push(h.start);
                }
                opened = true;
            }
        }
        opened
    }

    /// The hidden `||…||` holding source offset `p` inside it, if any.
    pub(crate) fn hidden_spoiler_at(&self, p: usize) -> Option<usize> {
        fn find(nodes: &[crate::parse::Inline], p: usize) -> Option<std::ops::Range<usize>> {
            use crate::parse::InlineKind;
            for n in nodes {
                if p <= n.range.start || p >= n.range.end {
                    continue;
                }
                match &n.kind {
                    InlineKind::Spoiler { .. } => return Some(n.range.clone()),
                    InlineKind::Delim { children, .. } | InlineKind::Link { children, .. } | InlineKind::Html { children, .. } => {
                        if let Some(r) = find(children, p) {
                            return Some(r);
                        }
                    }
                    _ => {}
                }
            }
            None
        }
        if !self.hide_on {
            return None;
        }
        let blocks = &self.doc.blocks;
        let i = blocks.partition_point(|b| b.range.end < p);
        let b = blocks.get(i).filter(|b| b.range.start <= p)?;
        let mut found = None;
        crate::parse::visit_inlines(std::slice::from_ref(b), &mut |nodes| {
            if found.is_none() {
                found = find(nodes, p);
            }
        });
        found.map(|r| r.start).filter(|s| !self.hide_shown(*s))
    }

    /// Shows the hidden `||…||` holding `p` (a find went there).
    pub(crate) fn show_spoiler_at(&mut self, p: usize) {
        if let Some(s) = self.hidden_spoiler_at(p) {
            if let Some(i) = self.hide_toggled.iter().position(|t| *t == s) {
                self.hide_toggled.remove(i);
            } else {
                self.hide_toggled.push(s);
            }
        }
    }

    /// Keeps the clicked eyes on their content when the text changes at `at` (`removed` bytes
    /// replaced by `inserted`); one whose start was removed goes.
    pub(crate) fn shift_hides(&mut self, at: usize, removed: usize, inserted: &str) {
        self.hide_toggled.retain_mut(|s| {
            if *s < at {
                true
            } else if *s >= at + removed {
                *s = *s - removed + inserted.len();
                true
            } else {
                false
            }
        });
    }

    /// A tap at document point (x, y) on an eye shows or hides its content, on a foldable
    /// callout's arrow (callout.rs) folds or opens it, nothing else (for views drawn without the
    /// engine's mouse handling). True when it hit one.
    pub fn hide_tap(&mut self, x: f32, y: f32) -> bool {
        if let Some(start) = self.callout_at(x, y) {
            return self.toggle_callout(start);
        }
        match self.hide_at(x, y) {
            Some(start) => self.toggle_hide(start),
            None => false,
        }
    }

    /// What of the hide state a block's look depends on (its layout cache key).
    pub(crate) fn hide_sig(&self, r: &Range<usize>) -> u64 {
        if !self.hide_on {
            return 0;
        }
        let mut h = FastHasher::default();
        self.hide_show_all.hash(&mut h);
        let mut inside: Vec<usize> = self.hide_toggled.iter().filter(|s| r.start <= **s && **s <= r.end).map(|s| s - r.start).collect();
        inside.sort_unstable();
        inside.hash(&mut h);
        h.finish()
    }

    /// The eye under document point (x, y): the start of the content it shows or hides.
    pub(crate) fn hide_at(&self, x: f32, y: f32) -> Option<usize> {
        if !self.hide_on {
            return None;
        }
        let i = self.placed.partition_point(|b| b.y + b.block.height < y);
        let p = self.placed.get(i)?;
        let (bx, by) = (x - self.content_x, y - p.y);
        p.block.targets.iter().find(|t| t.kind == TargetKind::Hide && bx >= t.x && bx <= t.x + t.w && by >= t.y && by <= t.y + t.h).map(|t| p.src.start + t.src.start)
    }
}

#[cfg(test)]
mod tests {
    use crate::layout::{Engine, TargetKind};

    fn engine(src: &str, editable: bool) -> Engine {
        let mut e = Engine::new(false, 15.0);
        e.editable = editable;
        e.set_text(src.into());
        e.set_hide(true);
        e.layout(640.0);
        e
    }

    /// Centres of the eyes drawn, by the content's start.
    fn eyes(e: &Engine) -> Vec<(usize, (f32, f32))> {
        let mut out = Vec::new();
        for p in &e.placed {
            for t in &p.block.targets {
                if t.kind == TargetKind::Hide {
                    out.push((p.src.start + t.src.start, (e.content_x + t.x + t.w / 2.0, p.y + t.y + t.h / 2.0)));
                }
            }
        }
        out
    }

    const DOC: &str = "问：牛顿第二定律？答：||F = ma||。\n\n> [!hide] 答案\n> 第一行\n> 第二行\n\n后面\n";

    #[test]
    fn eyes_show_and_hide_content_in_a_reader() {
        let mut e = engine(DOC, false);
        let h0 = e.doc_height();
        let spoiler = DOC.find("||F").unwrap();
        let callout = DOC.find("> [!hide]").unwrap();
        let ans = DOC.find("F = ma").unwrap();
        // Hidden: the answer is not drawn (no rectangle for its text), the callout's content folded.
        assert!(e.range_rects(ans, ans + 6, 0.0, 1e6).iter().all(|r| r.2 < 40.0), "the answer is one small eye");
        let inside = DOC.find("第一行").unwrap();
        assert!(e.range_rects(inside, inside + 9, 0.0, 1e6).is_empty(), "the callout's content is folded");
        let found: Vec<usize> = eyes(&e).iter().map(|x| x.0).collect();
        assert_eq!(found, vec![spoiler, callout]);
        // Clicking the eyes shows both; the document grows by the callout's content.
        let (_, (x, y)) = eyes(&e)[1];
        e.mouse_down(x, y, 1, false);
        e.layout(640.0);
        assert!(e.doc_height() > h0 + 30.0, "{} → {}", h0, e.doc_height());
        assert!(!e.range_rects(inside, inside + 9, 0.0, 1e6).is_empty());
        let (_, (x, y)) = eyes(&e)[0];
        e.mouse_down(x, y, 1, false);
        e.layout(640.0);
        assert!(e.range_rects(ans, ans + 6, 0.0, 1e6).iter().any(|r| r.2 > 30.0), "the answer is drawn");
        assert_eq!(e.source(), DOC, "the text does not change");
        // Clicking again hides; hide all / show all.
        let (_, (x, y)) = eyes(&e)[0];
        e.mouse_down(x, y, 1, false);
        e.layout(640.0);
        assert!(e.range_rects(ans, ans + 6, 0.0, 1e6).iter().all(|r| r.2 < 40.0));
        e.set_hide_all(true);
        e.layout(640.0);
        assert!(e.range_rects(ans, ans + 6, 0.0, 1e6).iter().any(|r| r.2 > 30.0));
        assert!(!e.range_rects(inside, inside + 9, 0.0, 1e6).is_empty());
        e.set_hide_all(false);
        e.layout(640.0);
        assert!((e.doc_height() - h0).abs() < 0.5);
        // Off: plain text and an ordinary callout.
        e.set_hide(false);
        e.layout(640.0);
        assert!(eyes(&e).is_empty());
        assert!(!e.range_rects(inside, inside + 9, 0.0, 1e6).is_empty());
        assert!(e.range_rects(spoiler, spoiler + 2, 0.0, 1e6).iter().any(|r| r.2 > 2.0), "`||` drawn as text");
    }

    #[test]
    fn display_switches_do_not_count_as_text_changes() {
        let mut e = engine(DOC, true);
        let rev = e.revision;
        e.set_hide(false);
        e.set_hide(true);
        e.set_hide_all(true);
        e.toggle_hide(0);
        e.set_collapse_long_math(true, 0);
        e.set_collapse_link_urls(true);
        e.set_source_mode(true);
        e.set_source_mode(false);
        e.set_joplin(true);
        e.set_joplin(false);
        e.set_wiki_images(true);
        e.layout(640.0);
        assert_eq!(e.revision, rev, "only the reading changed");
        e.insert_text("x", None);
        assert!(e.revision > rev);
        let r = e.revision;
        assert!(e.undo());
        assert!(e.revision > r);
    }

    #[test]
    fn state_follows_edits_and_a_find_shows_what_it_selects() {
        let mut e = engine(DOC, true);
        let callout = DOC.find("> [!hide]").unwrap();
        assert!(e.toggle_hide(callout));
        // Typing above keeps the callout shown.
        e.set_selection(0, 0);
        e.insert_text("新", None);
        e.layout(640.0);
        let inside = e.source().find("第一行").unwrap();
        assert!(!e.range_rects(inside, inside + 9, 0.0, 1e6).is_empty(), "still shown after the edit");
        // Hidden again, a find into it shows it.
        e.set_hide_all(false);
        e.layout(640.0);
        assert!(e.range_rects(inside, inside + 9, 0.0, 1e6).is_empty());
        e.select_revealing(inside, inside + 3);
        e.layout(640.0);
        assert!(!e.range_rects(inside, inside + 3, 0.0, 1e6).is_empty(), "the find opened it");
        // And one into hidden text in a reader.
        let mut r = engine(DOC, false);
        let ans = DOC.find("F = ma").unwrap();
        r.select_revealing(ans, ans + 1);
        r.layout(640.0);
        assert!(r.range_rects(ans, ans + 6, 0.0, 1e6).iter().any(|q| q.2 > 30.0), "shown for the find");
        // A tap that is only for eyes (a block drawn without mouse handling).
        let mut t = engine(DOC, false);
        assert!(!t.hide_tap(1.0, 1.0));
        let (_, (x, y)) = eyes(&t)[0];
        let sel = t.ed.range();
        assert!(t.hide_tap(x, y) && t.ed.range() == sel, "shown, the selection untouched");
        // Text with `||` that is not hidden text.
        let e = engine("a || b || c\n\n||x||y\n", false);
        assert_eq!(eyes(&e).len(), 1, "only ||x||");
    }
}
