//! Folding a heading's section (Obsidian): the blocks under a top-level heading, up to the next
//! heading of the same or a higher level, are hidden. A ▾ appears left of the heading under the
//! pointer, a folded one shows ▸ and a ⋯ after its text; clicking either toggles it.
//!
//! The host keeps which headings are folded (`folds`, their line starts) if it wants them back
//! next time; the engine keeps them across edits and opens a section the selection moves into
//! (find, undo, the host selecting text).

use std::ops::Range;

use parley::Affinity;

use crate::layout::Engine;
use crate::paint::{Item, PathOp};
use crate::parse::{BlockKind, block_stops};

/// A top-level heading with something under it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Section {
    /// Index in the document's top-level blocks.
    pub block: usize,
    pub level: u8,
    /// The heading's line start (what `folds` holds).
    pub start: usize,
    /// Where the heading's text starts (after `## `, which is not drawn without the caret).
    pub text_start: usize,
    /// The heading's line end.
    pub line_end: usize,
    /// What folding it hides: from the block after the heading to the end of the section.
    pub hidden: Range<usize>,
}

impl Engine {
    /// The document's foldable sections, in order (nested ones after their parent).
    pub(crate) fn sections(&self) -> Vec<Section> {
        let blocks = &self.doc.blocks;
        let mut out = Vec::new();
        for (k, b) in blocks.iter().enumerate() {
            let BlockKind::Heading { level, marker, content, setext } = &b.kind else { continue };
            let level = *level;
            let text_start = content.lines.first().map_or(marker.end, |l| l.start);
            // A setext heading's underline is not drawn: its line ends where its text does.
            let line_end = if *setext { content.lines.last().map_or(b.range.end, |l| l.end) } else { b.range.end };
            let m = (k + 1..blocks.len()).find(|&j| matches!(blocks[j].kind, BlockKind::Heading { level: l, .. } if l <= level)).unwrap_or(blocks.len());
            if !blocks[k + 1..m].iter().any(|c| !matches!(c.kind, BlockKind::Blank { .. })) {
                continue;
            }
            out.push(Section { block: k, level, start: b.range.start, text_start, line_end, hidden: blocks[k + 1].range.start..blocks[m - 1].range.end });
        }
        out
    }

    /// After a reparse or a change of `folds`: drops folds that are no longer foldable headings
    /// and takes the caret stops of folded sections away (the caret skips them).
    pub(crate) fn apply_folds(&mut self) {
        // `<details>` fold the same way (details.rs).
        let det = self.details();
        self.details_toggled.retain(|s| det.iter().any(|d| d.start == *s));
        self.details_state = det.iter().map(|d| (d.start, self.details_folded(d))).collect();
        let mut det_hidden: Vec<Range<usize>> = det.iter().filter(|d| self.details_folded(d)).filter_map(|d| d.hidden.clone()).collect();
        // Hidden `> [!hide]` callouts' content too (hide.rs).
        let hide_hidden = self.hidden_by_hide();
        det_hidden.extend(hide_hidden);
        // And folded `> [!x]-` callouts' (callout.rs).
        let callout_hidden = self.callout_folds();
        det_hidden.extend(callout_hidden);
        if self.folds.is_empty() && det_hidden.is_empty() && !self.stops_filtered {
            self.hidden.clear();
            return;
        }
        let secs = self.sections();
        self.folds.retain(|f| secs.iter().any(|s| s.start == *f));
        self.folds.sort_unstable();
        self.folds.dedup();
        let mut hidden: Vec<Range<usize>> = secs.iter().filter(|s| self.folds.contains(&s.start)).map(|s| s.hidden.clone()).collect();
        hidden.extend(det_hidden);
        if self.stops_filtered || !hidden.is_empty() {
            let mut stops = Vec::new();
            for b in &self.doc.blocks {
                block_stops(b, &mut stops);
            }
            stops.sort_by_key(|r| (r.start, r.end));
            stops.retain(|s| !hidden.iter().any(|h| h.start <= s.start && s.end <= h.end));
            self.doc.stops = stops;
            self.stops_filtered = !hidden.is_empty();
        }
        self.hidden = hidden;
    }

