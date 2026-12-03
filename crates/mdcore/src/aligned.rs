//! Centred and right-aligned HTML (`<p align="center">`, `<div align="center">`, `<center>`, `style=
//! "text-align: center"`: a README's logo and title). An HTML block whose elements all ask for one
//! alignment is laid out that way (layout.rs, `html_block`); an element opened in one HTML block and
//! closed in a later one (`<div align="center">`, Markdown, `</div>`) aligns the blocks in between.

use std::ops::Range;

use crate::layout::Engine;
use crate::parse::{Align, BlockKind};

impl Engine {
    /// The top-level blocks an open aligned element holds: their source and alignment.
    pub(crate) fn aligned_spans(&self) -> Vec<(Range<usize>, Align)> {
        let blocks = &self.doc.blocks;
        let mut out = Vec::new();
        let mut k = 0;
        while k < blocks.len() {
            let b = &blocks[k];
            k += 1;
            if !matches!(b.kind, BlockKind::Html { comment: false, .. }) {
                continue;
            }
            let (align, Some(name)) = crate::html_in::html_block_align(&self.text[b.range.clone()]) else { continue };
            let (open, close) = (format!("<{name}"), format!("</{name}"));
            let mut depth = 0isize;
            let low = self.text[b.range.clone()].to_ascii_lowercase();
            depth += low.matches(&open).count() as isize - low.matches(&close).count() as isize;
            // Up to the block closing it (unclosed: the rest of the document).
            let mut last = blocks.len() - 1;
            for (j, c) in blocks.iter().enumerate().skip(k) {
                if matches!(c.kind, BlockKind::Html { comment: false, .. }) {
                    let h = self.text[c.range.clone()].to_ascii_lowercase();
                    depth += h.matches(&open).count() as isize - h.matches(&close).count() as isize;
                    if depth <= 0 {
                        last = j;
                        break;
                    }
                }
            }
            if k <= last {
                out.push((blocks[k].range.start..blocks[last].range.end, align));
            }
            k = last + 1;
        }
        out
    }

    /// The alignment the open aligned element holding top-level block `r` asks for.
    pub(crate) fn span_align(&self, r: &Range<usize>) -> Align {
        self.aligned.iter().find(|(s, _)| s.start <= r.start && r.end <= s.end).map_or(Align::None, |s| s.1)
    }
}

#[cfg(test)]
mod tests {
    use crate::layout::Engine;

    /// The leftmost glyph drawn for the block holding `word` (HTML is not laid out from its source).
    fn left_of(e: &mut Engine, word: &str) -> f32 {
        let p = e.source().find(word).unwrap();
        let b = e.placed.iter().find(|b| b.src.start <= p && p < b.src.end).unwrap();
        let (y0, y1) = (b.y, b.y + b.block.height);
        e.paint(0.0, 1e6);
        let pb = &e.paint_buf;
        pb.cmds
            .iter()
            .filter(|c| c.kind == crate::paint::CMD_GLYPHS)
            .flat_map(|c| (c.start..c.start + c.count).map(|k| (pb.glyph_pos[2 * k as usize], pb.glyph_pos[2 * k as usize + 1])))
            .filter(|&(_, y)| y >= y0 && y <= y1)
            .map(|(x, _)| x)
            .fold(f32::MAX, f32::min)
    }

    fn engine(src: &str) -> Engine {
        let mut e = Engine::new(false, 15.0);
        e.set_text(src.into());
        e.layout(600.0);
        e
    }

    #[test]
    fn centred_html_is_centred() {
        // One block: every element centred.
        let mut e = engine("左边\n\n<p align=\"center\">居中的标题</p>\n<p style=\"text-align: center\">副标题</p>\n\n<p>普通</p>\n");
        let left = left_of(&mut e, "左边");
        assert!(left_of(&mut e, "居中的标题") > left + 100.0);
        assert!(left_of(&mut e, "副标题") > left + 100.0);
        assert!((left_of(&mut e, "普通") - left).abs() < 1.0);
        // Opened in one block, closed in a later one: the Markdown in between.
        let mut e = engine("左边\n\n<div align=\"center\">\n\n# 项目名\n\n一句介绍\n\n</div>\n\n后面\n");
        let left = left_of(&mut e, "左边");
        assert!(left_of(&mut e, "项目名") > left + 100.0, "heading centred");
        assert!(left_of(&mut e, "一句介绍") > left + 100.0, "paragraph centred");
        assert!((left_of(&mut e, "后面") - left).abs() < 1.0, "after </div>: back to the left");
        // Mixed alignments: none.
        let mut e = engine("左边\n\n<p align=\"center\">甲</p><p>乙乙乙</p>\n");
        let left = left_of(&mut e, "左边");
        assert!((left_of(&mut e, "乙乙乙") - left).abs() < 1.0);
    }
}
