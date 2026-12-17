//! Foldable callouts (Obsidian): `> [!note]- title` starts folded, `> [!note]+ title` open; a
//! callout without `+` / `-` cannot fold. A ▸ / ▾ after the title folds and opens it (in a reader,
//! anywhere on the title line). Folded, only the title line shows: its content is folded away as a
//! folded heading's section (no room, the caret skips it, the selection moving there — find, undo —
//! opens it).
//!
//! Like `<details>` (details.rs), only the view changes, never the text: clicks are kept by the
//! callout's position, and a note shows its callouts as the `+` / `-` say each time it is opened.
//! Fold All / Unfold All (`Engine::fold_all`) fold and open them with the headings.
//!
//! `> [!hide]-` / `> [!hide]+` while hidden content is on (hide.rs) follow the hide rules (the eye,
//! hidden to begin with); the `+` / `-` count only while it is off.

use std::hash::{Hash, Hasher};
use std::ops::Range;

use parley::Affinity;

use crate::fasthash::FastHasher;
use crate::layout::{Engine, TargetKind};
use crate::parse::{Block, BlockKind};

/// A callout written with `+` or `-`, with content.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FoldCallout {
    /// The callout's start (clicks are kept by it).
    pub start: usize,
    /// Written with `-`: folded to begin with.
    pub folded_default: bool,
    /// Its content (what folding hides).
    pub body: Range<usize>,
}

impl Engine {
    /// The document's foldable callouts, in order (nested ones after their parent).
    pub(crate) fn fold_callouts(&self) -> Vec<FoldCallout> {
        fn walk(e: &Engine, blocks: &[Block], out: &mut Vec<FoldCallout>) {
            for b in blocks {
                match &b.kind {
                    BlockKind::Callout { kind, header, children, .. } => {
                        let sign = e.text.as_bytes().get(header.end.wrapping_sub(1)).copied();
                        let hide = e.hide_on && crate::hide::is_hide(kind);
                        let mut content = children.iter().filter(|c| !matches!(c.kind, BlockKind::Blank { .. }));
                        let (first, last) = (content.next(), content.next_back());
                        if let (Some(f), Some(b'+' | b'-'), false) = (first, sign, hide) {
                            out.push(FoldCallout { start: b.range.start, folded_default: sign == Some(b'-'), body: f.range.start..last.unwrap_or(f).range.end });
                        }
                        walk(e, children, out);
                    }
                    BlockKind::Quote { children } | BlockKind::Footnote { children, .. } => walk(e, children, out),
                    BlockKind::List { items, .. } => items.iter().for_each(|it| walk(e, &it.children, out)),
                    _ => {}
                }
            }
        }
        let mut out = Vec::new();
        if !self.joplin && !self.source_view() {
            walk(self, &self.doc.blocks, &mut out);
        }
        out
    }

    /// Whether `c` is folded now: as its `+` / `-` says, unless clicked.
    pub(crate) fn callout_folded(&self, c: &FoldCallout) -> bool {
        c.folded_default != self.callout_toggled.contains(&c.start)
    }

    /// The foldable callout starting at `start`: Some(folded), or None when it cannot fold.
    pub(crate) fn callout_state_at(&self, start: usize) -> Option<bool> {
        let s = &self.callout_state;
        let i = s.partition_point(|c| c.0 < start);
        s.get(i).filter(|c| c.0 == start).map(|c| c.1)
    }

    /// After a reparse or a click: every foldable callout's state; returns what the folded ones hide.
    pub(crate) fn callout_folds(&mut self) -> Vec<Range<usize>> {
        let all = self.fold_callouts();
        self.callout_toggled.retain(|s| all.iter().any(|c| c.start == *s));
        self.callout_state = all.iter().map(|c| (c.start, self.callout_folded(c))).collect();
        self.callout_state.sort_by_key(|c| c.0);
        all.into_iter().filter(|c| self.callout_folded(c)).map(|c| c.body).collect()
    }

    /// Folds or opens the callout starting at `start`; a caret it folds over goes to its title line.
    pub fn toggle_callout(&mut self, start: usize) -> bool {
        if self.callout_state_at(start).is_none() {
            return false;
        }
        if let Some(i) = self.callout_toggled.iter().position(|s| *s == start) {
            self.callout_toggled.remove(i);
        } else {
            self.callout_toggled.push(start);
        }
        self.fold_revision += 1;
        self.apply_folds();
        self.caret_out_of_callouts();
        self.relayout();
        true
    }

    /// Folds (true) or opens every foldable callout (Fold All / Unfold All). True when one changed.
    pub(crate) fn fold_all_callouts(&mut self, fold: bool) -> bool {
        let mut want: Vec<usize> = self.fold_callouts().into_iter().filter(|c| c.folded_default != fold).map(|c| c.start).collect();
        want.sort_unstable();
        let mut have = self.callout_toggled.clone();
        have.sort_unstable();
        if want == have {
            return false;
        }
        self.callout_toggled = want;
        true
    }