    /// Keeps the folds on their headings when the text changes at `at` (`removed` bytes replaced
    /// by `inserted`); a fold whose heading was deleted goes.
    pub(crate) fn shift_folds(&mut self, at: usize, removed: usize, inserted: &str) {
        // Wide tables' offsets and clicked `<details>` are kept by position too.
        self.shift_table_scroll(at, removed, inserted);
        self.shift_details(at, removed, inserted);
        self.shift_hides(at, removed, inserted);
        self.shift_callouts(at, removed, inserted);
        if self.folds.is_empty() {
            return;
        }
        let n = self.folds.len();
        self.folds.retain_mut(|f| {
            if *f < at || (*f == at && removed == 0 && !inserted.ends_with('\n')) {
                true
            } else if *f >= at + removed {
                *f = *f - removed + inserted.len();
                true
            } else {
                false
            }
        });
        if self.folds.len() != n {
            self.fold_revision += 1;
        }
    }

    /// Opens the sections that hide the selection (it moved there by find, undo or the host).
    /// Select All leaves them folded.
    pub(crate) fn unfold_selection(&mut self) {
        if self.hidden.is_empty() {
            return;
        }
        let (lo, hi) = self.ed.range();
        if lo == 0 && hi == self.text.len() {
            return;
        }
        let inside = |p: usize, h: &Range<usize>| h.start <= p && p <= h.end;
        let secs = self.sections();
        let n = self.folds.len();
        self.folds.retain(|f| !secs.iter().any(|s| s.start == *f && (inside(lo, &s.hidden) || inside(hi, &s.hidden))));
        let details = self.open_details_holding(lo, hi) | self.open_hides_holding(lo, hi) | self.open_callouts_holding(lo, hi);
        if self.folds.len() != n || details {
            self.fold_revision += 1;
            self.apply_folds();
        }
    }

    /// Opens the sections hiding source offset `p`, without laying out again.
    pub(crate) fn open_folds_at(&mut self, p: usize) -> bool {
        if self.hidden.is_empty() {
            return false;
        }
        let secs = self.sections();
        let n = self.folds.len();
        self.folds.retain(|f| !secs.iter().any(|s| s.start == *f && s.hidden.start <= p && p <= s.hidden.end));
        let details = self.open_details_holding(p, p) | self.open_hides_holding(p, p) | self.open_callouts_holding(p, p);
        if self.folds.len() == n && !details {
            return false;
        }
        self.fold_revision += 1;
        self.apply_folds();
        true
    }

    /// Opens the sections hiding source offset `p` (going to a heading from the outline).
    pub fn unfold_at(&mut self, p: usize) -> bool {
        let opened = self.open_folds_at(p);
        if opened {
            self.relayout();
        }
        opened
    }

    /// Folded headings (line starts).
    pub fn folds(&self) -> &[usize] {
        &self.folds
    }

    /// Folds exactly these headings (line starts; the others open). Not a user action: no
    /// revision change, so the host is not told about what it set itself.
    pub fn set_folds(&mut self, starts: &[usize]) {
        self.folds = starts.to_vec();
        self.apply_folds();
        self.caret_out_of_folds();
        self.relayout();
    }

    fn set_fold(&mut self, start: usize, fold: bool) -> bool {
        let has = self.folds.contains(&start);
        if has == fold {
            return false;
        }
        if fold {
            self.folds.push(start);
        } else {
            self.folds.retain(|f| *f != start);
        }
        self.fold_revision += 1;
        self.apply_folds();
        self.caret_out_of_folds();
        self.relayout();
        true
    }

    /// A caret left inside a section that just folded goes to the end of its heading line.
    fn caret_out_of_folds(&mut self) {
        let f = self.ed.focus;
        let secs = self.sections();
        let outer = secs.iter().filter(|s| self.folds.contains(&s.start) && s.hidden.start <= f && f <= s.hidden.end).min_by_key(|s| s.start);
        if let Some(s) = outer {
            let p = self.snap(s.line_end, -1);
            self.ed.anchor = p;
            self.ed.focus = p;
            self.ed.affinity = Affinity::Downstream;
        }
    }

    pub fn toggle_fold(&mut self, start: usize) -> bool {
        let fold = !self.folds.contains(&start);
        self.set_fold(start, fold)
    }

