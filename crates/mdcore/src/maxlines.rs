//! A line limit (`md_set_max_lines`): a card or bubble shows the first `n` lines of its document,
//! the last one ending in "…" when more follows.
//!
//! The document is laid out in full first; then its lines are counted as they are drawn: every
//! line of a wrapped paragraph, a display formula, a table row, a rule each count one (things side
//! by side, like the cells of a row, are one line). The height stops after line `n`, and painting
//! draws nothing below it. When line `n` is text, its end makes room for "…" (glyphs that would
//! run into it are dropped); a line that is a formula, a table row or a picture gets no "…".
//! Laying out in full first means a display formula as wide as the column is never mistaken for
//! one that does not fit.

use crate::fonts::FontEntry;
use crate::layout::{Engine, TargetKind};
use crate::paint::{GlyphPos, Item};
use crate::parse::BlockKind;

/// Where the document is cut, worked out by each layout.
#[derive(Clone, Debug)]
pub struct Truncation {
    /// Nothing is drawn below this (document space).
    pub cut: f32,
    /// The "…" at the end of the last line, when that line is text.
    pub ellipsis: Option<Ellipsis>,
}

#[derive(Clone, Debug)]
pub struct Ellipsis {
    /// The last line's rows.
    pub top: f32,
    pub bottom: f32,
    /// Glyphs (and pictures, underlines…) of that line from here on are not drawn.
    pub from_x: f32,
    /// The "…" itself.
    pub item: Item,
}

#[derive(Clone, Copy, Debug)]
struct Band {
    top: f32,
    bottom: f32,
    text: bool,
    right: f32,
}

impl Engine {
    /// Counts the lines laid out and works out the cut (`None`: no limit, or everything fits).
    pub(crate) fn work_out_truncation(&mut self) -> Option<Truncation> {
        let max = self.max_lines as usize;
        if max == 0 {
            return None;
        }
        let cx = self.content_x;
        let mut bands: Vec<Band> = Vec::new();
        for i in 0..self.placed.len() {
            let (by, block) = (self.placed[i].y, self.placed[i].block.clone());
            if block.height <= 0.0 || matches!(self.doc.blocks.get(i).map(|b| &b.kind), Some(BlockKind::Blank { .. })) {
                continue;
            }
            for place in &block.places {
                let lines: Vec<(f32, f32)> = self
                    .with_layout(place, |l| l.lines().map(|ln| (ln.metrics().block_min_coord, ln.metrics().block_max_coord)).collect())
                    .unwrap_or_default();
                for (t, b) in lines {
                    bands.push(Band { top: by + place.y + t, bottom: by + place.y + b, text: true, right: cx + place.x + place.w });
                }
            }
            for t in &block.targets {
                if matches!(t.kind, TargetKind::Line | TargetKind::Cell) && t.h > 0.0 {
                    bands.push(Band { top: by + t.y, bottom: by + t.y + t.h, text: false, right: cx + t.x + t.w });
                }
            }
        }
        bands.sort_by(|a, b| a.top.total_cmp(&b.top));
        let mut lines: Vec<Band> = Vec::new();
        for b in bands {
            match lines.last_mut() {
                // Overlapping rows are one line (cells of a table row, a paragraph inside a cell).
                Some(l) if b.top < l.bottom - 0.5 => {
                    l.bottom = l.bottom.max(b.bottom);
                    l.text &= b.text;
                    l.right = l.right.max(b.right);
                }
                _ => lines.push(b),
            }
        }
        if lines.len() <= max {
            return None;
        }
        let last = lines[max - 1];
        let ellipsis = if last.text && !self.default_rtl { self.ellipsis_for(last) } else { None };
        Some(Truncation { cut: last.bottom, ellipsis })
    }

