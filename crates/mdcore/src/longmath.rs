//! Long formulas the host edits (`Engine::collapse_long_math`): while editing, a formula whose
//! TeX is longer than `long_math_len` characters stays drawn even with the caret at it, instead
//! of opening into its source (which in a table cell wraps over many lines and pushes the table
//! apart). The caret steps over it as one piece; arriving at it with ← / → selects it, as does
//! Backspace after it or Delete before it (the next press deletes it). A click on it, or Return
//! while it is selected, is the host's: it edits the TeX in a popover and writes it back with
//! `Engine::replace_math`. A find going into it shows its source until the selection moves.

use std::ops::Range;

use parley::Affinity;

use crate::layout::Engine;
use crate::parse::{Block, BlockKind, Inline, InlineKind, visit_inlines};

/// Formulas with more characters of TeX than this collapse when nothing else is said.
pub const DEFAULT_LEN: u32 = 40;

/// A collapsed formula.
#[derive(Clone, Debug, PartialEq)]
pub struct MathHit {
    /// The whole formula: `$…$`, or the `$$ … $$` block's lines.
    pub range: Range<usize>,
    /// The TeX between the delimiters, as written (in a quote or list, continuation lines keep
    /// their `> ` / indent: write back with `replace_math`, which puts them back).
    pub tex_range: Range<usize>,
    /// The TeX itself (a block's lines without their container prefixes, trimmed).
    pub tex: String,
    /// A `$$ … $$` block (display style).
    pub block: bool,
}

/// A long inline formula in `nodes` with `p` in it (inclusive ends).
fn inline_at(src: &str, nodes: &[Inline], p: usize, long: &impl Fn(&str) -> bool) -> Option<MathHit> {
    for n in nodes {
        if p < n.range.start || p > n.range.end {
            continue;
        }
        match &n.kind {
            InlineKind::Math { inner } if long(&src[inner.clone()]) => {
                return Some(MathHit { range: n.range.clone(), tex_range: inner.clone(), tex: src[inner.clone()].to_string(), block: false });
            }
            InlineKind::Delim { children, .. } | InlineKind::Link { children, .. } | InlineKind::Spoiler { children, .. } | InlineKind::Html { children, .. } => {
                if let Some(h) = inline_at(src, children, p, long) {
                    return Some(h);
                }
            }
            _ => {}
        }
    }
    None
}

/// The TeX between a block formula's `$$` delimiters (whitespace next to them left out).
/// Lines after the first start after their container prefix (`> `), so a range over several
/// lines does not begin or end in one.
fn block_tex_range(src: &str, lines: &[Range<usize>]) -> Range<usize> {
    let (Some(first), Some(last)) = (lines.first(), lines.last()) else { return 0..0 };
    let mut open = first.start + src[first.clone()].find("$$").map_or(0, |i| i + 2);
    let mut close = src[last.clone()].rfind("$$").map(|i| last.start + i).filter(|&c| c >= open).unwrap_or(last.end);
    // `$$` alone on its line: the TeX starts on the next one / ends on the one before.
    if lines.len() > 1 && src[open..first.end].trim().is_empty() {
        open = lines[1].start;
    }
    if lines.len() > 1 && src[last.start..close].trim().is_empty() {
        close = lines[lines.len() - 2].end.max(open);
    }
    let s = &src[open..close];
    let a = open + (s.len() - s.trim_start().len());
    let b = (open + s.trim_end().len()).max(a);
    a..b
}

/// A long block formula in `blocks` with `p` in it (inclusive ends).
fn block_at(src: &str, blocks: &[Block], p: usize, long: &impl Fn(&str) -> bool) -> Option<MathHit> {
    for b in blocks {
        if p < b.range.start || p > b.range.end {
            continue;
        }
        let found = match &b.kind {
            BlockKind::Math { lines, tex } if long(tex) => {
                Some(MathHit { range: b.range.clone(), tex_range: block_tex_range(src, lines), tex: tex.clone(), block: true })
            }
            BlockKind::Quote { children } | BlockKind::Callout { children, .. } | BlockKind::Footnote { children, .. } => block_at(src, children, p, long),
            BlockKind::List { items, .. } => items.iter().find_map(|it| block_at(src, &it.children, p, long)),
            _ => None,
        };
        if found.is_some() {
            return found;
        }
    }
    None
}