    /// Folds (or opens) the section the caret is in: the innermost one when folding, the one
    /// whose heading line holds the caret when opening.
    pub fn fold_at_caret(&mut self, fold: bool) -> bool {
        let c = self.caret_pos();
        let secs = self.sections();
        let target = if fold {
            secs.iter().rev().find(|s| s.start <= c && c <= s.hidden.end && !self.folds.contains(&s.start))
        } else {
            secs.iter().find(|s| s.start <= c && c <= s.line_end && self.folds.contains(&s.start))
        };
        match target.map(|s| s.start) {
            Some(start) => self.set_fold(start, fold),
            None => false,
        }
    }

    /// Folds every foldable heading and callout (callout.rs), or opens them all.
    pub fn fold_all(&mut self, fold: bool) {
        let all: Vec<usize> = if fold { self.sections().iter().map(|s| s.start).collect() } else { Vec::new() };
        let callouts = self.fold_all_callouts(fold);
        if all == self.folds && !callouts {
            return;
        }
        self.folds = all;
        self.fold_revision += 1;
        self.apply_folds();
        self.caret_out_of_folds();
        self.caret_out_of_callouts();
        self.relayout();
    }

    /// Whether anything Unfold All would open is folded: a heading or a callout.
    pub fn any_folded(&self) -> bool {
        !self.folds.is_empty() || self.any_callout_folded()
    }

    /// Room for the arrows: they sit in the left page margin.
    fn fold_gutter(&self) -> bool {
        self.content_x >= self.theme.base_size * 1.2
    }

    /// Whether the heading reads right to left (bidi.rs).
    fn heading_rtl(&self, s: &Section) -> bool {
        let end = s.line_end.min(self.text.len());
        crate::bidi::first_strong(&self.text[s.text_start.min(end)..end]).unwrap_or(self.default_rtl)
    }

    /// The heading's first line: (top, height) in document coordinates.
    fn heading_line(&mut self, s: &Section) -> Option<(f32, f32)> {
        self.caret_rect(s.text_start, Affinity::Downstream).map(|r| (r.1, r.3))
    }

    /// The fold arrow or the ⋯ of a folded heading under document point (x, y): its line start.
    pub(crate) fn fold_target_at(&mut self, x: f32, y: f32) -> Option<usize> {
        if !self.fold_gutter() {
            return None;
        }
        let base = self.theme.base_size;
        for s in self.sections() {
            let Some(p) = self.placed.get(s.block) else { continue };
            if y < p.y - 4.0 || y > p.y + p.block.height + 4.0 {
                continue;
            }
            let Some((top, h)) = self.heading_line(&s) else { continue };
            if y < top - 2.0 || y > top + h + 2.0 {
                continue;
            }
            let rtl = self.heading_rtl(&s);
            let (g0, g1) = if rtl {
                let right = self.content_x + self.column_w;
                (right + 1.0, right + base * 1.7)
            } else {
                (self.content_x - base * 1.7, self.content_x - 1.0)
            };
            if x >= g0 && x < g1 {
                return Some(s.start);
            }
            if self.folds.contains(&s.start) {
                if let Some(end) = self.caret_rect(s.line_end, Affinity::Upstream) {
                    let cx = if rtl { end.0 - base * 0.4 - base * 1.8 } else { end.0 + base * 0.4 };
                    if x >= cx && x <= cx + base * 1.8 {
                        return Some(s.start);
                    }
                }
            }
        }
        None
    }

    /// The pointer moved to document point (x, y) (negative: it left the view). True when the
    /// arrow shown changed (draw again).
    pub fn set_hover(&mut self, x: f32, y: f32) -> bool {
        let hovered = if x < 0.0 || y < 0.0 || !self.fold_gutter() {
            None
        } else {
            self.sections().into_iter().find(|s| self.placed.get(s.block).is_some_and(|p| y >= p.y && y <= p.y + p.block.height)).map(|s| s.start)
        };
        let changed = hovered != self.fold_hover;
        self.fold_hover = hovered;
        changed
    }