    /// The "…" after the text of line `band` (None when that line holds no text, a picture alone).
    fn ellipsis_for(&mut self, band: Band) -> Option<Ellipsis> {
        let cx = self.content_x;
        let inside = |y: f32| y >= band.top - 0.5 && y <= band.bottom + 0.5;
        // The line's glyphs (document space) with their ends, and its pictures.
        let mut glyphs: Vec<(f32, f32, u32, f32, u32, bool, f32)> = Vec::new(); // x, end, font, size, color, embolden, skew
        let mut baseline = None::<f32>;
        let mut pictures: Vec<(f32, f32)> = Vec::new();
        let start = self.placed.partition_point(|p| p.y + p.block.height < band.top);
        for p in &self.placed[start..] {
            if p.y > band.bottom {
                break;
            }
            for it in &p.block.items {
                match it {
                    Item::Glyphs { font, size, color, embolden, skew, glyphs: gs } => {
                        let in_line: Vec<&GlyphPos> = gs.iter().filter(|g| inside(g.y + p.y)).collect();
                        if in_line.is_empty() {
                            continue;
                        }
                        let ids: Vec<u16> = in_line.iter().map(|g| g.id).collect();
                        let adv = self.fonts.get(*font).map(|e| advances(e, *size, &ids)).unwrap_or_else(|| vec![0.0; ids.len()]);
                        for (g, a) in in_line.iter().zip(adv) {
                            glyphs.push((g.x + cx, g.x + cx + a, *font, *size, *color, *embolden, *skew));
                            baseline = Some(baseline.map_or(g.y + p.y, |b: f32| b.max(g.y + p.y)));
                        }
                    }
                    Item::Image { x, y, w, h, .. } if inside(y + p.y) && inside(y + h + p.y) => pictures.push((x + cx, x + w + cx)),
                    _ => {}
                }
            }
        }
        let baseline = baseline?;
        glyphs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let font_of = |g: &(f32, f32, u32, f32, u32, bool, f32)| (g.2, g.3, g.4, g.5, g.6);
        let style = font_of(glyphs.last()?);
        let (dots, dots_w) = self.dots(style.0, style.1)?;
        let end = glyphs.iter().map(|g| g.1).chain(pictures.iter().map(|p| p.1)).fold(f32::MIN, f32::max);
        let (from_x, at, style) = if end + dots_w <= band.right + 0.5 {
            (f32::MAX, end, style)
        } else {
            let limit = band.right - dots_w;
            let first_out = glyphs.iter().map(|g| (g.0, g.1)).chain(pictures.iter().copied()).filter(|g| g.1 > limit + 0.01).map(|g| g.0).fold(f32::MAX, f32::min);
            let kept = glyphs.iter().filter(|g| g.0 < first_out - 0.01);
            let at = kept.clone().map(|g| g.1).chain(pictures.iter().filter(|p| p.0 < first_out - 0.01).map(|p| p.1)).fold(f32::MIN, f32::max);
            let style = kept.last().map_or(style, font_of);
            (first_out - 0.01, if at == f32::MIN { first_out } else { at }, style)
        };
        let (dots, _) = if style.0 == glyphs.last().map_or(u32::MAX, |g| g.2) { (dots, dots_w) } else { self.dots(style.0, style.1)? };
        let mut x = at;
        let mut out = Vec::with_capacity(dots.len());
        for (id, w) in dots {
            out.push(GlyphPos { id, x, y: baseline });
            x += w;
        }
        let item = Item::Glyphs { font: style.0, size: style.1, color: style.2, embolden: style.3, skew: style.4, glyphs: out };
        Some(Ellipsis { top: band.top, bottom: band.bottom, from_x, item })
    }

    /// The glyphs of "…" in `font` (three full stops when it has no "…"), with their advances.
    fn dots(&self, font: u32, size: f32) -> Option<(Vec<(u16, f32)>, f32)> {
        let e = self.fonts.get(font)?;
        let ids = match crate::fonts::glyph_in(e.data.data(), e.index, 0x2026) {
            Some(g) => vec![g],
            None => vec![crate::fonts::glyph_in(e.data.data(), e.index, u32::from('.'))?; 3],
        };
        let adv = advances(e, size, &ids);
        let w = adv.iter().sum();
        Some((ids.into_iter().zip(adv).collect(), w))
    }

    /// `it` (block space, drawn at `dx`, `dy`) as drawn with the line limit: None when it is not
    /// drawn at all.
    pub(crate) fn truncated_item(&self, it: &Item, dx: f32, dy: f32) -> Option<Item> {
        let Some(t) = self.truncation.as_ref() else { return Some(it.clone()) };
        // Below the cut: not drawn (the clip would hide it anyway).
        let below = |y: f32| y + dy >= t.cut;
        let it = match it {
            Item::Glyphs { font, size, color, embolden, skew, glyphs } if glyphs.iter().any(|g| below(g.y)) => {
                let kept: Vec<GlyphPos> = glyphs.iter().filter(|g| !below(g.y)).copied().collect();
                if kept.is_empty() {
                    return None;
                }
                &Item::Glyphs { font: *font, size: *size, color: *color, embolden: *embolden, skew: *skew, glyphs: kept }
            }
            Item::Rect { y, .. } | Item::StrokeRect { y, .. } | Item::Image { y, .. } | Item::Custom { y, .. } | Item::Icon { y, .. } if below(*y) => return None,
            Item::Line { y0, y1, .. } if below(y0.min(*y1)) => return None,
            _ => it,
        };
        let Some(el) = t.ellipsis.as_ref() else { return Some(it.clone()) };
        let inside = |y: f32| y + dy >= el.top - 0.5 && y + dy <= el.bottom + 0.5;
        let cut = el.from_x - dx;
        match it {
            Item::Glyphs { font, size, color, embolden, skew, glyphs } => {
                if !glyphs.iter().any(|g| inside(g.y) && g.x >= cut) {
                    return Some(it.clone());
                }
                let kept: Vec<GlyphPos> = glyphs.iter().filter(|g| !(inside(g.y) && g.x >= cut)).copied().collect();
                (!kept.is_empty()).then(|| Item::Glyphs { font: *font, size: *size, color: *color, embolden: *embolden, skew: *skew, glyphs: kept })
            }
            Item::Image { x, y, h, .. } | Item::Icon { x, y, h, .. } if inside(*y) && inside(y + h) && *x >= cut => None,
            // Backgrounds and underlines of the line's text: up to the "…".
            Item::Rect { x, y, w, h, color, radius } if inside(*y) && inside(y + h) && x + w > cut => {
                (*x < cut).then(|| Item::Rect { x: *x, y: *y, w: cut - x, h: *h, color: *color, radius: *radius })
            }
            Item::Line { x0, y0, x1, y1, color, width } if inside(*y0) && inside(*y1) && x0.max(*x1) > cut => {
                (x0.min(*x1) < cut).then(|| Item::Line { x0: x0.min(cut), y0: *y0, x1: x1.min(cut), y1: *y1, color: *color, width: *width })
            }
            _ => Some(it.clone()),
        }
    }
}

