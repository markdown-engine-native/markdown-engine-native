//! Editing: selection, caret movement, text commands, undo, mouse, input-method composition.
//!
//! The source text is the only document state. Every edit replaces a source range and the
//! document is parsed and laid out again (cached blocks are reused). Offsets here are UTF-8
//! bytes; the `*_u16` methods are the input-method-facing variants the C interface uses.

use std::ops::Range;
use crate::clock::Instant;

use parley::Affinity;

use crate::layout::Engine;
use crate::parse::{Align, Block, BlockKind, Inline, InlineKind};
use crate::text::{floor_boundary, next_grapheme, next_word, prev_grapheme, prev_word, u16_to_u8, u8_to_u16, word_at};

/// Command codes for `Engine::command` (OR with `EXTEND` to extend the selection).
pub mod cmd {
    pub const LEFT: u32 = 1;
    pub const RIGHT: u32 = 2;
    pub const UP: u32 = 3;
    pub const DOWN: u32 = 4;
    pub const WORD_LEFT: u32 = 5;
    pub const WORD_RIGHT: u32 = 6;
    pub const LINE_START: u32 = 7;
    pub const LINE_END: u32 = 8;
    pub const DOC_START: u32 = 9;
    pub const DOC_END: u32 = 10;
    /// The left / right end of the visual line (⌘← / ⌘→ on a Mac): its start / end, swapped in
    /// right-to-left text. LINE_START / LINE_END (Home / End) go by the text's order.
    pub const LINE_LEFT: u32 = 11;
    pub const LINE_RIGHT: u32 = 12;
    pub const DELETE_BACK: u32 = 20;
    pub const DELETE_FORWARD: u32 = 21;
    pub const DELETE_WORD_BACK: u32 = 22;
    pub const DELETE_TO_LINE_START: u32 = 23;
    pub const NEWLINE: u32 = 30;
    pub const TAB: u32 = 31;
    pub const BACKTAB: u32 = 32;
    /// Shift+Enter: a new line in the same paragraph / list item, no new marker.
    pub const SOFT_NEWLINE: u32 = 33;
    pub const SELECT_ALL: u32 = 40;
    pub const EXTEND: u32 = 0x100;
}

/// Table operations for `Engine::table_op`.
pub mod table_op {
    pub const ROW_ABOVE: u32 = 1;
    pub const ROW_BELOW: u32 = 2;
    pub const COL_LEFT: u32 = 3;
    pub const COL_RIGHT: u32 = 4;
    pub const DELETE_ROW: u32 = 5;
    pub const DELETE_COL: u32 = 6;
    pub const ALIGN_LEFT: u32 = 7;
    pub const ALIGN_CENTER: u32 = 8;
    pub const ALIGN_RIGHT: u32 = 9;
    pub const ALIGN_NONE: u32 = 10;
    pub const MOVE_ROW_UP: u32 = 11;
    pub const MOVE_ROW_DOWN: u32 = 12;
    pub const MOVE_COL_LEFT: u32 = 13;
    pub const MOVE_COL_RIGHT: u32 = 14;
    /// Merge the cell holding the caret with the one to its right / below (`<` / `^` cells).
    pub const MERGE_RIGHT: u32 = 15;
    pub const MERGE_DOWN: u32 = 16;
    /// Split a merged cell back into single cells (the others become empty).
    pub const UNMERGE: u32 = 17;
    /// The caret's column wraps / does not wrap: its `-` in the delimiter row become `=` or back
    /// (`:--` ↔ `:==`); nothing else in the table changes. Not in Joplin mode.
    pub const TOGGLE_NOWRAP: u32 = 18;
}

/// Brackets and quotes that close themselves.
const PAIRS: &[(char, char)] = &[
    ('(', ')'),
    ('[', ']'),
    ('{', '}'),
    ('"', '"'),
    ('\'', '\''),
    ('`', '`'),
    ('（', '）'),
    ('【', '】'),
    ('「', '」'),
    ('『', '』'),
    ('《', '》'),
    ('“', '”'),
    ('‘', '’'),
    ('〈', '〉'),
];

/// With a selection, typing one of these wraps it (emphasis, strike, highlight, math).
const WRAPPERS: &[char] = &['*', '_', '~', '=', '$'];

/// Full-width pairs: they wrap a selection (typed with a selection only; no pairing as you type,
/// which gets in the way of Chinese input). An input method alternating quotes may give the closing
/// one (`”`, `’`): it wraps with the pair all the same.
fn wide_pair(c: char) -> Option<(char, char)> {
    Some(match c {
        '（' => ('（', '）'),
        '【' => ('【', '】'),
        '「' => ('「', '」'),
        '《' => ('《', '》'),
        '“' | '”' => ('“', '”'),
        '‘' | '’' => ('‘', '’'),
        _ => return None,
    })
}

fn closer_of(c: char) -> Option<char> {
    PAIRS.iter().find(|p| p.0 == c).map(|p| p.1)
}

fn is_closer(c: char) -> bool {
    PAIRS.iter().any(|p| p.1 == c)
}

#[derive(Clone, Debug)]
pub(crate) struct Find {
    pub query: String,
    pub case: bool,
    /// Searched in the source (markers, link addresses …) instead of the text as shown.
    pub source: bool,
    pub matches: Vec<Range<usize>>,
    /// For each match, the pieces of source it shows (several when it runs across hidden markers).
    pub pieces: Vec<Vec<Range<usize>>>,
}

/// Non-overlapping matches; case-insensitive compares ASCII letters only (byte offsets stay put).
pub(crate) fn find_matches(text: &str, q: &str, case: bool) -> Vec<Range<usize>> {
    if q.is_empty() {
        return Vec::new();
    }
    if case {
        text.match_indices(q).map(|(i, m)| i..i + m.len()).collect()
    } else {
        let hay = text.to_ascii_lowercase();
        let needle = q.to_ascii_lowercase();
        hay.match_indices(&needle).map(|(i, m)| i..i + m.len()).collect()
    }
}

fn prose_nodes(nodes: &[Inline], out: &mut Vec<Range<usize>>) {
    for n in nodes {
        match &n.kind {
            InlineKind::Text => out.push(n.range.clone()),
            InlineKind::Delim { children, .. } | InlineKind::Link { children, .. } | InlineKind::Spoiler { children, .. } | InlineKind::Html { children, .. } => prose_nodes(children, out),
            _ => {}
        }
    }
}

