//! Source-mapped parser for a practical Markdown subset (GFM tables, math, callouts, task lists,
//! footnotes, link references, HTML).
//!
//! Every node carries absolute byte ranges into the source, including the markers, so the
//! renderer can hide or reveal markers and map any on-screen position back to the source.
//! Container prefixes (`> `, list indentation) are never part of a node: nested blocks are parsed
//! from "line views" whose start is past the prefix. An edit on one line of a paragraph (most of
//! typing) parses only that paragraph again and moves the blocks after it (`reparse_edit`, checked
//! against a whole parse in debug builds and by a random-edit test); any other edit parses the
//! whole document.

use std::cell::RefCell;
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;

pub type R = Range<usize>;

// ---------------------------------------------------------------------------
// Tree
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DelimKind {
    Strong,
    Emph,
    StrongEmph,
    Strike,
    Highlight,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum InlineKind {
    Text,
    /// `\*`: the escaped character is the last char of the range.
    Escape,
    /// A source line break inside a paragraph; the range runs to the next line's content start.
    SoftBreak,
    /// Two trailing spaces or a backslash, then the line break.
    HardBreak,
    Code { inner: R },
    Math { inner: R },
    /// `marker` is the length of the opening (= closing) marker.
    Delim { kind: DelimKind, marker: usize, children: Vec<Inline> },
    Link { text: R, children: Vec<Inline> },
    Wiki { display: R },
    /// `![alt](src "title")`, or an Obsidian embed `![[file.png]]`. `src` is the destination as
    /// written (no angle brackets or title); `size` is an Obsidian size (`![alt|300](…)`,
    /// `![[file.png|300x200]]`), 0 where not given.
    Image { alt: R, src: R, size: (u32, u32) },
    /// A bare web address (`https://…`, `www.…`) or `<scheme:…>` / `<a@b.c>`; `url` is the
    /// address without the angle brackets.
    AutoLink { url: R },
    /// `[^label]` with a definition somewhere in the document; `label` is inside the brackets.
    FootnoteRef { label: R },
    /// An inline HTML element the engine draws (`<u>…</u>`, `<br>`, `<img …>` …). `close` is
    /// None for elements without content (`<br>`, `<img>`).
    Html { tag: HtmlTag, open: R, close: Option<R>, children: Vec<Inline> },
    /// `<!-- … -->` or Obsidian's `%%…%%` inside a paragraph: not shown.
    Comment,
    /// An Obsidian tag `#tag` (`#` included): letters, digits, `_`, `-`, `/`, not digits only.
    Tag,
    /// An HTML character reference (`&nbsp;`, `&lt;`, `&#20013;`, `&#x4e2d;`): shown as the
    /// character it names (`entity_text`).
    Entity,
    /// A checkbox `[ ]` / `[x]` outside a task list's marker: in a table cell, a paragraph, a
    /// heading … (`scan_checkbox`). Clicking it toggles it like a task's box.
    Checkbox { checked: bool },
    /// `||hidden||` (Discord's spoiler): shown as a small eye until clicked (hide.rs). In a table
    /// cell, where `|` separates cells, `\|\|hidden\|\|` (what typing `||` in a cell writes).
    /// `marker`: the length of each delimiter (2, or 4 escaped).
    Spoiler { marker: usize, children: Vec<Inline> },
}

/// The text an HTML character reference stands for (`&amp;` → `&`), or None when `s` is not one
/// the engine knows (it then stays text). Numeric references, and the named ones notes use.
pub fn entity_text(s: &str) -> Option<String> {
    let body = s.strip_prefix('&')?.strip_suffix(';')?;
    if let Some(num) = body.strip_prefix('#') {
        let n = match num.strip_prefix(['x', 'X']) {
            Some(hex) if (1..=6).contains(&hex.len()) => u32::from_str_radix(hex, 16).ok()?,
            None if (1..=7).contains(&num.len()) && num.bytes().all(|b| b.is_ascii_digit()) => num.parse().ok()?,
            _ => return None,
        };
        let c = if n == 0 { '\u{FFFD}' } else { char::from_u32(n).unwrap_or('\u{FFFD}') };
        return Some(c.to_string());
    }
    let c = match body {
        "nbsp" => '\u{A0}', "lt" => '<', "gt" => '>', "amp" => '&', "quot" => '"', "apos" => '\'',
        "copy" => '©', "reg" => '®', "trade" => '™', "hellip" => '…', "mdash" => '—', "ndash" => '–',
        "lsquo" => '‘', "rsquo" => '’', "ldquo" => '“', "rdquo" => '”', "laquo" => '«', "raquo" => '»',
        "middot" => '·', "bull" => '•', "times" => '×', "divide" => '÷', "deg" => '°', "plusmn" => '±',
        "para" => '¶', "sect" => '§', "cent" => '¢', "pound" => '£', "yen" => '¥', "euro" => '€',
        "ensp" => '\u{2002}', "emsp" => '\u{2003}', "thinsp" => '\u{2009}', "zwj" => '\u{200D}',
        "zwnj" => '\u{200C}', "shy" => '\u{AD}', "larr" => '←', "rarr" => '→', "uarr" => '↑',
        "darr" => '↓', "harr" => '↔', "lArr" => '⇐', "rArr" => '⇒', "le" => '≤', "ge" => '≥',
        "ne" => '≠', "asymp" => '≈', "infin" => '∞', "minus" => '−', "micro" => 'µ', "frac12" => '½',
        "frac14" => '¼', "frac34" => '¾', "sup2" => '²', "sup3" => '³', "iexcl" => '¡', "iquest" => '¿',
        "check" => '✓', "star" => '☆', "hearts" => '♥', "alpha" => 'α', "beta" => 'β', "gamma" => 'γ',
        "delta" => 'δ', "pi" => 'π', "sigma" => 'σ', "omega" => 'ω', "lambda" => 'λ', "mu" => 'μ',
        "theta" => 'θ', "Delta" => 'Δ', "Sigma" => 'Σ', "Omega" => 'Ω', "sum" => '∑', "prod" => '∏',
        "radic" => '√', "part" => '∂', "nabla" => '∇', "isin" => '∈', "forall" => '∀', "exist" => '∃',
        _ => return None,
    };
    Some(c.to_string())
}

/// A web address as it is shown: percent-encoded UTF-8 decoded (`%E7%8E%8B` → 王, as markdown-it
/// shows links), ASCII escapes such as `%20` kept. None when nothing changes.
pub fn display_url(url: &str) -> Option<String> {
    if !url.contains('%') {
        return None;
    }
    let b = url.as_bytes();
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    let mut changed = false;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                let v = h * 16 + l;
                if v >= 0x80 {
                    out.push(v);
                    changed = true;
                    i += 3;
                    continue;
                }
            }
        }
        out.push(b[i]);
        i += 1;
    }
    if !changed {
        return None;
    }
    // Bytes that are not valid UTF-8 (an address in another encoding) stay as written.
    String::from_utf8(out).ok()
}

/// A character reference at `i` (`&…;`): its end.
fn scan_entity(s: &str, i: usize) -> Option<usize> {
    let rest = &s[i..];
    let semi = rest[1..].find(';').filter(|&k| k > 0 && k <= 32)? + 1;
    let candidate = &rest[..=semi];
    if !candidate[1..semi].bytes().all(|b| b.is_ascii_alphanumeric() || b == b'#') {
        return None;
    }
    entity_text(candidate).map(|_| i + semi + 1)
}


/// The inline HTML elements the engine draws; any other tag stays text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HtmlTag {
    Bold,
    Italic,
    Underline,
    Strike,
    Mark,
    Code,
    Kbd,
    Sup,
    Sub,
    Small,
    /// `<span>` / `<font>`: a colour from `style="color: …"` or `color="…"`.
    Span,
    /// `<a href="…">`.
    Link,
    Br,
    Img,
}

