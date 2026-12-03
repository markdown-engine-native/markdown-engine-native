//! Selecting text that is not the document's own: an embedded note's content (`![[note]]`) or an
//! HTML block shown from its Markdown. Their text has no place in the document's source, so the
//! ordinary selection (source offsets) cannot hold it; layout keeps each such text with where its
//! paragraphs are (`Foreign`), and a press inside one starts an *aside* selection there: offsets in
//! that text. Dragging, double-clicking (a word) and triple-clicking (a paragraph) work as in the
//! document; the selection is drawn like the ordinary one, the caret is hidden meanwhile, and copying
//! takes the selected Markdown (`selected_text`). A press elsewhere, typing or any change of the
//! document ends it. A selection does not run from the document into such text or out of it.

use std::ops::Range;
use std::sync::Arc;

use parley::{Affinity, Cursor, Selection};

use crate::layout::{Engine, ParaPlace, disp_to_src, src_to_disp_clamped};
use crate::text::word_at;

/// Text in a block that is not the document's own, laid out (block-relative).
#[derive(Clone)]
pub struct Foreign {
    pub text: Arc<str>,
    pub places: Vec<ParaPlace>,
    /// Its box: a press inside selects in it.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum AsideDrag {
    Char,
    Word(usize, usize),
    Para(usize, usize),
}

/// A selection in a block's foreign text: the block (its source start), which foreign text, offsets.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Aside {
    pub block: usize,
    pub k: usize,
    pub anchor: usize,
    pub focus: usize,
    pub drag: AsideDrag,
}

impl Aside {
    fn range(&self) -> Range<usize> {
        self.anchor.min(self.focus)..self.anchor.max(self.focus)
    }
}

impl Engine {
    /// The foreign text whose box holds document point (x, y): (placed block index, its index).
    fn foreign_at(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        let i = self.placed.partition_point(|p| p.y + p.block.height < y);
        let p = self.placed.get(i)?;
        let (bx, by) = (x - self.content_x, y - p.y);
        // The innermost one (an HTML block inside an embedded note comes after the note).
        let k = p.block.foreign.iter().rposition(|f| bx >= f.x && bx <= f.x + f.w && by >= f.y && by <= f.y + f.h)?;
        Some((i, k))
    }

    /// The offset in foreign text `k` of placed block `bi` nearest to document point (x, y).
    fn foreign_offset(&mut self, bi: usize, k: usize, x: f32, y: f32) -> usize {
        let (by, block) = (self.placed[bi].y, self.placed[bi].block.clone());
        let f = &block.foreign[k];
        let (px, py) = ((x - self.content_x).clamp(f.x, f.x + f.w), (y - by).clamp(f.y, f.y + f.h));
        let dist = |p: &ParaPlace| {
            let dx = (p.x - px).max(px - (p.x + p.w)).max(0.0);
            let dy = (p.y - py).max(py - (p.y + p.h)).max(0.0);
            dy * 1000.0 + dx
        };
        let Some(place) = f.places.iter().min_by(|a, b| dist(a).total_cmp(&dist(b))) else { return 0 };
        let (lx, ly) = (px - place.x, py - place.y);
        match self.with_layout(place, |l| Cursor::from_point(l, lx, ly)) {
            Some(c) => disp_to_src(&place.runs, c.index()).min(f.text.len()),
            None => place.src.start,
        }
    }

    /// A press at (x, y): starts an aside selection when it is inside foreign text. True when it was.
    pub(crate) fn aside_press(&mut self, x: f32, y: f32, clicks: u32, shift: bool) -> bool {
        let Some((bi, k)) = self.foreign_at(x, y) else {
            self.ed.aside = None;
            return false;
        };
        let p = self.foreign_offset(bi, k, x, y);
        let block = self.placed[bi].src.start;
        let text = self.placed[bi].block.foreign[k].text.clone();
        let same = self.ed.aside.as_ref().is_some_and(|a| a.block == block && a.k == k);
        let (anchor, focus, drag) = match clicks {
            0 | 1 if shift && same => (self.ed.aside.as_ref().map_or(p, |a| a.anchor), p, AsideDrag::Char),
            0 | 1 => (p, p, AsideDrag::Char),
            2 => {
                let (s, e) = word_at(&text, p);
                (s, e, AsideDrag::Word(s, e))
            }
            _ => {
                let (s, e) = self.foreign_para(bi, k, p);
                (s, e, AsideDrag::Para(s, e))
            }
        };
        self.ed.aside = Some(Aside { block, k, anchor, focus, drag });
        // The document's own selection goes (one selection at a time).
        let f = self.ed.focus;
        self.ed.anchor = f;
        true
    }