fn prose_block(b: &Block, out: &mut Vec<Range<usize>>) {
    match &b.kind {
        BlockKind::Paragraph(i) | BlockKind::Heading { content: i, .. } => prose_nodes(&i.nodes, out),
        BlockKind::Quote { children } | BlockKind::Footnote { children, .. } => children.iter().for_each(|c| prose_block(c, out)),
        BlockKind::Callout { title, children, .. } => {
            prose_nodes(&title.nodes, out);
            children.iter().for_each(|c| prose_block(c, out));
        }
        BlockKind::List { items, .. } => items.iter().for_each(|it| it.children.iter().for_each(|c| prose_block(c, out))),
        BlockKind::Table { rows, .. } => rows.iter().for_each(|r| r.cells.iter().for_each(|c| prose_nodes(&c.inlines.nodes, out))),
        _ => {}
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Change {
    at: usize,
    removed: String,
    inserted: String,
    sel_before: (usize, usize),
    pub(crate) sel_after: (usize, usize),
    typing: bool,
    time: Instant,
}

#[derive(Clone, Debug, Default)]
enum Drag {
    #[default]
    Char,
    /// The press hit an arrow, a button or a check box: moving the pointer selects nothing.
    None,
    Word(usize, usize),
    Line(usize, usize),
}

#[derive(Default)]
pub struct EditState {
    pub anchor: usize,
    pub focus: usize,
    pub affinity: Affinity,
    /// The input method's composition (marked text) in the source.
    pub marked: Option<Range<usize>>,
    /// Where the composition started, the text it replaced, and the selection before it.
    compose: Option<(usize, String, (usize, usize))>,
    preferred_x: Option<f32>,
    pub(crate) undo: Vec<Change>,
    pub(crate) redo: Vec<Change>,
    drag: Drag,
    pub(crate) find: Option<Find>,
    /// An empty line Enter just made where the document has only a gap between two blocks (a
    /// paragraph split by Enter between its lines): the caret may stay there, drawn as a line,
    /// until it moves or text is typed on it.
    pub(crate) open_line: Option<usize>,
    /// The open line came from Enter at the start of a line (the line's text pushed down, the
    /// caret with it): it also stays a line while the caret is on that pushed-down line, so the
    /// caret can go up into it.
    pub(crate) open_below: bool,
    /// Set while the Enter command runs (its text change may make such a line).
    making_line: bool,
    /// Dragging a wide table's scroll bar: the table's start, the pointer x and the offset at the
    /// press, and offset points per pointer point.
    pub(crate) bar_drag: Option<(usize, f32, f32, f32)>,
    /// A selection in an embedded note or an HTML block (aside.rs).
    pub(crate) aside: Option<crate::aside::Aside>,
    /// While the mouse button is held (`Engine::hold_reveal`): markers stay revealed where they
    /// were at the press (that caret position, and the text's revision then), so nothing moves
    /// under the pointer while selecting; the release reveals them at the caret (Obsidian).
    pub(crate) reveal_hold: Option<(usize, u64)>,
    /// A link's collapsed `(address)`, or a collapsed long formula (longmath.rs), shown as text
    /// because a find selected something in it (`Engine::select_revealing`); collapsed again as
    /// soon as the selection moves.
    pub(crate) expanded: Option<Range<usize>>,
}

impl EditState {
    pub fn range(&self) -> (usize, usize) {
        (self.anchor.min(self.focus), self.anchor.max(self.focus))
    }
}

/// A table cell position: cell content ranges per row (row line, cells), row, column, and the
/// merged cells (`parse::table_spans`).
struct TablePos {
    rows: Vec<(Range<usize>, Vec<Range<usize>>)>,
    /// The end of the table's last line (the delimiter row when there are no data rows: `rows`
    /// leaves it out).
    end: usize,
    ri: usize,
    ci: usize,
    spans: Vec<Vec<(u16, u16)>>,
}

impl TablePos {
    /// The cell whose area holds (r, c): its row, column, columns and rows.
    fn owner(&self, r: usize, c: usize) -> (usize, usize, usize, usize) {
        for (or, sp) in self.spans.iter().enumerate().take(r + 1) {
            for (oc, &(cs, rs)) in sp.iter().enumerate().take(c + 1) {
                if cs > 0 && r < or + rs as usize && c < oc + cs as usize {
                    return (or, oc, cs as usize, rs as usize);
                }
            }
        }
        (r, c, 1, 1)
    }
}

/// A table as its visible cells, for rewriting it: each has a row, a column, how many columns
/// and rows it covers, and its text.
struct TableModel {
    cells: Vec<(usize, usize, usize, usize, String)>,
    rows: usize,
    cols: usize,
}

impl TableModel {
    fn cell_at(&self, r: usize, c: usize) -> Option<usize> {
        self.cells.iter().position(|x| r >= x.0 && r < x.0 + x.3 && c >= x.1 && c < x.1 + x.2)
    }

    /// Whether a cell over several rows (`rows`) or columns touches `a` or `b`.
    fn spans_touch(&self, rows: bool, a: usize, b: usize) -> bool {
        self.cells.iter().any(|x| {
            let (start, len) = if rows { (x.0, x.3) } else { (x.1, x.2) };
            len > 1 && [a, b].iter().any(|&k| k >= start && k < start + len)
        })
    }

    /// The rows of cell texts: `<` / `^` in the covered cells, empty cells where nothing is.
    fn grid(&self) -> Vec<Vec<String>> {
        let mut g = vec![vec![String::new(); self.cols]; self.rows];
        for (r, c, cs, rs, text) in &self.cells {
            for (j, row) in g.iter_mut().enumerate().skip(*r).take(*rs) {
                for (k, cell) in row.iter_mut().enumerate().skip(*c).take(*cs) {
                    *cell = match (j == *r, k == *c) {
                        // Text that is only `<` or `^` would join its neighbour now: escape it.
                        (true, true) if text == "<" || text == "^" => format!("\\{text}"),
                        (true, true) => text.clone(),
                        (false, true) => "^".into(),
                        _ => "<".into(),
                    };
                }
            }
        }
        g
    }
}

/// The marker of a list level: a bullet character, or an ordered number and delimiter.
enum LevelStyle {
    Bullet(char),
    Ordered(u64, char),
}

/// Container prefix tokens at the start of a source line.
enum Tok {
    Quote(Range<usize>),
    Indent(Range<usize>),
    Marker { r: Range<usize>, lead: usize, ordered: bool, number: u64, delim: char, task: bool },
}

fn leading_ws(s: &str) -> usize {
    s.bytes().take_while(|&b| b == b' ' || b == b'\t').count()
}

fn line_tokens(line: &str) -> Vec<Tok> {
    let mut toks = Vec::new();
    let mut i = 0;
    loop {
        let sp = leading_ws(&line[i..]);
        let after = &line[i + sp..];
        if after.starts_with('>') {
            let e = i + sp + 1 + usize::from(after[1..].starts_with(' '));
            toks.push(Tok::Quote(i..e));
            i = e;
            continue;
        }
        let b = after.as_bytes();
        let marker = if matches!(b.first(), Some(b'-' | b'*' | b'+')) && (b.len() == 1 || b[1] == b' ') {
            Some((b.len().min(2), false, 0, after[..1].chars().next().unwrap_or('-')))
        } else {
            let d = b.iter().take_while(|c| c.is_ascii_digit()).count();
            if d > 0 && d <= 9 && b.len() > d && matches!(b[d], b'.' | b')') && (b.len() == d + 1 || b[d + 1] == b' ') {
                Some(((d + 2).min(b.len()), true, after[..d].parse().unwrap_or(1), b[d] as char))
            } else {
                None
            }
        };
        if let Some((mlen, ordered, number, delim)) = marker {
            let mut e = i + sp + mlen;
            let task = ["[ ] ", "[x] ", "[X] "].iter().any(|t| line[e..].starts_with(t));
            if task {
                e += 4;
            }
            toks.push(Tok::Marker { r: i..e, lead: sp, ordered, number, delim, task });
            break;
        }
        if sp > 0 {
            toks.push(Tok::Indent(i..i + sp));
        }
        break;
    }
    toks
}

fn tokens_end(toks: &[Tok]) -> usize {
    toks.last().map_or(0, |t| match t {
        Tok::Quote(r) | Tok::Indent(r) | Tok::Marker { r, .. } => r.end,
    })
}

/// The prefix the next line should get: same quotes and indentation, the next list marker.
fn next_prefix(line: &str, toks: &[Tok]) -> String {
    let mut s = String::new();
    for t in toks {
        match t {
            Tok::Quote(r) | Tok::Indent(r) => s.push_str(&line[r.clone()]),
            Tok::Marker { r, lead, ordered, number, delim, task } => {
                s.push_str(&line[r.start..r.start + lead]);
                if *ordered {
                    s.push_str(&format!("{}{} ", number + 1, delim));
                } else {
                    s.push_str(&line[r.start + lead..r.start + lead + 1]);
                    s.push(' ');
                }
                if *task {
                    s.push_str("[ ] ");
                }
            }
        }
    }
    s
}

fn find_code_line(blocks: &[Block], p: usize) -> Option<Range<usize>> {
    for b in blocks {
        if p < b.range.start || p > b.range.end {
            continue;
        }
        match &b.kind {
            BlockKind::Code { body, .. } | BlockKind::FrontMatter { body, .. } => {
                return body.iter().find(|l| l.start <= p && p <= l.end).cloned();
            }
            BlockKind::Quote { children } | BlockKind::Callout { children, .. } | BlockKind::Footnote { children, .. } => return find_code_line(children, p),
            BlockKind::List { items, .. } => {
                for it in items {
                    if let Some(r) = find_code_line(&it.children, p) {
                        return Some(r);
                    }
                }
                return None;
            }
            _ => return None,
        }
    }
    None
}

impl Engine {
    // -----------------------------------------------------------------------
    // Selection
    // -----------------------------------------------------------------------

    /// Moves `p` to the nearest place the caret may rest: inside a line's content, never inside a
    /// hidden container prefix. `dir` picks the side when `p` is between stops (0 = nearest).
    pub(crate) fn snap(&self, p: usize, dir: i32) -> usize {
        let q = self.snap_lines(p, dir);
        // A link's address drawn as one icon, or a collapsed formula: before it or after it,
        // never inside.
        let part = match self.collapsed_url_at(q) {
            Some((part, _)) => Some(part),
            None => self.collapsed_math_at(q).map(|m| m.range),
        };
        match part {
            Some(part) if part.start < q && q < part.end => {
                if dir < 0 || (dir == 0 && q - part.start < part.end - q) { part.start } else { part.end }
            }
            _ => q,
        }
    }

    fn snap_lines(&self, p: usize, dir: i32) -> usize {
        if self.ed.open_line == Some(p) {
            return p;
        }
        let q = self.snap_to_stop(p, dir);
        // Markers never shown: a heading / callout prefix is not a place for the caret, nor a
        // setext heading's underline (forward it is skipped, otherwise the text's end).
        if !self.reveal_markers {
            if let Some(r) = self.doc.suffixes.iter().find(|r| r.start < q && q <= r.end) {
                return if dir > 0 && r.end < self.text.len() && self.snap_to_stop(r.end + 1, 1) > r.end { self.snap(r.end + 1, 1) } else { r.start };
            }
            let pre = &self.doc.prefixes;
            let i = pre.partition_point(|r| r.end <= q);
            if let Some(r) = pre.get(i).filter(|r| r.start <= q && q < r.end) {
                return if dir < 0 && r.start > 0 && self.snap_to_stop(r.start - 1, -1) < r.start {
                    self.snap(r.start - 1, -1)
                } else {
                    r.end
                };
            }
        }
        q
    }

    fn snap_to_stop(&self, p: usize, dir: i32) -> usize {
        let stops = &self.doc.stops;
        let p = floor_boundary(&self.text, p);
        if stops.is_empty() {
            return p;
        }
        let i = stops.partition_point(|s| s.end < p);
        if i < stops.len() && stops[i].start <= p {
            return p;
        }
        let next = stops.get(i).map(|s| s.start);
        let prev = i.checked_sub(1).map(|j| stops[j].end);
        match (dir, prev, next) {
            (d, _, Some(n)) if d > 0 => n,
            (d, Some(pv), _) if d < 0 => pv,
            (_, Some(pv), Some(n)) => {
                if p - pv <= n - p {
                    pv
                } else {
                    n
                }
            }
            (_, Some(pv), None) => pv,
            (_, None, Some(n)) => n,
            _ => p,
        }
    }

    fn doc_start(&self) -> usize {
        self.doc.stops.first().map_or(0, |s| s.start)
    }

    fn doc_end(&self) -> usize {
        self.doc.stops.last().map_or(self.text.len(), |s| s.end)
    }

    fn move_to(&mut self, p: usize, extend: bool, affinity: Affinity) {
        let p = if self.drop_expanded() { self.snap(p, 0) } else { p };
        if !extend {
            self.ed.anchor = p;
        }
        self.ed.focus = p;
        self.ed.affinity = affinity;
        self.relayout();
    }

    /// Collapses a link address a find expanded again (the selection moves elsewhere); the
    /// selection's ends leave it. True when there was one.
    fn drop_expanded(&mut self) -> bool {
        if self.ed.expanded.take().is_none() {
            return false;
        }
        self.ed.anchor = self.snap(self.ed.anchor, 0);
        self.ed.focus = self.snap(self.ed.focus, 0);
        true
    }

    /// Selects `anchor..focus` so that it can be seen (a find going to a match): folded sections
    /// holding it open, and a match in a link's address drawn as an icon shows that address as
    /// text until the selection moves (markers around the caret are revealed as always).
    pub fn select_revealing(&mut self, anchor: usize, focus: usize) {
        let (a, f) = (floor_boundary(&self.text, anchor.min(self.text.len())), floor_boundary(&self.text, focus.min(self.text.len())));
        self.ed.expanded = None;
        self.open_folds_at(a);
        self.open_folds_at(f);
        self.show_spoiler_at(a);
        if f != a {
            self.show_spoiler_at(f);
        }
        let inside = |e: &Self, p: usize| {
            let part = e.collapsed_url_at(p).map(|(r, _)| r).or_else(|| e.collapsed_math_at(p).map(|m| m.range));
            part.filter(|r| r.start < p && p < r.end)
        };
        self.ed.expanded = inside(self, f).or_else(|| inside(self, a));
        self.ed.open_line = None;
        self.ed.aside = None;
        self.ed.anchor = self.snap(a, 0);
        self.ed.focus = self.snap(f, 0);
        self.ed.preferred_x = None;
        self.ed.affinity = Affinity::Downstream;
        self.relayout();
    }

    pub fn set_selection(&mut self, anchor: usize, focus: usize) {
        self.drop_expanded();
        self.ed.open_line = None;
        self.ed.aside = None;
        self.ed.anchor = self.snap(anchor.min(self.text.len()), 0);
        self.ed.focus = self.snap(focus.min(self.text.len()), 0);
        self.ed.preferred_x = None;
        self.ed.affinity = Affinity::Downstream;
        self.relayout();
    }

    /// Whether the selection starts in text that is not Markdown (a code block, a formula block,
    /// the YAML properties, HTML source) or in a table cell: a paste there should be plain text.
    pub fn caret_in_code(&self) -> bool {
        fn walk(blocks: &[Block], p: usize) -> bool {
            blocks.iter().any(|b| {
                b.range.start <= p
                    && p <= b.range.end
                    && match &b.kind {
                        BlockKind::Code { .. } | BlockKind::Math { .. } | BlockKind::FrontMatter { .. } | BlockKind::Html { .. } | BlockKind::Comment { .. } | BlockKind::Table { .. } => true,
                        BlockKind::Quote { children } | BlockKind::Callout { children, .. } | BlockKind::Footnote { children, .. } => walk(children, p),
                        BlockKind::List { items, .. } => items.iter().any(|it| walk(&it.children, p)),
                        _ => false,
                    }
            })
        }
        walk(&self.doc.blocks, self.ed.range().0)
    }

    pub fn selected_text(&self) -> &str {
        if let Some(t) = self.aside_text() {
            return t;
        }
        let (lo, hi) = self.ed.range();
        &self.text[lo..hi]
    }

    /// The selection as shown (markers and link addresses left out), for "use the selection for
    /// find"; the source itself when none of it is shown.
    pub fn selected_shown_text(&self) -> String {
        if let Some(t) = self.aside_text() {
            return t.to_string();
        }
        let (lo, hi) = self.ed.range();
        let s = crate::findtext::shown_between(self, lo, hi);
        if s.is_empty() { self.text[lo..hi].to_string() } else { s }
    }

    pub fn caret(&mut self) -> Option<(f32, f32, f32, f32)> {
        // Hidden while text in an embedded note is selected.
        if self.has_aside_selection() {
            return None;
        }
        self.caret_rect(self.caret_pos(), self.ed.affinity)
    }

    /// Where the caret is drawn and moves from: the focus, or for a selection that reaches past
    /// hidden markers at the document edges (Select All), the nearest caret stop.
    pub(crate) fn caret_pos(&self) -> usize {
        self.snap(self.ed.focus, 0)
    }

    // -----------------------------------------------------------------------
    // Text changes and history
    // -----------------------------------------------------------------------

    pub(crate) fn replace(&mut self, r: Range<usize>, with: &str, caret: usize, typing: bool) {
        // Read-only: nothing changes the text (only set_text does).
        if !self.editable {
            return;
        }
        self.ed.expanded = None;
        let before = (self.ed.anchor, self.ed.focus);
        let removed = self.text[r.clone()].to_string();
        self.shift_folds(r.start, r.len(), with);
        self.text.replace_range(r.clone(), with);
        let reparse_at = (r.start, removed.clone());
        let now = Instant::now();
        let merge = typing
            && removed.is_empty()
            && self.ed.undo.last().is_some_and(|c| {
                c.typing && c.removed.is_empty() && c.at + c.inserted.len() == r.start && now.duration_since(c.time).as_secs_f32() < 1.5
            });
        if merge {
            let c = self.ed.undo.last_mut().expect("checked");
            c.inserted.push_str(with);
            c.sel_after = (caret, caret);
            c.time = now;
        } else {
            self.ed.undo.push(Change { at: r.start, removed, inserted: with.to_string(), sel_before: before, sel_after: (caret, caret), typing, time: now });
        }
        self.ed.redo.clear();
        self.reparse_edit(reparse_at.0, &reparse_at.1, with);
        // An edit that leaves the caret in a folded section (Enter at a folded heading's end) opens it.
        self.open_folds_at(caret);
        // Enter made an empty line that is only a gap between two blocks: the caret stays on it.
        if self.ed.making_line {
            let (ls, le) = self.line_bounds(caret);
            if self.snap_to_stop(caret, 0) != caret && self.text[ls..le].trim().is_empty() {
                self.ed.open_line = Some(caret);
                self.ed.open_below = false;
            } else if ls > 0 && !self.text[ls..le].trim().is_empty() {
                // Enter at the start of a line: the empty line it left above the caret is only a
                // gap between two blocks; it stays a line the caret can go up into.
                let (ps, pe) = self.line_bounds(ls - 1);
                if self.text[ps..pe].trim().is_empty() && self.snap_to_stop(ps, 0) != ps {
                    self.ed.open_line = Some(ps);
                    self.ed.open_below = true;
                }
            }
        }
        let caret = self.snap(caret, 0);
        self.ed.anchor = caret;
        self.ed.focus = caret;
        self.ed.preferred_x = None;
        self.ed.affinity = Affinity::Downstream;
        self.relayout();
    }

    pub fn can_undo(&self) -> bool {
        self.ed.marked.is_none() && !self.ed.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        self.ed.marked.is_none() && !self.ed.redo.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        self.ed.open_line = None;
        if self.ed.marked.is_some() || !self.editable {
            return false;
        }
        let Some(c) = self.ed.undo.pop() else { return false };
        self.shift_folds(c.at, c.inserted.len(), &c.removed);
        self.text.replace_range(c.at..c.at + c.inserted.len(), &c.removed);
        self.reparse_edit(c.at, &c.inserted, &c.removed);
        (self.ed.anchor, self.ed.focus) = c.sel_before;
        self.ed.redo.push(c);
        self.ed.preferred_x = None;
        self.relayout();
        true
    }

    pub fn redo(&mut self) -> bool {
        self.ed.open_line = None;
        if self.ed.marked.is_some() || !self.editable {
            return false;
        }
        let Some(c) = self.ed.redo.pop() else { return false };
        self.shift_folds(c.at, c.removed.len(), &c.inserted);
        self.text.replace_range(c.at..c.at + c.removed.len(), &c.inserted);
        self.reparse_edit(c.at, &c.removed, &c.inserted);
        (self.ed.anchor, self.ed.focus) = c.sel_after;
        self.ed.undo.push(c);
        self.ed.preferred_x = None;
        self.relayout();
        true
    }

    // -----------------------------------------------------------------------
    // Commands
    // -----------------------------------------------------------------------

    pub fn command(&mut self, code: u32) {
        self.ed.aside = None;
        let open = self.ed.open_line;
        let extend = code & cmd::EXTEND != 0;
        match code & 0xFF {
            cmd::LEFT => self.move_h(-1, extend, false),
            cmd::RIGHT => self.move_h(1, extend, false),
            cmd::UP => self.move_v(-1, extend),
            cmd::DOWN => self.move_v(1, extend),
            cmd::WORD_LEFT => self.move_h(-1, extend, true),
            cmd::WORD_RIGHT => self.move_h(1, extend, true),
            cmd::LINE_START => self.move_line_edge(false, extend),
            cmd::LINE_END => self.move_line_edge(true, extend),
            cmd::LINE_LEFT | cmd::LINE_RIGHT => {
                let rtl = self.para_rtl(self.caret_pos()).unwrap_or(false);
                self.move_line_edge((code & 0xFF == cmd::LINE_LEFT) == rtl, extend)
            }
            cmd::DOC_START => {
                let p = self.doc_start();
                self.move_to(p, extend, Affinity::Downstream);
            }
            cmd::DOC_END => {
                let p = self.doc_end();
                self.move_to(p, extend, Affinity::Downstream);
            }
            cmd::DELETE_BACK => self.delete_back(false),
            cmd::DELETE_WORD_BACK => self.delete_back(true),
            cmd::DELETE_FORWARD => self.delete_forward(),
            cmd::DELETE_TO_LINE_START => {
                let f = self.ed.focus;
                if let Some((s, _)) = self.visual_line(f, self.ed.affinity) {
                    if s < f {
                        self.replace(s..f, "", s, false);
                    }
                }
            }
            // A selected collapsed formula is the host's to edit (`selected_math`): Return does
            // not replace it.
            cmd::NEWLINE | cmd::SOFT_NEWLINE if self.math_selected().is_some() => {}
            cmd::NEWLINE => {
                self.ed.making_line = true;
                self.newline();
                self.ed.making_line = false;
            }
            cmd::SOFT_NEWLINE => self.soft_newline(),
            cmd::TAB => self.tab(false),
            cmd::BACKTAB => self.tab(true),
            cmd::SELECT_ALL => {
                // In a table cell the first press selects that cell's content (Typora); once the
                // whole cell is selected, or anywhere else, the whole document (all of the source,
                // so copying it keeps hidden markers such as the table's outer pipes).
                let (lo, hi) = self.ed.range();
                let cell = self.table_at(lo).map(|t| t.rows[t.ri].1[t.ci].clone());
                match cell {
                    Some(c) if c.start <= lo && hi <= c.end && (lo, hi) != (c.start, c.end) && !c.is_empty() => {
                        self.ed.anchor = c.start;
                        self.ed.focus = c.end;
                    }
                    _ => {
                        self.ed.anchor = 0;
                        self.ed.focus = self.text.len();
                    }
                }
                self.ed.affinity = Affinity::Upstream;
                self.relayout();
            }
            _ => {}
        }
        if !matches!(code & 0xFF, cmd::UP | cmd::DOWN) {
            self.ed.preferred_x = None;
        }
        // The empty line Enter made is a line only while the caret stays on it (or, for one left
        // above the caret by Enter at a line start, on the line Enter pushed down).
        if open.is_some_and(|p| self.ed.open_line == Some(p) && !self.open_line_kept(p, self.ed.anchor, self.ed.focus)) {
            self.ed.open_line = None;
            self.relayout();
        }
    }

    fn move_h(&mut self, dir: i32, extend: bool, word: bool) {
        // `dir`: the key (← -1, → 1); in right-to-left text the screen direction decides.
        let dir = match self.arrow_forward(self.caret_pos(), self.ed.affinity, dir > 0) {
            Some(forward) => if forward { 1 } else { -1 },
            None => dir,
        };
        let (lo, hi) = self.ed.range();
        if !extend && lo != hi {
            return self.move_to(if dir < 0 { self.snap(lo, 1) } else { self.snap(hi, -1) }, false, Affinity::Downstream);
        }
        let f = self.caret_pos();
        // Arriving at a collapsed formula selects it (Return then edits it, the next arrow
        // leaves it).
        if !extend && !word && self.select_math_beside(f, dir > 0) {
            return;
        }
        let q = match (dir < 0, word) {
            (true, false) => prev_grapheme(&self.text, f),
            (false, false) => next_grapheme(&self.text, f),
            (true, true) => prev_word(&self.text, f),
            (false, true) => next_word(&self.text, f),
        };
        let q = if q == f { f } else { self.snap(q, dir) };
        self.move_to(q, extend, Affinity::Downstream);
    }

    fn move_v(&mut self, dir: i32, extend: bool) {
        let Some(start) = self.caret() else { return };
        let x = self.ed.preferred_x.unwrap_or(start.0);
        let edge = if dir < 0 { self.doc_start() } else { self.doc_end() };
        // A line that stands for no source of its own (the picture under a revealed image) maps
        // back onto the caret's own line: look past it.
        let (mut rect, mut target) = (start, edge);
        for _ in 0..8 {
            let Some((p, top, bottom)) = self.line_target(rect, x, dir) else { break };
            let p = self.snap(p, 0);
            let moved = self.caret_rect(p, Affinity::Downstream).is_none_or(|r| {
                if dir < 0 { r.1 + r.3 <= start.1 + start.3 - 0.5 } else { r.1 >= start.1 + 0.5 }
            });
            if moved {
                target = p;
                break;
            }
            rect = (rect.0, top, rect.2, bottom - top);
        }
        let target = self.snap(target, 0);
        self.move_to(target, extend, Affinity::Downstream);
        self.ed.preferred_x = Some(x);
    }

    fn move_line_edge(&mut self, end: bool, extend: bool) {
        if let Some((s, e)) = self.visual_line(self.caret_pos(), self.ed.affinity) {
            let (p, a) = if end { (e, Affinity::Upstream) } else { (s, Affinity::Downstream) };
            self.move_to(p, extend, a);
        }
    }

    fn delete_back(&mut self, word: bool) {
        if self.ed.marked.is_some() {
            return;
        }
        let (lo, hi) = self.ed.range();
        // At the start of a property value edited in the panel: would join it to its key.
        if lo == hi && self.property_value_at(lo).is_some_and(|(_, v)| v.start == lo) {
            return;
        }
        if lo != hi {
            return self.replace(lo..hi, "", lo, false);
        }
        let f = self.ed.focus;
        // Right after a link's address drawn as an icon: the first press selects the address.
        if let Some((part, _)) = self.collapsed_url_at(f).filter(|(p, _)| p.end == f) {
            return self.select_collapsed(part);
        }
        // Right after a collapsed formula: the same.
        if let Some(m) = self.collapsed_math_at(f).filter(|m| m.range.end == f) {
            return self.select_collapsed(m.range);
        }
        if self.auto_pair && !word {
            let prev = self.text[..f].chars().next_back();
            let next = self.text[f..].chars().next();
            if let (Some(p), Some(n)) = (prev, next) {
                if closer_of(p) == Some(n) {
                    let a = f - p.len_utf8();
                    return self.replace(a..f + n.len_utf8(), "", a, false);
                }
            }
        }
        if !word {
            let (ls, le) = self.line_bounds(f);
            let rest_empty = self.text[f..le].trim().is_empty();
            let marker = self.doc.unwrap.iter().find(|u| u.end == f && u.start < u.end).cloned();
            // An empty list item / quote line, or a line of nothing but spaces: the whole line goes
            // and the caret ends where the line above ends (no invisible whitespace line is left).
            if rest_empty && (marker.is_some() || self.text[ls..f].trim().is_empty()) && ls < le {
                let (a, b) = if ls > 0 { (ls - 1, le) } else { (ls, (le + 1).min(self.text.len())) };
                return self.replace(a..b, "", a, false);
            }
            // At a list item's (or quote line's) content start, the first Backspace removes the marker.
            if let Some(u) = marker {
                return self.replace(u.clone(), "", u.start, false);
            }
        }
        // At a line start after two or more empty lines: one empty line goes (the last of them
        // is a gap, not a caret position, so snapping would take them all).
        if !word && self.text[..f].ends_with("\n\n\n") {
            return self.replace(f - 1..f, "", f - 1, false);
        }
        let q = if word { prev_word(&self.text, f) } else { prev_grapheme(&self.text, f) };
        if q == f {
            return;
        }
        let q = self.snap(q, -1);
        let table = self.table_at(f).is_some();
        // In a table cell `\|` goes as one (`||hidden||` is written `\|\|…\|\|` there).
        let b = self.text.as_bytes();
        let q = if table && q + 1 == f && b[q] == b'|' && q > 0 && b[q - 1] == b'\\' { q - 1 } else { q };
        if q >= f || (table && self.bare_pipe(q..f)) {
            return;
        }
        self.replace(q..f, "", q, false);
    }

    /// Whether `r` holds a `|` not escaped inside it (a table's cell separator).
    fn bare_pipe(&self, r: Range<usize>) -> bool {
        let b = self.text.as_bytes();
        (r.start..r.end).any(|k| b[k] == b'|' && !(k > r.start && b[k - 1] == b'\\'))
    }

    /// Selects a link's address drawn as an icon (Backspace / Delete next to it: the next press
    /// deletes it).
    pub(crate) fn select_collapsed(&mut self, part: Range<usize>) {
        self.ed.anchor = part.start;
        self.ed.focus = part.end;
        self.ed.affinity = Affinity::Upstream;
        self.relayout();
    }

    fn delete_forward(&mut self) {
        if self.ed.marked.is_some() {
            return;
        }
        let (lo, hi) = self.ed.range();
        if lo == hi && self.property_value_at(lo).is_some_and(|(_, v)| v.end == lo) {
            return;
        }
        if lo != hi {
            return self.replace(lo..hi, "", lo, false);
        }
        let f = self.ed.focus;
        if let Some((part, _)) = self.collapsed_url_at(f).filter(|(p, _)| p.start == f) {
            return self.select_collapsed(part);
        }
        if let Some(m) = self.collapsed_math_at(f).filter(|m| m.range.start == f) {
            return self.select_collapsed(m.range);
        }
        let q = next_grapheme(&self.text, f);
        if q == f {
            return;
        }
        let q = self.snap(q, 1);
        let table = self.table_at(f).is_some();
        let b = self.text.as_bytes();
        let q = if table && q == f + 1 && b[f] == b'\\' && b.get(q) == Some(&b'|') { q + 1 } else { q };
        if q <= f || (table && self.bare_pipe(f..q)) {
            return;
        }
        self.replace(f..q, "", f, false);
    }

    fn line_bounds(&self, p: usize) -> (usize, usize) {
        let ls = self.text[..p].rfind('\n').map_or(0, |i| i + 1);
        let le = self.text[p..].find('\n').map_or(self.text.len(), |i| p + i);
        (ls, le)
    }

    /// Whether the open line at `p` stays a line with the selection `a`..`f`: the caret on it, or
    /// for one Enter left above the caret, anywhere on the line it pushed down.
    fn open_line_kept(&self, p: usize, a: usize, f: usize) -> bool {
        if p > self.text.len() || !self.text.is_char_boundary(p) {
            return false;
        }
        let (ls, le) = self.line_bounds(p);
        if !self.text[ls..le].trim().is_empty() {
            return false;
        }
        if a == p && f == p {
            return true;
        }
        if !self.ed.open_below || le >= self.text.len() {
            return false;
        }
        let (bs, be) = self.line_bounds(le + 1);
        (bs..=be).contains(&a) && (bs..=be).contains(&f)
    }

    /// Typing / composing: the open line goes away, unless the caret is on the line Enter pushed
    /// down below it (typed there, it stays a line rather than jumping away under the caret).
    fn drop_open_line_for_typing(&mut self) {
        if self.ed.open_line.is_some_and(|p| p != self.ed.focus && self.open_line_kept(p, self.ed.anchor, self.ed.focus)) {
            return;
        }
        self.ed.open_line = None;
    }

    fn newline(&mut self) {
        if self.ed.marked.is_some() {
            return;
        }
        let (lo, hi) = self.ed.range();
        // Enter in a property value: on to the next value, or out of the panel after the last.
        if let Some((i, _)) = self.property_value_at(lo) {
            return self.next_property_value(i, false);
        }
        if let Some(t) = self.table_at(lo) {
            return self.table_move(t, 0, true);
        }
        let (ls, le) = self.line_bounds(lo);
        let line = self.text[ls..le].to_string();
        // Enter at the end of an opening ``` line without a closing fence: add the closing fence.
        if lo == le && lo == hi {
            if let Some(fence) = self.unclosed_fence(ls, le) {
                let prefix = &line[..line.len() - line.trim_start().len()];
                let ins = format!("\n{prefix}\n{prefix}{fence}");
                return self.replace(lo..hi, &ins, lo + 1 + prefix.len(), false);
            }
        }
        // Inside a fenced code block: keep the line's prefix and indentation.
        if let Some(cl) = find_code_line(&self.doc.blocks, lo) {
            let indent = leading_ws(&self.text[cl.start..cl.end]);
            let ins = format!("\n{}", &self.text[ls..cl.start + indent]);
            return self.replace(lo..hi, &ins, lo + ins.len(), false);
        }
        let toks = line_tokens(&line);
        let end = tokens_end(&toks);
        let content_empty = line[end.min(line.len())..].trim().is_empty() && lo >= ls + end;
        if content_empty {
            // Enter on an empty nested item moves it up one level (an item of the parent list).
            if let Some(Tok::Marker { r, lead, .. }) = toks.last() {
                if *lead > 0 {
                    let rep = self.parent_marker(ls, *lead).unwrap_or_else(|| line[r.start + lead..r.end].to_string());
                    let a = ls + r.start;
                    return self.replace(a..ls + r.end, &rep, a + rep.len(), false);
                }
            }
            // Enter on an empty list item or quote line leaves that list / quote level.
            if let Some(Tok::Marker { r, .. } | Tok::Quote(r)) = toks.last() {
                if r.start == 0 {
                    // Back at the top level: blank lines around the caret line, so what is typed
                    // next is a paragraph of its own instead of a lazy continuation of the item /
                    // quote line above (or of the paragraph swallowing the list below).
                    let prev_blank = ls == 0 || self.text[..ls - 1].rsplit('\n').next().is_none_or(|l| l.trim().is_empty());
                    let next_blank = le >= self.text.len() || self.text[le + 1..].split('\n').next().is_none_or(|l| l.trim().is_empty());
                    let rep = format!("{}{}", if prev_blank { "" } else { "\n" }, if next_blank { "" } else { "\n" });
                    let caret = ls + usize::from(!prev_blank);
                    return self.replace(ls..le, &rep, caret, false);
                }
                let r = ls + r.start..ls + r.end;
                return self.replace(r.clone(), "", r.start, false);
            }
        }
        let ins = format!("\n{}", next_prefix(&line, &toks));
        self.replace(lo..hi, &ins, lo + ins.len(), false);
    }

    /// The fence string (``` or ~~~…) if the line `ls..le` opens a code block that never closes.
    fn unclosed_fence(&self, ls: usize, le: usize) -> Option<String> {
        fn walk(blocks: &[Block], ls: usize, le: usize) -> Option<bool> {
            for b in blocks {
                match &b.kind {
                    BlockKind::Code { open, close, .. } if open.end == le && open.start >= ls => return Some(close.is_none()),
                    BlockKind::Quote { children } | BlockKind::Callout { children, .. } | BlockKind::Footnote { children, .. } => {
                        if let Some(r) = walk(children, ls, le) {
                            return Some(r);
                        }
                    }
                    BlockKind::List { items, .. } => {
                        for it in items {
                            if let Some(r) = walk(&it.children, ls, le) {
                                return Some(r);
                            }
                        }
                    }
                    _ => {}
                }
            }
            None
        }
        if !walk(&self.doc.blocks, ls, le)? {
            return None;
        }
        let t = self.text[ls..le].trim_start().trim_start_matches(['>', ' ']);
        let c = t.chars().next()?;
        let n = t.chars().take_while(|&x| x == c).count();
        Some(c.to_string().repeat(n))
    }

    /// Typing shortcuts from the original engine: `- ` + `[` → `- [ ] `, `- [` + `]` → `- [ ] `,
    /// `[` after `[` → `[[]]` (wiki link). True when handled.
    fn markdown_shortcut(&mut self, c: char) -> bool {
        let (lo, hi) = self.ed.range();
        if lo != hi || find_code_line(&self.doc.blocks, lo).is_some() {
            return false;
        }
        let (ls, _) = self.line_bounds(lo);
        let before = &self.text[ls..lo];
        let next = self.text[lo..].chars().next();
        let marker_then = |tail: &str| -> bool {
            let Some(rest) = before.strip_suffix(tail) else { return false };
            let toks = line_tokens(rest);
            matches!(toks.last(), Some(Tok::Marker { r, task: false, .. }) if r.end == rest.len())
        };
        if c == '[' && marker_then("") {
            let ins = if next == Some(' ') { "[ ]" } else { "[ ] " };
            self.replace(lo..lo, ins, lo + 4, false);
            return true;
        }
        if c == ']' && marker_then("[") {
            let close = usize::from(next == Some(']'));
            let space_after = self.text[lo + close..].starts_with(' ');
            let ins = if space_after { " ]" } else { " ] " };
            self.replace(lo..lo + close, ins, lo + 3, false);
            return true;
        }
        if c == '[' && before.ends_with('[') && !before.ends_with("[[") {
            if next == Some(']') {
                self.replace(lo - 1..lo + 1, "[[]]", lo + 1, false);
            } else {
                self.replace(lo..lo, "[]]", lo + 1, false);
            }
            return true;
        }
        false
    }

    /// `s` with the current line's quote prefix after every newline (pasting inside a quote).
    fn quote_continued(&self, s: &str) -> String {
        let (lo, _) = self.ed.range();
        if find_code_line(&self.doc.blocks, lo).is_some() {
            return s.to_string();
        }
        let (ls, le) = self.line_bounds(lo);
        let line = &self.text[ls..le];
        let mut prefix = String::new();
        for t in line_tokens(line) {
            match t {
                Tok::Quote(r) => prefix.push_str(&line[r]),
                _ => break,
            }
        }
        if prefix.is_empty() {
            return s.to_string();
        }
        s.replace('\n', &format!("\n{prefix}"))
    }

    /// Shift+Enter: new line with the same quotes / indentation, content aligned under the item text.
    fn soft_newline(&mut self) {
        if self.ed.marked.is_some() {
            return;
        }
        let (lo, hi) = self.ed.range();
        if self.table_at(lo).is_some() {
            return;
        }
        if find_code_line(&self.doc.blocks, lo).is_some() {
            return self.newline();
        }
        let (ls, le) = self.line_bounds(lo);
        let line = self.text[ls..le].to_string();
        let mut pre = String::new();
        for t in line_tokens(&line) {
            match t {
                Tok::Quote(r) | Tok::Indent(r) => pre.push_str(&line[r]),
                Tok::Marker { r, .. } => pre.push_str(&" ".repeat(line[r].chars().count())),
            }
        }
        let ins = format!("\n{pre}");
        self.replace(lo..hi, &ins, lo + ins.len(), false);
    }

    /// The marker an item gets when it moves up from indentation `lead`: the indentation and
    /// marker style of the nearest item above with a smaller indentation.
    fn parent_marker(&self, mut ls: usize, lead: usize) -> Option<String> {
        for _ in 0..500 {
            if ls == 0 {
                return None;
            }
            let pe = ls - 1;
            let ps = self.text[..pe].rfind('\n').map_or(0, |i| i + 1);
            let line = &self.text[ps..pe];
            ls = ps;
            if line.trim().is_empty() {
                continue;
            }
            let toks = line_tokens(line);
            match toks.last() {
                Some(Tok::Marker { r, lead: pl, ordered, number, delim, task }) if *pl < lead => {
                    let mut s = line[r.start..r.start + pl].to_string();
                    if *ordered {
                        s.push_str(&format!("{}{} ", number + 1, delim));
                    } else {
                        s.push_str(&line[r.start + pl..r.start + pl + 1]);
                        s.push(' ');
                    }
                    if *task {
                        s.push_str("[ ] ");
                    }
                    return Some(s);
                }
                Some(Tok::Marker { .. }) => continue,
                _ if leading_ws(line) >= lead => continue,
                _ => return None,
            }
        }
        None
    }

    /// The indentation of the nearest item above with a smaller indentation than `lead`.
    fn parent_lead(&self, mut ls: usize, lead: usize) -> Option<usize> {
        for _ in 0..500 {
            if ls == 0 {
                return None;
            }
            let pe = ls - 1;
            let ps = self.text[..pe].rfind('\n').map_or(0, |i| i + 1);
            let line = &self.text[ps..pe];
            ls = ps;
            if line.trim().is_empty() {
                continue;
            }
            match line_tokens(line).last() {
                Some(Tok::Marker { lead: l, .. }) if *l < lead => return Some(*l),
                Some(Tok::Marker { .. }) => continue,
                _ if leading_ws(line) >= lead => continue,
                _ => return None,
            }
        }
        None
    }

    /// The marker style of the items at indentation `lead` around the line `ls..le`: the nearest
    /// one above (an ordered one continues its numbering), else the nearest one below, as long
    /// as no shallower line comes in between.
    fn level_style(&self, ls: usize, le: usize, lead: usize) -> Option<LevelStyle> {
        let style = |line: &str, t: &Tok, above: bool| -> Option<LevelStyle> {
            let Tok::Marker { r, lead: l, ordered, number, delim, .. } = t else { return None };
            Some(if *ordered {
                LevelStyle::Ordered(if above { number + 1 } else { *number }, *delim)
            } else {
                LevelStyle::Bullet(line[r.start + l..].chars().next().unwrap_or('-'))
            })
        };
        // Above.
        let mut p = ls;
        for _ in 0..500 {
            if p == 0 {
                break;
            }
            let pe = p - 1;
            let ps = self.text[..pe].rfind('\n').map_or(0, |i| i + 1);
            let line = &self.text[ps..pe];
            p = ps;
            if line.trim().is_empty() {
                continue;
            }
            let toks = line_tokens(line);
            match toks.last() {
                Some(t @ Tok::Marker { lead: l, .. }) if *l == lead => return style(line, t, true),
                Some(Tok::Marker { lead: l, .. }) if *l < lead => break,
                Some(Tok::Marker { .. }) => continue,
                _ if leading_ws(line) > lead => continue,
                _ => break,
            }
        }
        // Below.
        let mut p = le;
        for _ in 0..500 {
            if p >= self.text.len() {
                break;
            }
            let ns = p + 1;
            let ne = self.text[ns..].find('\n').map_or(self.text.len(), |i| ns + i);
            let line = &self.text[ns..ne];
            p = ne;
            if line.trim().is_empty() {
                continue;
            }
            let toks = line_tokens(line);
            match toks.last() {
                Some(t @ Tok::Marker { lead: l, .. }) if *l == lead => return style(line, t, false),
                Some(Tok::Marker { lead: l, .. }) if *l < lead => break,
                Some(Tok::Marker { .. }) => continue,
                _ if leading_ws(line) > lead => continue,
                _ => break,
            }
        }
        None
    }

    /// Auto-closing pairs for one typed character; true when handled.
    fn try_pair(&mut self, c: char) -> bool {
        let (lo, hi) = self.ed.range();
        if lo != hi {
            let Some((c, cl)) = wide_pair(c).or_else(|| closer_of(c).or_else(|| WRAPPERS.contains(&c).then_some(c)).map(|cl| (c, cl))) else { return false };
            let inner = self.text[lo..hi].to_string();
            let open = c.len_utf8();
            self.replace(lo..hi, &format!("{c}{inner}{cl}"), lo + open, false);
            self.ed.anchor = lo + open;
            self.ed.focus = lo + open + inner.len();
            self.relayout();
            return true;
        }
        let next = self.text[lo..].chars().next();
        let prev = self.text[..lo].chars().next_back();
        // Typing the closer that is already there steps over it.
        if is_closer(c) && next == Some(c) {
            self.move_to(lo + c.len_utf8(), false, Affinity::Downstream);
            return true;
        }
        let Some(cl) = closer_of(c) else { return false };
        if !self.auto_pair_wide && wide_pair(c).is_some() {
            return false;
        }
        // Only before whitespace, a closer or punctuation; quotes not right after a letter (don't).
        let next_ok = next.is_none_or(|n| n.is_whitespace() || is_closer(n) || ",.;:!?，。；：！？、".contains(n));
        let prev_ok = cl != c || prev.is_none_or(|p| !(p.is_alphanumeric() || p == c));
        if !(next_ok && prev_ok) {
            return false;
        }
        self.replace(lo..lo, &format!("{c}{cl}"), lo + c.len_utf8(), false);
        true
    }

    // -----------------------------------------------------------------------
    // Table structure
    // -----------------------------------------------------------------------

    /// (row, column, rows, columns) of the cell holding the caret; row 0 is the header.
    pub fn table_state(&self) -> Option<(usize, usize, usize, usize)> {
        let t = self.table_at(self.ed.focus)?;
        Some((t.ri, t.ci, t.rows.len(), t.rows[0].1.len()))
    }

    /// (columns, rows) the merged cell holding the caret covers ((1, 1): not merged); None
    /// outside a table.
    pub fn table_span(&self) -> Option<(usize, usize)> {
        let t = self.table_at(self.ed.focus)?;
        let n = t.rows[0].1.len().max(1);
        let (_, _, cs, rs) = t.owner(t.ri, t.ci.min(n - 1));
        Some((cs, rs))
    }

    /// Alignment of the caret's column as the matching `table_op::ALIGN_*` code; None outside a table.
    pub fn table_align(&self) -> Option<u32> {
        let p = self.ed.focus;
        let t = self.table_at(p)?;
        let b = self.doc.blocks.iter().find(|b| b.range.start <= p && p <= b.range.end)?;
        let BlockKind::Table { aligns, .. } = &b.kind else { return None };
        Some(match aligns.get(t.ci).copied().unwrap_or(Align::None) {
            Align::Left => table_op::ALIGN_LEFT,
            Align::Center => table_op::ALIGN_CENTER,
            Align::Right => table_op::ALIGN_RIGHT,
            Align::None => table_op::ALIGN_NONE,
        })
    }

    /// Whether the caret's column (the first column of the merged cell holding the caret) is
    /// written not to wrap (`:==`); None outside a table and in Joplin mode, which does not read `=`.
    pub fn table_nowrap(&self) -> Option<bool> {
        if self.joplin {
            return None;
        }
        let p = self.ed.focus;
        let t = self.table_at(p)?;
        let b = self.doc.blocks.iter().find(|b| b.range.start <= p && p <= b.range.end)?;
        let BlockKind::Table { aligns, nowrap, .. } = &b.kind else { return None };
        let (_, oc, _, _) = t.owner(t.ri, t.ci.min(aligns.len().saturating_sub(1)));
        Some(nowrap.get(oc).copied().unwrap_or(false))
    }

    /// `table_op::TOGGLE_NOWRAP`: swaps `-` and `=` in the caret column's cell of the delimiter
    /// row, keeping its colons and spacing; one undo step, the selection stays.
    fn toggle_table_nowrap(&mut self) -> bool {
        let Some(now) = self.table_nowrap() else { return false };
        let p = self.ed.focus;
        let Some(t) = self.table_at(p) else { return false };
        let n = t.rows[0].1.len().max(1);
        let (_, oc, _, _) = t.owner(t.ri, t.ci.min(n - 1));
        // The delimiter row: the line after the header's.
        let start = (t.rows[0].0.end + 1).min(self.text.len());
        let end = self.text[start..].find('\n').map_or(self.text.len(), |i| start + i).min(t.end.max(start));
        let line = &self.text[start..end];
        // After the container's prefix (`> `, a list's indent): an optional leading `|`, then cells.
        let Some(first) = line.find(['|', '-', '=', ':']) else { return false };
        let from = first + usize::from(line.as_bytes()[first] == b'|');
        let mut at = from;
        let mut cell = None;
        for (k, seg) in line[from..].split('|').enumerate() {
            if k == oc {
                cell = Some(start + at..start + at + seg.len());
                break;
            }
            at += seg.len() + 1;
        }
        let Some(r) = cell else { return false };
        let (from_c, to_c) = if now { ('=', "-") } else { ('-', "=") };
        let with = self.text[r.clone()].replace(from_c, to_c);
        if with == self.text[r.clone()] {
            return false;
        }
        let (anchor, focus) = (self.ed.anchor, self.ed.focus);
        self.replace(r, &with, focus, false);
        // The same length: every position stays.
        if let Some(c) = self.ed.undo.last_mut() {
            c.sel_after = (anchor, focus);
        }
        self.ed.anchor = anchor;
        self.relayout();
        true
    }

    /// Inserts / deletes a row or column, moves one, sets a column's alignment, or merges /
    /// splits cells. The table's source is written out again (cell contents kept verbatim) as one
    /// undo step. Rows / columns go before or after the whole merged cell holding the caret; a
    /// merged cell grows when a row / column is inserted inside it and keeps its text when its
    /// first row / column is deleted. A row / column under a merged cell does not move.
    pub fn table_op(&mut self, op: u32) -> bool {
        self.ed.open_line = None;
        use table_op::*;
        if !self.editable {
            return false;
        }
        if op == TOGGLE_NOWRAP {
            return self.toggle_table_nowrap();
        }
        let p = self.ed.focus;
        let Some(t) = self.table_at(p) else { return false };
        let Some(b) = self.doc.blocks.iter().find(|b| b.range.start <= p && p <= b.range.end) else { return false };
        let BlockKind::Table { aligns, nowrap, rows } = &b.kind else { return false };
        let range = b.range.clone();
        let mut aligns = aligns.clone();
        // Columns that do not wrap (`:==`) keep that as they move.
        let mut nowrap = nowrap.clone();
        nowrap.resize(aligns.len(), false);
        let n = aligns.len();
        let mut m = TableModel { cells: Vec::new(), rows: rows.len(), cols: n };
        for (r, row) in rows.iter().enumerate() {
            for (c, &(cs, rs)) in t.spans[r].iter().enumerate() {
                if cs > 0 {
                    let text = row.cells.get(c).map_or(String::new(), |x| self.text[x.content.clone()].to_string());
                    m.cells.push((r, c, cs as usize, rs as usize, text));
                }
            }
        }
        let (or, oc, ocs, ors) = t.owner(t.ri, t.ci.min(n.saturating_sub(1)));
        // The caret's cell after the change (row, column).
        let (mut ri, mut ci) = (or, oc);
        let me = m.cell_at(or, oc).unwrap_or(0);
        match op {
            ROW_ABOVE | ROW_BELOW => {
                let at = if op == ROW_ABOVE { or.max(1) } else { or + ors };
                for x in &mut m.cells {
                    if x.0 >= at {
                        x.0 += 1;
                    } else if x.0 + x.3 > at {
                        x.3 += 1;
                    }
                }
                m.rows += 1;
                ri = at;
            }
            COL_LEFT | COL_RIGHT => {
                let at = if op == COL_LEFT { oc } else { oc + ocs };
                for x in &mut m.cells {
                    if x.1 >= at {
                        x.1 += 1;
                    } else if x.1 + x.2 > at {
                        x.2 += 1;
                    }
                }
                m.cols += 1;
                aligns.insert(at.min(aligns.len()), Align::None);
                nowrap.insert(at.min(nowrap.len()), false);
                ci = at;
            }
            DELETE_ROW => {
                let d = t.ri;
                if d == 0 || m.rows < 2 {
                    return false;
                }
                m.cells.retain(|x| !(x.0 == d && x.3 == 1));
                for x in &mut m.cells {
                    if x.0 > d {
                        x.0 -= 1;
                    } else if x.0 + x.3 > d {
                        x.3 -= 1;
                    }
                }
                m.rows -= 1;
                ri = d.min(m.rows - 1);
            }
            DELETE_COL => {
                let d = t.ci.min(n.saturating_sub(1));
                if n < 2 {
                    return false;
                }
                m.cells.retain(|x| !(x.1 == d && x.2 == 1));
                for x in &mut m.cells {
                    if x.1 > d {
                        x.1 -= 1;
                    } else if x.1 + x.2 > d {
                        x.2 -= 1;
                    }
                }
                m.cols -= 1;
                aligns.remove(d);
                nowrap.remove(d);
                ci = d.min(n - 2);
            }
            // The header row stays first: it cannot move, and no row moves above it.
            MOVE_ROW_UP | MOVE_ROW_DOWN => {
                let to = if op == MOVE_ROW_UP { or.checked_sub(1).filter(|&r| r >= 1 && or >= 2) } else { (or >= 1 && or + 1 < m.rows).then_some(or + 1) };
                let Some(to) = to else { return false };
                if m.spans_touch(true, or, to) {
                    return false;
                }
                for x in &mut m.cells {
                    if x.0 == or {
                        x.0 = to;
                    } else if x.0 == to {
                        x.0 = or;
                    }
                }
                ri = to;
            }
            MOVE_COL_LEFT | MOVE_COL_RIGHT => {
                let to = if op == MOVE_COL_LEFT { oc.checked_sub(1) } else { (oc + 1 < n).then_some(oc + 1) };
                let Some(to) = to else { return false };
                if m.spans_touch(false, oc, to) {
                    return false;
                }
                for x in &mut m.cells {
                    if x.1 == oc {
                        x.1 = to;
                    } else if x.1 == to {
                        x.1 = oc;
                    }
                }
                aligns.swap(oc, to);
                nowrap.swap(oc, to);
                ci = to;
            }
            ALIGN_LEFT => aligns[oc] = Align::Left,
            ALIGN_CENTER => aligns[oc] = Align::Center,
            ALIGN_RIGHT => aligns[oc] = Align::Right,
            ALIGN_NONE => aligns[oc] = Align::None,
            // Merging takes in the cells along the merged cell's right / bottom edge; it fails
            // when one of them reaches past that edge. Their text is kept, after a line break.
            MERGE_RIGHT | MERGE_DOWN => {
                let right = op == MERGE_RIGHT;
                let (c2, r2) = (oc + ocs, or + ors);
                // Cells reaching into the column right of / the row below the merged cell.
                let inside = |x: &(usize, usize, usize, usize, String)| {
                    if right {
                        x.1 <= c2 && c2 < x.1 + x.2 && x.0 < r2 && or < x.0 + x.3
                    } else {
                        x.0 <= r2 && r2 < x.0 + x.3 && x.1 < c2 && oc < x.1 + x.2
                    }
                };
                let edge_ok = if right { c2 < n } else { or >= 1 && r2 < m.rows };
                if !edge_ok {
                    return false;
                }
                let fits = |x: &(usize, usize, usize, usize, String)| {
                    if right { x.2 == 1 && x.0 >= or && x.0 + x.3 <= r2 } else { x.3 == 1 && x.1 >= oc && x.1 + x.2 <= c2 }
                };
                if m.cells.iter().any(|x| inside(x) && !fits(x)) {
                    return false;
                }
                let mut taken: Vec<_> = m.cells.iter().filter(|x| inside(x)).cloned().collect();
                taken.sort_by_key(|x| (x.0, x.1));
                m.cells.retain(|x| !inside(x));
                let me = m.cell_at(or, oc).unwrap_or(0);
                for x in taken.into_iter().filter(|x| !x.4.is_empty()) {
                    let text = &mut m.cells[me].4;
                    if !text.is_empty() {
                        text.push_str("<br>");
                    }
                    text.push_str(&x.4);
                }
                if right {
                    m.cells[me].2 += 1;
                } else {
                    m.cells[me].3 += 1;
                }
            }
            UNMERGE => {
                if ocs == 1 && ors == 1 {
                    return false;
                }
                m.cells[me].2 = 1;
                m.cells[me].3 = 1;
            }
            _ => return false,
        }
        let grid = m.grid();
        // The caret goes to the cell holding (ri, ci).
        let (ri, ci) = m.cell_at(ri, ci).map_or((ri, ci), |k| (m.cells[k].0, m.cells[k].1));
        let mut out = String::new();
        let mut caret = range.start;
        for (r, row) in grid.iter().enumerate() {
            if r > 0 {
                out.push('\n');
            }
            out.push('|');
            for (c, cell) in row.iter().enumerate() {
                out.push(' ');
                if r == ri && c == ci {
                    caret = range.start + out.len() + cell.len();
                }
                out.push_str(cell);
                out.push_str(" |");
            }
            if r == 0 {
                out.push_str("\n|");
                for (a, nw) in aligns.iter().zip(&nowrap) {
                    let line = if *nw { "===" } else { "---" };
                    out.push_str(&match a {
                        Align::Left => format!(" :{line} |"),
                        Align::Center => format!(" :{line}: |"),
                        Align::Right => format!(" {line}: |"),
                        Align::None => format!(" {line} |"),
                    });
                }
            }
        }
        self.replace(range, &out, caret, false);
        true
    }

    // -----------------------------------------------------------------------
    // Find and replace
    // -----------------------------------------------------------------------

    /// Highlights every match of `q` in the text as shown (findtext.rs: also across formatting,
    /// never in hidden markers or link addresses) and selects the first one at or after the
    /// selection. Returns the number of matches.
    pub fn find(&mut self, q: &str, case: bool) -> usize {
        self.find_in(q, case, false)
    }

    /// The matches of a search, as shown or in the source: (ranges, the pieces each shows).
    pub(crate) fn find_matches_for(&self, q: &str, case: bool, source: bool) -> (Vec<Range<usize>>, Vec<Vec<Range<usize>>>) {
        if source {
            let m = find_matches(&self.text, q, case);
            let p = m.iter().map(|r| vec![r.clone()]).collect();
            (m, p)
        } else {
            crate::findtext::find_shown(self, q, case).into_iter().map(|f| (f.range, f.pieces)).unzip()
        }
    }

    /// [`find`](Self::find), or with `source` in the Markdown source itself (markers, link
    /// addresses and all).
    pub fn find_in(&mut self, q: &str, case: bool, source: bool) -> usize {
        if q.is_empty() {
            self.ed.find = None;
            self.relayout();
            return 0;
        }
        let (matches, pieces) = self.find_matches_for(q, case, source);
        let n = matches.len();
        let lo = self.ed.range().0;
        let first = matches.iter().find(|m| m.start >= lo).or(matches.first()).cloned();
        self.ed.find = Some(Find { query: q.to_string(), case, source, matches, pieces });
        if let Some(m) = first {
            self.ed.anchor = m.start;
            self.ed.focus = m.end;
        }
        self.relayout();
        n
    }

    pub fn find_next(&mut self, back: bool) -> bool {
        let Some(f) = &self.ed.find else { return false };
        let (lo, hi) = self.ed.range();
        let m = if back {
            f.matches.iter().rev().find(|m| m.end <= lo).or(f.matches.last())
        } else {
            f.matches.iter().find(|m| m.start >= hi && !(m.start == lo && m.end == hi)).or(f.matches.first())
        };
        let Some(m) = m.cloned() else { return false };
        self.ed.anchor = m.start;
        self.ed.focus = m.end;
        self.relayout();
        true
    }

    /// (number of matches, index of the selected match).
    pub fn find_status(&self) -> (usize, Option<usize>) {
        let Some(f) = &self.ed.find else { return (0, None) };
        let (lo, hi) = self.ed.range();
        (f.matches.len(), f.matches.iter().position(|m| m.start == lo && m.end == hi))
    }

    /// Replaces the selected match (then selects the next) or every match (one undo step).
    pub fn replace_found(&mut self, with: &str, all: bool) -> usize {
        if !self.editable {
            return 0;
        }
        let Some(f) = self.ed.find.clone() else { return 0 };
        if all {
            if f.matches.is_empty() {
                return 0;
            }
            let mut out = String::with_capacity(self.text.len());
            let mut last = 0;
            for (m, pieces) in f.matches.iter().zip(&f.pieces) {
                out.push_str(&self.text[last..m.start]);
                // Across hidden markers: only what is shown is replaced, the markers stay.
                out.push_str(&crate::findtext::replacement(&self.text, &crate::findtext::Found { range: m.clone(), pieces: pieces.clone() }, with));
                last = m.end;
            }
            out.push_str(&self.text[last..]);
            let caret = self.ed.focus.min(out.len());
            let len = self.text.len();
            self.replace(0..len, &out, caret, false);
            return f.matches.len();
        }
        let (lo, hi) = self.ed.range();
        let Some(k) = f.matches.iter().position(|m| m.start == lo && m.end == hi) else {
            self.find_next(false);
            return 0;
        };
        let rep = crate::findtext::replacement(&self.text, &crate::findtext::Found { range: lo..hi, pieces: f.pieces[k].clone() }, with);
        self.replace(lo..hi, &rep, lo + with.len(), false);
        self.find_next(false);
        1
    }

    pub fn clear_find(&mut self) {
        self.ed.find = None;
        self.relayout();
    }

    /// Source ranges of plain prose (no code, formulas, link targets) in blocks intersecting
    /// `y0..y1`, for spell checking. Adjacent pieces are merged. What folding hides (sections,
    /// callouts, `<details>`, hidden `[!hide]` content) is left out: folded blocks take no room,
    /// so a folded document would otherwise put all of its text "in view".
    pub fn prose_ranges(&self, y0: f32, y1: f32) -> Vec<Range<usize>> {
        // The hidden ranges as a sorted union (folds nest), to look up by binary search.
        let mut hidden: Vec<Range<usize>> = self.hidden.clone();
        hidden.sort_unstable_by_key(|h| h.start);
        let mut union: Vec<Range<usize>> = Vec::with_capacity(hidden.len());
        for h in hidden {
            match union.last_mut() {
                Some(l) if h.start <= l.end => l.end = l.end.max(h.end),
                _ => union.push(h),
            }
        }
        let is_hidden = |r: &Range<usize>| {
            let k = union.partition_point(|h| h.start <= r.start);
            k > 0 && r.end <= union[k - 1].end
        };
        let start = self.placed.partition_point(|p| p.y + p.block.height < y0);
        let mut raw = Vec::new();
        for (i, p) in self.placed.iter().enumerate().skip(start) {
            if p.y > y1 {
                break;
            }
            if let Some(b) = self.doc.blocks.get(i).filter(|b| !is_hidden(&b.range)) {
                prose_block(b, &mut raw);
            }
        }
        if !union.is_empty() {
            raw.retain(|r| !is_hidden(r));
        }
        let mut out: Vec<Range<usize>> = Vec::with_capacity(raw.len());
        for r in raw {
            match out.last_mut() {
                Some(l) if l.end == r.start => l.end = r.end,
                _ => out.push(r),
            }
        }
        out
    }

    fn tab(&mut self, back: bool) {
        if self.ed.marked.is_some() {
            return;
        }
        let (lo, hi) = self.ed.range();
        // A selection over several lines: indent / outdent them all by one tab.
        if self.text[lo..hi].contains('\n') && self.table_at(lo).is_none() {
            return self.indent_lines(lo, hi, back);
        }
        if let Some((i, _)) = self.property_value_at(lo) {
            return self.next_property_value(i, back);
        }
        if let Some(t) = self.table_at(lo) {
            return self.table_move(t, if back { -1 } else { 1 }, false);
        }
        let (ls, le) = self.line_bounds(lo);
        let line = self.text[ls..le].to_string();
        let toks = line_tokens(&line);
        if let Some(Tok::Marker { r, lead, ordered, number, delim, task }) = toks.last() {
            // Indent by the item's marker width, or outdent to the parent item's indentation; the
            // item then takes the marker of the items already at that level (above first, then
            // below), else keeps its kind (an ordered item starts at 1).
            let width = if *ordered { number.to_string().len() + 2 } else { 2 };
            let new_lead = if back { self.parent_lead(ls, *lead).unwrap_or(lead.saturating_sub(width)) } else { lead + width };
            if new_lead == *lead {
                return;
            }
            let own_bullet = line[r.start + lead..].chars().next().unwrap_or('-');
            let marker = match self.level_style(ls, le, new_lead) {
                Some(LevelStyle::Bullet(c)) => format!("{c} "),
                Some(LevelStyle::Ordered(n, d)) => format!("{n}{d} "),
                None if *ordered => format!("1{delim} "),
                None => format!("{own_bullet} "),
            };
            let task_box = if *task { &line[r.end - 4..r.end] } else { "" };
            let rep = format!("{}{marker}{task_box}", " ".repeat(new_lead));
            let old_len = r.end - r.start;
            let f = self.ed.focus;
            // A caret in the content keeps its place in the text; one inside the marker goes after it.
            let caret = if f >= ls + r.end { f + rep.len() - old_len } else { ls + r.start + rep.len() };
            return self.replace(ls + r.start..ls + r.end, &rep, caret, false);
        }
        if find_code_line(&self.doc.blocks, lo).is_some() && !back {
            let (lo, hi) = self.ed.range();
            // YAML does not allow tabs for indentation.
            let ins = if self.in_front_matter(lo) { "  " } else { "\t" };
            self.replace(lo..hi, ins, lo + ins.len(), false);
            return;
        }
        // Source mode: Tab types a tab; Shift+Tab takes one indent off the line.
        if self.source_view() {
            if back {
                self.indent_lines(lo, hi, true);
            } else {
                self.replace(lo..hi, "\t", lo + 1, false);
            }
        }
    }

    /// Indents (one tab before each non-empty line) or outdents (one tab or up to 4 spaces off) the
    /// lines lo..hi touch, as one step; the selection follows its text.
    fn indent_lines(&mut self, lo: usize, hi: usize, back: bool) {
        let (start, _) = self.line_bounds(lo);
        // A selection ending at a line's start does not take that line.
        let last = if hi > lo && self.text[..hi].ends_with('\n') { hi - 1 } else { hi };
        let (_, end) = self.line_bounds(last.max(start));
        let old = self.text[start..end].to_string();
        let (mut new, mut shift_lo, mut shift_hi) = (String::with_capacity(old.len() + 16), 0isize, 0isize);
        let mut at = start;
        for (k, line) in old.split('\n').enumerate() {
            if k > 0 {
                new.push('\n');
            }
            let delta: isize = if back {
                let cut = if line.starts_with('\t') { 1 } else { line.bytes().take(4).take_while(|&b| b == b' ').count() };
                new.push_str(&line[cut..]);
                -(cut as isize)
            } else if line.trim().is_empty() {
                new.push_str(line);
                0
            } else {
                new.push('\t');
                new.push_str(line);
                1
            };
            // Positions after this line's start move by its change (one inside a removed indent
            // goes to the line start).
            // (A selection starting at a line start moves with its text, after the new tab: as
            // CodeMirror maps a range's start.)
            if at <= lo {
                shift_lo += if delta < 0 && lo < at + (-delta) as usize { -((lo - at) as isize) } else { delta };
            }
            if at <= hi {
                shift_hi += if delta < 0 && hi < at + (-delta) as usize { -((hi - at) as isize) } else { delta };
            }
            at += line.len() + 1;
        }
        if new == old {
            return;
        }
        let (a, f) = (self.ed.anchor, self.ed.focus);
        let forward = a <= f;
        let nlo = (lo as isize + shift_lo).max(start as isize) as usize;
        let nhi = (hi as isize + shift_hi).max(nlo as isize) as usize;
        self.replace(start..end, &new, nhi, false);
        if forward {
            self.ed.anchor = nlo;
            self.ed.focus = nhi;
        } else {
            self.ed.anchor = nhi;
            self.ed.focus = nlo;
        }
        self.relayout();
    }

    /// From property value `i`: the next (or previous) value edited in the panel; past the last,
    /// out of the panel to the text after it.
    fn next_property_value(&mut self, i: usize, back: bool) {
        let Some((block, _, _, rows)) = self.front_matter_rows() else { return };
        let editable: Vec<(usize, Range<usize>)> = rows.iter().enumerate().filter_map(|(k, r)| r.value_src.clone().map(|v| (k, v))).collect();
        let next = if back { editable.iter().rev().find(|(k, _)| *k < i) } else { editable.iter().find(|(k, _)| *k > i) };
        let p = match next {
            Some((_, v)) => v.end,
            None if back => return,
            None => self.snap((block.end + 1).min(self.text.len()), 1),
        };
        self.set_selection(p, p);
    }

    fn in_front_matter(&self, p: usize) -> bool {
        self.doc.blocks.first().is_some_and(|b| matches!(b.kind, BlockKind::FrontMatter { .. }) && b.range.start <= p && p <= b.range.end)
    }

    fn table_at(&self, p: usize) -> Option<TablePos> {
        for b in &self.doc.blocks {
            if p < b.range.start || p > b.range.end {
                continue;
            }
            let BlockKind::Table { rows, .. } = &b.kind else { return None };
            let rows: Vec<(Range<usize>, Vec<Range<usize>>)> =
                rows.iter().map(|r| (r.line.clone(), r.cells.iter().map(|c| c.content.clone()).collect())).collect();
            let BlockKind::Table { aligns, rows: parsed, .. } = &b.kind else { return None };
            let ri = rows.iter().position(|(line, _)| line.start <= p && p <= line.end)?;
            let cells = &rows[ri].1;
            let ci = cells.iter().position(|c| c.start <= p && p <= c.end).unwrap_or_else(|| {
                cells.iter().rposition(|c| c.end < p).unwrap_or(0)
            });
            let spans = crate::parse::table_spans(parsed, aligns.len(), None);
            return Some(TablePos { rows, end: b.range.end, ri, ci, spans });
        }
        None
    }

    /// Tab / Shift-Tab (`step` ±1, selects the target cell) or Enter (`down`, caret at the end of
    /// the cell below). Past the last row a new empty row is appended. Cells inside a merged one
    /// are skipped.
    fn table_move(&mut self, t: TablePos, step: i32, down: bool) {
        let n = t.rows[0].1.len().max(1);
        let (or, oc, _, rs) = t.owner(t.ri, t.ci.min(n - 1));
        let (mut ri, mut ci) = (or as i64, oc as i64);
        if down {
            ri += rs as i64;
        } else {
            loop {
                ci += step as i64;
                if ci >= n as i64 {
                    ci = 0;
                    ri += 1;
                } else if ci < 0 {
                    ci = n as i64 - 1;
                    ri -= 1;
                }
                if ri < 0 || ri as usize >= t.rows.len() || t.spans[ri as usize][ci as usize].0 > 0 {
                    break;
                }
            }
        }
        if ri < 0 {
            return;
        }
        let (ri, ci) = (ri as usize, ci as usize);
        if ri >= t.rows.len() {
            // After the last line: below the delimiter row in a table of only a header.
            let at = t.end;
            let row = format!("\n|{}", "   |".repeat(n));
            let caret = at + 3 + 4 * ci;
            return self.replace(at..at, &row, caret, false);
        }
        let (ri, ci, _, _) = t.owner(ri, ci);
        let cell = t.rows[ri].1.get(ci).cloned().unwrap_or(t.rows[ri].0.end..t.rows[ri].0.end);
        if down {
            self.move_to(cell.end, false, Affinity::Downstream);
        } else {
            self.ed.anchor = cell.start;
            self.ed.focus = cell.end;
            self.relayout();
        }
    }

    // -----------------------------------------------------------------------
    // Mouse
    // -----------------------------------------------------------------------

    /// Holds what is revealed as it is now (`on`), or reveals at the caret again (`!on`): hosts
    /// call it around a mouse press (before the press, and at the release) so the text does not
    /// move under the pointer while a selection is made. A change of the text ends it.
    pub fn hold_reveal(&mut self, on: bool) {
        if on {
            if self.ed.reveal_hold.is_none() && self.editable {
                self.ed.reveal_hold = Some((self.ed.focus, self.revision));
            }
        } else if self.ed.reveal_hold.take().is_some() {
            self.relayout();
        }
    }

    /// The caret position markers are revealed around: the held one while the mouse is down.
    pub(crate) fn reveal_caret(&self) -> usize {
        match self.ed.reveal_hold {
            Some((p, rev)) if rev == self.revision && p <= self.text.len() => p,
            _ => self.ed.focus,
        }
    }

    pub fn mouse_down(&mut self, x: f32, y: f32, clicks: u32, shift: bool) {
        self.drop_expanded();
        let open = self.ed.open_line.take();
        self.ed.bar_drag = None;
        // Paths that start a selection set their own kind; the rest (arrows, buttons) select nothing.
        self.ed.drag = Drag::None;
        // A wide table's scroll bar.
        if self.bar_press(x, y) {
            return;
        }
        // A heading's fold arrow, or the ⋯ of a folded one. Every press toggles, so a quick second
        // press (clicks == 2) opens what the first one folded.
        if let Some(h) = self.fold_target_at(x, y) {
            if !shift {
                self.toggle_fold(h);
            }
            return;
        }
        // The ▸ / ▾ of a `<details>`.
        if let Some(start) = self.details_at(x, y) {
            if !shift {
                self.toggle_details(start);
            }
            return;
        }
        // The ▸ / ▾ of a foldable callout (callout.rs).
        if let Some(start) = self.callout_at(x, y) {
            if !shift {
                self.toggle_callout(start);
            }
            return;
        }
        // The eye of hidden content (hide.rs): shows or hides it.
        if let Some(start) = self.hide_at(x, y) {
            if !shift {
                self.toggle_hide(start);
            }
            return;
        }
        // Properties panel buttons (collapse, add, delete).
        if let Some(code) = self.button_at(x, y) {
            if clicks == 1 && !shift {
                self.properties_button(code);
            }
            return;
        }
        // Text in an embedded note or an HTML block: selected there (aside.rs).
        if self.aside_press(x, y, clicks, shift) {
            self.ed.drag = Drag::Char;
            self.relayout();
            return;
        }
        let (p, affinity, checkbox, on_text) = self.hit_at(x, y);
        if let Some(bx) = checkbox {
            if clicks == 1 && !shift && self.editable {
                let on = self.text[bx.clone()].contains(' ');
                let (a, f) = (self.ed.anchor, self.ed.focus);
                self.replace(bx, if on { "[x]" } else { "[ ]" }, f, false);
                self.ed.anchor = a;
                return;
            }
        }
        // A click on the open line (drawn as a line), or on the line Enter pushed down below it.
        if clicks <= 1 && !shift && open.is_some_and(|o| self.open_line_kept(o, p, p)) {
            self.ed.open_line = open;
        }
        let p = self.snap(p, 0);
        // How the block under the press looks now: a press on a block drawn whole opens its source.
        let shape = |e: &Self| e.block_index(p).map(|i| (e.placed[i].block.height, e.placed[i].block.places.len()));
        let before = shape(self);
        match clicks {
            0 | 1 => {
                if !shift {
                    self.ed.anchor = p;
                }
                self.ed.focus = p;
                self.ed.affinity = affinity;
                self.ed.drag = Drag::Char;
            }
            2 => {
                let (s, e) = word_at(&self.text, p);
                let (s, e) = (self.snap(s, 1), self.snap(e, -1).max(s));
                self.ed.anchor = s;
                self.ed.focus = e;
                self.ed.drag = Drag::Word(s, e);
            }
            _ => {
                let (s, e) = self.stop_around(p);
                self.ed.anchor = s;
                self.ed.focus = e;
                self.ed.drag = Drag::Line(s, e);
            }
        }
        self.ed.preferred_x = None;
        self.relayout();
        // It did: what was under the pointer moved away (the source is laid out in its place), so a
        // trackpad's few pixels of movement would select from the block's start to wherever the
        // pointer now is in the source. This press selects nothing.
        if clicks <= 1 && !shift && !on_text && shape(self) != before {
            self.ed.drag = Drag::None;
        }
    }

    pub fn mouse_drag(&mut self, x: f32, y: f32) {
        if self.bar_drag(x) || matches!(self.ed.drag, Drag::None) || self.aside_drag(x, y) {
            return;
        }
        let (p, affinity, _) = self.hit(x, y);
        let p = self.snap(p, 0);
        match self.ed.drag.clone() {
            Drag::None => return,
            Drag::Char => {
                self.ed.focus = p;
                self.ed.affinity = affinity;
            }
            Drag::Word(s, e) => {
                let (ws, we) = word_at(&self.text, p);
                if p < s {
                    (self.ed.anchor, self.ed.focus) = (e, ws);
                } else if p > e {
                    (self.ed.anchor, self.ed.focus) = (s, we);
                } else {
                    (self.ed.anchor, self.ed.focus) = (s, e);
                }
            }
            Drag::Line(s, e) => {
                let (ls, le) = self.stop_around(p);
                if p < s {
                    (self.ed.anchor, self.ed.focus) = (e, ls);
                } else {
                    (self.ed.anchor, self.ed.focus) = (s, le.max(e));
                }
            }
        }
        self.relayout();
    }

    fn stop_around(&self, p: usize) -> (usize, usize) {
        self.doc.stops.iter().find(|s| s.start <= p && p <= s.end).map_or((p, p), |s| (s.start, s.end))
    }

    // -----------------------------------------------------------------------
    // Typing and the input method (UTF-16 positions at this boundary)
    // -----------------------------------------------------------------------

    fn u16_range(&self, start: usize, len: usize) -> Range<usize> {
        let (a, b) = crate::text::u16_span_to_u8(&self.text, start, start.saturating_add(len));
        a..b
    }

    /// The host replaces `r` (bytes) with `text` as one undo step (a completion written back, a
    /// find-and-replace of its own); the caret goes after the new text.
    pub fn replace_range(&mut self, r: Range<usize>, text: &str) {
        self.ed.open_line = None;
        let r = floor_boundary(&self.text, r.start.min(self.text.len()))..floor_boundary(&self.text, r.end.min(self.text.len()));
        let caret = r.start + text.len();
        self.replace(r, text, caret, false);
        // A link's address written back (the host's address editor): the caret stays in the link,
        // after its address icon.
        if let Some((part, _)) = self.collapsed_url_at(caret).filter(|(p, _)| p.start < caret && caret < p.end) {
            self.ed.anchor = part.end;
            self.ed.focus = part.end;
            self.relayout();
        }
    }

    /// A custom block's view writes its source back (grapher's "save view"): the block's body is
    /// replaced by `source` as one undo step, keeping container prefixes (`> `, list indents).
    pub fn replace_custom_source(&mut self, id: u32, source: &str) -> bool {
        let Some(frame) = self.custom_frames().into_iter().find(|f| f.id == id) else { return false };
        fn find(blocks: &[Block], p: usize) -> Option<(Range<usize>, Vec<Range<usize>>)> {
            for b in blocks {
                if p < b.range.start || p > b.range.end {
                    continue;
                }
                match &b.kind {
                    BlockKind::Code { open, body, .. } => return Some((open.clone(), body.clone())),
                    BlockKind::Quote { children } | BlockKind::Callout { children, .. } | BlockKind::Footnote { children, .. } => return find(children, p),
                    BlockKind::List { items, .. } => return items.iter().find_map(|it| find(&it.children, p)),
                    _ => return None,
                }
            }
            None
        }
        let Some((open, body)) = find(&self.doc.blocks, frame.src) else { return false };
        let line_start = |p: usize| self.text[..p].rfind('\n').map_or(0, |i| i + 1);
        let (range, prefix, lead) = match (body.first(), body.last()) {
            (Some(f), Some(l)) => (f.start..l.end, self.text[line_start(f.start)..f.start].to_string(), String::new()),
            // An empty block: the source goes on a new line after the opening fence.
            _ => {
                let ls = line_start(open.start);
                let pre: String = self.text[ls..open.start].to_string();
                (open.end..open.end, pre.clone(), format!("\n{pre}"))
            }
        };
        let text = format!("{lead}{}", source.split('\n').collect::<Vec<_>>().join(&format!("\n{prefix}")));
        let caret = self.ed.focus.min(range.start);
        self.replace(range, &text, caret, false);
        true
    }

    /// Inserts typed or committed text. `repl` (UTF-16 start, length) overrides the target.
    pub fn insert_text(&mut self, s: &str, repl: Option<(usize, usize)>) {
        self.drop_open_line_for_typing();
        self.ed.aside = None;
        if !self.editable {
            return;
        }
        let s = s.replace("\r\n", "\n").replace('\r', "\n");
        // A property value is one line: pasted line breaks become spaces.
        let s = if s.len() > 1 && s.contains('\n') && self.property_value_at(self.ed.range().0).is_some() { s.replace('\n', " ") } else { s };
        if let Some(m) = self.ed.marked.take() {
            let target = repl.map(|(a, l)| self.u16_range(a, l)).unwrap_or(m);
            let (at, orig, sel_before) = self.ed.compose.take().unwrap_or((target.start, String::new(), (self.ed.anchor, self.ed.focus)));
            self.shift_folds(target.start, target.len(), &s);
            self.text.replace_range(target.clone(), &s);
            let caret = target.start + s.len();
            if at <= caret {
                let inserted = self.text[at..caret].to_string();
                self.ed.undo.push(Change { at, removed: orig, inserted, sel_before, sel_after: (caret, caret), typing: false, time: Instant::now() });
            }
            self.ed.redo.clear();
            self.revision += 1;
            self.reparse();
            self.ed.anchor = caret;
            self.ed.focus = caret;
            self.relayout();
            return;
        }
        self.ed.compose = None;
        // However it arrives (key command, input method commit, insertText), a lone newline is
        // Enter: list / quote continuation, table navigation, fence completion.
        if s == "\n" && repl.is_none() {
            return self.newline();
        }
        if repl.is_none() {
            let mut it = s.chars();
            if let (Some(c), None) = (it.next(), it.next()) {
                if self.markdown_shortcut(c) {
                    return;
                }
                if self.auto_pair && self.try_pair(c) {
                    return;
                }
            }
        }
        // A multi-line paste inside a quote stays inside it: every new line gets the `> ` prefix.
        let s = if s.contains('\n') && repl.is_none() { self.quote_continued(&s) } else { s };
        let target = repl.map(|(a, l)| self.u16_range(a, l)).unwrap_or_else(|| {
            let (lo, hi) = self.ed.range();
            lo..hi
        });
        let s = if self.table_at(target.start).is_some() { s.replace('|', "\\|").replace('\n', " ") } else { s };
        let typing = target.is_empty() && s.chars().count() == 1;
        let caret = target.start + s.len();
        self.replace(target, &s, caret, typing);
    }

    /// The input method's in-progress text: it goes into the source (underlined) right away.
    pub fn set_marked_text(&mut self, s: &str, sel: (usize, usize), repl: Option<(usize, usize)>) {
        self.drop_open_line_for_typing();
        if !self.editable {
            return;
        }
        let target = if let Some((a, l)) = repl {
            self.u16_range(a, l)
        } else if let Some(m) = self.ed.marked.clone() {
            m
        } else {
            let (lo, hi) = self.ed.range();
            lo..hi
        };
        if self.ed.compose.is_none() {
            self.ed.compose = Some((target.start, self.text[target.clone()].to_string(), (self.ed.anchor, self.ed.focus)));
        }
        let removed = self.text[target.clone()].to_string();
        self.shift_folds(target.start, target.len(), s);
        self.text.replace_range(target.clone(), s);
        // The composition and the caret first: should parsing or layout fail, the text in the
        // source is still the input method's (it replaces it next time), not plain typed text.
        if s.is_empty() {
            self.ed.marked = None;
            self.ed.anchor = target.start;
            self.ed.focus = target.start;
        } else {
            self.ed.marked = Some(target.start..target.start + s.len());
            self.ed.anchor = target.start + u16_to_u8(s, sel.0);
            self.ed.focus = target.start + u16_to_u8(s, sel.0 + sel.1);
        }
        self.ed.redo.clear();
        self.reparse_edit(target.start, &removed, s);
        self.relayout();
    }

    /// Accepts the composition as it is.
    pub fn unmark_text(&mut self) {
        if let Some(m) = self.ed.marked.take() {
            if let Some((at, orig, sel_before)) = self.ed.compose.take() {
                if at <= m.end {
                    let inserted = self.text[at..m.end].to_string();
                    self.ed.undo.push(Change { at, removed: orig, inserted, sel_before, sel_after: (m.end, m.end), typing: false, time: Instant::now() });
                }
            }
        }
        self.ed.compose = None;
        self.relayout();
    }

    pub fn selected_range_u16(&self) -> (usize, usize) {
        let (lo, hi) = self.ed.range();
        let a = u8_to_u16(&self.text, lo);
        (a, u8_to_u16(&self.text, hi) - a)
    }

    pub fn marked_range_u16(&self) -> Option<(usize, usize)> {
        let m = self.ed.marked.clone()?;
        let a = u8_to_u16(&self.text, m.start);
        Some((a, u8_to_u16(&self.text, m.end) - a))
    }

    pub fn set_selected_range_u16(&mut self, start: usize, len: usize) {
        let r = self.u16_range(start, len);
        self.set_selection(r.start, r.end);
    }

    /// UTF-8 byte range for a UTF-16 range (for substring requests).
    pub fn range_u8(&self, start: usize, len: usize) -> Range<usize> {
        self.u16_range(start, len)
    }

    /// First rectangle of a UTF-16 range (the caret rectangle for an empty one): where the input
    /// method puts its candidate window.
    pub fn first_rect_u16(&mut self, start: usize, len: usize) -> Option<(f32, f32, f32, f32)> {
        let r = self.u16_range(start, len);
        if r.start < r.end {
            if let Some(first) = self.range_rects(r.start, r.end, f32::MIN, f32::MAX).into_iter().next() {
                return Some(first);
            }
        }
        self.caret_rect(r.start, self.ed.affinity)
    }

    pub fn index_at_u16(&mut self, x: f32, y: f32) -> usize {
        let (p, _, _) = self.hit(x, y);
        u8_to_u16(&self.text, p)
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn click_on_empty_line_left_by_enter_at_line_start() {
        // "i i i i‸asdad" Enter, Enter at the start of "asdad": the empty line between the two
        // paragraphs is drawn as a line; a click on it puts the caret there (UniReader report).
        let mut e = Engine::new(false, 15.0);
        e.editable = true;
        e.set_text("i i i iasdad\ndasda".into());
        e.layout(600.0);
        e.set_selection(7, 7);
        e.command(cmd::NEWLINE);
        e.command(cmd::NEWLINE);
        assert_eq!(e.source(), "i i i i\n\nasdad\ndasda");
        assert_eq!(e.ed.focus, 9);
        let top = e.caret_rect(0, Affinity::Downstream).unwrap();
        let mid = e.caret_rect(8, Affinity::Downstream).expect("the empty line has a place");
        let low = e.caret_rect(9, Affinity::Downstream).unwrap();
        assert!(top.1 + top.3 <= mid.1 + 0.5 && mid.1 + mid.3 <= low.1 + 0.5, "{top:?} {mid:?} {low:?}");
        e.mouse_down(mid.0 + 2.0, mid.1 + mid.3 / 2.0, 1, false);
        assert_eq!((e.ed.anchor, e.ed.focus), (8, 8));
        e.insert_text("x", None);
        assert_eq!(e.source(), "i i i i\nx\nasdad\ndasda");
        // Clicking elsewhere afterwards: an empty line between two paragraphs is only the gap.
        e.set_text("a\n\nb".into());
        e.layout(600.0);
        e.set_selection(3, 3);
        let r = e.caret_rect(3, Affinity::Downstream).unwrap();
        e.mouse_down(r.0, r.1 - 1.0, 1, false);
        assert_ne!(e.ed.focus, 2);
    }

    #[test]
    fn host_replacements_are_one_undo_step() {
        let mut e = Engine::new(false, 15.0);
        e.editable = true;
        e.set_text("see [[No".into());
        e.layout(600.0);
        e.replace_range(4..8, "[[Note]]");
        assert_eq!(e.source(), "see [[Note]]");
        assert_eq!(e.ed.focus, 12);
        assert!(e.undo());
        assert_eq!(e.source(), "see [[No");
        // A custom block in a quote writes its source back with the quote prefix kept.
        e.customs.register("anim");
        e.set_text("> ```anim\n> a\n> ```\n".into());
        e.layout(600.0);
        while let Some((id, _)) = e.customs.next_request() {
            e.customs.set_height(id, 50.0);
        }
        e.layout(600.0);
        let id = e.custom_frames()[0].id;
        assert!(e.replace_custom_source(id, "x\ny"));
        assert_eq!(e.source(), "> ```anim\n> x\n> y\n> ```\n");
        assert!(e.undo());
        assert_eq!(e.source(), "> ```anim\n> a\n> ```\n");
    }

    #[test]
    fn table_align_reports_the_caret_column() {
        let mut e = Engine::new(false, 15.0);
        e.editable = true;
        let src = "| a | b | c |\n|:--|:-:|---|\n| 1 | 2 | 3 |";
        e.set_text(src.into());
        e.layout(600.0);
        let at = |e: &mut Engine, s: &str| {
            let p = src.find(s).unwrap();
            e.set_selection(p, p);
            e.table_align()
        };
        assert_eq!(at(&mut e, "1"), Some(table_op::ALIGN_LEFT));
        assert_eq!(at(&mut e, "2"), Some(table_op::ALIGN_CENTER));
        assert_eq!(at(&mut e, "3"), Some(table_op::ALIGN_NONE));
        e.set_text("text".into());
        assert_eq!(e.table_align(), None);
    }

    #[test]
    fn toggling_a_column_that_does_not_wrap_changes_only_its_delimiter() {
        let mut e = Engine::new(false, 15.0);
        e.editable = true;
        let src = "前\n\n|a|b|c|d|\n|:--|:-:|--:|---|\n|1|2|3|4|\n";
        e.set_text(src.into());
        e.layout(600.0);
        let mut toggle = |e: &mut Engine, cell: &str, want: &str| {
            let p = e.source().find(cell).unwrap();
            e.set_selection(p, p + 1);
            let was = e.table_nowrap().unwrap();
            assert!(e.table_op(table_op::TOGGLE_NOWRAP));
            assert_eq!(e.source(), want);
            assert_eq!(e.ed.range(), (p, p + 1), "the selection stays");
            assert_eq!(e.table_nowrap(), Some(!was), "every column `=` is still a table");
        };
        toggle(&mut e, "1", "前\n\n|a|b|c|d|\n|:==|:-:|--:|---|\n|1|2|3|4|\n");
        toggle(&mut e, "b", "前\n\n|a|b|c|d|\n|:==|:=:|--:|---|\n|1|2|3|4|\n");
        toggle(&mut e, "3", "前\n\n|a|b|c|d|\n|:==|:=:|==:|---|\n|1|2|3|4|\n");
        toggle(&mut e, "4", "前\n\n|a|b|c|d|\n|:==|:=:|==:|===|\n|1|2|3|4|\n");
        toggle(&mut e, "1", "前\n\n|a|b|c|d|\n|:--|:=:|==:|===|\n|1|2|3|4|\n");
        // One undo step each, and the layout follows.
        assert!(e.undo());
        assert_eq!(e.table_nowrap(), Some(true));
        // No outer bars, a merged cell (its first column).
        let mut q = Engine::new(false, 15.0);
        q.editable = true;
        q.set_text("a | b\n--- | :--\nx | y\n".into());
        let y = q.source().find('y').unwrap();
        q.set_selection(y, y);
        assert!(q.table_op(table_op::TOGGLE_NOWRAP));
        assert_eq!(q.source(), "a | b\n--- | :==\nx | y\n");
        let mut m = Engine::new(false, 15.0);
        m.editable = true;
        m.set_text("| a | b | c |\n|---|---|---|\n| 合并 | < | 3 |\n".into());
        let x = m.source().find("合并").unwrap();
        m.set_selection(x, x);
        assert!(m.table_op(table_op::TOGGLE_NOWRAP));
        assert_eq!(m.source(), "| a | b | c |\n|===|---|---|\n| 合并 | < | 3 |\n");
        // Outside a table, and Joplin (no `=` there): nothing.
        m.set_selection(0, 0);
        m.set_text("text".into());
        assert_eq!(m.table_nowrap(), None);
        assert!(!m.table_op(table_op::TOGGLE_NOWRAP));
    }
    use super::*;

    fn engine(text: &str) -> Engine {
        let mut e = Engine::new(false, 15.0);
        e.editable = true;
        e.set_text(text.to_string());
        e.layout(600.0);
        e
    }

    fn type_str(e: &mut Engine, s: &str) {
        for c in s.chars() {
            e.insert_text(&c.to_string(), None);
        }
    }

    #[test]
    fn typing_newlines_and_undo() {
        let mut e = engine("");
        type_str(&mut e, "abc");
        e.command(cmd::NEWLINE);
        type_str(&mut e, "d");
        assert_eq!(e.source(), "abc\nd");
        assert!(e.undo());
        assert_eq!(e.source(), "abc\n");
        assert!(e.undo());
        assert!(e.undo());
        assert_eq!(e.source(), "");
        assert!(e.redo());
        assert_eq!(e.source(), "abc");
    }

    /// The checkboxes drawn on their own (not a task list's): (source range, centre).
    fn inline_boxes(e: &Engine) -> Vec<(std::ops::Range<usize>, (f32, f32))> {
        let mut out = Vec::new();
        for p in &e.placed {
            for t in &p.block.targets {
                if t.kind == crate::layout::TargetKind::Checkbox {
                    out.push((p.src.start + t.src.start..p.src.start + t.src.end, (e.content_x + t.x + t.w / 2.0, p.y + t.y + t.h / 2.0)));
                }
            }
        }
        out
    }

    #[test]
    fn table_columns_written_with_equals_do_not_wrap() {
        let long = "一段很长很长的说明文字，".repeat(6);
        let src = format!("| 名称 | 说明 |\n|:==|---|\n| 牛顿第二定律的完整名称写在这里 | {long} |\n");
        let doc = crate::parse::parse_document(&src);
        let BlockKind::Table { aligns, nowrap, .. } = &doc.blocks[0].kind else { panic!("{:?}", doc.blocks[0].kind) };
        assert_eq!((aligns.clone(), nowrap.clone()), (vec![Align::Left, Align::None], vec![true, false]));
        // Joplin reads GFM: not a table.
        assert!(!crate::parse::with_joplin(true, || matches!(crate::parse::parse_document(&src).blocks[0].kind, BlockKind::Table { .. })));
        // Laid out narrow: the first column's cells are one line each, the second wraps.
        let lines = |e: &mut Engine, text: &str| -> usize {
            let at = e.source().find(text).unwrap();
            let mut ys: Vec<i32> = e.range_rects(at, at + text.len(), 0.0, 1e6).iter().map(|r| r.1 as i32).collect();
            ys.dedup();
            ys.len()
        };
        let mut e = engine(&src);
        e.layout(360.0);
        assert_eq!(lines(&mut e, "牛顿第二定律的完整名称写在这里"), 1, "one line");
        assert!(lines(&mut e, &long) > 1, "the other column wraps");
        assert_eq!(e.placed[0].block.scrolls.len(), 1, "the table scrolls instead");
        // Without `=` the first column wraps.
        let plain = src.replace("|:==|", "|:--|");
        let mut p = engine(&plain);
        p.layout(360.0);
        assert!(lines(&mut p, "牛顿第二定律的完整名称写在这里") > 1);
        // Table operations keep it with its column.
        e.set_selection(src.find("牛顿").unwrap(), src.find("牛顿").unwrap());
        assert!(e.table_op(table_op::COL_LEFT));
        assert!(e.source().contains("| --- | :=== | --- |"), "{}", e.source());
        let at = e.source().find("牛顿").unwrap();
        e.set_selection(at, at);
        assert!(e.table_op(table_op::ALIGN_CENTER));
        assert!(e.source().contains("| :===: |"), "{}", e.source());
        // HTML.
        let h = crate::html::to_html(&src);
        assert!(h.contains("style=\"text-align:left;white-space:nowrap\""), "{h}");
    }

    #[test]
    fn checkboxes_outside_lists_toggle_in_tables_and_paragraphs() {
        let src = "开头\n\n| 事 | 好了 |\n|---|---|\n| 买菜 | [x] |\n| 做饭 | [ ] |\n\n[ ] 待办 和 完成 [x]\n\na[x] 和 [x](链接) 不是";
        let mut e = engine(src);
        let boxes = inline_boxes(&e);
        let at: Vec<usize> = boxes.iter().map(|b| b.0.start).collect();
        let expect = [src.find("[x] |").unwrap(), src.find("[ ] |").unwrap(), src.find("[ ] 待办").unwrap(), src.find("[x]\n").unwrap()];
        assert_eq!(at, expect, "four boxes, none in `a[x]` or the link");
        // A click toggles the box, the caret stays where it was.
        let (r, (x, y)) = boxes[0].clone();
        e.mouse_down(x, y, 1, false);
        assert_eq!(&e.source()[r.clone()], "[ ]");
        assert_eq!(e.ed.focus, 0);
        let (r, (x, y)) = inline_boxes(&e)[2].clone();
        e.mouse_down(x, y, 1, false);
        assert_eq!(&e.source()[r.clone()], "[x]");
        // With the caret at it, its source shows (no box to click).
        e.set_selection(r.end, r.end);
        e.relayout();
        assert!(inline_boxes(&e).iter().all(|b| b.0 != r), "the box at the caret shows as written");
        // HTML out: a disabled checkbox.
        let h = crate::html::to_html(&e.source());
        assert!(h.contains("<td><input type=\"checkbox\" disabled></td>"), "{h}");
    }

    #[test]
    fn list_continuation_and_exit() {
        let mut e = engine("- [x] one");
        e.command(cmd::DOC_END);
        e.command(cmd::NEWLINE);
        assert_eq!(e.source(), "- [x] one\n- [ ] ");
        e.command(cmd::NEWLINE);
        // Leaving the list adds a blank line, so the next text is a paragraph of its own.
        assert_eq!(e.source(), "- [x] one\n\n");
        assert_eq!(e.ed.focus, e.source().len());
        let mut e = engine("1. a");
        e.command(cmd::DOC_END);
        e.command(cmd::NEWLINE);
        type_str(&mut e, "b");
        assert_eq!(e.source(), "1. a\n2. b");
        // Backspace at the item's content start removes the marker first.
        e.command(cmd::LEFT);
        e.command(cmd::DELETE_BACK);
        assert_eq!(e.source(), "1. a\nb");
    }

    #[test]
    fn enter_after_an_item_with_children_and_in_quotes() {
        // Enter at the end of "1. a" (which has a sub-list): a new item 2 directly below; the caret
        // goes into its empty first line and that line takes up space.
        let src = "1. a\n   - c\n2. b";
        let mut e = engine(src);
        e.set_selection(4, 4);
        let before = e.caret().unwrap();
        e.command(cmd::NEWLINE);
        assert_eq!(e.source(), "1. a\n2. \n   - c\n2. b");
        assert_eq!(e.ed.focus, 8);
        let new_item = e.caret().unwrap();
        assert!(new_item.1 > before.1 + 5.0, "caret did not move to a new line: {before:?} -> {new_item:?}");
        type_str(&mut e, "x");
        assert_eq!(e.source(), "1. a\n2. x\n   - c\n2. b");
        // Enter at the end of a quote line: the new empty "> " line holds the caret.
        let mut e = engine("> a");
        e.command(cmd::DOC_END);
        let before = e.caret().unwrap();
        e.command(cmd::NEWLINE);
        assert_eq!(e.source(), "> a\n> ");
        assert_eq!(e.ed.focus, 6);
        assert!(e.caret().unwrap().1 > before.1 + 5.0);
        type_str(&mut e, "b");
        assert_eq!(e.source(), "> a\n> b");
    }

    #[test]
    fn enter_in_the_sample_list() {
        // The case from the screenshot: Enter at the end of "2. 排版：…" in samples/demo.md.
        let src = include_str!("../../../samples/demo.md");
        let mut e = engine(src);
        let at = src.find("RaTeX 负责公式").unwrap() + "RaTeX 负责公式".len();
        e.set_selection(at, at);
        let before = e.caret().unwrap();
        e.command(cmd::NEWLINE);
        assert!(e.source()[at..].starts_with("\n3. \n   - 表格是真正的网格"), "{:?}", &e.source()[at..at + 30]);
        assert_eq!(e.ed.focus, at + "\n3. ".len());
        let after = e.caret().unwrap();
        assert!(after.1 > before.1 + 10.0 && (after.0 - before.0).abs() > 50.0, "{before:?} -> {after:?}");
        type_str(&mut e, "新的一项");
        assert!(e.source()[at..].starts_with("\n3. 新的一项\n   - 表格"));
    }

    #[test]
    fn newline_as_text_and_shortcuts() {
        // "\n" typed as text (input-method commit) continues the list like the Enter command.
        let src = include_str!("../../../samples/demo.md");
        let mut e = engine(src);
        let at = src.find("RaTeX 负责公式").unwrap() + "RaTeX 负责公式".len();
        e.set_selection(at, at);
        e.insert_text("\n", None);
        e.set_marked_text("deng", (4, 0), None);
        e.insert_text("等等", None);
        assert!(e.source()[at..].starts_with("\n3. 等等\n   - 表格"), "{:?}", &e.source()[at..at + 30]);

        let mut e = engine("- ");
        e.command(cmd::DOC_END);
        type_str(&mut e, "[");
        assert_eq!(e.source(), "- [ ] ");
        type_str(&mut e, "todo");
        e.command(cmd::NEWLINE);
        assert_eq!(e.source(), "- [ ] todo\n- [ ] ");

        let mut e = engine("");
        type_str(&mut e, "[[");
        assert_eq!(e.source(), "[[]]");
        type_str(&mut e, "Note]]");
        assert_eq!(e.source(), "[[Note]]");

        let mut e = engine("```rust");
        e.command(cmd::DOC_END);
        e.command(cmd::NEWLINE);
        assert_eq!(e.source(), "```rust\n\n```");
        assert_eq!(e.ed.focus, 8);
        type_str(&mut e, "fn x() {}");
        e.command(cmd::NEWLINE);
        assert_eq!(e.source(), "```rust\nfn x() {}\n\n```");

        let mut e = engine("> a");
        e.command(cmd::DOC_END);
        e.insert_text("b\nc\nd", None);
        assert_eq!(e.source(), "> ab\n> c\n> d");
    }

    #[test]
    fn leaving_lists_and_quotes_and_renumbering() {
        // Exit after the last item: the typed text is a separate paragraph.
        let mut e = engine("1. a\n2. b");
        e.command(cmd::DOC_END);
        e.command(cmd::NEWLINE);
        e.command(cmd::NEWLINE);
        type_str(&mut e, "text");
        assert_eq!(e.source(), "1. a\n2. b\n\ntext");
        assert!(matches!(e.doc.blocks.last().unwrap().kind, BlockKind::Paragraph(_)));
        // Exit in the middle: blank lines on both sides, the caret line holds the caret.
        let mut e = engine("1. a\n2. b");
        e.set_selection(4, 4);
        e.command(cmd::NEWLINE);
        e.command(cmd::NEWLINE);
        assert_eq!(e.source(), "1. a\n\n\n\n2. b");
        assert_eq!(e.ed.focus, 6);
        assert!(e.caret().is_some());
        // Quote exit.
        let mut e = engine("> a");
        e.command(cmd::DOC_END);
        e.command(cmd::NEWLINE);
        e.command(cmd::NEWLINE);
        type_str(&mut e, "out");
        assert_eq!(e.source(), "> a\n\nout");
        // One blank line between two items only separates them (no caret stop); with a second one
        // the first is a full line the caret can sit on (the last one stays the gap).
        let mut e = engine("- a\n\n- b");
        e.set_selection(4, 4);
        assert_eq!(e.ed.focus, 3);
        let mut e = engine("- a\n\n\n- b");
        e.set_selection(4, 4);
        assert_eq!(e.ed.focus, 4);
        assert!(e.caret().is_some());
        // Tab renumbers: a new nested level starts at 1; Shift-Tab continues the outer numbering.
        let mut e = engine("1. a\n2. b\n3. c");
        e.command(cmd::DOC_END);
        e.command(cmd::TAB);
        assert_eq!(e.source(), "1. a\n2. b\n   1. c");
        e.command(cmd::BACKTAB);
        assert_eq!(e.source(), "1. a\n2. b\n3. c");
        assert_eq!(e.ed.focus, e.source().len());
    }

    #[test]
    fn auto_pairs() {
        let mut e = engine("");
        type_str(&mut e, "f(x)");
        assert_eq!(e.source(), "f(x)");
        type_str(&mut e, " [");
        assert_eq!(e.source(), "f(x) []");
        e.command(cmd::DELETE_BACK);
        assert_eq!(e.source(), "f(x) ");
        type_str(&mut e, "don't （中）");
        assert_eq!(e.source(), "f(x) don't （中）");
        e.set_selection(0, 1);
        type_str(&mut e, "**");
        assert!(e.source().starts_with("**f**(x)"), "{}", e.source());
        assert_eq!(e.selected_text(), "f");
    }

    #[test]
    fn list_soft_newline_and_outdent() {
        let mut e = engine("- a\n  - b");
        e.command(cmd::DOC_END);
        e.command(cmd::NEWLINE);
        assert_eq!(e.source(), "- a\n  - b\n  - ");
        e.command(cmd::NEWLINE);
        assert_eq!(e.source(), "- a\n  - b\n- ");
        type_str(&mut e, "c");
        e.command(cmd::SOFT_NEWLINE);
        type_str(&mut e, "d");
        assert_eq!(e.source(), "- a\n  - b\n- c\n  d");
    }

    #[test]
    fn table_operations() {
        let mut e = engine("| a | b |\n|---|:-:|\n| 1 | 2 |");
        e.set_selection(2, 2);
        assert_eq!(e.table_state(), Some((0, 0, 2, 2)));
        assert!(e.table_op(table_op::COL_RIGHT));
        assert_eq!(e.source(), "| a |  | b |\n| --- | --- | :---: |\n| 1 |  | 2 |");
        assert_eq!(e.table_state(), Some((0, 1, 2, 3)));
        assert!(e.table_op(table_op::ROW_BELOW));
        assert_eq!(e.source(), "| a |  | b |\n| --- | --- | :---: |\n|  |  |  |\n| 1 |  | 2 |");
        assert!(e.table_op(table_op::DELETE_ROW));
        assert!(e.table_op(table_op::ALIGN_RIGHT));
        assert!(e.source().contains("| --- | ---: | :---: |"), "{}", e.source());
        assert!(e.undo());
        assert!(e.source().contains("| --- | --- | :---: |"));
    }

    #[test]
    fn find_and_replace() {
        let mut e = engine("Cat cat CAT dog");
        assert_eq!(e.find("cat", false), 3);
        assert_eq!(e.find_status(), (3, Some(0)));
        assert!(e.find_next(false));
        assert_eq!(e.find_status(), (3, Some(1)));
        assert_eq!(e.replace_found("cow", false), 1);
        assert_eq!(e.source(), "Cat cow CAT dog");
        assert_eq!(e.find_status(), (2, Some(1)));
        assert_eq!(e.replace_found("x", true), 2);
        assert_eq!(e.source(), "x cow x dog");
        assert!(e.undo());
        assert_eq!(e.source(), "Cat cow CAT dog");
    }

    #[test]
    fn caret_skips_hidden_prefixes() {
        let mut e = engine("> one\n> two");
        e.command(cmd::DOC_START);
        assert_eq!(e.ed.focus, 2);
        for _ in 0..4 {
            e.command(cmd::RIGHT);
        }
        // From the end of "one" one step right lands at the start of "two", past "\n> ".
        assert_eq!(e.ed.focus, 8);
        e.command(cmd::DELETE_BACK);
        assert_eq!(e.source(), "> onetwo");
    }

    #[test]
    fn table_tab_and_enter() {
        let mut e = engine("| a | b |\n|---|---|\n| 1 | 2 |");
        e.set_selection(2, 2);
        e.command(cmd::TAB);
        assert_eq!(e.selected_text(), "b");
        e.command(cmd::TAB);
        assert_eq!(e.selected_text(), "1");
        e.command(cmd::TAB);
        e.command(cmd::TAB);
        // Past the last cell: a new row.
        assert_eq!(e.source(), "| a | b |\n|---|---|\n| 1 | 2 |\n|   |   |");
        type_str(&mut e, "x|y");
        assert!(e.source().ends_with("| x\\|y  |   |"), "{}", e.source());
    }

    #[test]
    fn typing_in_a_table_delimiter_row_after_a_paragraph() {
        // The incremental parse took only the paragraph: the table below could start or end
        // elsewhere (debug builds check it against a whole parse).
        for (src, at) in [("<\n#12\t]| a | b |\n|---|---|\n]()\n", "|---"), ("x\n| a | b |\n|---|---|\n", "|---|---|")] {
            let mut e = engine(src);
            let p = src.find(at).unwrap() + at.len();
            e.set_selection(p, p);
            e.set_marked_text("s", (1, 0), None);
            assert!(e.marked_range_u16().is_some());
            e.insert_text("是", None);
        }
    }

    #[test]
    fn composition_is_one_undo_step() {
        let mut e = engine("ab");
        e.command(cmd::DOC_END);
        e.set_marked_text("n", (1, 0), None);
        e.set_marked_text("ni", (2, 0), None);
        e.set_marked_text("ni h", (4, 0), None);
        assert_eq!(e.source(), "abni h");
        assert_eq!(e.marked_range_u16(), Some((2, 4)));
        e.insert_text("你好", None);
        assert_eq!(e.source(), "ab你好");
        assert!(e.ed.marked.is_none());
        assert!(e.undo());
        assert_eq!(e.source(), "ab");
    }

    #[test]
    fn caret_geometry_exists_everywhere() {
        let src = "# Title\n\nPara **bold** $x^2$ end.\n\n- item\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n$$\nx\n$$\n";
        let mut e = engine(src);
        let mut p = e.ed.focus;
        let mut steps = 0;
        loop {
            assert!(e.caret().is_some(), "no caret rectangle at {p} in {:?}", &src[..p]);
            e.command(cmd::RIGHT);
            if e.ed.focus == p || steps > 400 {
                break;
            }
            p = e.ed.focus;
            steps += 1;
        }
        assert_eq!(p, src.len());
    }
}