    /// Whether any callout is folded now.
    pub(crate) fn any_callout_folded(&self) -> bool {
        self.callout_state.iter().any(|c| c.1)
    }

    /// A caret in content just folded away goes to the end of its callout's title line.
    pub(crate) fn caret_out_of_callouts(&mut self) {
        let f = self.ed.focus;
        let outer = self.fold_callouts().into_iter().filter(|c| self.callout_folded(c) && c.body.start <= f && f <= c.body.end).min_by_key(|c| c.start);
        if let Some(c) = outer {
            let p = self.snap(c.body.start.saturating_sub(1), -1);
            self.ed.anchor = p;
            self.ed.focus = p;
            self.ed.affinity = Affinity::Downstream;
        }
    }

    /// Opens the folded callouts holding `lo` or `hi` (the selection moved there). True when one opened.
    pub(crate) fn open_callouts_holding(&mut self, lo: usize, hi: usize) -> bool {
        let inside = |p: usize, h: &Range<usize>| h.start <= p && p <= h.end;
        let mut opened = false;
        for c in self.fold_callouts() {
            if self.callout_folded(&c) && (inside(lo, &c.body) || inside(hi, &c.body)) {
                if let Some(i) = self.callout_toggled.iter().position(|s| *s == c.start) {
                    self.callout_toggled.remove(i);
                } else {
                    self.callout_toggled.push(c.start);
                }
                opened = true;
            }
        }
        opened
    }