    /// The arrows (hovered heading: ▾, folded ones: ▸) and the ⋯ after folded headings.
    pub(crate) fn paint_folds(&mut self, y0: f32, y1: f32) {
        if !self.fold_gutter() || (self.folds.is_empty() && self.fold_hover.is_none() && !self.fold_arrows) {
            return;
        }
        let base = self.theme.base_size;
        let color = self.theme.muted;
        for s in self.sections() {
            let folded = self.folds.contains(&s.start);
            if !folded && self.fold_hover != Some(s.start) && !self.fold_arrows {
                continue;
            }
            let Some(p) = self.placed.get(s.block) else { continue };
            if p.y > y1 || p.y + p.block.height < y0 {
                continue;
            }
            let Some((top, h)) = self.heading_line(&s) else { continue };
            let cy = top + h / 2.0;
            let a = base * 0.32;
            // A right-to-left heading: the arrow in the right margin, pointing left when folded.
            let rtl = self.heading_rtl(&s);
            let ax = if rtl { self.content_x + self.column_w + base * 0.95 } else { self.content_x - base * 0.95 };
            let ops = if folded && rtl {
                vec![PathOp::Move(ax + a * 0.45, cy - a), PathOp::Line(ax - a * 0.75, cy), PathOp::Line(ax + a * 0.45, cy + a), PathOp::Close]
            } else if folded {
                vec![PathOp::Move(ax - a * 0.45, cy - a), PathOp::Line(ax + a * 0.75, cy), PathOp::Line(ax - a * 0.45, cy + a), PathOp::Close]
            } else {
                vec![PathOp::Move(ax - a, cy - a * 0.45), PathOp::Line(ax + a, cy - a * 0.45), PathOp::Line(ax, cy + a * 0.75), PathOp::Close]
            };
            self.paint_buf.push(&Item::Path { ops, color, fill: true, width: 0.0 }, 0.0, 0.0);
            if folded {
                if let Some(end) = self.caret_rect(s.line_end, Affinity::Upstream) {
                    let (w, hh) = (base * 1.8, base * 0.95);
                    let x = if rtl { end.0 - base * 0.4 - w } else { end.0 + base * 0.4 };
                    self.paint_buf.push(&Item::Rect { x, y: cy - hh / 2.0, w, h: hh, color: self.theme.code_bg, radius: hh / 2.0 }, 0.0, 0.0);
                    let r = base * 0.085;
                    for i in 0..3 {
                        let dx = x + w / 2.0 + (i as f32 - 1.0) * base * 0.38;
                        self.paint_buf.push(&Item::Rect { x: dx - r, y: cy - r, w: 2.0 * r, h: 2.0 * r, color, radius: r }, 0.0, 0.0);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_screens_show_every_arrow() {
        let mut e = Engine::new(false, 15.0);
        e.set_text(DOC.into());
        e.layout(600.0);
        let paths = |e: &mut Engine| {
            e.paint(0.0, 1e6);
            e.paint_buf.cmds.iter().filter(|c| c.kind == crate::paint::CMD_FILL_PATH).count()
        };
        let before = paths(&mut e);
        e.fold_arrows = true;
        // A, B and C each have a section to fold.
        assert_eq!(paths(&mut e) - before, 3);
    }

    const DOC: &str = "# A\n\none\n\n## B\n\ntwo\n\n# C\n\nthree\n";

    fn engine() -> Engine {
        let mut e = Engine::new(false, 15.0);
        e.editable = true;
        e.set_text(DOC.into());
        e.layout(640.0);
        e
    }

    #[test]
    fn sections_run_to_the_next_heading_of_the_same_level() {
        let e = engine();
        let s: Vec<(u8, &str)> = e.sections().iter().map(|s| (s.level, &DOC[s.hidden.clone()])).collect();
        assert_eq!(s, [(1, "\none\n\n## B\n\ntwo\n"), (2, "\ntwo\n"), (1, "\nthree\n")]);
    }

    #[test]
    fn folding_hides_the_section_and_the_caret_skips_it() {
        let mut e = engine();
        let open = e.layout(640.0);
        assert!(e.toggle_fold(0));
        let folded = e.layout(640.0);
        assert!(folded < open - 40.0, "{open} → {folded}");
        // Right from the end of "# A" goes to "# C" (the hidden lines are not caret positions).
        e.set_selection(3, 3);
        e.command(crate::edit::cmd::RIGHT);
        assert_eq!(e.ed.focus, DOC.find("# C").unwrap());
        // Typing above moves the fold with its heading.
        e.set_selection(0, 0);
        e.insert_text("x\n\n", None);
        assert_eq!(e.folds(), &[3]);
        assert!(e.layout(640.0) < open);
    }

    #[test]
    fn the_selection_moving_into_a_fold_opens_it() {
        let mut e = engine();
        e.toggle_fold(0);
        let n = e.find("two", true);
        assert_eq!(n, 1);
        e.layout(640.0);
        assert!(e.folds().is_empty(), "find opened the section");
        // Folding with the caret inside puts the caret on the heading line.
        e.set_selection(DOC.find("one").unwrap(), DOC.find("one").unwrap());
        assert!(e.fold_at_caret(true));
        assert_eq!(e.folds(), &[0]);
        assert_eq!(e.ed.focus, 3);
        // Select All keeps it folded.
        e.command(crate::edit::cmd::SELECT_ALL);
        e.layout(640.0);
        assert_eq!(e.folds(), &[0]);
        e.fold_all(true);
        assert_eq!(e.folds().len(), 3);
        e.fold_all(false);
        assert!(e.folds().is_empty());
    }

    #[test]
    fn folded_sections_are_not_spell_checked() {
        let mut e = engine();
        let words = |e: &Engine| -> Vec<String> { e.prose_ranges(f32::MIN, f32::MAX).iter().map(|r| DOC[r.clone()].to_string()).collect() };
        assert_eq!(words(&e), ["A", "one", "B", "two", "C", "three"]);
        e.toggle_fold(0);
        e.layout(640.0);
        assert_eq!(words(&e), ["A", "C", "three"]);
        e.fold_all(true);
        e.layout(640.0);
        assert_eq!(words(&e), ["A", "C"]);
    }

    #[test]
    fn arrows_toggle_on_click() {
        let mut e = engine();
        e.page.left = 40.0;
        e.layout(640.0);
        let s = e.sections()[2].clone();
        let (top, h) = e.heading_line(&s).unwrap();
        let (x, y) = (e.content_x - 15.0, top + h / 2.0);
        assert!(e.set_hover(x, y));
        e.mouse_down(x, y, 1, false);
        assert_eq!(e.folds(), &[s.start]);
        e.layout(640.0);
        // The ⋯ after the folded heading opens it again.
        let end = e.caret_rect(s.line_end, Affinity::Upstream).unwrap();
        e.mouse_down(end.0 + 15.0 * 1.2, y, 1, false);
        assert!(e.folds().is_empty());
        // No margin, no arrows.
        e.page.left = 0.0;
        e.layout(640.0);
        assert!(!e.set_hover(1.0, y) || e.fold_hover.is_none());
    }

    /// The arrow of the third heading ("# C") at the left margin.
    fn arrow_of_c(e: &mut Engine) -> (usize, f32, f32) {
        e.page.left = 40.0;
        e.layout(640.0);
        let s = e.sections()[2].clone();
        let (top, h) = e.heading_line(&s).unwrap();
        (s.start, e.content_x - 15.0, top + h / 2.0)
    }

    #[test]
    fn moving_after_a_press_on_the_arrow_selects_nothing() {
        let mut e = engine();
        let (_, x, y) = arrow_of_c(&mut e);
        let caret = DOC.find("one").unwrap() + 1;
        e.set_selection(caret, caret);
        e.mouse_down(x, y, 1, false);
        // A trackpad click moves a few pixels before it lets go; mouseDragged follows.
        e.mouse_drag(x + 3.0, y + 2.0);
        e.mouse_drag(x + 40.0, y + 6.0);
        assert_eq!((e.ed.anchor, e.ed.focus), (caret, caret));
        // A press on text afterwards drags a selection as before ("# C" is folded now).
        let at = DOC.find("two").unwrap();
        e.layout(640.0);
        let r = e.caret_rect(at, Affinity::Downstream).unwrap();
        e.mouse_down(r.0 + 1.0, r.1 + r.3 / 2.0, 1, false);
        let end = e.caret_rect(at + 3, Affinity::Upstream).unwrap();
        e.mouse_drag(end.0, end.1 + end.3 / 2.0);
        assert_eq!((e.ed.anchor, e.ed.focus), (at, at + 3));
    }

    #[test]
    fn a_quick_second_press_on_the_arrow_opens_it_again() {
        let mut e = engine();
        let (h, x, y) = arrow_of_c(&mut e);
        e.mouse_down(x, y, 1, false);
        assert_eq!(e.folds(), &[h]);
        e.layout(640.0);
        // The system counts it as a double click.
        e.mouse_down(x, y, 2, false);
        assert!(e.folds().is_empty());
    }
}
