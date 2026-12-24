//! Editing scenario tests: a small text format shared by the engine runner (`cargo test`,
//! `tests/editing.rs`) and the macOS key-path runner (`MdDemo --cases`).
//!
//! ```text
//! === 有序项末尾回车：编号加一
//! ref: 原引擎 MarkdownListHandler
//! options: auto_pair=off
//! before:
//! 1. a‸
//! keys: <Enter>b
//! after:
//! 1. a
//! 2. b‸
//! ```
//!
//! `‸` is the caret; `⟦…⟧` a selection (the caret at `⟧`). A text block runs to the next
//! directive; trailing empty lines are dropped, and a last line `⏎` means the text ends with a
//! newline. Keys: `<Enter> <S-Enter> <Tab> <S-Tab> <BS> <Del> <M-BS> <Left> <Right> <Up> <Down>
//! <Home> <End> <M-Left> <M-Right> <DocStart> <DocEnd>` (prefix `S-` to extend the selection
//! where it makes sense), `<Marked:…> <Commit:…> <Paste:…>` (input method / paste; `\n` is a
//! newline), `<Undo> <Redo> <SelectAll>`, `<TableOp:11>` (a table operation, `edit::table_op`), `<Fold> <Unfold>`
//! (⌘⌥[ / ⌘⌥]: fold the section the caret is in, open the folded heading it is on); anything else is typed one character at a time
//! (`\<` types `<`).
//!
//! `options:` `auto_pair=off`, `reveal=off`; `images=200x100` answers every image source with
//! that natural size (as the host would after loading it), `images=missing` reports each as
//! not loadable. Without it, images stay unanswered (placeholders). `custom=anim:80` registers
//! the fence language `anim` as a custom block and answers every measurement with 80 pt.
//! `fold=all` folds every heading before the keys, `fold=2` the second heading of the outline.
//! `cjk=on` adds the gap between CJK and Latin text (`Engine::set_cjk_spacing`).
//! `link_urls=collapse` draws links' addresses as icons (`Engine::set_collapse_link_urls`).
//! `hide=on` hides `||…||` and `> [!hide]` content behind an eye (`Engine::set_hide`).
//! `long_math=10` collapses formulas longer than 10 characters (`Engine::set_collapse_long_math`).
//! `cards=320` lays out 320 pt wide with wide tables as cards (`md_set_table_cards`), and checks
//! that no table scrolls sideways instead.
//!
//! Besides comparing the result, every step checks invariants (see `check`): the caret has a
//! rectangle, rests on a caret stop and does not overlap a paragraph it is not part of; undoing
//! everything restores the original and redoing gives the result again; a fresh layout of the
//! result matches the incremental one; and walking the caret through the result is clean.

use crate::edit::cmd;
use crate::layout::Engine;

pub const CARET: char = '‸';
pub const SEL_START: char = '⟦';
pub const SEL_END: char = '⟧';
pub const WIDTH: f32 = 640.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Key {
    Enter,
    ShiftEnter,
    Tab,
    ShiftTab,
    Backspace,
    Delete,
    WordBackspace,
    Left(bool),
    Right(bool),
    Up(bool),
    Down(bool),
    Home(bool),
    End(bool),
    WordLeft(bool),
    WordRight(bool),
    DocStart(bool),
    DocEnd(bool),
    Marked(String),
    Commit(String),
    Paste(String),
    /// A table operation (`edit::table_op` code).
    TableOp(u32),
    /// Fold (true) / open the section at the caret.
    Fold(bool),
    Undo,
    Redo,
    SelectAll,
    Char(char),
}

