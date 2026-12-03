//! `<details>` (HTML): shown folded, as browsers and Obsidian show it — only its `<summary>`,
//! with ▸ — unless the tag says `open`. A click on the ▸ / ▾ (in a reader, anywhere on the
//! summary line) opens or folds it.
//!
//! Written over several blocks (`<details><summary>…</summary>`, then Markdown, then a line with
//! `</details>`), folding hides the blocks in between the way a folded heading does (fold.rs: no
//! room, the caret skips them, the selection moving there — find, undo — opens it). Written as one
//! HTML block, what follows its summary is left out of the block. The state starts from the
//! source; clicks are kept by the block's position, not by the host: a note shows its details
//! folded each time it is opened, as a web page does.

use std::ops::Range;

use parley::Affinity;

use crate::layout::Engine;
use crate::parse::BlockKind;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Details {
    /// The `<details>` block's start (clicks are kept by it).
    pub start: usize,
    /// Its end (where the caret goes when the details fold over it).
    pub end: usize,
    pub open_attr: bool,
    /// The blocks it holds when written over several blocks (up to its `</details>` line).
    pub hidden: Option<Range<usize>>,
}

fn count(h: &str, pat: &str) -> usize {
    h.matches(pat).count()
}

/// `<details …>` at the start of an HTML block's text (lower-cased): whether it says `open`.
fn opener(html: &str) -> Option<bool> {
    let at = html.find("<details")?;
    if !matches!(html.as_bytes().get(at + 8), Some(b'>' | b' ' | b'\t' | b'\n' | b'\r' | b'/')) || !html.contains("<summary") {
        return None;
    }
    let end = html[at..].find('>').map_or(html.len(), |e| at + e);
    Some(html[at + 8..end].split(|c: char| c.is_whitespace() || c == '/').any(|a| a == "open" || a.starts_with("open=")))
}

/// A folded one-block `<details>`: its HTML without what follows the summary.
pub(crate) fn fold_html(html: &str) -> String {
    let low = html.to_ascii_lowercase();
    let Some(s) = low.find("</summary>").map(|i| i + "</summary>".len()) else { return html.to_string() };
    let e = low.rfind("</details>").filter(|&e| e >= s).unwrap_or(html.len());
    format!("{}{}", &html[..s], &html[e..])
}

impl Engine {
    /// The document's top-level `<details>` (with a `<summary>`), in order.
    pub(crate) fn details(&self) -> Vec<Details> {
        let blocks = &self.doc.blocks;
        let mut out = Vec::new();
        for (k, b) in blocks.iter().enumerate() {
            if !matches!(b.kind, BlockKind::Html { comment: false, .. }) {
                continue;
            }
            let html = self.text[b.range.clone()].to_ascii_lowercase();
            let Some(open_attr) = opener(&html) else { continue };
            let mut depth = count(&html, "<details") as isize - count(&html, "</details") as isize;
            let hidden = (depth > 0 && k + 1 < blocks.len()).then(|| {
                // Up to the block closing it (unclosed: the rest of the document).
                let mut last = blocks.len() - 1;
                for (j, c) in blocks.iter().enumerate().skip(k + 1) {
                    if matches!(c.kind, BlockKind::Html { comment: false, .. }) {
                        let h = self.text[c.range.clone()].to_ascii_lowercase();
                        depth += count(&h, "<details") as isize - count(&h, "</details") as isize;
                        if depth <= 0 {
                            last = j;
                            break;
                        }
                    }
                }
                blocks[k + 1].range.start..blocks[last].range.end
            });
            out.push(Details { start: b.range.start, end: b.range.end, open_attr, hidden });
        }
        out
    }

    /// Whether `d` is folded now: as the source says, unless clicked.
    pub(crate) fn details_folded(&self, d: &Details) -> bool {
        d.open_attr == self.details_toggled.contains(&d.start)
    }

    /// The `<details>` block starting at `start`: Some(folded), or None when there is none.
    pub(crate) fn details_state_at(&self, start: usize) -> Option<bool> {
        self.details_state.iter().find(|d| d.0 == start).map(|d| d.1)
    }

    /// Opens or folds the `<details>` starting at `start`; a caret it folds over goes to its summary.
    pub fn toggle_details(&mut self, start: usize) -> bool {
        let Some(d) = self.details().into_iter().find(|d| d.start == start) else { return false };
        if !self.details_toggled.contains(&start) {
            self.details_toggled.push(start);
        } else {
            self.details_toggled.retain(|s| *s != start);
        }
        self.fold_revision += 1;
        self.apply_folds();
        if self.details_folded(&d) && d.hidden.as_ref().is_some_and(|h| h.start <= self.ed.focus && self.ed.focus <= h.end) {
            let p = self.snap(d.end, -1);
            self.ed.anchor = p;
            self.ed.focus = p;
            self.ed.affinity = Affinity::Downstream;
        }
        self.relayout();
        true
    }

