//! Tables and block formulas wider than the text column scroll sideways, each on its own (as in
//! Obsidian and on GitHub), instead of squeezing every column to a character or two or running
//! off the page (a phone is narrow).
//!
//! The table is laid out once at its full width (cached like any block); a scrolled table is a
//! shifted copy of that layout (`layout::shift_tables`), so the caret, clicks and selections need
//! nothing special. Its drawing is clipped to the column (`Item::Clip` … `Item::Unclip`) and a
//! thin scroll bar goes under it. The host scrolls it with horizontal wheel / trackpad movement
//! (`scroll_table_at`); the bar can be dragged; moving the caret into a hidden part scrolls the
//! table to show it. Offsets are kept by the table's source position, moved along with edits.

use crate::layout::{Engine, HScroll};

/// Space under a wide table for its scroll bar.
pub(crate) const BAR_GAP: f32 = 12.0;
const BAR_TOP: f32 = 4.0;
const BAR_H: f32 = 5.0;

/// x, y, w, h.
type Rect = (f32, f32, f32, f32);

/// A wide table's scroll bar: the track and the thumb (block-relative).
pub(crate) fn bar_rects(s: &HScroll) -> (Rect, Rect) {
    let y = s.y + s.h + BAR_TOP;
    let w = (s.w * s.w / s.content_w.max(1.0)).max(24.0).min(s.w);
    let x = s.x + if s.max_offset() > 0.0 { s.offset / s.max_offset() * (s.w - w) } else { 0.0 };
    ((s.x, y, s.w, BAR_H), (x, y, w, BAR_H))
}

impl Engine {
    pub(crate) fn table_offset(&self, at: usize) -> f32 {
        self.table_scroll.iter().find(|(p, _)| *p == at).map_or(0.0, |(_, o)| *o)
    }

    /// `off`: how far the table is shifted left. A right-to-left table keeps how far it is from
    /// its right end (it starts there).
    fn set_table_offset(&mut self, at: usize, off: f32) {
        let off = match self.wide_table(at) {
            Some(s) if s.rtl => (s.max_offset() - off).max(0.0),
            _ => off,
        };
        self.table_scroll.retain(|(p, _)| *p != at);
        if off > 0.0 {
            self.table_scroll.push((at, off));
        }
    }

    /// The wide table at document point (x, y), its scroll bar included: (block index, its index
    /// in the block's `scrolls`).
    fn wide_table_at(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        let i = self.placed.partition_point(|p| p.y + p.block.height < y);
        let p = self.placed.get(i)?;
        let (bx, by) = (x - self.content_x, y - p.y);
        let k = p.block.scrolls.iter().position(|s| bx >= s.x && bx <= s.x + s.w && by >= s.y && by <= s.y + s.h + BAR_GAP)?;
        Some((i, k))
    }

    /// The wide table that starts at source offset `at`, as laid out now.
    fn wide_table(&self, at: usize) -> Option<HScroll> {
        self.placed.iter().flat_map(|p| p.block.scrolls.iter().filter(move |s| p.src.start + s.rel == at)).next().cloned()
    }

    /// Scrolls the wide table under document point (x, y) sideways by `dx` points (positive shows
    /// more of its right side) and lays out again. False when there is no wide table there or it
    /// is already at that end: the host then passes the movement on.
    pub fn scroll_table_at(&mut self, x: f32, y: f32, dx: f32) -> bool {
        let Some((i, k)) = self.wide_table_at(x, y) else { return false };
        let s = self.placed[i].block.scrolls[k].clone();
        let off = (s.offset + dx).clamp(0.0, s.max_offset());
        if (off - s.offset).abs() < 0.01 {
            return false;
        }
        self.set_table_offset(self.placed[i].src.start + s.rel, off);
        self.relayout();
        true
    }

    /// A press on a wide table's scroll bar: the thumb follows the pointer from now on (a press
    /// on the track beside it moves the thumb there first). False when the press is elsewhere.
    pub(crate) fn bar_press(&mut self, x: f32, y: f32) -> bool {
        let Some((i, k)) = self.wide_table_at(x, y) else { return false };
        let s = self.placed[i].block.scrolls[k].clone();
        if y - self.placed[i].y < s.y + s.h {
            return false;
        }
        let at = self.placed[i].src.start + s.rel;
        let (_, thumb) = bar_rects(&s);
        let travel = (s.w - thumb.2).max(1.0);
        let bx = x - self.content_x;
        let mut off = s.offset;
        if bx < thumb.0 || bx > thumb.0 + thumb.2 {
            off = ((bx - s.x - thumb.2 / 2.0) / travel * s.max_offset()).clamp(0.0, s.max_offset());
            self.set_table_offset(at, off);
            self.relayout();
        }
        self.ed.bar_drag = Some((at, x, off, s.max_offset() / travel));
        true
    }