    /// The paragraph of foreign text `k` holding offset `p`.
    fn foreign_para(&self, bi: usize, k: usize, p: usize) -> (usize, usize) {
        let f = &self.placed[bi].block.foreign[k];
        f.places.iter().find(|pl| pl.src.start <= p && p <= pl.src.end).map_or((p, p), |pl| (pl.src.start, pl.src.end.min(f.text.len())))
    }

    /// A drag to (x, y) after an aside press. True when there is an aside selection to extend.
    pub(crate) fn aside_drag(&mut self, x: f32, y: f32) -> bool {
        let Some(a) = self.ed.aside.clone() else { return false };
        let Some(bi) = self.placed.iter().position(|p| p.src.start == a.block) else { return false };
        if a.k >= self.placed[bi].block.foreign.len() {
            return false;
        }
        let p = self.foreign_offset(bi, a.k, x, y);
        let text = self.placed[bi].block.foreign[a.k].text.clone();
        let (anchor, focus) = match a.drag {
            AsideDrag::Char => (a.anchor, p),
            AsideDrag::Word(s, e) => {
                let (ws, we) = word_at(&text, p);
                if p < s { (e, ws) } else if p > e { (s, we) } else { (s, e) }
            }
            AsideDrag::Para(s, e) => {
                let (ps, pe) = self.foreign_para(bi, a.k, p);
                if p < s { (e, ps) } else { (s, pe.max(e)) }
            }
        };
        if let Some(a) = self.ed.aside.as_mut() {
            a.anchor = anchor;
            a.focus = focus;
        }
        true
    }

    /// The aside selection's foreign text and range, when it selects something.
    fn aside_now(&self) -> Option<(usize, usize, Range<usize>)> {
        let a = self.ed.aside.as_ref()?;
        let r = a.range();
        if r.is_empty() {
            return None;
        }
        let bi = self.placed.iter().position(|p| p.src.start == a.block)?;
        (a.k < self.placed[bi].block.foreign.len()).then_some((bi, a.k, r))
    }

    /// The selected Markdown of an aside selection, if there is one.
    pub fn aside_text(&self) -> Option<&str> {
        let (bi, k, r) = self.aside_now()?;
        let f = &self.placed[bi].block.foreign[k];
        f.text.get(r)
    }

    /// Whether the last press went into an embedded note's or an HTML block's text (an aside
    /// selection is being made, maybe still empty).
    pub fn aside_active(&self) -> bool {
        self.ed.aside.is_some()
    }

    /// Whether an aside selection selects something (the caret is hidden meanwhile).
    pub fn has_aside_selection(&self) -> bool {
        self.aside_now().is_some()
    }

    /// The aside selection's rectangles in document rows y0..y1.
    pub(crate) fn aside_rects(&mut self, y0: f32, y1: f32) -> Vec<(f32, f32, f32, f32)> {
        let Some((bi, k, r)) = self.aside_now() else { return Vec::new() };
        let (by, block) = (self.placed[bi].y, self.placed[bi].block.clone());
        if by > y1 || by + block.height < y0 {
            return Vec::new();
        }
        let cx = self.content_x;
        let mut out = Vec::new();
        for place in &block.foreign[k].places {
            let (s, e) = (r.start.max(place.src.start), r.end.min(place.src.end));
            if s >= e {
                continue;
            }
            let (d0, d1) = (src_to_disp_clamped(&place.runs, s), src_to_disp_clamped(&place.runs, e));
            let rects = self
                .with_layout(place, |l| {
                    let a = Cursor::from_byte_index(l, d0, Affinity::Downstream);
                    let b = Cursor::from_byte_index(l, d1, Affinity::Upstream);
                    Selection::new(a, b).geometry(l)
                })
                .unwrap_or_default();
            for (bb, _) in rects {
                out.push((cx + place.x + bb.x0 as f32, by + place.y + bb.y0 as f32, (bb.x1 - bb.x0) as f32, (bb.y1 - bb.y0) as f32));
            }
        }
        out
    }