impl Engine {
    /// While editing, long formulas stay drawn with the caret at them (see the module). `len`:
    /// more characters of TeX than this make a formula long (0 = every formula).
    pub fn set_collapse_long_math(&mut self, on: bool, len: u32) {
        if (self.collapse_long_math, self.long_math_len) != (on, len) {
            self.collapse_long_math = on;
            self.long_math_len = len;
            let (a, f) = (self.ed.anchor, self.ed.focus);
            self.ed.anchor = self.snap(a, 0);
            self.ed.focus = self.snap(f, 0);
            self.relayout();
        }
    }

    /// Whether long formulas collapse now (editing, markers shown, not source mode).
    pub(crate) fn collapsing_math(&self) -> bool {
        self.collapse_long_math && self.editable && self.reveal_markers && !self.source_view()
    }

    fn is_long(&self, tex: &str) -> bool {
        tex.trim().chars().count() > self.long_math_len as usize
    }

    /// Whether the formula `range` with TeX `tex` is drawn collapsed now.
    pub(crate) fn math_collapsed(&self, tex: &str, range: &Range<usize>) -> bool {
        self.collapsing_math() && self.is_long(tex) && self.ed.expanded.as_ref() != Some(range)
    }

    /// The collapsed formula containing source offset `p` (inclusive ends).
    pub(crate) fn collapsed_math_at(&self, p: usize) -> Option<MathHit> {
        if !self.collapsing_math() {
            return None;
        }
        let blocks = &self.doc.blocks;
        let i = blocks.partition_point(|b| b.range.end < p);
        let b = blocks.get(i).filter(|b| b.range.start <= p)?;
        let long = |t: &str| self.is_long(t);
        let mut found = block_at(&self.text, std::slice::from_ref(b), p, &long);
        if found.is_none() {
            visit_inlines(std::slice::from_ref(b), &mut |nodes| {
                if found.is_none() {
                    found = inline_at(&self.text, nodes, p, &long);
                }
            });
        }
        // The one a find opened shows as text.
        found.filter(|m| self.ed.expanded.as_ref() != Some(&m.range))
    }

    /// The collapsed formula drawn under document point (x, y), and its rectangle there.
    pub fn math_at(&mut self, x: f32, y: f32) -> Option<(MathHit, (f32, f32, f32, f32))> {
        let (p, _, _) = self.hit(x, y);
        let m = self.collapsed_math_at(p)?;
        let rect = self.range_rects(m.range.start, m.range.end, y - 1.0, y + 1.0).into_iter().find(|q| x >= q.0 - 1.0 && x <= q.0 + q.2 + 1.0 && y >= q.1 && y <= q.1 + q.3)?;
        Some((m, rect))
    }

    /// The collapsed formula the selection covers exactly (arrived at with ← / →, or selected by
    /// Backspace), and the rectangle around it.
    pub fn selected_math(&mut self) -> Option<(MathHit, (f32, f32, f32, f32))> {
        let m = self.math_selected()?;
        let (lo, hi) = (m.range.start, m.range.end);
        let rects = self.range_rects(lo, hi, f32::MIN, f32::MAX);
        let (x0, y0) = rects.iter().fold((f32::MAX, f32::MAX), |(x, y), r| (x.min(r.0), y.min(r.1)));
        let (x1, y1) = rects.iter().fold((f32::MIN, f32::MIN), |(x, y), r| (x.max(r.0 + r.2), y.max(r.1 + r.3)));
        let rect = if rects.is_empty() { (0.0, 0.0, 0.0, 0.0) } else { (x0, y0, x1 - x0, y1 - y0) };
        Some((m, rect))
    }

    /// The collapsed formula the selection covers exactly.
    pub(crate) fn math_selected(&self) -> Option<MathHit> {
        let (lo, hi) = self.ed.range();
        self.collapsed_math_at(lo).filter(|m| lo < hi && m.range == (lo..hi))
    }

    /// ← / → arriving at a collapsed formula (`forward`: the caret is before it) selects it.
    /// True when it did.
    pub(crate) fn select_math_beside(&mut self, p: usize, forward: bool) -> bool {
        let Some(m) = self.collapsed_math_at(p).filter(|m| if forward { m.range.start == p } else { m.range.end == p }) else { return false };
        let (a, f) = if forward { (m.range.start, m.range.end) } else { (m.range.end, m.range.start) };
        self.ed.anchor = a;
        self.ed.focus = f;
        self.ed.affinity = if forward { Affinity::Upstream } else { Affinity::Downstream };
        self.relayout();
        true
    }