fn html_tag(name: &str) -> Option<HtmlTag> {
    Some(match name.to_ascii_lowercase().as_str() {
        "b" | "strong" => HtmlTag::Bold,
        "i" | "em" | "cite" | "var" | "dfn" => HtmlTag::Italic,
        "u" | "ins" => HtmlTag::Underline,
        "s" | "del" | "strike" => HtmlTag::Strike,
        "mark" => HtmlTag::Mark,
        "code" | "tt" | "samp" => HtmlTag::Code,
        "kbd" => HtmlTag::Kbd,
        "sup" => HtmlTag::Sup,
        "sub" => HtmlTag::Sub,
        "small" => HtmlTag::Small,
        "span" | "font" => HtmlTag::Span,
        "a" => HtmlTag::Link,
        "br" => HtmlTag::Br,
        "img" => HtmlTag::Img,
        _ => return None,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Inline {
    pub range: R,
    pub kind: InlineKind,
}

/// Inline content plus the source range of each of its lines (caret stops).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct Inlines {
    pub nodes: Vec<Inline>,
    pub lines: Vec<R>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Align {
    #[default]
    None,
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Block {
    pub range: R,
    pub kind: BlockKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum BlockKind {
    Paragraph(Inlines),
    /// `marker` is `## ` (hashes and the following space), or for a setext heading (`setext`,
    /// text lines underlined with `===` / `---`) the underline line.
    Heading { level: u8, marker: R, content: Inlines, setext: bool },
    /// Lines are the content after any container prefix.
    Code { lang: String, open: R, close: Option<R>, body: Vec<R> },
    Math { lines: Vec<R>, tex: String },
    Rule { line: R },
    /// YAML properties at the very start of the document: `---`, lines, `---` (or `...`).
    FrontMatter { open: R, body: Vec<R>, close: R },
    Quote { children: Vec<Block> },
    /// `header` is `[!type]` (plus `+`/`-`); `line` is the whole title line.
    Callout { kind: String, header: R, title: Inlines, line: R, children: Vec<Block> },
    List { ordered: bool, start: u64, items: Vec<ListItem> },
    /// `rows[0]` is the header row. `nowrap`: per column, the delimiter written with `=` instead
    /// of `-` (`:==`, `:=:`, `==:`, `===`, this engine's own): its cells stay on one line.
    Table { aligns: Vec<Align>, nowrap: Vec<bool>, rows: Vec<Row> },
    /// `[^label]: text`; `marker` runs from `[` to the content (`: ` included). Text on the
    /// following lines indented by 4 belongs to it.
    Footnote { label: R, marker: R, children: Vec<Block> },
    /// `[label]: destination "title"` (a link reference definition), one line.
    LinkDef { label: R, dest: R },
    /// Raw HTML lines (`<div>`, `<details>`, `<table>`, a comment …), ended by a blank line (or by
    /// `-->`, `</pre>` … for those). `comment`: it starts with `<!--`.
    Html { lines: Vec<R>, comment: bool },
    /// An Obsidian comment `%% … %%` on lines of its own (it may span empty lines).
    Comment { lines: Vec<R> },
    /// One or more empty lines. `sep`: between two blocks of the same container, where the last
    /// line (next to the following block) only separates them (drawn as the ordinary gap, not a
    /// caret stop); the lines before it are full lines the caret can sit on, so the new line Enter
    /// makes at the end of a block is one. At the start / end of a container every line is one.
    Blank { lines: Vec<R>, sep: bool },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ListItem {
    pub range: R,
    /// From the marker to the content start, task box included.
    pub marker: R,
    pub ordered: bool,
    pub number: u64,
    /// Checked state and the `[ ]` box.
    pub task: Option<(bool, R)>,
    pub content_start: usize,
    pub children: Vec<Block>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Row {
    pub line: R,
    pub cells: Vec<Cell>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Cell {
    /// Trimmed content; empty cells get an empty range after the leading space.
    pub content: R,
    pub inlines: Inlines,
    /// The cell holds only `<` or `^` (Obsidian's Sheets Extended): it may join the cell to its
    /// left / above. Whether it does depends on its neighbours, see `table_spans`.
    pub merge: Merge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Merge {
    #[default]
    No,
    /// `<`: part of the cell to the left.
    Left,
    /// `^`: part of the cell above.
    Up,
}

/// Merged cells of a table: (columns, rows) each cell covers; (0, 0) for a cell inside another
/// one's area (not drawn). A cell holding `<` joins the cell to its left, `^` the cell above, and
/// an area is a rectangle: below its first row every cell holds `^` in its first column and `<` or
/// `^` in the others. The header row does not join the rows below it. A `<` / `^` that fits no
/// area is shown as written. `literal`: a cell (row, column) taken as written whatever it holds
/// (the caret is in it, so the `<` being typed stays visible).
pub fn table_spans(rows: &[Row], n: usize, literal: Option<(usize, usize)>) -> Vec<Vec<(u16, u16)>> {
    let mark = |r: usize, c: usize| -> Merge {
        if literal == Some((r, c)) {
            return Merge::No;
        }
        rows[r].cells.get(c).map_or(Merge::No, |x| x.merge)
    };
    let mut out = vec![vec![(1u16, 1u16); n]; rows.len()];
    let mut covered = vec![vec![false; n]; rows.len()];
    for r in 0..rows.len() {
        for c in 0..n {
            if covered[r][c] {
                continue;
            }
            let mut cs = 1;
            while c + cs < n && !covered[r][c + cs] && mark(r, c + cs) == Merge::Left {
                cs += 1;
            }
            let mut rs = 1;
            if r > 0 {
                while r + rs < rows.len()
                    && mark(r + rs, c) == Merge::Up
                    && (c..c + cs).all(|k| !covered[r + rs][k])
                    && (c + 1..c + cs).all(|k| mark(r + rs, k) != Merge::No)
                {
                    rs += 1;
                }
            }
            for (rr, row) in covered.iter_mut().enumerate().skip(r).take(rs) {
                for (k, cov) in row.iter_mut().enumerate().skip(c).take(cs) {
                    *cov = true;
                    out[rr][k] = (0, 0);
                }
            }
            out[r][c] = (cs as u16, rs as u16);
        }
    }
    out
}

/// Whether any cell of the table joins another.
pub fn table_has_merges(spans: &[Vec<(u16, u16)>]) -> bool {
    spans.iter().flatten().any(|&s| s != (1, 1))
}

pub struct Doc {
    pub blocks: Vec<Block>,
    /// Where the caret may rest (inclusive ends), sorted.
    pub stops: Vec<R>,
    /// Hidden prefixes that Backspace at their end removes (list markers, quote `> `).
    pub unwrap: Vec<R>,
    /// Line prefixes that are not caret positions while markers are never shown (heading `## `,
    /// callout `> [!note] `, footnote `[^1]: `), sorted.
    pub prefixes: Vec<R>,
    /// The same at a block's end: a setext heading's underline, from the line break before it.
    pub suffixes: Vec<R>,
    /// Link reference definitions: (normalised label, destination); the first one wins.
    pub link_defs: Vec<(String, R)>,
    /// Footnote definitions: (label, block range, content start).
    pub notes: Vec<(String, R, usize)>,
    /// Changes when the set of defined labels does (blocks using `[…]` must lay out again).
    pub refs_sig: u64,
    /// Footnote labels in the order they are first referred to: footnotes are numbered 1, 2, …
    /// in that order (as GitHub and Obsidian show them), whatever their labels.
    pub note_order: Vec<String>,
    /// Changes with `note_order` (blocks with `[^…]` must lay out again).
    pub notes_sig: u64,
    /// The labels defined (a paragraph parsed again alone reads `[x]` the same way).
    pub(crate) refs: Refs,
}

impl Doc {
    /// Where link reference `label` points (its destination in the source).
    pub fn link_def(&self, label: &str) -> Option<R> {
        let k = normalize_label(label);
        self.link_defs.iter().find(|(l, _)| *l == k).map(|(_, d)| d.clone())
    }
    /// Footnote `label`'s definition: (block range, content start).
    pub fn note(&self, label: &str) -> Option<(R, usize)> {
        self.notes.iter().find(|(l, ..)| l == label).map(|(_, r, c)| (r.clone(), *c))
    }
    /// The number footnote `label` is shown with (1 for the first one referred to); None when
    /// nothing refers to it.
    pub fn note_number(&self, label: &str) -> Option<usize> {
        self.note_order.iter().position(|l| l == label).map(|i| i + 1)
    }
}

/// A link label as compared: blanks collapsed, case ignored (`[Foo  Bar]` = `[foo bar]`).
pub fn normalize_label(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Labels the document defines, found before parsing so that `[x]` and `[^x]` are read as
/// references only when something defines them.
#[derive(Default, Clone)]
pub(crate) struct Refs {
    links: HashSet<String>,
    notes: HashSet<String>,
}

thread_local! {
    static REFS: RefCell<Refs> = RefCell::new(Refs::default());
}

thread_local! {
    /// Every `![[…]]` is a picture (see `with_wiki_images`).
    static WIKI_IMAGES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f` (parsing) with every `![[…]]` read as a picture, whatever its extension, or as
/// usual. For hosts whose `![[…]]` always name pictures and carry more than the name
/// (`![[name|id]]`, `![[name|id|300]]`): a last part that is a size (`300`, `300x200`) is the
/// size, the rest (`name|id`) the picture's source, as the host gets it, and `name` its
/// alternative text. Engines set it around their own parses (`Engine::wiki_images`).
pub fn with_wiki_images<T>(on: bool, f: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            WIKI_IMAGES.with(|w| w.set(self.0));
        }
    }
    let _restore = Restore(WIKI_IMAGES.with(|w| w.replace(on)));
    f()
}

thread_local! {
    /// `||…||` is hidden text (see `with_spoilers`).
    static SPOILERS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f` (parsing) with `||…||` read as hidden text (hide.rs), or as plain text (the default).
pub fn with_spoilers<T>(on: bool, f: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            SPOILERS.with(|w| w.set(self.0));
        }
    }
    let _restore = Restore(SPOILERS.with(|w| w.replace(on)));
    f()
}

thread_local! {
    /// Parsing a table cell's text (`\|\|…\|\|` is hidden text there).
    static IN_CELL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

thread_local! {
    /// Parsing a link's text: no bare addresses in it (a link in a link).
    static NO_AUTOLINK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Parses a link's text (no bare addresses inside: `[https://x](https://x)` is one link).
fn parse_link_text(s: &str, base: usize) -> Vec<Inline> {
    let before = NO_AUTOLINK.with(|n| n.replace(true));
    let out = parse_inlines(s, base);
    NO_AUTOLINK.with(|n| n.set(before));
    out
}

thread_local! {
    /// Joplin's Markdown instead of Obsidian's (see `with_joplin`).
    static JOPLIN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f` (parsing) reading Joplin's Markdown (markdown-it with Joplin's default plugins) instead
/// of Obsidian's: no `#tags`, `%%comments%%`, `[[links]]` / `![[embeds]]`, callouts, table cell
/// merges (`<` / `^`) or image sizes in the alternative text (`![a|300](…)`); task boxes only in
/// bullet lists; bare domains (`pan.baidu.com`) and addresses after quotes are links (linkify).
/// Engines set it around their own parses (`Engine::joplin`).
pub fn with_joplin<T>(on: bool, f: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            JOPLIN.with(|w| w.set(self.0));
        }
    }
    let _restore = Restore(JOPLIN.with(|w| w.replace(on)));
    f()
}

/// Whether the parse running on this thread reads Joplin's Markdown.
pub(crate) fn joplin() -> bool {
    JOPLIN.with(|w| w.get())
}

/// Clears the labels when parsing ends, also when it fails.
struct RefsScope;

impl Drop for RefsScope {
    fn drop(&mut self) {
        REFS.with(|r| *r.borrow_mut() = Refs::default());
    }
}

fn scan_refs(lines: &[Line]) -> Refs {
    let mut refs = Refs::default();
    let mut fence: Option<(u8, usize)> = None;
    for l in lines {
        let (cols, bytes) = indent_of(l.text);
        let t = &l.text[bytes..];
        if let Some((c, n)) = fence {
            if is_fence_close(t, c, n) {
                fence = None;
            }
            continue;
        }
        if cols >= 4 {
            continue;
        }
        if let Some((c, n, _)) = fence_open(t) {
            fence = Some((c, n));
            continue;
        }
        let mut t = t;
        while let Some(r) = t.strip_prefix('>') {
            t = r.trim_start();
        }
        if let Some((label, _)) = footnote_def(t) {
            refs.notes.insert(t[label].to_string());
        } else if let Some((label, _)) = link_def(t) {
            refs.links.insert(normalize_label(&t[label]));
        }
    }
    refs
}

/// `[^label]:` at the start of `t`: (label range, bytes up to the content).
fn footnote_def(t: &str) -> Option<(R, usize)> {
    let rest = t.strip_prefix("[^")?;
    let close = rest.find(']')?;
    let label = &rest[..close];
    if label.is_empty() || label.len() > 100 || label.contains(|c: char| c.is_whitespace() || c == '[' || c == '^') {
        return None;
    }
    let after = 2 + close + 1;
    if t.as_bytes().get(after) != Some(&b':') {
        return None;
    }
    let mut end = after + 1;
    if matches!(t.as_bytes().get(end), Some(b' ' | b'\t')) {
        end += 1;
    }
    Some((2..2 + close, end))
}

/// `[label]: destination "title"` filling `t`: (label range, destination range). A destination
/// that is Chinese text without `/` or `.` (`[注]: 这是说明`) is not taken for one.
fn link_def(t: &str) -> Option<(R, R)> {
    if !t.starts_with('[') || t.starts_with("[^") {
        return None;
    }
    let b = t.as_bytes();
    let mut j = 1;
    while j < b.len() && b[j] != b']' {
        if b[j] == b'[' || j > 1000 {
            return None;
        }
        j += if b[j] == b'\\' { 2 } else { 1 };
    }
    if j >= b.len() || t[1..j].trim().is_empty() || b.get(j + 1) != Some(&b':') {
        return None;
    }
    let label = 1..j;
    let mut k = j + 2;
    while k < b.len() && (b[k] == b' ' || b[k] == b'\t') {
        k += 1;
    }
    if k >= b.len() {
        return None;
    }
    let dest = if b[k] == b'<' {
        let e = t[k + 1..].find('>')?;
        let d = k + 1..k + 1 + e;
        k = k + 1 + e + 1;
        d
    } else {
        let st = k;
        while k < b.len() && !b[k].is_ascii_whitespace() {
            k += 1;
        }
        st..k
    };
    let d = &t[dest.clone()];
    if !d.is_ascii() && !d.contains(['/', '.']) {
        return None;
    }
    let rest = t[k..].trim();
    if !rest.is_empty() {
        let rb = rest.as_bytes();
        let quoted = rb.len() >= 2 && matches!((rb[0], rb[rb.len() - 1]), (b'"', b'"') | (b'\'', b'\'') | (b'(', b')'));
        if !quoted || !t[k..].starts_with([' ', '\t']) {
            return None;
        }
    }
    Some((label, dest))
}

#[derive(Clone, Copy)]
enum HtmlEnd {
    Comment,
    Close(&'static str),
    Blank,
}

/// Tags that start an HTML block (CommonMark's list).
const HTML_BLOCK_TAGS: &[&str] = &[
    "address", "article", "aside", "base", "basefont", "blockquote", "body", "caption", "center", "col", "colgroup", "dd", "details",
    "dialog", "dir", "div", "dl", "dt", "fieldset", "figcaption", "figure", "footer", "form", "frame", "frameset", "h1", "h2", "h3",
    "h4", "h5", "h6", "head", "header", "hr", "html", "iframe", "legend", "li", "link", "main", "menu", "menuitem", "nav",
    "noframes", "ol", "optgroup", "option", "p", "param", "search", "section", "summary", "table", "tbody", "td", "tfoot", "th",
    "thead", "title", "tr", "track", "ul",
];

/// Whether `t` (indentation removed) starts an HTML block, and what ends it.
fn html_block_start(t: &str) -> Option<HtmlEnd> {
    let rest = t.strip_prefix('<')?;
    if rest.starts_with("!--") {
        return Some(HtmlEnd::Comment);
    }
    let closing = rest.starts_with('/');
    let name_part = if closing { &rest[1..] } else { rest };
    let n = name_part.bytes().take_while(u8::is_ascii_alphanumeric).count();
    if n == 0 {
        return None;
    }
    let name = name_part[..n].to_ascii_lowercase();
    let after = &name_part[n..];
    if !(after.is_empty() || after.starts_with([' ', '\t', '>']) || after.starts_with("/>")) {
        return None;
    }
    if !closing {
        for (tag, close) in [("script", "</script>"), ("pre", "</pre>"), ("style", "</style>"), ("textarea", "</textarea>")] {
            if name == tag {
                return Some(HtmlEnd::Close(close));
            }
        }
    }
    HTML_BLOCK_TAGS.contains(&name.as_str()).then_some(HtmlEnd::Blank)
}

/// The lines of the HTML block starting at line `i`: (their ranges, index of the last one).
fn html_block(lines: &[Line], i: usize, end: HtmlEnd) -> (Vec<R>, usize) {
    let mut out = Vec::new();
    let mut j = i;
    while j < lines.len() {
        let l = lines[j];
        if matches!(end, HtmlEnd::Blank) && l.is_blank() {
            break;
        }
        out.push(l.range());
        let done = match end {
            HtmlEnd::Comment => {
                let from = if j == i { l.text.find("<!--").map_or(0, |p| p + 4) } else { 0 };
                l.text[from..].contains("-->")
            }
            HtmlEnd::Close(c) => crate::html_in::find_ci(l.text, 0, c).is_some(),
            HtmlEnd::Blank => false,
        };
        if done {
            return (out, j);
        }
        j += 1;
    }
    (out, (j.max(i + 1) - 1).min(lines.len() - 1))
}

// ---------------------------------------------------------------------------
// Lines
// ---------------------------------------------------------------------------

/// A line, or what is left of it after container prefixes: `text` starts at byte `start`.
#[derive(Clone, Copy)]
struct Line<'a> {
    start: usize,
    text: &'a str,
}

impl<'a> Line<'a> {
    fn end(&self) -> usize {
        self.start + self.text.len()
    }
    fn range(&self) -> R {
        self.start..self.end()
    }
    /// The line without its first `n` bytes.
    fn skip(&self, n: usize) -> Line<'a> {
        let n = n.min(self.text.len());
        Line { start: self.start + n, text: &self.text[n..] }
    }
    /// Without leading spaces and tabs (CommonMark: a full-width space U+3000 that indents a
    /// Chinese paragraph is text and stays).
    fn trim_start(&self) -> Line<'a> {
        let t = self.text.trim_start_matches([' ', '\t']);
        self.skip(self.text.len() - t.len())
    }
    fn is_blank(&self) -> bool {
        self.text.trim().is_empty()
    }
}

/// Lines without their `\n` (and `\r`). A text that is empty or ends with `\n` gets a final
/// empty line, so the position after the last newline is a place the caret can be.
fn split_lines(text: &str) -> Vec<Line<'_>> {
    let mut out = Vec::new();
    let mut start = 0;
    for (i, b) in text.bytes().enumerate() {
        if b == b'\n' {
            let t = &text[start..i];
            out.push(Line { start, text: t.strip_suffix('\r').unwrap_or(t) });
            start = i + 1;
        }
    }
    out.push(Line { start, text: &text[start..] });
    out
}

pub fn parse_document(text: &str) -> Doc {
    let lines = split_lines(text);
    let refs = scan_refs(&lines);
    let refs_sig = {
        let mut h = DefaultHasher::new();
        let mut links: Vec<&String> = refs.links.iter().collect();
        let mut notes: Vec<&String> = refs.notes.iter().collect();
        links.sort();
        notes.sort();
        (links, notes).hash(&mut h);
        h.finish()
    };
    let _scope = RefsScope;
    REFS.with(|r| *r.borrow_mut() = refs.clone());
    let mut unwrap = Vec::new();
    let blocks = parse_blocks(&lines, true, &mut unwrap);
    let mut stops = Vec::new();
    for b in &blocks {
        block_stops(b, &mut stops);
    }
    stops.sort_by_key(|r| (r.start, r.end));
    unwrap.sort_by_key(|r| r.start);
    let (mut prefixes, mut suffixes) = (Vec::new(), Vec::new());
    line_prefixes(&blocks, &mut prefixes, &mut suffixes);
    prefixes.sort_by_key(|r| r.start);
    suffixes.sort_by_key(|r| r.start);
    let (mut link_defs, mut notes) = (Vec::new(), Vec::new());
    collect_defs(text, &blocks, &mut link_defs, &mut notes);
    let note_order = note_order(text, &blocks);
    let notes_sig = {
        let mut h = DefaultHasher::new();
        note_order.hash(&mut h);
        h.finish()
    };
    Doc { blocks, stops, unwrap, prefixes, suffixes, link_defs, notes, refs_sig, note_order, notes_sig, refs }
}

/// After an edit — `removed` replaced by `inserted` at `at`, `text` being the new document — when
/// it stays on one line of one top-level paragraph and leaves that line neither a definition
/// (`[x]: …`, `[^x]: …`) nor a code fence: parses only that paragraph again and moves the blocks
/// after it. When the paragraph is still one paragraph, the rest of the document reads as before
/// (a paragraph's neighbours are separate whatever its words; definitions are found line by line).
/// Returns the paragraph's index, or None when the document must be parsed whole (`doc` untouched).
pub(crate) fn reparse_edit(doc: &mut Doc, text: &str, at: usize, removed: &str, inserted: &str) -> Option<usize> {
    if removed.contains(['\n', '\r']) || inserted.contains(['\n', '\r']) {
        return None;
    }
    let k = doc.blocks.partition_point(|b| b.range.end < at);
    let old = doc.blocks.get(k)?;
    let BlockKind::Paragraph(inl) = &old.kind else { return None };
    let (start, old_end) = (old.range.start, old.range.end);
    if at < start || at + removed.len() > old_end {
        return None;
    }
    // The line edited: as it was, and as it is.
    let line = inl.lines.iter().find(|l| l.start <= at && at + removed.len() <= l.end)?.clone();
    let delta = inserted.len() as isize - removed.len() as isize;
    let shift = |p: usize| (p as isize + delta) as usize;
    let new_line = &text[line.start..shift(line.end)];
    let mut old_line = String::with_capacity(line.len());
    old_line.push_str(&new_line[..at - line.start]);
    old_line.push_str(removed);
    old_line.push_str(&new_line[at - line.start + inserted.len()..]);
    let special = |l: &str| {
        let (cols, bytes) = indent_of(l);
        let t = &l[bytes..];
        cols < 4 && (fence_open(t).is_some() || footnote_def(t).is_some() || link_def(t).is_some())
    };
    if special(&old_line) || special(new_line) {
        return None;
    }
    // A table's delimiter row, or the row above one (its header): whether a table starts there,
    // and where the blocks around it end, can change.
    let next_line = text.get(shift(line.end) + 1..).map(|t| t.split('\n').next().unwrap_or(""));
    let delim = |l: &str| parse_delim_row(l.trim()).is_some();
    if delim(&old_line) || delim(new_line) || ((old_line.contains('|') || new_line.contains('|')) && next_line.is_some_and(delim)) {
        return None;
    }
    // The paragraph alone, with the document's definitions.
    let new_end = shift(old_end);
    let lines: Vec<Line> = {
        let mut out = Vec::new();
        let mut s = start;
        for part in text[start..new_end].split('\n') {
            out.push(Line { start: s, text: part.strip_suffix('\r').unwrap_or(part) });
            s += part.len() + 1;
        }
        out
    };
    let block = {
        let _scope = RefsScope;
        REFS.with(|r| *r.borrow_mut() = doc.refs.clone());
        let mut unwrap = Vec::new();
        let mut blocks = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| parse_blocks(&lines, start == 0, &mut unwrap))).ok()?;
        if blocks.len() != 1 || !unwrap.is_empty() || !matches!(blocks[0].kind, BlockKind::Paragraph(_)) || blocks[0].range != (start..new_end) {
            return None;
        }
        blocks.pop()?
    };
    // In: the paragraph; the blocks after it and everything found in them move.
    let notes_touched = text[start..new_end].contains("[^") || inl.nodes.iter().any(|n| matches!(n.kind, InlineKind::FootnoteRef { .. })) || removed.contains("[^");
    let after = |r: &R| r.start > old_end;
    let mv = |r: &mut R| {
        if r.start > old_end {
            *r = shift(r.start)..shift(r.end);
        }
    };
    doc.blocks[k] = block;
    for b in &mut doc.blocks[k + 1..] {
        remap_block(b, &shift);
    }
    let mut stops: Vec<R> = doc.stops.iter().filter(|s| !(s.start >= start && s.end <= old_end && !after(s))).cloned().collect();
    stops.iter_mut().for_each(mv);
    block_stops(&doc.blocks[k], &mut stops);
    stops.sort_by_key(|r| (r.start, r.end));
    doc.stops = stops;
    doc.unwrap.iter_mut().for_each(mv);
    doc.prefixes.iter_mut().for_each(mv);
    doc.suffixes.iter_mut().for_each(mv);
    for (_, d) in &mut doc.link_defs {
        mv(d);
    }
    for (_, r, c) in &mut doc.notes {
        if r.start > old_end {
            *r = shift(r.start)..shift(r.end);
            *c = shift(*c);
        }
    }
    if notes_touched {
        doc.note_order = note_order(text, &doc.blocks);
        let mut h = DefaultHasher::new();
        doc.note_order.hash(&mut h);
        doc.notes_sig = h.finish();
    }
    Some(k)
}

/// Whether two parses agree (an incremental one and a whole one: checked in debug builds and tests).
#[cfg(any(test, debug_assertions))]
pub(crate) fn same_doc(a: &Doc, b: &Doc) -> bool {
    a.blocks == b.blocks
        && a.stops == b.stops
        && a.unwrap == b.unwrap
        && a.prefixes == b.prefixes
        && a.suffixes == b.suffixes
        && a.link_defs == b.link_defs
        && a.notes == b.notes
        && a.refs_sig == b.refs_sig
        && a.note_order == b.note_order
        && a.notes_sig == b.notes_sig
        && a.refs.links == b.refs.links
        && a.refs.notes == b.refs.notes
}

/// Every position in `b` through `f` (the blocks after an edit move).
fn remap_block(b: &mut Block, f: &impl Fn(usize) -> usize) {
    let m = |r: &mut R| *r = f(r.start)..f(r.end);
    let inl = |i: &mut Inlines| {
        i.lines.iter_mut().for_each(m);
        i.nodes.iter_mut().for_each(|n| remap(n, f));
    };
    m(&mut b.range);
    match &mut b.kind {
        BlockKind::Paragraph(i) => inl(i),
        BlockKind::Heading { marker, content, .. } => {
            m(marker);
            inl(content);
        }
        BlockKind::Code { open, close, body, .. } => {
            m(open);
            if let Some(c) = close {
                m(c);
            }
            body.iter_mut().for_each(m);
        }
        BlockKind::Math { lines, .. } | BlockKind::Html { lines, .. } | BlockKind::Comment { lines } | BlockKind::Blank { lines, .. } => lines.iter_mut().for_each(m),
        BlockKind::Rule { line } => m(line),
        BlockKind::FrontMatter { open, body, close } => {
            m(open);
            body.iter_mut().for_each(m);
            m(close);
        }
        BlockKind::Quote { children } => children.iter_mut().for_each(|c| remap_block(c, f)),
        BlockKind::Callout { header, title, line, children, .. } => {
            m(header);
            inl(title);
            m(line);
            children.iter_mut().for_each(|c| remap_block(c, f));
        }
        BlockKind::List { items, .. } => {
            for it in items {
                m(&mut it.range);
                m(&mut it.marker);
                if let Some((_, r)) = &mut it.task {
                    m(r);
                }
                it.content_start = f(it.content_start);
                it.children.iter_mut().for_each(|c| remap_block(c, f));
            }
        }
        BlockKind::Table { rows, .. } => {
            for row in rows {
                m(&mut row.line);
                for c in &mut row.cells {
                    m(&mut c.content);
                    inl(&mut c.inlines);
                }
            }
        }
        BlockKind::Footnote { label, marker, children } => {
            m(label);
            m(marker);
            children.iter_mut().for_each(|c| remap_block(c, f));
        }
        BlockKind::LinkDef { label, dest } => {
            m(label);
            m(dest);
        }
    }
}

/// Footnote labels in the order they are first referred to.
fn note_order(text: &str, blocks: &[Block]) -> Vec<String> {
    fn walk(text: &str, nodes: &[Inline], out: &mut Vec<String>) {
        for n in nodes {
            match &n.kind {
                InlineKind::FootnoteRef { label } => {
                    let l = &text[label.clone()];
                    if !out.iter().any(|x| x == l) {
                        out.push(l.to_string());
                    }
                }
                InlineKind::Delim { children, .. } | InlineKind::Link { children, .. } | InlineKind::Spoiler { children, .. } | InlineKind::Html { children, .. } => walk(text, children, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    visit_inlines(blocks, &mut |nodes| walk(text, nodes, &mut out));
    out
}

fn collect_defs(src: &str, blocks: &[Block], links: &mut Vec<(String, R)>, notes: &mut Vec<(String, R, usize)>) {
    for b in blocks {
        match &b.kind {
            BlockKind::LinkDef { label, dest } => {
                let k = normalize_label(&src[label.clone()]);
                if !links.iter().any(|(l, _)| *l == k) {
                    links.push((k, dest.clone()));
                }
            }
            BlockKind::Footnote { label, marker, children } => {
                notes.push((src[label.clone()].to_string(), b.range.clone(), marker.end));
                collect_defs(src, children, links, notes);
            }
            BlockKind::Quote { children } | BlockKind::Callout { children, .. } => collect_defs(src, children, links, notes),
            BlockKind::List { items, .. } => items.iter().for_each(|it| collect_defs(src, &it.children, links, notes)),
            _ => {}
        }
    }
}

fn line_prefixes(blocks: &[Block], out: &mut Vec<R>, suffixes: &mut Vec<R>) {
    for b in blocks {
        match &b.kind {
            BlockKind::Heading { content, marker, setext: true, .. } => {
                suffixes.push(content.lines.last().map_or(marker.start, |l| l.end)..marker.end);
            }
            BlockKind::Heading { content, .. } => {
                let start = content.lines.first().map_or(b.range.end, |l| l.start);
                out.push(b.range.start..start);
            }
            BlockKind::Callout { title, line, children, .. } => {
                out.push(line.start..title.lines.first().map_or(line.end, |l| l.start));
                line_prefixes(children, out, suffixes);
            }
            BlockKind::Footnote { marker, children, .. } => {
                out.push(marker.clone());
                line_prefixes(children, out, suffixes);
            }
            BlockKind::Quote { children } => line_prefixes(children, out, suffixes),
            BlockKind::List { items, .. } => items.iter().for_each(|it| line_prefixes(&it.children, out, suffixes)),
            _ => {}
        }
    }
}

/// The document as plain text, used when the parser fails on it: one paragraph per line, no
/// markup, so it can still be shown and edited.
pub fn plain_document(text: &str) -> Doc {
    let mut blocks = Vec::new();
    for l in split_lines(text) {
        let r = l.range();
        blocks.push(if l.text.trim().is_empty() {
            Block { range: r.clone(), kind: BlockKind::Blank { lines: vec![r], sep: false } }
        } else {
            Block {
                range: r.clone(),
                kind: BlockKind::Paragraph(Inlines { nodes: vec![Inline { range: r.clone(), kind: InlineKind::Text }], lines: vec![r] }),
            }
        });
    }
    let mut stops = Vec::new();
    for b in &blocks {
        block_stops(b, &mut stops);
    }
    Doc { blocks, stops, unwrap: Vec::new(), prefixes: Vec::new(), suffixes: Vec::new(), link_defs: Vec::new(), notes: Vec::new(), refs_sig: 0, note_order: Vec::new(), notes_sig: 0, refs: Refs::default() }
}

pub fn block_stops(b: &Block, out: &mut Vec<R>) {
    match &b.kind {
        BlockKind::Paragraph(inl) => out.extend(inl.lines.iter().cloned()),
        BlockKind::Heading { content, marker, setext: true, .. } => {
            out.extend(content.lines.iter().cloned());
            out.push(marker.clone());
        }
        BlockKind::Heading { .. } => out.push(b.range.clone()),
        BlockKind::Code { open, close, body, .. } => {
            out.push(open.clone());
            out.extend(body.iter().cloned());
            if let Some(c) = close {
                out.push(c.clone());
            }
        }
        BlockKind::Math { lines, .. } => out.extend(lines.iter().cloned()),
        BlockKind::Rule { line } => out.push(line.clone()),
        BlockKind::FrontMatter { open, body, close } => {
            out.push(open.clone());
            out.extend(body.iter().cloned());
            out.push(close.clone());
        }
        BlockKind::Quote { children } => children.iter().for_each(|c| block_stops(c, out)),
        BlockKind::Callout { line, children, .. } => {
            out.push(line.clone());
            children.iter().for_each(|c| block_stops(c, out));
        }
        BlockKind::List { items, .. } => {
            for it in items {
                if it.children.is_empty() {
                    out.push(it.content_start..it.content_start);
                }
                it.children.iter().for_each(|c| block_stops(c, out));
            }
        }
        // Cells inside a merged one too: with the caret in it, its `<` / `^` is shown as written.
        BlockKind::Table { rows, .. } => {
            for r in rows {
                out.extend(r.cells.iter().map(|c| c.content.clone()));
            }
        }
        BlockKind::Blank { lines, sep } => out.extend(lines.iter().take(lines.len() - usize::from(*sep)).cloned()),
        BlockKind::Footnote { marker, children, .. } => {
            out.push(marker.clone());
            children.iter().for_each(|c| block_stops(c, out));
        }
        BlockKind::LinkDef { .. } => out.push(b.range.clone()),
        BlockKind::Html { lines, .. } | BlockKind::Comment { lines } => out.extend(lines.iter().cloned()),
    }
}

/// Leading whitespace as (columns, bytes); a tab advances to the next multiple of 4.
fn indent_of(s: &str) -> (usize, usize) {
    let (mut cols, mut bytes) = (0, 0);
    for b in s.bytes() {
        match b {
            b' ' => cols += 1,
            b'\t' => cols += 4 - cols % 4,
            _ => break,
        }
        bytes += 1;
    }
    (cols, bytes)
}

/// Bytes covering up to `n` columns of leading whitespace.
fn cols_bytes(s: &str, n: usize) -> usize {
    let (mut cols, mut bytes) = (0, 0);
    for b in s.bytes() {
        if cols >= n {
            break;
        }
        match b {
            b' ' => cols += 1,
            b'\t' => cols += 4 - cols % 4,
            _ => break,
        }
        bytes += 1;
    }
    bytes
}

fn fence_open(t: &str) -> Option<(u8, usize, &str)> {
    let c = *t.as_bytes().first()?;
    if c != b'`' && c != b'~' {
        return None;
    }
    let n = t.bytes().take_while(|&x| x == c).count();
    if n < 3 {
        return None;
    }
    let info = t[n..].trim();
    if c == b'`' && info.contains('`') {
        return None;
    }
    Some((c, n, info))
}

fn is_fence_close(t: &str, c: u8, n: usize) -> bool {
    let t = t.trim();
    let m = t.bytes().take_while(|&x| x == c).count();
    m >= n && t[m..].trim().is_empty()
}

/// (level, marker length including the following space).
fn atx(t: &str) -> Option<(u8, usize)> {
    let n = t.bytes().take_while(|&b| b == b'#').count();
    if n == 0 || n > 6 {
        return None;
    }
    let rest = &t[n..];
    if rest.is_empty() {
        return Some((n as u8, n));
    }
    if !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }
    Some((n as u8, n + 1))
}

fn is_rule(t: &str) -> bool {
    let t = t.trim_end();
    let c = match t.bytes().next() {
        Some(c @ (b'-' | b'*' | b'_')) => c,
        _ => return false,
    };
    let mut count = 0;
    for b in t.bytes() {
        if b == c {
            count += 1;
        } else if b != b' ' && b != b'\t' {
            return false;
        }
    }
    count >= 3
}

struct Marker {
    ordered: bool,
    number: u64,
    indent: usize,
    indent_bytes: usize,
    content_col: usize,
    content_byte: usize,
}

fn list_marker(line: &str) -> Option<Marker> {
    let (cols, bytes) = indent_of(line);
    let rest = &line[bytes..];
    let rb = rest.as_bytes();
    if rb.is_empty() {
        return None;
    }
    let (ordered, number, mlen) = if matches!(rb[0], b'-' | b'*' | b'+') {
        (false, 0, 1)
    } else {
        let d = rb.iter().take_while(|b| b.is_ascii_digit()).count();
        if d == 0 || d > 9 || rb.len() <= d || !matches!(rb[d], b'.' | b')') {
            return None;
        }
        (true, rest[..d].parse().ok()?, d + 1)
    };
    let after = &rest[mlen..];
    if after.is_empty() {
        return Some(Marker {
            ordered,
            number,
            indent: cols,
            indent_bytes: bytes,
            content_col: cols + mlen + 1,
            content_byte: bytes + mlen,
        });
    }
    let ab = after.as_bytes();
    if ab[0] != b' ' && ab[0] != b'\t' {
        return None;
    }
    let sp = ab.iter().take_while(|&&b| b == b' ').count();
    let sp = if sp == 0 || sp > 4 { 1 } else { sp };
    Some(Marker {
        ordered,
        number,
        indent: cols,
        indent_bytes: bytes,
        content_col: cols + mlen + sp,
        content_byte: bytes + mlen + sp.min(after.len()),
    })
}

/// Whether `line` starts a block that interrupts a paragraph.
fn starts_block(line: &str) -> bool {
    let (cols, bytes) = indent_of(line);
    if cols >= 4 {
        return false;
    }
    let t = &line[bytes..];
    t.trim().is_empty()
        || fence_open(t).is_some()
        || t.starts_with("$$")
        || atx(t).is_some()
        || is_rule(t)
        || t.starts_with('>')
        || list_marker(line).is_some_and(|m| !m.ordered || m.number == 1)
        || footnote_def(t).is_some()
        || html_block_start(t).is_some()
}

/// A list marker with nothing after it. CommonMark: such an item does not interrupt a paragraph
/// (`27:` then `1.` is one paragraph). Applied to the document's own paragraphs only: inside a
/// list item the empty item that Return then Tab leave must stay an item while it is edited.
fn empty_item(line: &str) -> bool {
    list_marker(line).is_some_and(|m| line[m.content_byte..].trim().is_empty())
}

/// Per column of a delimiter row: written with `=` (its cells do not wrap).
fn delim_nowrap(line: &str) -> Vec<bool> {
    split_row(line).into_iter().map(|r| line[r].contains('=')).collect()
}

fn parse_delim_row(line: &str) -> Option<Vec<Align>> {
    // Every column may be written with `=` (none wraps).
    if !line.contains('|') || !(line.contains('-') || (line.contains('=') && !joplin())) {
        return None;
    }
    let mut out = Vec::new();
    for r in split_row(line) {
        let c = line[r].trim();
        let left = c.starts_with(':');
        let right = c.ends_with(':');
        let mid = c.trim_matches(':');
        // `=` (a column that does not wrap) is this engine's own; not in Joplin.
        if mid.is_empty() || !mid.bytes().all(|b| b == b'-' || (b == b'=' && !joplin())) {
            return None;
        }
        out.push(match (left, right) {
            (true, true) => Align::Center,
            (true, false) => Align::Left,
            (false, true) => Align::Right,
            _ => Align::None,
        });
    }
    Some(out)
}

/// Raw cell ranges (local to `line`). A `|` inside a code span or a `$…$` formula does not
/// split; neither does `\|`.
fn split_row(line: &str) -> Vec<R> {
    let lead = line.len() - line.trim_start().len();
    let mut s = lead;
    let mut e = line.trim_end().len();
    if line[s..e].starts_with('|') {
        s += 1;
    }
    if e > s && line[s..e].ends_with('|') && !line[s..e].ends_with("\\|") {
        e -= 1;
    }
    let b = line.as_bytes();
    let mut cells = Vec::new();
    let mut cell_start = s;
    let mut i = s;
    while i < e {
        match b[i] {
            b'\\' if b.get(i + 1) == Some(&b'|') => {
                i += 2;
                continue;
            }
            b'`' => {
                let run = count_run(b, i, b'`');
                if let Some(close) = find_backtick_close(&b[..e], i + run, run) {
                    i = close + run;
                    continue;
                }
            }
            b'$' => {
                if let Some((_, end)) = scan_inline_math(&line[..e], i) {
                    i = end;
                    continue;
                }
            }
            b'|' => {
                cells.push(cell_start..i);
                cell_start = i + 1;
            }
            _ => {}
        }
        i += line[i..].chars().next().map_or(1, char::len_utf8);
    }
    cells.push(cell_start..e);
    cells
}

fn parse_blocks(lines: &[Line], top: bool, unwrap: &mut Vec<R>) -> Vec<Block> {
    parse_blocks_from(lines, top, false, unwrap)
}

/// Like `parse_blocks`, the first line read as paragraph text whatever it starts with.
fn parse_blocks_para_first(lines: &[Line], unwrap: &mut Vec<R>) -> Vec<Block> {
    parse_blocks_from(lines, false, true, unwrap)
}

fn parse_blocks_from(lines: &[Line], top: bool, para_first: bool, unwrap: &mut Vec<R>) -> Vec<Block> {
    #[cfg(test)]
    if lines.iter().any(|l| l.text.contains("PARSE-PANIC-TEST")) {
        panic!("parser bug (test)");
    }
    let mut out = Vec::new();
    let mut i = 0;
    // YAML front matter: `---` on the document's first line, closed by `---` or `...`.
    if top && lines.first().is_some_and(|l| l.start == 0 && l.text.trim_end() == "---") {
        if let Some(j) = (1..lines.len()).find(|&j| matches!(lines[j].text.trim_end(), "---" | "...")) {
            let body = lines[1..j].iter().map(|l| l.range()).collect();
            out.push(Block {
                range: lines[0].start..lines[j].end(),
                kind: BlockKind::FrontMatter { open: lines[0].range(), body, close: lines[j].range() },
            });
            i = j + 1;
        }
    }
    while i < lines.len() {
        let line = lines[i];
        let (cols, bytes) = indent_of(line.text);
        let t = line.skip(bytes);
        if line.is_blank() {
            let mut j = i;
            let mut blank = Vec::new();
            while j < lines.len() && lines[j].is_blank() {
                blank.push(lines[j].range());
                j += 1;
            }
            let sep = i > 0 && j < lines.len();
            out.push(Block { range: blank[0].start..blank[blank.len() - 1].end, kind: BlockKind::Blank { lines: blank, sep } });
            i = j;
            continue;
        }
        if cols < 4 && !(para_first && i == 0) {
            if let Some((c, n, info)) = fence_open(t.text) {
                let lang = info.split_whitespace().next().unwrap_or("").to_string();
                let mut j = i + 1;
                let mut body = Vec::new();
                let mut close = None;
                while j < lines.len() {
                    let lt = lines[j];
                    let (_, lb) = indent_of(lt.text);
                    if is_fence_close(&lt.text[lb..], c, n) {
                        close = Some(lt.range());
                        break;
                    }
                    body.push(lt.skip(cols_bytes(lt.text, cols)).range());
                    j += 1;
                }
                let last = j.min(lines.len() - 1);
                out.push(Block {
                    range: line.start..lines[last].end(),
                    kind: BlockKind::Code { lang, open: line.range(), close, body },
                });
                i = last + 1;
                continue;
            }
            if let Some(rest) = t.text.strip_prefix("$$") {
                let mut ranges = vec![line.range()];
                let r = rest.trim();
                let mut tex = String::new();
                let mut j = i;
                if r.len() >= 2 && r.ends_with("$$") {
                    tex.push_str(r[..r.len() - 2].trim());
                } else {
                    if !r.is_empty() {
                        tex.push_str(r);
                        tex.push('\n');
                    }
                    j = i + 1;
                    while j < lines.len() {
                        let lt = lines[j];
                        ranges.push(lt.range());
                        let body = lt.text.trim();
                        if let Some(b) = body.strip_suffix("$$") {
                            tex.push_str(b);
                            break;
                        }
                        tex.push_str(body);
                        tex.push('\n');
                        j += 1;
                    }
                }
                let last = j.min(lines.len() - 1);
                out.push(Block {
                    range: line.start..lines[last].end(),
                    kind: BlockKind::Math { lines: ranges, tex: tex.trim().to_string() },
                });
                i = last + 1;
                continue;
            }
            if let Some((level, mlen)) = atx(t.text) {
                let content = t.skip(mlen);
                let content = Line { start: content.start, text: content.text.trim_end() };
                out.push(Block {
                    range: t.range(),
                    kind: BlockKind::Heading {
                        level,
                        marker: t.start..t.start + mlen.min(t.text.len()),
                        content: inlines_of(&[content]),
                        setext: false,
                    },
                });
                i += 1;
                continue;
            }
            if is_rule(t.text) {
                out.push(Block { range: t.range(), kind: BlockKind::Rule { line: t.range() } });
                i += 1;
                continue;
            }
            if t.text.starts_with('>') {
                let mut j = i;
                let mut inner = Vec::new();
                while j < lines.len() {
                    let lt = lines[j];
                    let (c2, b2) = indent_of(lt.text);
                    let tt = lt.skip(b2);
                    if c2 >= 4 || !tt.text.starts_with('>') {
                        // Lazy continuation (CommonMark): a line without `>` that would go on the
                        // quote's last paragraph still belongs to the quote.
                        // (Any list item ends a quote, also one not starting at 1, which would
                        // not interrupt a plain paragraph: markdown-it.)
                        let item = c2 < 4 && list_marker(lt.text).is_some();
                        if !lt.is_blank() && !starts_block(lt.text) && !item && ends_in_paragraph(&inner) {
                            inner.push(if c2 >= 4 { lt } else { lt.trim_start() });
                            j += 1;
                            continue;
                        }
                        break;
                    }
                    let mut v = tt.skip(1);
                    if v.text.starts_with(' ') {
                        v = v.skip(1);
                    }
                    if j == i {
                        unwrap.push(lt.start..v.start);
                    }
                    inner.push(v);
                    j += 1;
                }
                out.push(Block { range: line.start..lines[j - 1].end(), kind: quote_kind(&inner, unwrap) });
                i = j;
                continue;
            }
            if let Some(m) = list_marker(line.text) {
                let (block, next) = parse_list(lines, i, m, unwrap);
                out.push(block);
                i = next;
                continue;
            }
            if let Some(last) = comment_block(lines, i, t.text) {
                out.push(Block {
                    range: line.start..lines[last].end(),
                    kind: BlockKind::Comment { lines: lines[i..=last].iter().map(|l| l.range()).collect() },
                });
                i = last + 1;
                continue;
            }
            if let Some(end) = html_block_start(t.text) {
                let (ranges, last) = html_block(lines, i, end);
                out.push(Block {
                    range: line.start..lines[last].end(),
                    kind: BlockKind::Html { lines: ranges, comment: matches!(end, HtmlEnd::Comment) },
                });
                i = last + 1;
                continue;
            }
            if let Some((label, mlen)) = footnote_def(t.text) {
                let (block, next) = parse_footnote(lines, i, t, label, mlen, unwrap);
                out.push(block);
                i = next;
                continue;
            }
            if let Some((label, dest)) = link_def(t.text) {
                let o = t.start;
                out.push(Block {
                    range: t.range(),
                    kind: BlockKind::LinkDef { label: o + label.start..o + label.end, dest: o + dest.start..o + dest.end },
                });
                i += 1;
                continue;
            }
            if i + 1 < lines.len() && t.text.contains('|') {
                if let Some(aligns) = parse_delim_row(lines[i + 1].text) {
                    let header = row_of(line);
                    if header.cells.len() == aligns.len() {
                        let n = aligns.len();
                        let mut rows = vec![header];
                        let mut j = i + 2;
                        while j < lines.len() {
                            let lt = lines[j];
                            // GFM (Joplin): any line goes on the table until a blank line or another
                            // block; Obsidian's needs a `|`.
                            let ends = if joplin() { starts_block(lt.text) } else { !lt.text.contains('|') };
                            if lt.is_blank() || ends {
                                break;
                            }
                            let mut row = row_of(lt);
                            row.cells.truncate(n);
                            while row.cells.len() < n {
                                let p = lt.end();
                                row.cells.push(Cell { content: p..p, inlines: Inlines::default(), merge: Merge::No });
                            }
                            rows.push(row);
                            j += 1;
                        }
                        let nowrap = delim_nowrap(lines[i + 1].text);
                        out.push(Block { range: line.start..lines[j - 1].end(), kind: BlockKind::Table { aligns, nowrap, rows } });
                        i = j;
                        continue;
                    }
                }
            }
        }
        // Paragraph (or the text of a setext heading, when an underline follows).
        let mut j = i;
        let mut para = Vec::new();
        let mut setext = None;
        while j < lines.len() {
            let lt = lines[j];
            if lt.is_blank() {
                break;
            }
            if j > i {
                if let Some(level) = setext_underline(lt.text) {
                    setext = Some((level, lt.trim_start()));
                    j += 1;
                    break;
                }
            }
            if j > i && starts_block(lt.text) && !(top && empty_item(lt.text)) {
                break;
            }
            if j > i && j + 1 < lines.len() && lt.text.contains('|') && parse_delim_row(lines[j + 1].text).is_some() {
                break;
            }
            para.push(lt.trim_start());
            j += 1;
        }
        let last = para.len() - 1;
        match setext {
            Some((level, under)) => {
                // A heading's text ends at its last character (trailing blanks are not part of it).
                para[last] = Line { start: para[last].start, text: para[last].text.trim_end() };
                let marker = under.start..under.start + under.text.trim_end().len();
                out.push(Block { range: para[0].start..marker.end, kind: BlockKind::Heading { level, marker, content: inlines_of(&para), setext: true } });
            }
            None => {
                let range = para[0].start..para[last].end();
                out.push(Block { range, kind: BlockKind::Paragraph(inlines_of(&para)) });
            }
        }
        i = j;
    }
    out
}

/// A footnote definition starting at line `i` (`t`: the line without indentation): its first
/// line's text, lines indented by 4 (with blank lines between), and lazy continuation lines.
fn parse_footnote(lines: &[Line], i: usize, t: Line, label: R, mlen: usize, unwrap: &mut Vec<R>) -> (Block, usize) {
    let first = t.skip(mlen);
    let mut content = vec![first];
    let mut last = i;
    let mut j = i + 1;
    let mut blanks = Vec::new();
    while j < lines.len() {
        let lt = lines[j];
        if lt.is_blank() {
            blanks.push(lt);
            j += 1;
            continue;
        }
        let (c2, _) = indent_of(lt.text);
        if c2 >= 4 {
            content.append(&mut blanks);
            content.push(lt.skip(cols_bytes(lt.text, 4)));
            last = j;
            j += 1;
            continue;
        }
        let table_next = lt.text.contains('|') && j + 1 < lines.len() && parse_delim_row(lines[j + 1].text).is_some();
        if blanks.is_empty() && !starts_block(lt.text) && link_def(lt.text.trim_start()).is_none() && !table_next {
            content.push(lt.trim_start());
            last = j;
            j += 1;
            continue;
        }
        break;
    }
    let marker = t.start..first.start;
    let label = t.start + label.start..t.start + label.end;
    let children = if content.len() == 1 && first.is_blank() { Vec::new() } else { parse_blocks(&content, false, unwrap) };
    (Block { range: t.start..lines[last].end(), kind: BlockKind::Footnote { label, marker, children } }, last + 1)
}

/// A setext underline (up to 3 spaces, then 3 or more `=` or `-`, trailing blanks): its level.
/// CommonMark takes a single one; three keep a line from turning into a heading while `-` or `==`
/// is typed under it.
fn setext_underline(line: &str) -> Option<u8> {
    let (cols, bytes) = indent_of(line);
    let t = line[bytes..].trim_end();
    if cols >= 4 || t.len() < 3 {
        return None;
    }
    if t.bytes().all(|b| b == b'=') {
        Some(1)
    } else if t.bytes().all(|b| b == b'-') {
        Some(2)
    } else {
        None
    }
}

/// An Obsidian comment block starting at line `i` (`t`: its text without indentation): `%%` …
/// `%%` with nothing after the closing one. Its last line, or None (no closing `%%`: not one).
fn comment_block(lines: &[Line], i: usize, t: &str) -> Option<usize> {
    if joplin() {
        return None;
    }
    let rest = t.strip_prefix("%%")?;
    if let Some(close) = rest.find("%%") {
        return rest[close + 2..].trim().is_empty().then_some(i);
    }
    for (j, l) in lines.iter().enumerate().skip(i + 1) {
        if let Some(close) = l.text.find("%%") {
            return l.text[close + 2..].trim().is_empty().then_some(j);
        }
    }
    None
}

fn row_of(line: Line) -> Row {
    let cells = split_row(line.text)
        .into_iter()
        .map(|raw| {
            let cell = &line.text[raw.clone()];
            let lead = cell.len() - cell.trim_start().len();
            let trimmed = cell.trim();
            let content = if trimmed.is_empty() {
                let p = line.start + raw.start + usize::from(cell.starts_with(' '));
                p..p
            } else {
                let s = line.start + raw.start + lead;
                s..s + trimmed.len()
            };
            let view = Line { start: content.start, text: &line.text[content.start - line.start..content.end - line.start] };
            let merge = match trimmed {
                _ if joplin() => Merge::No,
                "<" => Merge::Left,
                "^" => Merge::Up,
                _ => Merge::No,
            };
            IN_CELL.with(|c| c.set(true));
            let inlines = inlines_of(&[view]);
            IN_CELL.with(|c| c.set(false));
            Cell { content, inlines, merge }
        })
        .collect();
    Row { line: line.range(), cells }
}

/// Whether these lines (a quote's content so far) end inside a paragraph, which a lazy line
/// continues.
fn ends_in_paragraph(inner: &[Line]) -> bool {
    if inner.last().is_none_or(|l| l.is_blank()) {
        return false;
    }
    let mut scratch = Vec::new();
    matches!(parse_blocks(inner, false, &mut scratch).last().map(|b| &b.kind), Some(BlockKind::Paragraph(_)))
}

fn quote_kind(inner: &[Line], unwrap: &mut Vec<R>) -> BlockKind {
    let first = inner[0];
    let ft = first.trim_start();
    if let Some(rest) = ft.text.strip_prefix("[!").filter(|_| !joplin()) {
        if let Some(close) = rest.find(']') {
            let kind = rest[..close].to_ascii_lowercase();
            let mut hlen = 2 + close + 1;
            if ft.text[hlen..].starts_with('+') || ft.text[hlen..].starts_with('-') {
                hlen += 1;
            }
            let title = ft.skip(hlen).trim_start();
            let title = Line { start: title.start, text: title.text.trim_end() };
            return BlockKind::Callout {
                kind,
                header: ft.start..ft.start + hlen,
                title: inlines_of(&[title]),
                line: first.range(),
                children: parse_blocks(&inner[1..], false, unwrap),
            };
        }
    }
    BlockKind::Quote { children: parse_blocks(inner, false, unwrap) }
}

fn parse_list(lines: &[Line], first_idx: usize, first: Marker, unwrap: &mut Vec<R>) -> (Block, usize) {
    let start = lines[first_idx].start;
    let mut items = Vec::new();
    let mut last_line = first_idx;
    let mut i = first_idx;
    while i < lines.len() {
        let Some(m) = list_marker(lines[i].text) else { break };
        if m.ordered != first.ordered || m.indent >= first.content_col || m.indent >= 4 {
            break;
        }
        let line = lines[i];
        let mut content = vec![line.skip(m.content_byte)];
        last_line = i;
        let mut j = i + 1;
        let mut blanks = Vec::new();
        while j < lines.len() {
            let lt = lines[j];
            if lt.is_blank() {
                blanks.push(lt);
                j += 1;
                continue;
            }
            let (c2, _) = indent_of(lt.text);
            if c2 >= m.content_col {
                content.append(&mut blanks);
                content.push(lt.skip(cols_bytes(lt.text, m.content_col)));
                last_line = j;
                j += 1;
                continue;
            }
            // (A marker indented 4 or more columns, less than this item's content, starts
            // nothing: the line goes on the paragraph, as markdown-it reads it.)
            // (Kept as written: indented 4 or more, the paragraph inside takes it as a lazy line
            // too, instead of the start of a block.)
            if blanks.is_empty() && !starts_block(lt.text) && list_marker(lt.text).is_none_or(|n| n.indent >= 4) {
                content.push(if indent_of(lt.text).0 >= 4 { lt } else { lt.trim_start() });
                last_line = j;
                j += 1;
                continue;
            }
            break;
        }
        // Blank lines between this item and the next one: keep them in this item (as a trailing
        // blank block) so the caret can sit on them.
        let between_items = !blanks.is_empty()
            && j < lines.len()
            && list_marker(lines[j].text).is_some_and(|n| n.ordered == first.ordered && n.indent < first.content_col && n.indent < 4);
        if between_items {
            content.append(&mut blanks);
            last_line = j - 1;
        }
        // Task box.
        let mut task = None;
        let first_line = content[0];
        let boxes: &[(&str, bool)] = if m.ordered && joplin() { &[] } else { &[("[ ]", false), ("[x]", true), ("[X]", true)] };
        for &(p, checked) in boxes {
            if first_line.text == p || first_line.text.starts_with(&format!("{p} ")) {
                task = Some((checked, first_line.start..first_line.start + 3));
                content[0] = first_line.skip(if first_line.text.len() > 3 { 4 } else { 3 });
                break;
            }
        }
        let content_start = content[0].start;
        let marker = line.start + m.indent_bytes..content_start;
        unwrap.push(marker.clone());
        // After a task box the line is text (`- [x] 1. a` is a box and "1. a", not a list).
        let mut children = if task.is_some() { parse_blocks_para_first(&content, unwrap) } else { parse_blocks(&content, false, unwrap) };
        if between_items {
            // They separate this item from the next one.
            if let Some(Block { kind: BlockKind::Blank { sep, .. }, .. }) = children.last_mut() {
                *sep = true;
            }
        }
        let range = line.start..lines[last_line].end();
        items.push(ListItem { range, marker, ordered: m.ordered, number: m.number, task, content_start, children });
        i = j;
        // Blank lines that ended the item belong to the next block unless another item follows.
        let sibling = i < lines.len()
            && list_marker(lines[i].text).is_some_and(|n| n.ordered == first.ordered && n.indent < first.content_col && n.indent < 4);
        if !sibling {
            while i > last_line + 1 && lines[i - 1].is_blank() {
                i -= 1;
            }
        }
    }
    let kind = BlockKind::List { ordered: first.ordered, start: first.number, items };
    (Block { range: start..lines[last_line].end(), kind }, i)
}

// ---------------------------------------------------------------------------
// Inlines
// ---------------------------------------------------------------------------

/// Parses the lines as one inline run. The lines are joined with `\n` into a virtual string,
/// parsed, and every range is mapped back to the source.
fn inlines_of(lines: &[Line]) -> Inlines {
    let mut virt = String::new();
    let mut segs: Vec<(usize, usize)> = Vec::with_capacity(lines.len()); // (virtual start, source start)
    for (k, l) in lines.iter().enumerate() {
        if k > 0 {
            virt.push('\n');
        }
        segs.push((virt.len(), l.start));
        virt.push_str(l.text);
    }
    let mut nodes = parse_inlines(&virt, 0);
    let map = |p: usize| -> usize {
        let i = segs.partition_point(|s| s.0 <= p).saturating_sub(1);
        segs[i].1 + (p - segs[i].0)
    };
    for n in &mut nodes {
        remap(n, &map);
    }
    Inlines { nodes, lines: lines.iter().map(|l| l.range()).collect() }
}

fn remap(n: &mut Inline, f: &impl Fn(usize) -> usize) {
    n.range = f(n.range.start)..f(n.range.end);
    match &mut n.kind {
        InlineKind::Code { inner } | InlineKind::Math { inner } => *inner = f(inner.start)..f(inner.end),
        InlineKind::Delim { children, .. } | InlineKind::Spoiler { children, .. } => children.iter_mut().for_each(|c| remap(c, f)),
        InlineKind::Link { text, children } => {
            *text = f(text.start)..f(text.end);
            children.iter_mut().for_each(|c| remap(c, f));
        }
        InlineKind::Wiki { display } => *display = f(display.start)..f(display.end),
        InlineKind::Image { alt, src, .. } => {
            *alt = f(alt.start)..f(alt.end);
            *src = f(src.start)..f(src.end);
        }
        InlineKind::AutoLink { url } => *url = f(url.start)..f(url.end),
        InlineKind::FootnoteRef { label } => *label = f(label.start)..f(label.end),
        InlineKind::Html { open, close, children, .. } => {
            *open = f(open.start)..f(open.end);
            if let Some(c) = close {
                *c = f(c.start)..f(c.end);
            }
            children.iter_mut().for_each(|c| remap(c, f));
        }
        _ => {}
    }
}

fn count_run(b: &[u8], i: usize, c: u8) -> usize {
    b[i..].iter().take_while(|&&x| x == c).count()
}

fn find_backtick_close(b: &[u8], from: usize, run: usize) -> Option<usize> {
    let mut j = from;
    while j < b.len() {
        if b[j] == b'`' {
            let r = count_run(b, j, b'`');
            if r == run {
                return Some(j);
            }
            j += r;
        } else {
            j += 1;
        }
    }
    None
}

/// `$…$` (or `$$…$$` inside a paragraph) starting at byte `i`: (inner range, end).
/// `$5 and $10` is not a formula: the opening `$` must not be followed by a space, the closing
/// one not preceded by a space nor followed by a digit.
pub fn scan_inline_math(s: &str, i: usize) -> Option<(R, usize)> {
    let b = s.as_bytes();
    if b.get(i) != Some(&b'$') {
        return None;
    }
    if b.get(i + 1) == Some(&b'$') {
        let close = s[i + 2..].find("$$")?;
        if s[i + 2..i + 2 + close].trim().is_empty() {
            return None;
        }
        return Some((i + 2..i + 2 + close, i + 2 + close + 2));
    }
    let first = s[i + 1..].chars().next()?;
    if first.is_whitespace() {
        return None;
    }
    let mut j = i + 1;
    while j < b.len() {
        match b[j] {
            b'\\' => {
                j += 2;
                continue;
            }
            b'\n' => return None,
            b'$' => {
                let prev = s[..j].chars().next_back().unwrap();
                let next_digit = b.get(j + 1).is_some_and(|x| x.is_ascii_digit());
                if !prev.is_whitespace() && !next_digit && j > i + 1 {
                    return Some((i + 1..j, j + 1));
                }
                return None;
            }
            _ => j += 1,
        }
    }
    None
}

/// The `]` matching the `[` at `i` (code spans and escapes skipped).
fn scan_brackets(s: &str, i: usize) -> Option<usize> {
    let b = s.as_bytes();
    let mut depth = 0i32;
    let mut j = i;
    let text_end = loop {
        if j >= b.len() {
            return None;
        }
        match b[j] {
            b'\\' => {
                j += 2;
                continue;
            }
            b'`' => {
                let r = count_run(b, j, b'`');
                j = find_backtick_close(b, j + r, r).map_or(j + r, |c| c + r);
                continue;
            }
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    break j;
                }
            }
            _ => {}
        }
        j += 1;
    };
    Some(text_end)
}

/// `[text](url)` at `i`: (index of `]`, byte past `)`).
fn scan_link(s: &str, i: usize) -> Option<(usize, usize)> {
    let b = s.as_bytes();
    let text_end = scan_brackets(s, i)?;
    if b.get(text_end + 1) != Some(&b'(') {
        return None;
    }
    let mut k = text_end + 2;
    let mut pd = 1;
    while k < b.len() {
        match b[k] {
            b'(' => pd += 1,
            b')' => {
                pd -= 1;
                if pd == 0 {
                    break;
                }
            }
            b'\n' => return None,
            _ => {}
        }
        k += 1;
    }
    (k < b.len()).then_some((text_end, k + 1))
}

/// The destination inside a link's parentheses `s[open..close]`: surrounding blanks, `<…>` and
/// a trailing `"title"` / `'title'` / `(title)` removed.
pub(crate) fn link_destination(s: &str, open: usize, close: usize) -> R {
    let inner = &s[open..close];
    let lead = inner.len() - inner.trim_start().len();
    let start = open + lead;
    let rest = &s[start..close];
    if let Some(stripped) = rest.strip_prefix('<') {
        if let Some(e) = stripped.find('>') {
            return start + 1..start + 1 + e;
        }
    }
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    start..start + end
}

/// `[text][label]`, `[text][]` or `[label]` at `i` whose label is defined: (index of the
/// text's `]`, end).
fn scan_ref_link(s: &str, i: usize) -> Option<(usize, usize)> {
    let text_end = scan_brackets(s, i)?;
    let b = s.as_bytes();
    let (label, end) = if b.get(text_end + 1) == Some(&b'[') {
        let close = s[text_end + 2..].find(']')? + text_end + 2;
        let l = &s[text_end + 2..close];
        if l.contains(['[', '\n']) {
            return None;
        }
        (if l.trim().is_empty() { &s[i + 1..text_end] } else { l }, close + 1)
    } else {
        if matches!(b.get(text_end + 1), Some(b'(' | b':')) {
            return None;
        }
        (&s[i + 1..text_end], text_end + 1)
    };
    let key = normalize_label(label);
    (!key.is_empty() && REFS.with(|r| r.borrow().links.contains(&key))).then_some((text_end, end))
}

/// `||…||` (`delim`, or `\|\|` in a table cell) at `i`: where the closing one starts. The text
/// in between is not empty and neither starts nor ends with a blank (so `a || b || c` stays
/// text), and has no blank line.
fn scan_spoiler(s: &str, i: usize, delim: &str) -> Option<usize> {
    let from = i + delim.len();
    let first = s[from..].chars().next()?;
    if first.is_whitespace() || first == '|' || first == '\\' {
        return None;
    }
    let mut at = from;
    while let Some(k) = s[at..].find(delim) {
        let close = at + k;
        let inner = &s[from..close];
        if inner.contains("\n\n") {
            return None;
        }
        if !inner.is_empty() && !inner.ends_with(char::is_whitespace) && !inner.ends_with('\\') {
            return Some(close);
        }
        at = close + 1;
    }
    None
}

/// A checkbox `[ ]`, `[x]` or `[X]` at `i` standing on its own (not a link): after the start of
/// the text, a blank or a non-ASCII character (Chinese), and before the end, a blank or a
/// non-ASCII character. So `| [x] |`, `[ ] 待办`, `完成 [x]` are checkboxes; `a[x]`, `[x](…)`,
/// `[x]:` are not. Whether it is checked. Not in Joplin, which has none outside task lists.
fn scan_checkbox(s: &str, i: usize) -> Option<bool> {
    let checked = match s.as_bytes().get(i..i + 3)? {
        b"[ ]" => false,
        b"[x]" | b"[X]" => true,
        _ => return None,
    };
    let free = |c: Option<char>| c.is_none_or(|c| c.is_whitespace() || !c.is_ascii());
    (!joplin() && free(s[..i].chars().next_back()) && free(s[i + 3..].chars().next())).then_some(checked)
}

/// An Obsidian tag `#tag` at `i` (after a line start or a blank): its end. Letters (any script),
/// digits, `_`, `-` and `/`; not digits only (`#123` is an issue number, not a tag).
fn scan_tag(s: &str, i: usize) -> Option<usize> {
    let body = &s[i + 1..];
    let len = body.char_indices().find(|(_, c)| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '/'))).map_or(body.len(), |(k, _)| k);
    let tag = &body[..len];
    (!tag.is_empty() && !tag.chars().all(|c| c.is_ascii_digit())).then_some(i + 1 + len)
}

/// `[^label]` at `i` with a definition: (label range, end).
fn scan_footnote_ref(s: &str, i: usize) -> Option<(R, usize)> {
    let rest = s[i..].strip_prefix("[^")?;
    let close = rest.find(']')?;
    let label = &rest[..close];
    if label.is_empty() || label.contains(|c: char| c.is_whitespace() || c == '[') {
        return None;
    }
    REFS.with(|r| r.borrow().notes.contains(label)).then_some((i + 2..i + 2 + close, i + 2 + close + 1))
}

/// An inline HTML element (`<u>…</u>`, `<br>`, `<img …>`) or comment at `i`.
fn scan_inline_html(s: &str, i: usize, base: usize) -> Option<(Inline, usize)> {
    if s[i..].starts_with("<!--") {
        let end = s[i + 4..].find("-->")? + i + 4 + 3;
        return Some((Inline { range: base + i..base + end, kind: InlineKind::Comment }, end));
    }
    let t = crate::html_in::scan_tag(s, i)?;
    if t.closing {
        return None;
    }
    let name = &s[t.name.clone()];
    let tag = html_tag(name)?;
    let open = base + i..base + t.end;
    if matches!(tag, HtmlTag::Br | HtmlTag::Img) {
        return Some((Inline { range: open.clone(), kind: InlineKind::Html { tag, open, close: None, children: Vec::new() } }, t.end));
    }
    if t.self_closing {
        return None;
    }
    let (cs, ce) = find_html_close(s, t.end, name)?;
    let children = if tag == HtmlTag::Link { parse_link_text(&s[t.end..cs], base + t.end) } else { parse_inlines(&s[t.end..cs], base + t.end) };
    Some((Inline { range: base + i..base + ce, kind: InlineKind::Html { tag, open, close: Some(base + cs..base + ce), children } }, ce))
}

/// The `</name>` closing an element opened before `from` (elements of the same name nest).
fn find_html_close(s: &str, from: usize, name: &str) -> Option<(usize, usize)> {
    let mut depth = 0;
    let mut j = from;
    while let Some(off) = s[j..].find('<') {
        let at = j + off;
        match crate::html_in::scan_tag(s, at) {
            Some(t) => {
                if !t.self_closing && s[t.name.clone()].eq_ignore_ascii_case(name) {
                    if t.closing {
                        if depth == 0 {
                            return Some((at, t.end));
                        }
                        depth -= 1;
                    } else {
                        depth += 1;
                    }
                }
                j = t.end;
            }
            None => j = at + 1,
        }
    }
    None
}

/// `<https://…>`, `<mailto:…>` (a scheme of 2–32 characters, no blanks) or `<a@b.c>`:
/// (address range without the brackets, end).
fn scan_angle_autolink(s: &str, i: usize) -> Option<(R, usize)> {
    let rest = &s[i + 1..];
    let close = rest.find(['>', '<', ' ', '\t', '\n'])?;
    if !rest[close..].starts_with('>') || close == 0 {
        return None;
    }
    let inner = &rest[..close];
    let scheme_ok = inner.split_once(':').is_some_and(|(sch, _)| {
        (2..=32).contains(&sch.len())
            && sch.starts_with(|c: char| c.is_ascii_alphabetic())
            && sch.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
    });
    let email_ok = !inner.contains(':')
        && inner.split_once('@').is_some_and(|(user, host)| !user.is_empty() && host.contains('.') && !host.starts_with('.') && !host.ends_with('.'));
    (scheme_ok || email_ok).then_some((i + 1..i + 1 + close, i + close + 2))
}

/// A bare `http://`, `https://` or `www.` address starting at `i` (GFM; Joplin's linkify, which
/// has its fuzzy matching turned off: `http://`, `https://`, `ftp://`, `file:`, `mailto:`, no
/// `www.`): its end. It runs to a blank, `<` or a non-ASCII character (Chinese text right after an
/// address is not part of it), minus trailing punctuation and unbalanced closing parentheses (and
/// in Joplin's, brackets).
fn scan_bare_url(s: &str, i: usize) -> Option<usize> {
    let rest = &s[i..];
    let prefixes: &[&str] = if joplin() { &["https://", "http://", "ftp://", "file:", "mailto:"] } else { &["https://", "http://", "www."] };
    // Compare bytes: slicing `rest` at the prefix length could land inside a Chinese character.
    let prefix = prefixes
        .iter()
        .copied()
        .find(|p| rest.len() > p.len() && rest.as_bytes()[..p.len()].eq_ignore_ascii_case(p.as_bytes()))?;
    let b = rest.as_bytes();
    let mut end = b.iter().position(|&c| c.is_ascii_whitespace() || c == b'<' || c >= 0x80).unwrap_or(b.len());
    loop {
        let last = b[..end].last().copied();
        match last {
            Some(b'?' | b'!' | b'.' | b',' | b':' | b'*' | b'_' | b'~' | b'\'' | b'"' | b';') => end -= 1,
            Some(b')') if b[..end].iter().filter(|&&c| c == b'(').count() < b[..end].iter().filter(|&&c| c == b')').count() => end -= 1,
            Some(b']') if joplin() && b[..end].iter().filter(|&&c| c == b'[').count() < b[..end].iter().filter(|&&c| c == b']').count() => end -= 1,
            _ => break,
        }
    }
    // Trailing punctuation may have eaten into the prefix (`www.` followed by Chinese).
    if end <= prefix.len() {
        return None;
    }
    let host = &rest[prefix.len()..end];
    (!host.starts_with('.')).then_some(i + end)
}

/// Calls `f` with every inline sequence in `blocks` (paragraphs, headings, callout titles,
/// table cells; through quotes, callouts and lists).
pub fn visit_inlines<'a>(blocks: &'a [Block], f: &mut impl FnMut(&'a [Inline])) {
    for b in blocks {
        match &b.kind {
            BlockKind::Paragraph(i) | BlockKind::Heading { content: i, .. } => f(&i.nodes),
            BlockKind::Quote { children } => visit_inlines(children, f),
            BlockKind::Callout { title, children, .. } => {
                f(&title.nodes);
                visit_inlines(children, f);
            }
            BlockKind::List { items, .. } => items.iter().for_each(|it| visit_inlines(&it.children, f)),
            BlockKind::Table { rows, .. } => rows.iter().for_each(|r| r.cells.iter().for_each(|c| f(&c.inlines.nodes))),
            BlockKind::Footnote { children, .. } => visit_inlines(children, f),
            _ => {}
        }
    }
}

/// `300` or `300x200` (Obsidian image sizes).
fn parse_size(s: &str) -> Option<(u32, u32)> {
    let s = s.trim();
    let (w, h) = match s.split_once('x') {
        Some((w, h)) => (w, h),
        None => (s, "0"),
    };
    let (w, h) = (w.parse::<u32>().ok()?, h.parse::<u32>().ok()?);
    (w > 0).then_some((w, h))
}

/// Whether an embed target names an image file (by extension).
pub fn is_image_path(p: &str) -> bool {
    let p = p.split(['#', '?']).next().unwrap_or(p);
    let Some((_, ext)) = p.rsplit_once('.') else { return false };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "heic" | "heif" | "avif" | "svg" | "ico"
    )
}

fn find_close(s: &str, from: usize, c: u8, n: usize) -> Option<usize> {
    let b = s.as_bytes();
    let mut j = from;
    while j < b.len() {
        match b[j] {
            b'\\' => j += 2,
            b'`' => {
                let r = count_run(b, j, b'`');
                j = find_backtick_close(b, j + r, r).map_or(j + r, |cl| cl + r);
            }
            b'$' => match scan_inline_math(s, j) {
                Some((_, end)) => j = end,
                None => j += 1,
            },
            x if x == c => {
                let r = count_run(b, j, c);
                let prev_ok = s[..j].chars().next_back().is_some_and(|p| !p.is_whitespace());
                let intraword_ok = c != b'_' || s[j + r..].chars().next().is_none_or(|nx| !nx.is_alphanumeric());
                if prev_ok && intraword_ok {
                    if r == n {
                        return Some(j);
                    }
                    if r == 3 && n < 3 {
                        return Some(j + (3 - n));
                    }
                }
                j += r;
            }
            _ => j += 1,
        }
    }
    None
}

fn try_delim(s: &str, i: usize, c: u8, run: usize, base: usize) -> Option<(Inline, usize)> {
    let n = match c {
        b'~' | b'=' if run == 2 => 2,
        b'~' | b'=' => return None,
        _ if run > 3 => return None,
        _ => run,
    };
    let after = i + run;
    let next = s[after..].chars().next()?;
    if next.is_whitespace() {
        return None;
    }
    if c == b'_' && s[..i].chars().next_back().is_some_and(|p| p.is_alphanumeric()) {
        return None;
    }
    let close = find_close(s, after, c, n)?;
    if close == after {
        return None;
    }
    let children = parse_inlines(&s[after..close], base + after);
    let kind = match (c, n) {
        (b'~', _) => DelimKind::Strike,
        (b'=', _) => DelimKind::Highlight,
        (_, 1) => DelimKind::Emph,
        (_, 2) => DelimKind::Strong,
        _ => DelimKind::StrongEmph,
    };
    let end = close + n;
    Some((Inline { range: base + i..base + end, kind: InlineKind::Delim { kind, marker: n, children } }, end))
}

/// Parses `s`; ranges are offset by `base`.
pub fn parse_inlines(s: &str, base: usize) -> Vec<Inline> {
    let b = s.as_bytes();
    let mut out: Vec<Inline> = Vec::new();
    let mut text_start: Option<usize> = None;
    let mut i = 0;
    let flush = |out: &mut Vec<Inline>, ts: &mut Option<usize>, end: usize| {
        if let Some(t) = ts.take() {
            if end > t {
                out.push(Inline { range: base + t..base + end, kind: InlineKind::Text });
            }
        }
    };
    while i < b.len() {
        let c = b[i];
        let found: Option<(Inline, usize)> = match c {
            // `\|\|hidden\|\|` in a table cell.
            b'\\' if s[i..].starts_with("\\|\\|") && !joplin() && SPOILERS.with(|w| w.get()) && IN_CELL.with(|w| w.get()) && scan_spoiler(s, i, "\\|\\|").is_some() => {
                scan_spoiler(s, i, "\\|\\|").map(|close| {
                    let children = parse_inlines(&s[i + 4..close], base + i + 4);
                    (Inline { range: base + i..base + close + 4, kind: InlineKind::Spoiler { marker: 4, children } }, close + 4)
                })
            }
            b'\\' => match s[i + 1..].chars().next() {
                Some('\n') => Some((Inline { range: base + i..base + i + 2, kind: InlineKind::HardBreak }, i + 2)),
                Some(nx) if nx.is_ascii_punctuation() => {
                    Some((Inline { range: base + i..base + i + 2, kind: InlineKind::Escape }, i + 2))
                }
                _ => None,
            },
            b'\n' => {
                // Two or more trailing spaces make a hard break.
                let mut sp = i;
                while sp > 0 && b[sp - 1] == b' ' && text_start.is_some_and(|t| sp > t) {
                    sp -= 1;
                }
                if i - sp >= 2 {
                    flush(&mut out, &mut text_start, sp);
                    Some((Inline { range: base + sp..base + i + 1, kind: InlineKind::HardBreak }, i + 1))
                } else {
                    Some((Inline { range: base + i..base + i + 1, kind: InlineKind::SoftBreak }, i + 1))
                }
            }
            b'`' => {
                let run = count_run(b, i, b'`');
                find_backtick_close(b, i + run, run).map(|close| {
                    (
                        Inline { range: base + i..base + close + run, kind: InlineKind::Code { inner: base + i + run..base + close } },
                        close + run,
                    )
                })
            }
            b'$' => scan_inline_math(s, i).map(|(inner, end)| {
                (
                    Inline { range: base + i..base + end, kind: InlineKind::Math { inner: base + inner.start..base + inner.end } },
                    end,
                )
            }),
            b'!' | b'[' => {
                let embed = c == b'!';
                let at = if embed { i + 1 } else { i };
                let note = if embed { None } else { scan_footnote_ref(s, at) };
                if let Some((label, end)) = note {
                    Some((Inline { range: base + i..base + end, kind: InlineKind::FootnoteRef { label: base + label.start..base + label.end } }, end))
                } else if s[at..].starts_with("[[") && !joplin() {
                    s[at + 2..].find("]]").filter(|&close| !s[at + 2..at + 2 + close].contains('\n')).map(|close| {
                        let inner = at + 2..at + 2 + close;
                        let bar = s[inner.clone()].find('|').map(|p| inner.start + p);
                        let target = inner.start..bar.unwrap_or(inner.end);
                        let display = match bar {
                            Some(p) => p + 1..inner.end,
                            None => inner.clone(),
                        };
                        let end = inner.end + 2;
                        let kind = if embed && WIKI_IMAGES.with(|w| w.get()) && !s[target.clone()].trim().is_empty() {
                            // `![[name|id|300]]`: source `name|id`, size 300, alternative text `name`.
                            let last = s[inner.clone()].rfind('|').map(|p| inner.start + p);
                            let size = last.and_then(|p| parse_size(&s[p + 1..inner.end]));
                            let src_end = match (last, size) {
                                (Some(p), Some(_)) => p,
                                _ => inner.end,
                            };
                            InlineKind::Image { alt: base + target.start..base + target.end, src: base + inner.start..base + src_end, size: size.unwrap_or((0, 0)) }
                        } else if embed && is_image_path(&s[target.clone()]) {
                            // `![[a.png|300]]` is a size, `![[a.png|caption]]` alternative text.
                            let size = bar.and_then(|p| parse_size(&s[p + 1..inner.end]));
                            let alt = if bar.is_some() && size.is_none() { display } else { target.clone() };
                            InlineKind::Image { alt: base + alt.start..base + alt.end, src: base + target.start..base + target.end, size: size.unwrap_or((0, 0)) }
                        } else {
                            InlineKind::Wiki { display: base + display.start..base + display.end }
                        };
                        (Inline { range: base + i..base + end, kind }, end)
                    })
                } else if embed && s[at..].starts_with('[') {
                    scan_link(s, at).map(|(text_end, end)| {
                        let mut alt = at + 1..text_end;
                        let mut size = (0, 0);
                        if let Some(p) = s[alt.clone()].rfind('|').filter(|_| !joplin()) {
                            if let Some(sz) = parse_size(&s[alt.start + p + 1..alt.end]) {
                                size = sz;
                                alt.end = alt.start + p;
                            }
                        }
                        let dest = link_destination(s, text_end + 2, end - 1);
                        (
                            Inline {
                                range: base + i..base + end,
                                kind: InlineKind::Image { alt: base + alt.start..base + alt.end, src: base + dest.start..base + dest.end, size },
                            },
                            end,
                        )
                    })
                } else if s[at..].starts_with('[') {
                    scan_link(s, at)
                        .or_else(|| scan_ref_link(s, at))
                        .map(|(text_end, end)| {
                            let children = parse_link_text(&s[at + 1..text_end], base + at + 1);
                            (
                                Inline {
                                    range: base + i..base + end,
                                    kind: InlineKind::Link { text: base + at + 1..base + text_end, children },
                                },
                                end,
                            )
                        })
                        .or_else(|| scan_checkbox(s, i).map(|checked| (Inline { range: base + i..base + i + 3, kind: InlineKind::Checkbox { checked } }, i + 3)))
                } else {
                    None
                }
            }
            b'<' => scan_inline_html(s, i, base).or_else(|| {
                scan_angle_autolink(s, i).map(|(url, end)| {
                    (Inline { range: base + i..base + end, kind: InlineKind::AutoLink { url: base + url.start..base + url.end } }, end)
                })
            }),
            b'&' => scan_entity(s, i).map(|end| (Inline { range: base + i..base + end, kind: InlineKind::Entity }, end)),
            c if c.is_ascii_alphanumeric()
                && (i == 0
                    || matches!(b[i - 1], b' ' | b'\t' | b'\n' | b'*' | b'_' | b'~' | b'(')
                    || b[i - 1] >= 0x80
                    || (joplin() && matches!(b[i - 1], b'"' | b'\'' | b'['))) =>
            {
                let url = if NO_AUTOLINK.with(|n| n.get()) { None } else { scan_bare_url(s, i) };
                url.map(|end| (Inline { range: base + i..base + end, kind: InlineKind::AutoLink { url: base + i..base + end } }, end))
            }
            b'|' if s[i..].starts_with("||") && !joplin() && SPOILERS.with(|w| w.get()) => scan_spoiler(s, i, "||").map(|close| {
                let children = parse_inlines(&s[i + 2..close], base + i + 2);
                (Inline { range: base + i..base + close + 2, kind: InlineKind::Spoiler { marker: 2, children } }, close + 2)
            }),
            b'%' if s[i..].starts_with("%%") && !joplin() => s[i + 2..].find("%%").map(|close| {
                let end = i + 2 + close + 2;
                (Inline { range: base + i..base + end, kind: InlineKind::Comment }, end)
            }),
            b'#' if !joplin() && (i == 0 || s[..i].ends_with(char::is_whitespace)) => {
                scan_tag(s, i).map(|end| (Inline { range: base + i..base + end, kind: InlineKind::Tag }, end))
            }
            b'*' | b'_' | b'~' | b'=' => {
                let run = count_run(b, i, c);
                match try_delim(s, i, c, run, base) {
                    Some(x) => Some(x),
                    None => {
                        // The whole run is text.
                        if text_start.is_none() {
                            text_start = Some(i);
                        }
                        i += run;
                        continue;
                    }
                }
            }
            _ => None,
        };
        match found {
            Some((node, end)) => {
                flush(&mut out, &mut text_start, i);
                out.push(node);
                i = end;
            }
            None => {
                if text_start.is_none() {
                    text_start = Some(i);
                }
                i += s[i..].chars().next().map_or(1, char::len_utf8);
            }
        }
    }
    flush(&mut out, &mut text_start, b.len());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(nodes: &[Inline]) -> Vec<&'static str> {
        nodes
            .iter()
            .map(|n| match &n.kind {
                InlineKind::Text => "text",
                InlineKind::Escape => "escape",
                InlineKind::SoftBreak => "soft",
                InlineKind::HardBreak => "hard",
                InlineKind::Code { .. } => "code",
                InlineKind::Math { .. } => "math",
                InlineKind::Delim { .. } => "delim",
                InlineKind::Link { .. } => "link",
                InlineKind::Wiki { .. } => "wiki",
                InlineKind::Image { .. } => "image",
                InlineKind::AutoLink { .. } => "auto",
                InlineKind::FootnoteRef { .. } => "note",
                InlineKind::Html { .. } => "html",
                InlineKind::Comment => "comment",
                InlineKind::Tag => "tag",
                InlineKind::Entity => "entity",
                InlineKind::Checkbox { .. } => "checkbox",
                InlineKind::Spoiler { .. } => "spoiler",
            })
            .collect()
    }

    fn block_kinds(blocks: &[Block]) -> Vec<&'static str> {
        blocks
            .iter()
            .map(|b| match &b.kind {
                BlockKind::Paragraph(_) => "para",
                BlockKind::Blank { .. } => "blank",
                BlockKind::Footnote { .. } => "footnote",
                BlockKind::LinkDef { .. } => "linkdef",
                BlockKind::Html { .. } => "html",
                BlockKind::Comment { .. } => "comment",
                BlockKind::Heading { .. } => "heading",
                BlockKind::Rule { .. } => "rule",
                BlockKind::List { .. } => "list",
                _ => "other",
            })
            .collect()
    }

    fn html(src: &str) -> String {
        crate::html::to_html(src).replace("<meta charset=\"utf-8\">", "").replace('\n', "")
    }

    fn joplin_html(src: &str) -> String {
        with_joplin(true, || html(src))
    }

    /// CommonMark details Joplin's notes showed (markdown-it's output in the comments).
    #[test]
    fn commonmark_details_from_joplin_notes() {
        // A marker indented 4 columns under `33.  ` (content at column 5) starts nothing: it goes
        // on the paragraph. Under `34. ` (content at 4) it is a nested list.
        // markdown-it: <ol start="33"><li>__<br>1. a</li><li>__<ol><li>b</li></ol></li></ol>
        let h = html("33.  __\n\t1. a\n34. __\n\t1. b\n");
        assert!(h.starts_with("<ol start=\"33\"><li>"), "{h}");
        assert!(h.contains("__<br>1. a</li><li>"), "{h}");
        assert!(h.contains("<ol><li>b</li></ol></li></ol>"), "{h}");
        // Lazy continuation of a quote. markdown-it: <blockquote><p>a<br>b</p></blockquote>
        assert_eq!(html("> a\nb\n"), "<blockquote><p>a<br>b</p></blockquote>");
        // …but not of a quote ending in something else, nor across a blank line.
        assert!(html("> ```\nb\n").contains("</blockquote><p>b</p>"), "{}", html("> ```\nb\n"));
        assert!(html("> a\n\nb\n").ends_with("</blockquote><p>b</p>"));
        // Any list item ends the quote. markdown-it: `> q\n4. four` → quote, then <ol start="4">.
        assert!(html("> q\n4. four\n").contains("</blockquote><ol start=\"4\">"), "{}", html("> q\n4. four\n"));
        assert!(html("- item\n> q\n2. two\n").matches("<li>").count() >= 2, "{}", html("- item\n> q\n2. two\n"));
        assert!(html("para\n4. four\n").starts_with("<p>para<br>4. four"), "a plain paragraph goes on");
        // An empty list item does not interrupt a paragraph. markdown-it: <p>27:<br>1.<br>2. X</p>
        assert_eq!(html("27:\n1.\n2. X\n"), "<p>27:<br>1.<br>2. X</p>");
        assert!(html("a\n- b\n").contains("<ul>"), "an item with text still interrupts");
        // After a task box the line is text. markdown-it: a box, then " 1. 文字".
        let h = html("- [x] 1. 文字\n");
        assert!(h.contains("checked") && h.contains("1. 文字") && !h.contains("<ol>"), "{h}");
        // Character references. markdown-it: <p>a b &lt; &amp; 中</p>
        let doc = parse_document("a&nbsp;b &lt; &amp; &#x4e2d; &bogus; &#20013;");
        let mut kinds_seen = Vec::new();
        visit_inlines(&doc.blocks, &mut |n| kinds_seen.extend(kinds(n)));
        assert_eq!(kinds_seen.iter().filter(|k| **k == "entity").count(), 5, "{kinds_seen:?}");
        assert_eq!(entity_text("&#x4e2d;").as_deref(), Some("中"));
        assert_eq!(entity_text("&nbsp;").as_deref(), Some("\u{A0}"));
        assert_eq!(entity_text("&bogus;"), None);
        assert!(html("`&lt;`").contains("<code>&amp;lt;</code>"), "no references in code");
        // A full-width space indent stays. markdown-it: <p>　　首行<br>　　次行</p>
        assert_eq!(html("\u{3000}\u{3000}首行\n\u{3000}\u{3000}次行"), "<p>\u{3000}\u{3000}首行<br>\u{3000}\u{3000}次行</p>");
        // Percent-encoded UTF-8 in addresses is shown decoded; ASCII escapes stay.
        assert_eq!(display_url("https://zh.wikipedia.org/wiki/%E7%8E%8B").as_deref(), Some("https://zh.wikipedia.org/wiki/王"));
        assert_eq!(display_url("https://a.com/a%20b"), None);
        assert_eq!(display_url("https://a.com/%FF"), None);
    }

    /// Joplin's Markdown: Obsidian's extras are plain text; linkify finds bare domains.
    #[test]
    fn joplin_dialect() {
        // Obsidian reads these…
        assert!(html("x #chatgpt y").contains("tag") || kinds(&parse_inlines("x #chatgpt y", 0)).contains(&"tag"));
        // …Joplin does not.
        with_joplin(true, || {
            assert_eq!(kinds(&parse_inlines("x #chatgpt y", 0)), vec!["text"]);
            assert_eq!(kinds(&parse_inlines("a %%hidden%% b", 0)), vec!["text"]);
            assert!(!kinds(&parse_inlines("see [[Note]] and ![[pic.png]]", 0)).contains(&"wiki"));
            assert!(!kinds(&parse_inlines("![[pic.png]]", 0)).contains(&"image"));
            let n = parse_inlines("![a|300](x.png)", 0);
            assert!(matches!(&n[0].kind, InlineKind::Image { size: (0, 0), .. }), "{n:?}");
        });
        assert!(with_joplin(true, || block_kinds(&parse_document("%%\nhidden\n%%\n").blocks)).contains(&"para"));
        assert!(!joplin_html("> [!note] T\n> body\n").contains("callout"), "{}", joplin_html("> [!note] T\n> body\n"));
        let t = joplin_html("| a | b |\n|---|---|\n| x | < |\n");
        assert!(t.contains("&lt;") && !t.contains("colspan"), "{t}");
        // Task boxes only in bullet lists.
        assert!(!joplin_html("1. [ ] x\n").contains("checkbox"), "{}", joplin_html("1. [ ] x\n"));
        assert!(joplin_html("- [ ] x\n").contains("checkbox"));
        // Linkify as Joplin sets it up (setupLinkify.ts: fuzzyLink, fuzzyIP, fuzzyEmail off; `file:`
        // added): only addresses with a scheme, also after quotes and brackets; no `www.`, bare
        // domains (`Node.js`) or e-mail addresses.
        with_joplin(true, || {
            let t = "see \"https://a.com/x\" Node.js pan.baidu.com www.example.com/a a@b.com ftp://x.org mailto:a@b.com (t)[https://c.com/d] file:///tmp/a";
            let n = parse_inlines(t, 0);
            let links: Vec<&str> = n.iter().filter(|x| matches!(x.kind, InlineKind::AutoLink { .. })).map(|x| &t[x.range.clone()]).collect();
            assert_eq!(links, vec!["https://a.com/x", "ftp://x.org", "mailto:a@b.com", "https://c.com/d", "file:///tmp/a"]);
        });
        // A table row needs no `|` in GFM (Joplin): the line after the table is its last row.
        let t = joplin_html("| a | b |\n|---|---|\n| 1 | 2 |\n移除记录\n");
        assert!(t.contains("移除记录") && !t.contains("<p>移除记录"), "{t}");
        assert!(html("| a | b |\n|---|---|\n| 1 | 2 |\n移除记录\n").contains("<p>移除记录"), "Obsidian: a paragraph");
        // No link inside a link's text (both dialects).
        for j in [false, true] {
            let h = with_joplin(j, || html("[https://x.com](https://x.com)"));
            assert_eq!(h.matches("<a ").count(), 1, "{h}");
        }
        // Obsidian (GFM) does not link bare domains.
        assert!(!kinds(&parse_inlines("pan.baidu.com", 0)).contains(&"auto"));
    }

    /// Random edits (Markdown's special characters, Chinese, deletions) all over real documents:
    /// whenever the incremental reparse takes an edit, it agrees with parsing the whole text.
    #[test]
    fn incremental_reparse_matches_a_whole_parse() {
        let docs = [include_str!("../../../samples/demo.md"), include_str!("../../../README.md"), include_str!("../../../DEV.md")];
        let pieces = [
            "a", "字", "词语", "*", "**", "_", "`", "[", "]", "(", ")", "#", "# ", "- ", "1. ", "|", "---", "===", ">", "$", "$$", "!", "\\", "[^1]",
            "[x]", ": ", "<", "</", "%%", "==", "~~", " ", "  ", "[[", "]]", "https://e.com", "```", "^", "<div>", "    ", "\t", "[^a]: ", "[d]: /x",
        ];
        // MD_FUZZ_EDITS / MD_FUZZ_SEED: a longer run with another seed.
        let rounds: usize = std::env::var("MD_FUZZ_EDITS").ok().and_then(|v| v.parse().ok()).unwrap_or(1500);
        let mut seed: u64 = std::env::var("MD_FUZZ_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(0x2545_F491_4F6C_DD1D);
        let mut rnd = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n.max(1) as u64) as usize
        };
        let (mut fast, mut total) = (0, 0);
        for src in docs {
            let mut text = src.to_string();
            let mut doc = parse_document(&text);
            for _ in 0..rounds {
                let mut at = rnd(text.len() + 1);
                while !text.is_char_boundary(at) {
                    at -= 1;
                }
                let (removed, inserted) = if rnd(3) == 0 {
                    let n = rnd(3) + 1;
                    let end = text[at..].char_indices().nth(n).map_or(text.len(), |(i, _)| at + i);
                    (text[at..end].to_string(), String::new())
                } else {
                    (String::new(), pieces[rnd(pieces.len())].to_string())
                };
                text.replace_range(at..at + removed.len(), &inserted);
                total += 1;
                match reparse_edit(&mut doc, &text, at, &removed, &inserted) {
                    Some(_) => {
                        fast += 1;
                        let whole = parse_document(&text);
                        let line = text[..at].rfind('\n').map_or(0, |i| i + 1);
                        assert!(same_doc(&doc, &whole), "replacing {removed:?} by {inserted:?} at {at} in line {:?}", &text[line..text[at..].find('\n').map_or(text.len(), |i| at + i)]);
                    }
                    None => doc = parse_document(&text),
                }
            }
        }
        eprintln!("incremental: {fast} of {total} edits");
        assert!(fast * 3 > total, "the incremental path took {fast} of {total} edits");
    }

    #[test]
    fn footnotes_and_link_references() {
        let src = "See[^1] and [^no] and [text][ref], [ref][], [Ref] or [none].\n\n[^1]: The **note**\n    more\n[ref]: https://e.com \"T\"\n[注]: 这是说明\n";
        let doc = parse_document(src);
        assert_eq!(block_kinds(&doc.blocks), ["para", "blank", "footnote", "linkdef", "para", "blank"]);
        let BlockKind::Paragraph(p) = &doc.blocks[0].kind else { panic!() };
        assert_eq!(kinds(&p.nodes), ["text", "note", "text", "link", "text", "link", "text", "link", "text"]);
        let InlineKind::FootnoteRef { label } = &p.nodes[1].kind else { panic!() };
        assert_eq!(&src[label.clone()], "1");
        // Every reference form points at the definition's destination.
        for n in p.nodes.iter().filter(|n| matches!(n.kind, InlineKind::Link { .. })) {
            let InlineKind::Link { text, .. } = &n.kind else { unreachable!() };
            let dest = crate::links::link_dest(src, &doc, &n.range, text).expect("defined");
            assert_eq!(&src[dest], "https://e.com", "{}", &src[n.range.clone()]);
        }
        let BlockKind::Footnote { label, marker, children } = &doc.blocks[2].kind else { panic!() };
        assert_eq!((&src[label.clone()], &src[marker.clone()]), ("1", "[^1]: "));
        let BlockKind::Paragraph(note) = &children[0].kind else { panic!() };
        assert_eq!(note.lines.iter().map(|l| &src[l.clone()]).collect::<Vec<_>>(), ["The **note**", "more"]);
        assert_eq!(doc.note("1").map(|(_, c)| c), Some(marker.end));
        assert!(doc.stops.iter().any(|s| *s == *marker), "the label is a caret position");
        // Labels compare like CommonMark: case and blanks ignored; without a definition `[x]` is text.
        assert!(doc.link_def("REF").is_some() && doc.link_def("none").is_none());
        let plain = parse_document("[ref] [^1]\n");
        let BlockKind::Paragraph(p) = &plain.blocks[0].kind else { panic!() };
        assert_eq!(kinds(&p.nodes), ["text"]);
    }

    #[test]
    fn obsidian_tags_comments_and_setext_headings() {
        // Tags: after a line start or a blank; letters of any script, digits, _ - /; not digits only.
        let src = "#tag 中文#no #标签/子 #123 C#x issue #1a (#paren) `#code` https://e.com/#frag";
        let doc = parse_document(src);
        let BlockKind::Paragraph(p) = &doc.blocks[0].kind else { panic!() };
        let tags: Vec<&str> = p.nodes.iter().filter(|n| matches!(n.kind, InlineKind::Tag)).map(|n| &src[n.range.clone()]).collect();
        assert_eq!(tags, ["#tag", "#标签/子", "#1a"]);

        // %% comments: inline, and blocks of their own lines (across empty lines); no closing %%, no comment.
        let src = "a %%hidden%% b\n\n%%\nblock\n\nstill\n%%\n\n%% one line %%\n\n%% no close\ntext\n";
        let doc = parse_document(src);
        assert_eq!(block_kinds(&doc.blocks), ["para", "blank", "comment", "blank", "comment", "blank", "para", "blank"]);
        let BlockKind::Paragraph(p) = &doc.blocks[0].kind else { panic!() };
        assert_eq!(kinds(&p.nodes), ["text", "comment", "text"]);
        let BlockKind::Comment { lines } = &doc.blocks[2].kind else { panic!() };
        assert_eq!(lines.len(), 5);

        // Setext headings: 3 or more = / - under text; a --- after an empty line stays a rule.
        let src = "Title\nmore\n===\n\nSub\n---\n\npara\n\n---\n\n-- x\nno\n==\n";
        let doc = parse_document(src);
        assert_eq!(block_kinds(&doc.blocks), ["heading", "blank", "heading", "blank", "para", "blank", "rule", "blank", "para", "blank"]);
        let BlockKind::Heading { level, marker, content, setext } = &doc.blocks[0].kind else { panic!() };
        assert_eq!((*level, &src[marker.clone()], *setext), (1, "===", true));
        assert_eq!(content.lines.iter().map(|l| &src[l.clone()]).collect::<Vec<_>>(), ["Title", "more"]);
        assert!(matches!(doc.blocks[2].kind, BlockKind::Heading { level: 2, setext: true, .. }));
        assert!(doc.stops.contains(marker), "the underline is a caret position");
        assert_eq!(doc.suffixes.first().map(|r| &src[r.clone()]), Some("\n==="));
    }

    #[test]
    fn inline_and_block_html() {
        let src = "a <b>bold</b> <br> <img src=\"x.png\" width=20> <span style=\"color:red\">r</span> <!-- c --> Vec<T> x</b>\n\n<details>\n<summary>S</summary>\n\nbody\n\n</details>\n\n<!-- multi\nline -->\ntext\n<div>interrupts</div>\n";
        let doc = parse_document(src);
        let BlockKind::Paragraph(p) = &doc.blocks[0].kind else { panic!() };
        assert_eq!(kinds(&p.nodes), ["text", "html", "text", "html", "text", "html", "text", "html", "text", "comment", "text"]);
        let InlineKind::Html { tag, open, close, children } = &p.nodes[1].kind else { panic!() };
        assert_eq!((*tag, &src[open.clone()], close.as_ref().map(|c| &src[c.clone()])), (HtmlTag::Bold, "<b>", Some("</b>")));
        assert_eq!(kinds(children), ["text"]);
        assert!(matches!(p.nodes[3].kind, InlineKind::Html { tag: HtmlTag::Br, close: None, .. }));
        assert!(matches!(p.nodes[5].kind, InlineKind::Html { tag: HtmlTag::Img, close: None, .. }));
        assert_eq!(&src[p.nodes[10].range.clone()], " Vec<T> x</b>", "unknown and unmatched tags stay text");
        assert_eq!(block_kinds(&doc.blocks), ["para", "blank", "html", "blank", "para", "blank", "html", "blank", "html", "para", "html", "blank"]);
        let BlockKind::Html { lines, comment } = &doc.blocks[8].kind else { panic!() };
        assert!(*comment && lines.len() == 2);
        let BlockKind::Html { lines, .. } = &doc.blocks[2].kind else { panic!() };
        assert_eq!(lines.iter().map(|l| &src[l.clone()]).collect::<Vec<_>>(), ["<details>", "<summary>S</summary>"]);
    }

    #[test]
    fn inline_ranges_point_into_the_source() {
        let src = "a **b *c*** $x^2$ [l](u) [[t|w]]";
        let n = parse_inlines(src, 0);
        assert_eq!(kinds(&n), ["text", "delim", "text", "math", "text", "link", "text", "wiki"]);
        assert_eq!(&src[n[1].range.clone()], "**b *c***");
        let InlineKind::Math { inner } = &n[3].kind else { panic!() };
        assert_eq!(&src[inner.clone()], "x^2");
        let InlineKind::Wiki { display } = &n[7].kind else { panic!() };
        assert_eq!(&src[display.clone()], "w");
        assert_eq!(kinds(&parse_inlines("snake_case_name", 0)), ["text"]);
        assert_eq!(kinds(&parse_inlines("$5 and $10", 0)), ["text"]);
    }

    #[test]
    fn front_matter() {
        let src = "---\ntitle: 笔记\ntags:\n  - a\n---\n\n# H\n";
        let doc = parse_document(src);
        let BlockKind::FrontMatter { body, close, .. } = &doc.blocks[0].kind else { panic!("{:?}", doc.blocks) };
        assert_eq!(body.iter().map(|r| &src[r.clone()]).collect::<Vec<_>>(), ["title: 笔记", "tags:", "  - a"]);
        assert_eq!(&src[close.clone()], "---");
        assert!(matches!(doc.blocks[1].kind, BlockKind::Blank { sep: true, .. }));
        assert!(matches!(doc.blocks[2].kind, BlockKind::Heading { .. }));
        // Not at the very start, or never closed: a rule.
        assert!(matches!(parse_document("x\n\n---\na: b\n---\n").blocks[2].kind, BlockKind::Rule { .. }));
        assert!(matches!(parse_document("---\na: b\n").blocks[0].kind, BlockKind::Rule { .. }));
    }

    #[test]
    fn bare_url_check_never_cuts_a_character() {
        // UniReader crash (v0.4.0): `w` / `h` followed within a few bytes by Chinese.
        for s in ["只有两条 wiki 链接", "h链", "ht链接", "www链", "www.链接", "www.：", "http:链", "https:/链", "hello世界", "www.!"] {
            let n = parse_inlines(s, 0);
            assert!(!n.iter().any(|n| matches!(n.kind, InlineKind::AutoLink { .. })), "{s}");
        }
    }

    #[test]
    fn autolinks() {
        let src = "见https://e.com/a_(b)。和 www.x.org, <mailto:a@b.c> <a@b.cn> (https://p.q/r) <br> http://";
        let n = parse_inlines(src, 0);
        let urls: Vec<&str> = n
            .iter()
            .filter_map(|n| match &n.kind {
                InlineKind::AutoLink { url } => Some(&src[url.clone()]),
                _ => None,
            })
            .collect();
        assert_eq!(urls, ["https://e.com/a_(b)", "www.x.org", "mailto:a@b.c", "a@b.cn", "https://p.q/r"]);
        // Inside a link's text the link wins (its children may hold the address).
        let n = parse_inlines("[https://a.b](https://c.d)", 0);
        assert_eq!(kinds(&n), ["link"]);
    }

    #[test]
    fn images() {
        let src = r#"![a cat](img/cat.png "Title") ![w|300](<my pic.jpg>) ![[b.png|120x80]] ![[c.webp|caption]] ![[Note]] [x](y)"#;
        let n = parse_inlines(src, 0);
        assert_eq!(kinds(&n), ["image", "text", "image", "text", "image", "text", "image", "text", "wiki", "text", "link"]);
        let img = |k: usize| match &n[k].kind {
            InlineKind::Image { alt, src: s, size } => (&src[alt.clone()], &src[s.clone()], *size),
            _ => panic!(),
        };
        assert_eq!(img(0), ("a cat", "img/cat.png", (0, 0)));
        assert_eq!(img(2), ("w", "my pic.jpg", (300, 0)));
        assert_eq!(img(4), ("b.png", "b.png", (120, 80)));
        assert_eq!(img(6), ("caption", "c.webp", (0, 0)));
        assert_eq!(&src[n[0].range.clone()], r#"![a cat](img/cat.png "Title")"#);
        // Inside a link (a linked image).
        let n = parse_inlines("[![x](a.png)](https://e.com)", 0);
        let InlineKind::Link { children, .. } = &n[0].kind else { panic!() };
        assert_eq!(kinds(children), ["image"]);
    }

    #[test]
    fn wiki_embeds_as_images() {
        let src = "![[image.png|8C1F-A]] ![[截图.jpg|8C1F-B|300]] ![[Demo image|8C1F-C]] ![[d.png|40x30]] ![[e.png|caption]] ![[|300]] [[Note]]";
        let img = |n: &[Inline], k: usize| match &n[k].kind {
            InlineKind::Image { alt, src: s, size } => (src[alt.clone()].to_string(), src[s.clone()].to_string(), *size),
            other => panic!("{other:?}"),
        };
        let n = with_wiki_images(true, || parse_inlines(src, 0));
        assert_eq!(kinds(&n), ["image", "text", "image", "text", "image", "text", "image", "text", "image", "text", "wiki", "text", "wiki"]);
        assert_eq!(img(&n, 0), ("image.png".into(), "image.png|8C1F-A".into(), (0, 0)));
        assert_eq!(img(&n, 2), ("截图.jpg".into(), "截图.jpg|8C1F-B".into(), (300, 0)));
        assert_eq!(img(&n, 4), ("Demo image".into(), "Demo image|8C1F-C".into(), (0, 0)));
        assert_eq!(img(&n, 6), ("d.png".into(), "d.png".into(), (40, 30)));
        assert_eq!(img(&n, 8), ("e.png".into(), "e.png|caption".into(), (0, 0)));
        // Off (the default, and again after the scope): as before.
        let n = parse_inlines(src, 0);
        assert_eq!(kinds(&n)[4], "wiki");
        assert_eq!(img(&n, 2), ("8C1F-B|300".into(), "截图.jpg".into(), (0, 0)));
    }

    #[test]
    fn nested_quote_paragraph_maps_across_prefixes() {
        let src = "> one **two\n> three** four\n";
        let doc = parse_document(src);
        let BlockKind::Quote { children } = &doc.blocks[0].kind else { panic!("{:?}", doc.blocks) };
        let BlockKind::Paragraph(inl) = &children[0].kind else { panic!() };
        let strong = &inl.nodes[1];
        assert_eq!(&src[strong.range.clone()], "**two\n> three**");
        assert_eq!(inl.lines.iter().map(|r| &src[r.clone()]).collect::<Vec<_>>(), ["one **two", "three** four"]);
        assert_eq!(doc.unwrap.iter().map(|r| &src[r.clone()]).collect::<Vec<_>>(), ["> "]);
    }

    #[test]
    fn table_cells_and_pipes_in_math() {
        let src = "| a | b |\n|---|:-:|\n| $|A|$ |  |\n";
        let doc = parse_document(src);
        let BlockKind::Table { aligns, rows, .. } = &doc.blocks[0].kind else { panic!() };
        assert_eq!(aligns, &vec![Align::None, Align::Center]);
        assert_eq!(&src[rows[1].cells[0].content.clone()], "$|A|$");
        assert!(rows[1].cells[1].content.is_empty());
    }

    #[test]
    fn merged_table_cells() {
        let src = "| a | b | c |\n|---|---|---|\n| x | < | y |\n| ^ | ^ | z |\n| ^ | w | < |\n| < | ^ | \\< |\n";
        let doc = parse_document(src);
        let BlockKind::Table { rows, .. } = &doc.blocks[0].kind else { panic!() };
        let sp = table_spans(rows, 3, None);
        assert_eq!(sp[1], [(2, 2), (0, 0), (1, 1)]);
        assert_eq!(sp[2], [(0, 0), (0, 0), (1, 1)]);
        // `^` under a two-column area that is not a rectangle: shown as written; `w <` joins.
        assert_eq!(sp[3], [(1, 1), (2, 1), (0, 0)]);
        // `<` in the first column, a `^` that would not keep `w <` a rectangle, `\<`: as written.
        assert_eq!(sp[4], [(1, 1), (1, 1), (1, 1)]);
        // The header does not join the body; the caret in a `<` shows it as written.
        let src = "| a | < |\n|---|---|\n| ^ | b |\n";
        let doc = parse_document(src);
        let BlockKind::Table { rows, .. } = &doc.blocks[0].kind else { panic!() };
        assert_eq!(table_spans(rows, 2, None), [[(2, 1), (0, 0)], [(1, 1), (1, 1)]]);
        assert_eq!(table_spans(rows, 2, Some((0, 1))), [[(1, 1), (1, 1)], [(1, 1), (1, 1)]]);
    }

    #[test]
    fn lists_tasks_blank_lines_and_stops() {
        let src = "- [ ] one\n- [x] two\n  - nested\n\n\n1. a\n";
        let doc = parse_document(src);
        let BlockKind::List { items, .. } = &doc.blocks[0].kind else { panic!("{:?}", doc.blocks) };
        assert_eq!(items[0].task.as_ref().map(|t| t.0), Some(false));
        assert_eq!(&src[items[1].marker.clone()], "- [x] ");
        assert!(matches!(doc.blocks[1].kind, BlockKind::Blank { ref lines, sep: true } if lines.len() == 2));
        assert!(matches!(doc.blocks[2].kind, BlockKind::List { ordered: true, .. }));
        // The final empty line after the last newline is a caret stop.
        assert_eq!(doc.stops.last(), Some(&(src.len()..src.len())));
    }

    #[test]
    fn callout_heading_math_code() {
        let src = "> [!warning] 注意\n> 正文\n\n## 标题\n\n$$\n\\frac{a}{b}\n$$\n\n```rs\nfn main() {}\n```";
        let doc = parse_document(src);
        let BlockKind::Callout { kind, header, .. } = &doc.blocks[0].kind else { panic!() };
        assert_eq!(kind, "warning");
        assert_eq!(&src[header.clone()], "[!warning]");
        let BlockKind::Heading { marker, .. } = &doc.blocks[2].kind else { panic!() };
        assert_eq!(&src[marker.clone()], "## ");
        assert!(matches!(&doc.blocks[4].kind, BlockKind::Math { tex, .. } if tex == "\\frac{a}{b}"));
        assert!(matches!(&doc.blocks[6].kind, BlockKind::Code { lang, body, .. } if lang == "rs" && body.len() == 1));
    }
}