#[derive(Clone, Debug)]
pub struct Case {
    pub title: String,
    pub reference: String,
    pub options: Vec<(String, String)>,
    pub before: String,
    pub keys: Vec<Key>,
    pub after: String,
    /// 1-based line of the `===` header, for messages.
    pub line: usize,
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(o) => out.push(o),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub fn parse_keys(s: &str) -> Result<Vec<Key>, String> {
    let mut keys = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && i + 1 < chars.len() {
            keys.push(Key::Char(match chars[i + 1] {
                'n' => '\n',
                't' => '\t',
                o => o,
            }));
            i += 2;
            continue;
        }
        if c != '<' {
            keys.push(Key::Char(c));
            i += 1;
            continue;
        }
        // A token up to the matching '>' (escaped '\>' allowed inside).
        let mut j = i + 1;
        let mut raw = String::new();
        while j < chars.len() && chars[j] != '>' {
            if chars[j] == '\\' && j + 1 < chars.len() {
                raw.push(chars[j]);
                raw.push(chars[j + 1]);
                j += 2;
                continue;
            }
            raw.push(chars[j]);
            j += 1;
        }
        if j >= chars.len() {
            return Err(format!("unterminated key token <{raw}"));
        }
        i = j + 1;
        let (name, arg) = raw.split_once(':').map_or((raw.as_str(), None), |(a, b)| (a, Some(b)));
        let (shift, base) = name.strip_prefix("S-").map_or((false, name), |b| (true, b));
        keys.push(match (base, arg) {
            ("Enter", None) if shift => Key::ShiftEnter,
            ("Enter", None) => Key::Enter,
            ("Tab", None) if shift => Key::ShiftTab,
            ("Tab", None) => Key::Tab,
            ("BS", None) => Key::Backspace,
            ("Del", None) => Key::Delete,
            ("M-BS", None) => Key::WordBackspace,
            ("Left", None) => Key::Left(shift),
            ("Right", None) => Key::Right(shift),
            ("Up", None) => Key::Up(shift),
            ("Down", None) => Key::Down(shift),
            ("Home", None) => Key::Home(shift),
            ("End", None) => Key::End(shift),
            ("M-Left", None) => Key::WordLeft(shift),
            ("M-Right", None) => Key::WordRight(shift),
            ("DocStart", None) => Key::DocStart(shift),
            ("DocEnd", None) => Key::DocEnd(shift),
            ("Marked", Some(a)) => Key::Marked(unescape(a)),
            ("Commit", Some(a)) => Key::Commit(unescape(a)),
            ("Paste", Some(a)) => Key::Paste(unescape(a)),
            ("TableOp", Some(a)) => Key::TableOp(a.trim().parse().map_err(|_| format!("bad table op <TableOp:{a}>"))?),
            ("Undo", None) => Key::Undo,
            ("Redo", None) => Key::Redo,
            ("SelectAll", None) => Key::SelectAll,
            ("Fold", None) => Key::Fold(true),
            ("Unfold", None) => Key::Fold(false),
            _ => return Err(format!("unknown key <{raw}>")),
        });
    }
    Ok(keys)
}

fn block_text(lines: &[&str]) -> String {
    let mut lines: Vec<&str> = lines.to_vec();
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    let newline = lines.last() == Some(&"⏎");
    if newline {
        lines.pop();
    }
    let mut s = lines.join("\n");
    if newline {
        s.push('\n');
    }
    s
}

pub fn parse_cases(src: &str) -> Result<Vec<Case>, String> {
    let lines: Vec<&str> = src.lines().collect();
    let mut cases = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i];
        if !l.starts_with("===") {
            i += 1;
            continue;
        }
        let header = i + 1;
        let title = l.trim_start_matches('=').trim().to_string();
        i += 1;
        let (mut reference, mut options, mut before, mut keys, mut after) = (String::new(), Vec::new(), None, None, None);
        while i < lines.len() && !lines[i].starts_with("===") {
            let l = lines[i];
            if let Some(r) = l.strip_prefix("ref:") {
                reference = r.trim().to_string();
                i += 1;
            } else if let Some(o) = l.strip_prefix("options:") {
                for kv in o.split_whitespace() {
                    let (k, v) = kv.split_once('=').unwrap_or((kv, "on"));
                    options.push((k.to_string(), v.to_string()));
                }
                i += 1;
            } else if let Some(k) = l.strip_prefix("keys:") {
                keys = Some(parse_keys(k.trim_start()).map_err(|e| format!("line {}: {e}", i + 1))?);
                i += 1;
            } else if l == "before:" || l == "after:" {
                let is_before = l == "before:";
                i += 1;
                let start = i;
                while i < lines.len() && !is_directive(lines[i]) {
                    i += 1;
                }
                let text = block_text(&lines[start..i]);
                if is_before { before = Some(text) } else { after = Some(text) }
            } else if l.trim().is_empty() || l.starts_with('#') {
                i += 1;
            } else {
                return Err(format!("line {}: unexpected `{l}` in case `{title}`", i + 1));
            }
        }
        let missing = |what: &str| format!("case `{title}` (line {header}) has no `{what}`");
        cases.push(Case {
            title: title.clone(),
            reference,
            options,
            before: before.ok_or_else(|| missing("before:"))?,
            keys: keys.ok_or_else(|| missing("keys:"))?,
            after: after.ok_or_else(|| missing("after:"))?,
            line: header,
        });
    }
    Ok(cases)
}