    /// Opens the folded `<details>` hiding `lo` or `hi` (the selection moved there). True when one opened.
    pub(crate) fn open_details_holding(&mut self, lo: usize, hi: usize) -> bool {
        let inside = |p: usize, h: &Range<usize>| h.start <= p && p <= h.end;
        let mut opened = false;
        for d in self.details() {
            if self.details_folded(&d) && d.hidden.as_ref().is_some_and(|h| inside(lo, h) || inside(hi, h)) {
                if d.open_attr {
                    self.details_toggled.retain(|s| *s != d.start);
                } else {
                    self.details_toggled.push(d.start);
                }
                opened = true;
            }
        }
        opened
    }

    /// The ▸ / ▾ of a `<details>` under document point (x, y): its start.
    pub(crate) fn details_at(&self, x: f32, y: f32) -> Option<usize> {
        let i = self.placed.partition_point(|b| b.y + b.block.height < y);
        let p = self.placed.get(i)?;
        let (bx, by) = (x - self.content_x, y - p.y);
        p.block
            .targets
            .iter()
            .find(|t| t.kind == crate::layout::TargetKind::Details && bx >= t.x && bx <= t.x + t.w && by >= t.y && by <= t.y + t.h)
            .map(|t| p.src.start + t.src.start)
    }

    /// Keeps the clicked `<details>` with their blocks when the text changes at `at`.
    pub(crate) fn shift_details(&mut self, at: usize, removed: usize, inserted: &str) {
        self.details_toggled.retain_mut(|s| {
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
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = "前\n\n<details>\n<summary>答案</summary>\n\n隐藏的内容\n\n- 列表\n\n</details>\n\n后\n";

    fn engine(src: &str, editable: bool) -> Engine {
        let mut e = Engine::new(false, 15.0);
        e.editable = editable;
        e.set_text(src.into());
        e.layout(600.0);
        e
    }

    fn shown(e: &mut Engine, word: &str) -> bool {
        let p = e.source().find(word).unwrap();
        !e.range_rects(p, p + word.len(), 0.0, 1e6).is_empty()
    }

    fn click_marker(e: &mut Engine) {
        let i = e.placed.iter().position(|p| p.block.targets.iter().any(|t| t.kind == crate::layout::TargetKind::Details)).expect("a toggle");
        let p = &e.placed[i];
        let t = p.block.targets.iter().find(|t| t.kind == crate::layout::TargetKind::Details).unwrap();
        let (x, y) = (e.content_x + t.x + 4.0, p.y + t.y + t.h / 2.0);
        e.mouse_down(x, y, 1, false);
        e.layout(600.0);
    }

    #[test]
    fn details_start_folded_and_a_click_opens_them() {
        for editable in [false, true] {
            let mut e = engine(DOC, editable);
            let folded_h = e.doc_height();
            assert!(!shown(&mut e, "隐藏的内容") && shown(&mut e, "后"), "folded (editable {editable})");
            click_marker(&mut e);
            assert!(shown(&mut e, "隐藏的内容") && shown(&mut e, "列表"), "opened (editable {editable})");
            assert!(e.doc_height() > folded_h + 20.0);
            click_marker(&mut e);
            assert!(!shown(&mut e, "隐藏的内容"), "folded again");
        }
        // Folded, it is followed by the ordinary gap (its hidden `</details>` took none).
        let e = engine(&format!("{DOC}\n<details>\n<summary>第二个</summary>\n\n内容\n\n</details>\n"), false);
        let openers: Vec<(f32, f32)> = e.placed.iter().filter(|p| p.block.targets.iter().any(|t| t.kind == crate::layout::TargetKind::Details)).map(|p| (p.y, p.block.height)).collect();
        let after = e.placed.iter().find(|p| e.source()[p.src.clone()].starts_with("后")).map(|p| p.y).unwrap();
        assert!(after - (openers[0].0 + openers[0].1) >= e.theme.base_size * 0.8, "gap after a folded details: {openers:?} / {after}");
        // `open`: open to begin with.
        let mut e = engine(&DOC.replace("<details>", "<details open>"), false);
        assert!(shown(&mut e, "隐藏的内容"));
    }

    #[test]
    fn a_one_block_details_shows_only_its_summary() {
        let src = "前\n\n<details><summary>提示</summary>里面的字</details>\n\n后\n";
        let mut e = engine(src, false);
        let h = e.doc_height();
        click_marker(&mut e);
        assert!(e.doc_height() > h + 10.0, "the content shows when opened: {h} → {}", e.doc_height());
        assert_eq!(fold_html("<details><summary>提示</summary>里面的字</details>"), "<details><summary>提示</summary></details>");
    }

    #[test]
    fn the_selection_moving_inside_opens_them() {
        let mut e = engine(DOC, true);
        assert_eq!(e.find("隐藏的内容", true), 1);
        e.layout(600.0);
        assert!(shown(&mut e, "隐藏的内容"), "find opens it");
        // Typing before it keeps the click with its block.
        e.set_selection(0, 0);
        e.insert_text("新", None);
        e.layout(600.0);
        assert!(shown(&mut e, "隐藏的内容"));
    }
}