    /// Replaces the TeX of the formula containing source offset `at` (any formula, collapsed or
    /// not) with `tex`, as one undo step; the caret goes after the formula. A block's lines get
    /// their container prefixes (`> `, list indent) back; a one-line block stays one line while the
    /// TeX is; an inline formula's line breaks become spaces. False when there is no formula there.
    pub fn replace_math(&mut self, at: usize, tex: &str) -> bool {
        if !self.editable {
            return false;
        }
        let tex = tex.replace("\r\n", "\n").replace('\r', "\n");
        let tex = tex.trim();
        let any = |_: &str| true;
        let blocks = &self.doc.blocks;
        let i = blocks.partition_point(|b| b.range.end < at);
        let Some(b) = blocks.get(i).filter(|b| b.range.start <= at) else { return false };
        let mut found = block_at(&self.text, std::slice::from_ref(b), at, &any);
        if found.is_none() {
            visit_inlines(std::slice::from_ref(b), &mut |nodes| {
                if found.is_none() {
                    found = inline_at(&self.text, nodes, at, &any);
                }
            });
        }
        let Some(m) = found else { return false };
        let (range, text) = if !m.block {
            (m.tex_range.clone(), tex.split('\n').map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" "))
        } else {
            let line_start = |p: usize| self.text[..p].rfind('\n').map_or(0, |i| i + 1);
            let first = line_start(m.range.start);
            // What stands before the `$$` on its line: the container prefix.
            let prefix: String = self.text[first..m.range.start].to_string();
            let one_line = !self.text[m.range.clone()].contains('\n');
            if one_line && !tex.contains('\n') {
                (m.tex_range.clone(), tex.to_string())
            } else {
                // `$$` + new lines + `$$`, from after the opening to before the closing delimiter.
                let open = m.range.start + self.text[m.range.clone()].find("$$").map_or(0, |i| i + 2);
                let last = line_start(m.range.end);
                let close = self.text[last..m.range.end].rfind("$$").map(|i| last + i).filter(|&c| c >= open).unwrap_or(m.range.end);
                // The closing `$$` goes on a line of its own (with the prefix) in any case.
                let body = tex.split('\n').map(|l| format!("{prefix}{l}")).collect::<Vec<_>>().join("\n");
                (open..close, format!("\n{body}\n{prefix}"))
            }
        };
        // After the formula.
        let caret = m.range.end - range.len() + text.len();
        self.replace(range, &text, caret, false);
        let caret = self.snap(caret.min(self.text.len()), 1);
        self.ed.anchor = caret;
        self.ed.focus = caret;
        self.relayout();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::TargetKind;

    fn engine(src: &str, collapse: bool) -> Engine {
        let mut e = Engine::new(false, 15.0);
        e.editable = true;
        e.set_text(src.into());
        e.set_collapse_long_math(collapse, DEFAULT_LEN);
        e.layout(640.0);
        e
    }

    /// The table's height and its cells' rectangles.
    fn table_shape(e: &Engine, at: usize) -> (f32, Vec<(f32, f32, f32, f32)>) {
        let p = &e.placed[e.block_index(at).unwrap()];
        let cells = p.block.targets.iter().filter(|t| t.kind == TargetKind::Cell).map(|t| (t.x, t.y, t.w, t.h)).collect();
        (p.block.height, cells)
    }

    const TABLE: &str = "开头\n\n| 式子 | 说明 |\n|---|---|\n| $1+x+\\dfrac{x^2}{2!}+\\cdots=\\sum\\limits_{n=0}^{\\infty}\\dfrac{x^n}{n!}$ | 指数函数 |\n| $y$ | 短 |\n";

    #[test]
    fn a_long_formula_in_a_table_cell_keeps_the_table_as_it_is() {
        let end = TABLE.find("$ | 指数").unwrap() + 1;
        let start = TABLE.find("$1+x").unwrap();
        for at in [end, start] {
            let mut e = engine(TABLE, true);
            let before = table_shape(&e, end);
            e.set_selection(at, at);
            e.layout(640.0);
            assert_eq!(table_shape(&e, end), before, "the caret at {at} changes nothing in the table");
            // Typing after it neither.
            if at == end {
                e.insert_text("。", None);
                e.layout(640.0);
                assert_eq!(table_shape(&e, end).0, before.0, "same height after typing");
            }
        }
        // Off, the source opens and the table changes (what this is for).
        let mut e = engine(TABLE, false);
        let before = table_shape(&e, end);
        e.set_selection(end, end);
        e.layout(640.0);
        assert_ne!(table_shape(&e, end), before);
        // A short formula still opens.
        let mut e = engine(TABLE, true);
        let y = TABLE.find("$y$").unwrap() + 1;
        e.set_selection(y, y);
        assert_eq!(e.ed.focus, y, "the caret goes into a short formula");
    }