fn is_directive(l: &str) -> bool {
    l.starts_with("===") || l == "before:" || l == "after:" || l.starts_with("keys:") || l.starts_with("ref:") || l.starts_with("options:")
}

/// Text with selection marks → (plain text, anchor, focus) as UTF-8 offsets.
pub fn split_marks(s: &str) -> (String, usize, usize) {
    let mut text = String::new();
    let (mut caret, mut a, mut f) = (None, None, None);
    for c in s.chars() {
        match c {
            CARET => caret = Some(text.len()),
            SEL_START => a = Some(text.len()),
            SEL_END => f = Some(text.len()),
            _ => text.push(c),
        }
    }
    match (caret, a, f) {
        (Some(p), _, _) => (text, p, p),
        (None, Some(a), Some(f)) => (text, a, f),
        _ => {
            let n = text.len();
            (text, n, n)
        }
    }
}

/// Plain text with the selection marked.
pub fn with_marks(text: &str, anchor: usize, focus: usize) -> String {
    let mut s = text.to_string();
    if anchor == focus {
        s.insert(focus.min(s.len()), CARET);
    } else {
        let (lo, hi) = (anchor.min(focus), anchor.max(focus));
        s.insert(hi, SEL_END);
        s.insert(lo, SEL_START);
    }
    s
}

fn configured(opts: &[(String, String)]) -> Engine {
    let mut e = Engine::new(false, 15.0);
    e.editable = true;
    e.embeds_on = true;
    for (k, v) in opts {
        let on = !matches!(v.as_str(), "off" | "false" | "0");
        match k.as_str() {
            "auto_pair" => e.auto_pair = on,
            "reveal" => e.reveal_markers = on,
            "cjk" => e.set_cjk_spacing(on),
            "link_urls" => e.set_collapse_link_urls(v == "collapse"),
            "hide" => e.set_hide(on),
            "long_math" => e.set_collapse_long_math(true, v.parse().unwrap_or(crate::longmath::DEFAULT_LEN)),
            "cards" => e.table_cards = 1,
            "custom" => e.customs.register(v.split(':').next().unwrap_or("")),
            _ => {}
        }
    }
    e
}

/// The width to lay out at: `cards=N`, else the usual one.
fn width(opts: &[(String, String)]) -> f32 {
    opts.iter().find(|(k, _)| k == "cards").and_then(|(_, v)| v.parse().ok()).unwrap_or(WIDTH)
}

/// Plays the host for images (`options: images=WxH | missing`): answers every new request and
/// lays out again, as the shell does after a layout.
fn serve_images(e: &mut Engine, opts: &[(String, String)]) {
    let mut any = false;
    if let Some((_, v)) = opts.iter().find(|(k, _)| k == "images") {
        let (w, h) = v.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))).unwrap_or((0.0, 0.0));
        while let Some((id, _)) = e.images.next_request() {
            e.images.set_size(id, w, h);
            any = true;
        }
    }
    if let Some((_, v)) = opts.iter().find(|(k, _)| k == "custom") {
        let h: f32 = v.split_once(':').and_then(|(_, h)| h.parse().ok()).unwrap_or(60.0);
        while let Some((id, _)) = e.customs.next_request() {
            e.customs.set_height(id, h);
            any = true;
        }
    }
    if any {
        e.relayout();
    }
}