/// Advances of glyphs `ids` of `entry` at `size` points (its variation settings applied).
fn advances(entry: &FontEntry, size: f32, ids: &[u16]) -> Vec<f32> {
    use skrifa::instance::{LocationRef, Size};
    use skrifa::{FontRef, GlyphId, MetadataProvider};
    let Ok(font) = FontRef::from_index(entry.data.data(), entry.index) else { return vec![0.0; ids.len()] };
    let coords: Vec<(skrifa::Tag, f32)> =
        entry.var_tags.iter().zip(&entry.var_values).map(|(t, v)| (skrifa::Tag::from_be_bytes(t.to_be_bytes()), *v)).collect();
    let location = font.axes().location(coords.iter().copied());
    let m = font.glyph_metrics(Size::new(size), LocationRef::from(&location));
    ids.iter().map(|&g| m.advance_width(GlyphId::new(g as u32)).unwrap_or(0.0)).collect()
}

#[cfg(test)]
mod tests {
    use crate::layout::Engine;
    use crate::paint::CMD_GLYPHS;

    fn engine(md: &str, max: u32, width: f32) -> (Engine, f32) {
        let mut e = Engine::new(false, 15.0);
        e.page = crate::layout::Page { top: 0.0, left: 0.0, bottom: 0.0, right: 0.0, max_width: 0.0 };
        e.set_text(md.into());
        let full = e.layout(width);
        e.max_lines = max;
        let cut = e.layout(width);
        (e, full - cut)
    }

    fn glyph_count(e: &mut Engine) -> usize {
        e.paint(0.0, 1e6);
        e.paint_buf.cmds.iter().filter(|c| c.kind == CMD_GLYPHS).map(|c| c.count as usize).sum()
    }

    #[test]
    fn short_documents_are_left_alone() {
        let (mut e, saved) = engine("one line\n\nanother", 3, 400.0);
        assert_eq!(saved, 0.0);
        assert!(e.truncation.is_none());
        let n = glyph_count(&mut e);
        e.max_lines = 0;
        e.layout(400.0);
        assert_eq!(glyph_count(&mut e), n);
    }

    #[test]
    fn wrapped_lines_are_cut_with_an_ellipsis() {
        let long = "word ".repeat(80);
        let (mut e, saved) = engine(&long, 2, 300.0);
        assert!(saved > 0.0);
        let t = e.truncation.clone().expect("cut");
        let el = t.ellipsis.expect("…");
        assert!(el.from_x < f32::MAX, "the second line is full: glyphs make room");
        // Nothing drawn below the cut but the clip itself.
        e.paint(0.0, 1e6);
        let glyph_ys: Vec<f32> = e.paint_buf.glyph_pos.chunks(2).map(|p| p[1]).collect();
        assert!(glyph_ys.iter().all(|y| *y <= t.cut), "{glyph_ys:?} vs {}", t.cut);
        // Two lines' worth of glyphs plus "…", far fewer than the whole text.
        e.max_lines = 0;
        e.layout(300.0);
        let all = glyph_count(&mut e);
        e.max_lines = 2;
        e.layout(300.0);
        assert!(glyph_count(&mut e) < all / 4);
    }

    #[test]
    fn a_short_last_line_gets_the_ellipsis_after_its_text() {
        let (e, _) = engine("first\n\nsecond\n\nthird", 2, 400.0);
        let el = e.truncation.clone().unwrap().ellipsis.unwrap();
        assert_eq!(el.from_x, f32::MAX, "nothing is dropped from \"second\"");
    }

    #[test]
    fn a_formula_as_the_last_line_gets_no_ellipsis() {
        let (e, _) = engine("text\n\n$$\nx^2+y^2\n$$\n\nmore text", 2, 400.0);
        let t = e.truncation.clone().expect("cut");
        assert!(t.ellipsis.is_none());
    }

    #[test]
    fn a_table_row_is_one_line() {
        let md = "| a | b |\n|---|---|\n| one two three four five six seven | x |\n| y | z |\n";
        let (e, _) = engine(md, 2, 200.0);
        let t = e.truncation.clone().expect("cut");
        assert!(t.ellipsis.is_none(), "a table row ends it");
        // Header + first row: the row's wrapped cell does not count as more lines.
        let (e3, saved) = engine(md, 3, 200.0);
        assert!(e3.truncation.is_none(), "three rows fit in three lines (saved {saved})");
    }
}