    #[test]
    fn click_select_and_write_back() {
        let mut e = engine(TABLE, true);
        let start = TABLE.find("$1+x").unwrap();
        let end = TABLE.find("$ | 指数").unwrap() + 1;
        // A click on the drawn formula finds it, with its TeX and rectangle.
        let r = e.range_rects(start, end, 0.0, 1e6);
        assert_eq!(r.len(), 1, "one piece: {r:?}");
        let (m, rect) = e.math_at(r[0].0 + r[0].2 / 2.0, r[0].1 + r[0].3 / 2.0).expect("the formula");
        assert_eq!((m.range.clone(), m.block), (start..end, false));
        assert_eq!(m.tex, &TABLE[start + 1..end - 1]);
        assert!(rect.2 > 100.0, "{rect:?}");
        // Selected (arrived at with →), it is the selected formula.
        e.set_selection(start, start);
        e.command(crate::edit::cmd::RIGHT);
        assert_eq!(e.selected_math().map(|s| s.0.range), Some(start..end));
        // Writing the TeX back: one undo step, the caret after the formula.
        assert!(e.replace_math(start, "e^x"));
        let s = e.source().to_string();
        assert!(s.contains("| $e^x$ | 指数函数 |"), "{s}");
        assert_eq!(e.ed.focus, s.find("$ | 指数").unwrap() + 1);
        assert!(e.undo());
        assert_eq!(e.source(), TABLE);
    }

    #[test]
    fn block_formulas_collapse_and_write_back_with_prefixes() {
        let long = "\\sum_{n=0}^{\\infty} \\frac{x^n}{n!} = e^x \\quad (x \\in \\mathbb{R})";
        let src = format!("前\n\n> $$\n> {long}\n> $$\n\n后\n");
        let mut e = engine(&src, true);
        let open = src.find("$$").unwrap();
        let m = e.collapsed_math_at(open).expect("collapsed");
        assert!(m.block);
        assert_eq!(m.tex, long);
        assert_eq!(&src[m.tex_range.clone()], long);
        // The caret never rests inside it.
        let inside = src.find("\\frac").unwrap();
        e.set_selection(inside, inside);
        assert!(e.ed.focus == m.range.start || e.ed.focus == m.range.end, "{}", e.ed.focus);
        // Two lines written back keep the quote.
        assert!(e.replace_math(open, "a+b\n=c"));
        assert_eq!(e.source(), "前\n\n> $$\n> a+b\n> =c\n> $$\n\n后\n");
        // One line stays one line.
        let src = format!("$$ {long} $$\n");
        let mut e = engine(&src, true);
        assert!(e.replace_math(0, "a+b"));
        assert_eq!(e.source(), "$$ a+b $$\n");
        // A formula wider than the column scrolls sideways (no overlap with the column's edge).
        let wide = format!("$$\n{}\n$$\n", "x_1+".repeat(80) + "x");
        let e = engine(&wide, true);
        assert_eq!(e.placed[0].block.scrolls.len(), 1, "scrolls");
    }

    #[test]
    fn a_find_shows_the_source_until_the_selection_moves() {
        let mut e = engine(TABLE, true);
        let n = TABLE.find("dfrac{x^2}").unwrap();
        e.select_revealing(n, n + 5);
        assert_eq!(e.ed.range(), (n, n + 5), "selected inside the formula");
        e.layout(640.0);
        let r = e.range_rects(n, n + 5, 0.0, 1e6);
        assert!(r.len() == 1 && r[0].2 > 20.0, "the source is drawn: {r:?}");
        e.command(crate::edit::cmd::RIGHT);
        let m = e.collapsed_math_at(n).expect("collapsed again");
        let c = e.ed.focus;
        assert!(c <= m.range.start || c >= m.range.end, "caret {c} left {:?}", m.range);
    }
}