fn apply(e: &mut Engine, k: &Key) {
    let x = |c: u32, s: bool| if s { c | cmd::EXTEND } else { c };
    match k {
        Key::Enter => e.command(cmd::NEWLINE),
        Key::ShiftEnter => e.command(cmd::SOFT_NEWLINE),
        Key::Tab => e.command(cmd::TAB),
        Key::ShiftTab => e.command(cmd::BACKTAB),
        Key::Backspace => e.command(cmd::DELETE_BACK),
        Key::Delete => e.command(cmd::DELETE_FORWARD),
        Key::WordBackspace => e.command(cmd::DELETE_WORD_BACK),
        Key::Left(s) => e.command(x(cmd::LEFT, *s)),
        Key::Right(s) => e.command(x(cmd::RIGHT, *s)),
        Key::Up(s) => e.command(x(cmd::UP, *s)),
        Key::Down(s) => e.command(x(cmd::DOWN, *s)),
        Key::Home(s) => e.command(x(cmd::LINE_START, *s)),
        Key::End(s) => e.command(x(cmd::LINE_END, *s)),
        Key::WordLeft(s) => e.command(x(cmd::WORD_LEFT, *s)),
        Key::WordRight(s) => e.command(x(cmd::WORD_RIGHT, *s)),
        Key::DocStart(s) => e.command(x(cmd::DOC_START, *s)),
        Key::DocEnd(s) => e.command(x(cmd::DOC_END, *s)),
        Key::Marked(t) => {
            let n = crate::text::len_u16(t);
            e.set_marked_text(t, (n, 0), None);
        }
        Key::Commit(t) | Key::Paste(t) => e.insert_text(t, None),
        Key::Undo => {
            e.undo();
        }
        Key::Redo => {
            e.redo();
        }
        Key::SelectAll => e.command(cmd::SELECT_ALL),
        Key::TableOp(op) => {
            e.table_op(*op);
        }
        Key::Fold(f) => {
            e.fold_at_caret(*f);
        }
        Key::Char(c) => e.insert_text(&c.to_string(), None),
    }
}

/// Invariants of the current state; problems are appended with `when`.
pub fn check(e: &mut Engine, when: &str, out: &mut Vec<String>) {
    let p = e.ed.focus;
    // A selection may reach the very start / end of the document past hidden markers (Select All).
    let edge = e.ed.anchor != p && (p == 0 || p == e.text.len());
    if e.snap(p, 0) != p && !edge {
        out.push(format!("{when}: the caret ({p}) is not on a caret stop"));
    }
    if e.table_cards != 0 && e.placed.iter().any(|p| !p.block.scrolls.is_empty()) {
        out.push(format!("{when}: the table scrolls sideways instead of being cards"));
    }
    if let Some(problem) = e.caret_problem() {
        out.push(format!("{when}: {problem}"));
    }
}

/// Walks the caret from the start to the end of the document checking every stop.
pub fn walk(e: &mut Engine, out: &mut Vec<String>) {
    e.command(cmd::DOC_START);
    let mut seen = 0;
    loop {
        let p = e.ed.focus;
        let before = out.len();
        check(e, &format!("walking, at {p}"), out);
        if out.len() > before + 3 {
            return;
        }
        e.command(cmd::RIGHT);
        seen += 1;
        if e.ed.focus == p || seen > 5000 {
            break;
        }
    }
}

pub struct Outcome {
    pub ok: bool,
    pub report: String,
}