    /// Keeps the clicked callouts with their blocks when the text changes at `at`.
    pub(crate) fn shift_callouts(&mut self, at: usize, removed: usize, inserted: &str) {
        self.callout_toggled.retain_mut(|s| {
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

    /// The ▸ / ▾ of a foldable callout under document point (x, y) (in a reader, its title line):
    /// the callout's start.
    pub(crate) fn callout_at(&self, x: f32, y: f32) -> Option<usize> {
        let i = self.placed.partition_point(|b| b.y + b.block.height < y);
        let p = self.placed.get(i)?;
        let (bx, by) = (x - self.content_x, y - p.y);
        p.block
            .targets
            .iter()
            .find(|t| t.kind == TargetKind::Callout && bx >= t.x && bx <= t.x + t.w && by >= t.y && by <= t.y + t.h)
            .map(|t| p.src.start + t.src.start)
    }

    /// What of the callouts' folding a block's look depends on (its layout cache key).
    pub(crate) fn callout_sig(&self, r: &Range<usize>) -> u64 {
        let s = &self.callout_state;
        let i = s.partition_point(|c| c.0 < r.start);
        let inside = s[i..].iter().take_while(|c| c.0 <= r.end);
        let mut h = FastHasher::default();
        for c in inside {
            (c.0 - r.start, c.1).hash(&mut h);
        }
        h.finish()
    }
}

#[cfg(test)]
mod tests {
    use crate::layout::{Engine, TargetKind};

    const DOC: &str = "前\n\n> [!note]- 答案\n> 选 C，因为……\n> 第二行\n\n> [!tip]+ 提示\n> 默认展开，可以收起\n\n> [!warning] 普通提示框\n> 不带加减号\n\n后\n";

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

    /// The arrows drawn: (callout start, centre of the arrow).
    fn arrows(e: &Engine) -> Vec<(usize, (f32, f32))> {
        let mut out = Vec::new();
        for p in &e.placed {
            for t in &p.block.targets {
                // The arrow itself (in a reader the title line is a target too: the narrow one).
                if t.kind == TargetKind::Callout && t.w < 60.0 {
                    out.push((p.src.start + t.src.start, (e.content_x + t.x + t.w / 2.0, p.y + t.y + t.h / 2.0)));
                }
            }
        }
        out
    }

    fn click(e: &mut Engine, n: usize) {
        let (_, (x, y)) = arrows(e)[n];
        e.mouse_down(x, y, 1, false);
        e.layout(600.0);
    }

    #[test]
    fn minus_starts_folded_plus_open_and_arrows_toggle() {
        for editable in [false, true] {
            let mut e = engine(DOC, editable);
            let h0 = e.doc_height();
            assert!(!shown(&mut e, "第二行") && shown(&mut e, "答案"), "`-` folded (editable {editable})");
            assert!(shown(&mut e, "默认展开"), "`+` open");
            assert!(shown(&mut e, "不带加减号"));
            // Two arrows: the plain callout has none.
            let a: Vec<usize> = arrows(&e).iter().map(|a| a.0).collect();
            assert_eq!(a, vec![DOC.find("> [!note]").unwrap(), DOC.find("> [!tip]").unwrap()]);
            click(&mut e, 0);
            assert!(shown(&mut e, "第二行") && shown(&mut e, "选 C"), "opened (editable {editable})");
            assert!(e.doc_height() > h0 + 30.0);
            click(&mut e, 1);
            assert!(!shown(&mut e, "默认展开"), "`+` folds");
            click(&mut e, 1);
            assert!(shown(&mut e, "默认展开"));
            click(&mut e, 0);
            assert!(!shown(&mut e, "第二行"));
            assert_eq!(e.source(), DOC, "the text does not change");
            assert_eq!(e.revision, engine(DOC, editable).revision, "nothing counts as a text change");
        }
    }

    #[test]
    fn a_reader_folds_from_the_title_line() {
        let mut e = engine(DOC, false);
        let at = DOC.find("答案").unwrap();
        let r = e.caret_rect(at, parley::Affinity::Downstream).unwrap();
        e.mouse_down(r.0 + 4.0, r.1 + r.3 / 2.0, 1, false);
        e.layout(600.0);
        assert!(shown(&mut e, "第二行"));
    }

    #[test]
    fn the_caret_skips_folded_content_and_a_find_opens_it() {
        let mut e = engine(DOC, true);
        // Down from the line before goes past the folded content.
        let title_end = DOC.find("答案").unwrap() + "答案".len();
        e.set_selection(title_end, title_end);
        e.command(crate::edit::cmd::RIGHT);
        assert!(e.ed.focus > DOC.find("第二行").unwrap(), "skipped to {}", e.ed.focus);
        assert_eq!(e.find("第二行", true), 1);
        e.layout(600.0);
        assert!(shown(&mut e, "第二行"), "find opened it");
        // Folding with the caret inside puts the caret on the title line.
        let inside = DOC.find("第二行").unwrap();
        e.set_selection(inside, inside);
        assert!(e.toggle_callout(DOC.find("> [!note]").unwrap()));
        assert_eq!(e.ed.focus, title_end);
        // Typing above keeps the state with the callout.
        e.toggle_callout(DOC.find("> [!note]").unwrap());
        e.set_selection(0, 0);
        e.insert_text("新", None);
        e.layout(600.0);
        assert!(shown(&mut e, "第二行"), "still open after the edit");
    }

    #[test]
    fn fold_all_folds_callouts_with_the_headings() {
        let mut e = engine(&format!("# 标题\n\n{DOC}"), true);
        e.fold_all(false);
        e.layout(600.0);
        assert!(shown(&mut e, "第二行") && shown(&mut e, "默认展开"));
        assert!(!e.any_folded());
        e.fold_all(true);
        e.layout(600.0);
        assert!(e.any_folded());
        assert_eq!(e.folds().len(), 1);
        // The heading's section holds them: open it, the callouts stay folded.
        e.set_folds(&[]);
        e.layout(600.0);
        assert!(!shown(&mut e, "第二行") && !shown(&mut e, "默认展开"));
        assert!(shown(&mut e, "不带加减号"), "plain callouts do not fold");
    }

    #[test]
    fn hide_callouts_follow_the_hide_rules_while_hide_is_on() {
        let src = "> [!hide]+ 答案\n> 内容\n";
        let mut e = engine(src, false);
        assert!(shown(&mut e, "内容"));
        assert_eq!(arrows(&e).len(), 1, "off: an ordinary foldable callout");
        e.set_hide(true);
        e.layout(600.0);
        assert!(arrows(&e).is_empty(), "on: the eye, no arrow");
        assert!(!shown(&mut e, "内容"), "hidden as the hide rules say");
        // `hide_tap` (MdTextBlock) folds callouts too.
        e.set_hide(false);
        e.layout(600.0);
        let (_, (x, y)) = arrows(&e)[0];
        assert!(e.hide_tap(x, y));
        e.layout(600.0);
        assert!(!shown(&mut e, "内容"));
    }

    #[test]
    fn nested_and_set_text() {
        let src = "- 列表\n  > [!info]- 里面\n  > 嵌套的内容\n";
        let mut e = engine(src, false);
        assert!(!shown(&mut e, "嵌套的内容"));
        click(&mut e, 0);
        assert!(shown(&mut e, "嵌套的内容"));
        // Another note: as its `-` says again.
        e.set_text("> [!info]- 别的\n> 内容\n".into());
        e.layout(600.0);
        assert!(!shown(&mut e, "内容"));
    }

    #[test]
    fn folded_content_is_not_spell_checked() {
        let mut e = engine(DOC, true);
        let prose = |e: &Engine| e.prose_ranges(f32::MIN, f32::MAX).iter().map(|r| DOC[r.clone()].to_string()).collect::<Vec<_>>().join("|");
        let p = prose(&e);
        assert!(p.contains("答案") && !p.contains("第二行"), "{p}");
        assert!(p.contains("默认展开") && p.contains("不带加减号"), "{p}");
        click(&mut e, 0);
        assert!(prose(&e).contains("第二行"));
    }
}