    /// The pointer moved while dragging a scroll bar. False when no bar is being dragged.
    pub(crate) fn bar_drag(&mut self, x: f32) -> bool {
        let Some((at, x0, off0, scale)) = self.ed.bar_drag else { return false };
        let max = self.wide_table(at).map_or(0.0, |s| s.max_offset());
        self.set_table_offset(at, (off0 + (x - x0) * scale).clamp(0.0, max));
        self.relayout();
        true
    }

    /// The caret is in a wide table, in (or next to) its part scrolled out of the column: sets the
    /// offset that shows it with a little room. True when the offset changed (lay out again).
    pub(crate) fn reveal_caret_in_table(&mut self) -> bool {
        let f = self.ed.focus;
        let Some(bi) = self.block_index(f) else { return false };
        if self.placed[bi].block.scrolls.is_empty() {
            return false;
        }
        let Some((cx, cy, _, ch)) = self.caret_rect(f, self.ed.affinity) else { return false };
        let p = &self.placed[bi];
        let (bx, by) = (cx - self.content_x, cy + ch / 2.0 - p.y);
        let Some(s) = p.block.scrolls.iter().find(|s| by >= s.y && by < s.y + s.h).cloned() else { return false };
        let room = self.theme.base_size.min(s.w / 4.0);
        let off = if bx < s.x + room {
            s.offset - (s.x + room - bx)
        } else if bx > s.x + s.w - room {
            s.offset + (bx - (s.x + s.w - room))
        } else {
            return false;
        };
        let off = off.clamp(0.0, s.max_offset());
        if (off - s.offset).abs() < 0.01 {
            return false;
        }
        self.set_table_offset(p.src.start + s.rel, off);
        true
    }