pub fn run_case(case: &Case) -> Outcome {
    let mut problems = Vec::new();
    let (text, a, f) = split_marks(&case.before);
    let (want_text, want_a, want_f) = split_marks(&case.after);
    let mut e = configured(&case.options);
    e.set_text(text.clone());
    e.layout(width(&case.options));
    serve_images(&mut e, &case.options);
    match case.options.iter().find(|(k, _)| k == "fold").map(|(_, v)| v.as_str()) {
        Some("all") => e.fold_all(true),
        Some(n) => {
            if let Some(h) = n.parse::<usize>().ok().and_then(|n| e.outline().get(n.wrapping_sub(1)).cloned()) {
                e.set_folds(&[h.range.start]);
            }
        }
        None => {}
    }
    e.set_selection(a, f);
    if (e.ed.anchor, e.ed.focus) != (a, f) {
        problems.push(format!(
            "`before` puts the caret where it cannot be: wanted {:?}, the engine moved it to {:?}",
            with_marks(&text, a, f),
            with_marks(&text, e.ed.anchor, e.ed.focus)
        ));
    }
    check(&mut e, "before any key", &mut problems);
    for (i, k) in case.keys.iter().enumerate() {
        apply(&mut e, k);
        serve_images(&mut e, &case.options);
        check(&mut e, &format!("after key {} {:?}", i + 1, k), &mut problems);
    }
    let got = with_marks(e.source(), e.ed.anchor, e.ed.focus);
    let final_text = e.source().to_string();
    let want = with_marks(&want_text, want_a, want_f);
    if got != want {
        problems.push(format!("result differs\n    want: {want:?}\n    got:  {got:?}"));
    }
    // A fresh layout of the result has the same geometry as the incremental one.
    let (sel_a, sel_f, aff) = (e.ed.anchor, e.ed.focus, e.ed.affinity);
    let inc_caret = e.caret_rect(sel_f, aff);
    let inc_height = e.doc_height();
    let mut fresh = configured(&case.options);
    fresh.set_text(e.source().to_string());
    let folds = e.folds().to_vec();
    fresh.set_folds(&folds);
    // Wide tables scrolled as far as in the incremental run (the view state, like folds).
    fresh.table_scroll = e.table_scroll.clone();
    fresh.table_caret_seen = (sel_f, fresh.revision);
    fresh.layout(width(&case.options));
    serve_images(&mut fresh, &case.options);
    fresh.set_selection(sel_a, sel_f);
    if e.ed.open_line.is_some() {
        fresh.ed.open_line = e.ed.open_line;
        (fresh.ed.anchor, fresh.ed.focus) = (sel_a, sel_f);
        fresh.relayout();
    }
    fresh.ed.affinity = aff;
    let fresh_caret = fresh.caret_rect(sel_f, aff);
    let close = |a: Option<(f32, f32, f32, f32)>, b: Option<(f32, f32, f32, f32)>| match (a, b) {
        (Some(a), Some(b)) => (a.0 - b.0).abs() < 0.6 && (a.1 - b.1).abs() < 0.6 && (a.3 - b.3).abs() < 0.6,
        (None, None) => true,
        _ => false,
    };
    if (inc_height - fresh.doc_height()).abs() > 0.6 || !close(inc_caret, fresh_caret) {
        problems.push(format!(
            "incremental and fresh layout differ: height {inc_height:.1} vs {:.1}, caret {inc_caret:?} vs {fresh_caret:?}",
            fresh.doc_height()
        ));
    }
    walk(&mut fresh, &mut problems);
    // Undo everything → the original text; redo everything → the result.
    let mut n = 0;
    while e.undo() && n < 10_000 {
        n += 1;
    }
    if e.source() != text {
        problems.push(format!("undoing everything gives {:?}, not the original", e.source()));
    }
    while e.redo() && n > 0 {
        n -= 1;
    }
    if e.source() != final_text {
        problems.push(format!("redoing everything gives {:?}, not the result {final_text:?}", e.source()));
    }
    let mut report = format!("{} (line {})", case.title, case.line);
    for p in &problems {
        report.push_str("\n  - ");
        report.push_str(p);
    }
    Outcome { ok: problems.is_empty(), report }
}

/// Runs every `*.cases` file in `dir`; returns (passed, failed, report).
pub fn run_dir(dir: &std::path::Path) -> (usize, usize, String) {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x == "cases")).collect())
        .unwrap_or_default();
    files.sort();
    let (mut pass, mut fail) = (0, 0);
    let mut report = String::new();
    for f in files {
        let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let src = std::fs::read_to_string(&f).unwrap_or_default();
        match parse_cases(&src) {
            Err(e) => {
                fail += 1;
                report.push_str(&format!("✗ {name}: {e}\n"));
            }
            Ok(cases) => {
                for c in &cases {
                    let o = run_case(c);
                    if o.ok {
                        pass += 1;
                        report.push_str(&format!("✓ {name}: {}\n", c.title));
                    } else {
                        fail += 1;
                        report.push_str(&format!("✗ {name}: {}\n", o.report));
                    }
                }
            }
        }
    }
    (pass, fail, report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_round_trip() {
        let src = "=== t\nref: r\nbefore:\na‸\n\nkeys: <Enter>b\\<<Paste:x\\ny>\nafter:\na\nb<x\ny‸\n⏎\n";
        let cases = parse_cases(src).unwrap();
        assert_eq!(cases.len(), 1);
        let c = &cases[0];
        assert_eq!(c.before, "a‸");
        assert_eq!(c.after, "a\nb<x\ny‸\n");
        assert_eq!(c.keys, vec![Key::Enter, Key::Char('b'), Key::Char('<'), Key::Paste("x\ny".into())]);
        assert_eq!(split_marks("a⟦bc⟧d"), ("abcd".into(), 1, 3));
        assert_eq!(with_marks("abcd", 1, 3), "a⟦bc⟧d");
    }
}