    /// The first rectangle of an aside selection (where a menu for it goes).
    pub fn aside_rect(&mut self) -> Option<(f32, f32, f32, f32)> {
        self.aside_rects(f32::MIN, f32::MAX).into_iter().next()
    }
}

#[cfg(test)]
mod tests {
    use crate::layout::Engine;

    const NOTE: &str = "第一段的文字 hello world。\n\n第二段内容。\n";

    fn engine(editable: bool) -> Engine {
        let mut e = Engine::new(false, 15.0);
        e.embeds_on = true;
        e.editable = editable;
        e.set_text("前面的段落\n\n![[读书]]\n\n后面的段落\n".into());
        e.layout(600.0);
        let (id, _) = e.embeds.next_request().unwrap();
        e.embeds.set(id, Some(NOTE));
        e.layout(600.0);
        e
    }

    /// Document point of offset `p` in the first foreign text (the middle of its line).
    fn point(e: &mut Engine, p: usize) -> (f32, f32) {
        let bi = e.placed.iter().position(|b| !b.block.foreign.is_empty()).unwrap();
        let (by, block) = (e.placed[bi].y, e.placed[bi].block.clone());
        let f = &block.foreign[0];
        let place = f.places.iter().find(|pl| pl.src.start <= p && p <= pl.src.end).unwrap();
        let d = crate::layout::src_to_disp_clamped(&place.runs, p);
        let r = e
            .with_layout(place, |l| {
                let c = parley::Cursor::from_byte_index(l, d, parley::Affinity::Downstream);
                c.geometry(l, 1.0)
            })
            .unwrap();
        (e.content_x + place.x + r.x0 as f32 + 0.5, by + place.y + ((r.y0 + r.y1) / 2.0) as f32)
    }

    #[test]
    fn text_in_an_embedded_note_can_be_selected_and_copied() {
        for editable in [false, true] {
            let mut e = engine(editable);
            let before = e.source().to_string();
            // Drag over "hello world".
            let h = NOTE.find("hello").unwrap();
            let (x0, y0) = point(&mut e, h);
            let (x1, y1) = point(&mut e, h + "hello world".len());
            e.mouse_down(x0, y0, 1, false);
            e.mouse_drag(x1, y1);
            assert_eq!(e.selected_text(), "hello world", "editable {editable}");
            assert!(e.has_aside_selection());
            assert_eq!(e.source(), before, "nothing changed in the document");
            if editable {
                assert!(e.caret().is_none(), "the caret is hidden while text in the box is selected");
            }
            // Drawn like a selection.
            e.paint(0.0, 1e6);
            let sel = crate::theme::with_alpha(e.theme.accent, 0x40);
            assert!(e.paint_buf.cmds.iter().any(|c| c.kind == crate::paint::CMD_FILL_RECT && c.color == sel));
            // A double click: a word; a triple click: the paragraph.
            let (x, y) = point(&mut e, NOTE.find("第二段").unwrap() + 3);
            e.mouse_down(x, y, 2, false);
            assert!(!e.selected_text().is_empty() && "第二段内容".contains(e.selected_text()), "{:?}", e.selected_text());
            e.mouse_down(x, y, 3, false);
            assert_eq!(e.selected_text(), "第二段内容。");
            // A press in the document ends it.
            let (dx, dy) = (e.content_x + 5.0, 30.0);
            e.mouse_down(dx, dy, 1, false);
            assert!(!e.has_aside_selection() && e.selected_text().is_empty());
        }
    }

    #[test]
    fn typing_ends_it_and_html_blocks_work_too() {
        let mut e = engine(true);
        let h = NOTE.find("hello").unwrap();
        let (x, y) = point(&mut e, h + 1);
        e.mouse_down(x, y, 2, false);
        assert_eq!(e.selected_text(), "hello");
        e.insert_text("新", None);
        assert!(!e.has_aside_selection());
        // An HTML block shown from its Markdown.
        let mut e = Engine::new(false, 15.0);
        e.set_text("前\n\n<div>看 <b>这里的</b> 说明文字</div>\n\n后\n".into());
        e.layout(600.0);
        let bi = e.placed.iter().position(|b| !b.block.foreign.is_empty()).expect("kept");
        let md = e.placed[bi].block.foreign[0].text.to_string();
        let (x, y) = point(&mut e, md.find("说明").unwrap() + 3);
        e.mouse_down(x, y, 3, false);
        assert!(e.selected_text().contains("说明文字"), "{:?}", e.selected_text());
    }
}