    /// Moves the kept offsets with a text change (`removed` bytes at `at` became `inserted`), as
    /// folds move; a table whose start was removed forgets its offset.
    pub(crate) fn shift_table_scroll(&mut self, at: usize, removed: usize, inserted: &str) {
        self.table_scroll.retain_mut(|(p, _)| {
            if *p < at || (*p == at && removed == 0 && !inserted.ends_with('\n')) {
                true
            } else if *p >= at + removed {
                *p = *p - removed + inserted.len();
                true
            } else {
                false
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::{CMD_CLIP, CMD_UNCLIP};
    use parley::Affinity;

    /// Eight columns of long Chinese text: wider than a 600 pt page.
    fn wide() -> String {
        let head = (1..=8).map(|i| format!("第{i}列")).collect::<Vec<_>>().join(" | ");
        let rule = ["---"; 8].join(" | ");
        let row = (1..=8).map(|i| format!("这一格写了比较长的说明文字{i}")).collect::<Vec<_>>().join(" | ");
        format!("前面\n\n| {head} |\n| {rule} |\n| {row} |\n\n后面\n")
    }

    /// The placed block holding the wide table.
    fn at(e: &Engine) -> usize {
        e.placed.iter().position(|p| !p.block.scrolls.is_empty()).expect("a wide table")
    }

    fn engine(text: &str, editable: bool) -> Engine {
        let mut e = Engine::new(false, 15.0);
        e.editable = editable;
        e.set_text(text.into());
        e.layout(600.0);
        e
    }

    #[test]
    fn wide_tables_scroll_and_narrow_ones_do_not() {
        let src = wide();
        let mut e = engine(&src, false);
        let t = at(&e);
        let s = e.placed[t].block.scrolls[0].clone();
        assert!(s.content_w > s.w + 100.0, "{s:?}");
        e.paint(0.0, 1e6);
        let kinds: Vec<u32> = e.paint_buf.cmds.iter().map(|c| c.kind).collect();
        assert_eq!((kinds.iter().filter(|k| **k == CMD_CLIP).count(), kinds.iter().filter(|k| **k == CMD_UNCLIP).count()), (1, 1));
        // Scrolling moves the cells left (the last column's text comes into view), up to the end.
        let last = src.find("文字8").unwrap();
        let before = e.caret_rect(last, Affinity::Downstream).unwrap().0;
        let (x, y) = (e.content_x + 100.0, e.placed[t].y + 10.0);
        assert!(e.scroll_table_at(x, y, 150.0));
        let after = e.caret_rect(last, Affinity::Downstream).unwrap().0;
        assert!((before - after - 150.0).abs() < 0.5, "{before} → {after}");
        assert!(e.scroll_table_at(x, y, 1e5));
        assert!(!e.scroll_table_at(x, y, 10.0), "already at the right end");
        assert!(e.caret_rect(last, Affinity::Downstream).unwrap().0 < e.content_x + s.w);
        // Text above the table does not scroll; nor does a table that fits.
        assert!(!e.scroll_table_at(e.content_x + 10.0, e.placed[0].y + 5.0, 10.0));
        let narrow = engine("| a | b |\n|---|---|\n| 1 | 2 |\n", false);
        assert!(narrow.placed.iter().all(|p| p.block.scrolls.is_empty()));
        // A click beside the visible part lands in it, not in a cell scrolled out of view.
        let mut e = engine(&src, true);
        let (p, _, _) = e.hit(e.content_x + s.w + 40.0, e.placed[t].y + s.h - 12.0);
        let shown = e.caret_rect(p, Affinity::Downstream).unwrap().0;
        assert!(shown <= e.content_x + s.w + 1.0, "{shown}");
    }

    #[test]
    fn the_caret_scrolls_its_table_into_view_and_offsets_follow_edits() {
        let src = wide();
        let mut e = engine(&src, true);
        let last = src.find("文字8").unwrap();
        e.set_selection(last, last);
        let s = e.placed[at(&e)].block.scrolls[0].clone();
        assert!(s.offset > 0.0, "the table scrolled to the caret");
        let (cx, ..) = e.caret().unwrap();
        assert!(cx > e.content_x + s.x && cx < e.content_x + s.x + s.w, "caret {cx} visible in {s:?}");
        // Typing above the table keeps its offset (moved with the text).
        let off = s.offset;
        e.set_selection(0, 0);
        e.insert_text("新的一行\n\n", None);
        assert_eq!(e.table_offset(src.find("| 第1列").unwrap() + "新的一行\n\n".len()), off);
        // The selection is not drawn outside the column.
        e.set_selection(0, e.source().len());
        let rects = e.range_rects(0, e.source().len(), 0.0, 1e6);
        let right = e.content_x + s.w;
        assert!(rects.iter().all(|r| r.0 + r.2 <= right + 0.5), "{rects:?}");
    }

    #[test]
    fn wide_formulas_scroll_too() {
        let tex = (1..=16).map(|i| format!("x_{{{i}}}")).collect::<Vec<_>>().join(" + ");
        let src = format!("前\n\n$$\n{tex}\n$$\n\n后\n");
        let mut e = engine(&src, false);
        let t = at(&e);
        let s = e.placed[t].block.scrolls[0].clone();
        assert!(s.content_w > s.w + 50.0, "{s:?}");
        let (x, y) = (e.content_x + 50.0, e.placed[t].y + s.h / 2.0);
        assert!(e.scroll_table_at(x, y, 80.0));
        assert_eq!(e.placed[t].block.scrolls[0].offset, 80.0);
        // A click on it still puts the caret in the formula (its source opens), scrolled as before.
        let mut e = engine(&src, true);
        let t = at(&e);
        assert!(e.scroll_table_at(x, e.placed[t].y + s.h / 2.0, 80.0));
        let (p, _, _) = e.hit(x, e.placed[t].y + s.h / 2.0);
        assert!(p > src.find("$$").unwrap() && p < src.rfind("$$").unwrap() + 2, "{p}");
        e.set_selection(p, p);
        let t = at(&e);
        assert_eq!(e.placed[t].block.scrolls[0].offset, 80.0, "the preview under the source keeps its offset");
        // A short formula fits: no scrolling.
        let short = engine("$$\na + b\n$$\n", false);
        assert!(short.placed.iter().all(|p| p.block.scrolls.is_empty()));
    }

    #[test]
    fn the_scroll_bar_can_be_dragged() {
        let src = wide();
        let mut e = engine(&src, false);
        let t = at(&e);
        let s = e.placed[t].block.scrolls[0].clone();
        let (_, thumb) = bar_rects(&s);
        let (x, y) = (e.content_x + thumb.0 + 5.0, e.placed[t].y + thumb.1 + 2.0);
        e.mouse_down(x, y, 1, false);
        e.mouse_drag(x + 60.0, y);
        let moved = e.placed[t].block.scrolls[0].offset;
        assert!(moved > 60.0, "the content moves faster than the thumb: {moved}");
        e.mouse_drag(x + 1e4, y);
        assert_eq!(e.placed[t].block.scrolls[0].offset, s.max_offset());
        // A press on the track beside the thumb jumps there.
        let mut e = engine(&src, false);
        e.mouse_down(e.content_x + s.w - 4.0, y, 1, false);
        assert!(e.placed[t].block.scrolls[0].offset > s.max_offset() * 0.8);
    }
}
