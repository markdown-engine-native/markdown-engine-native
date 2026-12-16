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
use crate::parse::{Block, BlockKind, Inline, InlineKind};

/// What the context menu can do with hidden text (`Engine::spoiler_action`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpoilerAction {
    /// Hide the selection: wrap it in `||…||`.
    Wrap = 1,
    /// Show the hidden text for good: take its `||` off.
    Unwrap = 2,
}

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

    /// A right-click at document point (x, y), before the context menu: as a click, except that on
    /// the eye of hidden text it does not show the text but puts the caret after it (the menu then
    /// offers to unhide it), and on a hidden callout's eye it leaves everything as it is.
    pub fn context_press(&mut self, x: f32, y: f32) {
        match self.hide_at(x, y) {
            Some(start) => {
                if let Some((r, _)) = self.spoiler_holding(start + 1, start + 1).filter(|(r, _)| r.start == start) {
                    self.set_selection(r.end, r.end);
                }
            }
            None => self.mouse_down(x, y, 1, false),
        }
    }

    /// What the context menu can do with hidden text at the selection (`set_hide` on, editing):
    /// `Some(Spoiler::Wrap)` hides the selection, `Some(Spoiler::Unwrap)` takes the `||` off the
    /// hidden text holding the selection (or the caret); None for neither.
    pub fn spoiler_action(&self) -> Option<SpoilerAction> {
        if !self.hide_on || !self.editable || self.joplin || self.source_view() || self.ed.marked.is_some() {
            return None;
        }
        let (lo, hi) = self.ed.range();
        if self.spoiler_holding(lo, hi).is_some() {
            return Some(SpoilerAction::Unwrap);
        }
        self.wrap_target(lo, hi).map(|_| SpoilerAction::Wrap)
    }

    /// Does what `spoiler_action` says, as one undo step. Hiding wraps the selection without the
    /// blanks at its ends in `||…||` (`\|\|…\|\|` in a table cell) and puts the caret after it;
    /// unhiding removes the two delimiters and selects the text that was hidden. True when the text
    /// changed.
    pub fn toggle_spoiler(&mut self) -> bool {
        let (lo, hi) = self.ed.range();
        match self.spoiler_action() {
            Some(SpoilerAction::Unwrap) => {
                let Some((r, marker)) = self.spoiler_holding(lo, hi) else { return false };
                let inner = self.text[r.start + marker..r.end - marker].to_string();
                self.replace(r.clone(), &inner, r.start, false);
                let sel = (r.start, r.start + inner.len());
                if let Some(c) = self.ed.undo.last_mut() {
                    c.sel_after = sel;
                }
                (self.ed.anchor, self.ed.focus) = sel;
                self.ed.affinity = Affinity::Downstream;
                self.relayout();
                true
            }
            Some(SpoilerAction::Wrap) => {
                let Some((r, cell)) = self.wrap_target(lo, hi) else { return false };
                let d = if cell { "\\|\\|" } else { "||" };
                let with = format!("{d}{}{d}", &self.text[r.clone()]);
                let end = r.start + with.len();
                self.replace(r.clone(), &with, end, false);
                // It must read back as hidden text (`spoiler_holding` checks the parse).
                if self.spoiler_holding(r.start, end).is_none_or(|(h, _)| h != (r.start..end)) {
                    self.undo();
                    self.ed.redo.pop();
                    return false;
                }
                self.relayout();
                true
            }
            None => false,
        }
    }

    /// The hidden text `||…||` holding `lo..hi` (ends included: the caret just before or after it
    /// counts): its range and delimiter length.
    fn spoiler_holding(&self, lo: usize, hi: usize) -> Option<(Range<usize>, usize)> {
        fn find(nodes: &[Inline], lo: usize, hi: usize) -> Option<(Range<usize>, usize)> {
            for n in nodes {
                if lo < n.range.start || hi > n.range.end {
                    continue;
                }
                match &n.kind {
                    InlineKind::Spoiler { marker, .. } => return Some((n.range.clone(), *marker)),
                    InlineKind::Delim { children, .. } | InlineKind::Link { children, .. } | InlineKind::Html { children, .. } => {
                        if let Some(r) = find(children, lo, hi) {
                            return Some(r);
                        }
                    }
                    _ => {}
                }
            }
            None
        }
        let mut found = None;
        crate::parse::visit_inlines(&self.doc.blocks, &mut |nodes| {
            if found.is_none() {
                found = find(nodes, lo, hi);
            }
        });
        found
    }

    /// What hiding the selection `lo..hi` would wrap: the selection without blanks at its ends,
    /// and whether it is in a table cell. None when it cannot be hidden: nothing selected, more than
    /// one line, more than one paragraph or table cell, not in text (a code block, a formula block),
    /// cutting through code, a formula, a link, an image, an HTML tag or the markers of `**…**`,
    /// or holding hidden text or `||` already.
    fn wrap_target(&self, lo: usize, hi: usize) -> Option<(Range<usize>, bool)> {
        let sel = &self.text[lo..hi];
        let lo = lo + (sel.len() - sel.trim_start().len());
        let hi = hi - (sel.len() - sel.trim_end().len());
        if lo >= hi {
            return None;
        }
        let inner = &self.text[lo..hi];
        if inner.contains('\n') || inner.contains("||") || inner.contains("\\|") || inner.starts_with(['|', '\\']) || inner.ends_with('\\') {
            return None;
        }
        /// Whether `lo..hi` sits in `nodes` without cutting through anything that is not plain text.
        fn clean(nodes: &[Inline], lo: usize, hi: usize) -> bool {
            for n in nodes {
                let (s, e) = (n.range.start, n.range.end);
                if hi <= s || lo >= e {
                    continue;
                }
                let whole = lo <= s && e <= hi;
                match &n.kind {
                    InlineKind::Text => {}
                    InlineKind::Spoiler { .. } => return false,
                    InlineKind::Delim { children, .. } | InlineKind::Link { children, .. } | InlineKind::Html { children, .. } => {
                        if whole {
                            if !clean(children, lo, hi) {
                                return false;
                            }
                            continue;
                        }
                        // Partly: only inside its content.
                        let (cs, ce) = (children.first().map_or(e, |c| c.range.start), children.last().map_or(s, |c| c.range.end));
                        if !(cs <= lo && hi <= ce) || !clean(children, lo, hi) {
                            return false;
                        }
                    }
                    _ if whole => {}
                    _ => return false,
                }
            }
            true
        }
        let mut found = None;
        fn lists<'a>(blocks: &'a [Block], cell: bool, f: &mut impl FnMut(&'a [Inline], bool)) {
            for b in blocks {
                match &b.kind {
                    BlockKind::Paragraph(i) | BlockKind::Heading { content: i, .. } => f(&i.nodes, cell),
                    BlockKind::Quote { children } | BlockKind::Footnote { children, .. } => lists(children, cell, f),
                    BlockKind::Callout { title, children, .. } => {
                        f(&title.nodes, cell);
                        lists(children, cell, f);
                    }
                    BlockKind::List { items, .. } => items.iter().for_each(|it| lists(&it.children, cell, f)),
                    BlockKind::Table { rows, .. } => rows.iter().for_each(|r| r.cells.iter().for_each(|c| f(&c.inlines.nodes, true))),
                    _ => {}
                }
            }
        }
        lists(&self.doc.blocks, false, &mut |nodes, cell| {
            if found.is_none() {
                let (Some(first), Some(last)) = (nodes.first(), nodes.last()) else { return };
                if first.range.start <= lo && hi <= last.range.end {
                    found = Some((clean(nodes, lo, hi), cell));
                }
            }
        });
        match found {
            Some((true, cell)) => Some((lo..hi, cell)),
            _ => None,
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
    fn the_menu_hides_and_unhides_a_selection() {
        use crate::hide::SpoilerAction::{Unwrap, Wrap};
        let src = "问：单位是 牛顿 吧\n";
        let mut e = engine(src, true);
        let at = src.find(" 牛顿 ").unwrap();
        // With the blanks around it: they stay outside.
        e.set_selection(at, at + " 牛顿 ".len());
        assert_eq!(e.spoiler_action(), Some(Wrap));
        assert!(e.toggle_spoiler());
        assert_eq!(e.source(), "问：单位是 ||牛顿|| 吧\n");
        let end = e.source().find(" 吧").unwrap();
        assert_eq!(e.ed.range(), (end, end), "the caret after it");
        // The caret next to it: unhide; one undo step each way.
        assert_eq!(e.spoiler_action(), Some(Unwrap));
        assert!(e.toggle_spoiler());
        assert_eq!(e.source(), src);
        assert_eq!(e.ed.range(), (at + 1, at + 1 + "牛顿".len()), "the text that was hidden selected");
        assert!(e.undo());
        assert_eq!(e.source(), "问：单位是 ||牛顿|| 吧\n");
        assert!(e.undo());
        assert_eq!(e.source(), src);
        // Off, read-only, nothing selected: nothing.
        e.set_selection(at, at);
        assert_eq!(e.spoiler_action(), None);
        e.set_selection(at, at + 4);
        e.set_hide(false);
        assert_eq!(e.spoiler_action(), None);
        let r = engine(src, false);
        assert_eq!(r.spoiler_action(), None);
    }

    #[test]
    fn hiding_in_a_table_cell_writes_escaped_bars() {
        let src = "| 问 | 答 |\n|---|---|\n| 单位 | 牛顿 |\n";
        let mut e = engine(src, true);
        let at = src.find("牛顿").unwrap();
        e.set_selection(at, at + "牛顿".len());
        assert!(e.toggle_spoiler());
        assert_eq!(e.source(), "| 问 | 答 |\n|---|---|\n| 单位 | \\|\\|牛顿\\|\\| |\n");
        // Unhide from inside it (the find selects inside).
        let inside = e.source().find("牛顿").unwrap();
        e.set_selection(inside, inside + 3);
        assert_eq!(e.spoiler_action(), Some(crate::hide::SpoilerAction::Unwrap));
        assert!(e.toggle_spoiler());
        assert_eq!(e.source(), src);
        // Across two cells: no.
        let from = src.find("单位").unwrap();
        e.set_selection(from, at + 3);
        assert_eq!(e.spoiler_action(), None);
    }

    #[test]
    fn what_cannot_be_hidden() {
        let cases = [
            ("一段\n\n二段\n", "一段", "二段"),          // two paragraphs
            ("一行\n二行\n", "一行", "二行"),              // two lines
            ("看 `co de` 吧\n", "看 `co", "看 `co"),        // into inline code
            ("看 $x+y$ 吧\n", "x", "+y"),                  // inside a formula
            ("看 [链接](http://a.b) 吧\n", "接", "http"),   // out of a link\'s text
            ("前 **粗体** 后\n", "体", "后"),              // through `**`
            ("前 ||答|| 后\n", "前", "后"),                // holding hidden text
            ("a || b c\n", "a", "c"),                      // holding `||`
            ("```\ncode\n```\n", "code", "code"),        // in a code block
        ];
        for (src, from, to) in cases {
            let mut e = engine(src, true);
            let lo = src.find(from).unwrap();
            let hi = src.rfind(to).unwrap() + to.len();
            e.set_selection(lo, hi);
            assert_eq!(e.spoiler_action(), None, "{src:?} {:?}", &src[lo..hi]);
            assert!(!e.toggle_spoiler());
            assert_eq!(e.source(), src);
        }
        // What can: inside bold, inside a link's text, a whole formula, a heading, a list item.
        for (src, word, want) in [
            ("前 **粗体字** 后\n", "体", "前 **粗||体||字** 后\n"),
            ("看 [链接文字](http://a.b) 吧\n", "文字", "看 [链接||文字||](http://a.b) 吧\n"),
            ("看 $x+y$ 吧\n", "$x+y$", "看 ||$x+y$|| 吧\n"),
            ("## 标题词\n", "题", "## 标||题||词\n"),
            ("- 列表项\n", "表", "- 列||表||项\n"),
        ] {
            let mut e = engine(src, true);
            let at = src.find(word).unwrap();
            e.set_selection(at, at + word.len());
            assert!(e.toggle_spoiler(), "{src:?}");
            assert_eq!(e.source(), want);
        }
    }

    #[test]
    fn a_right_click_on_an_eye_does_not_show_the_text() {
        let src = "问 ||答案|| 好\n";
        let mut e = engine(src, true);
        e.set_selection(src.len(), src.len());
        let (start, (x, y)) = eyes(&e)[0];
        e.context_press(x, y);
        e.layout(640.0);
        let end = start + "||答案||".len();
        assert_eq!(e.ed.range(), (end, end));
        assert!(!e.hide_shown(start), "still hidden");
        assert_eq!(e.spoiler_action(), Some(crate::hide::SpoilerAction::Unwrap));
        // Elsewhere it is a click.
        e.context_press(1.0, y);
        assert_eq!(e.ed.range().0, 0);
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
