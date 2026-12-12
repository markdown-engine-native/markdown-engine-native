//! Replays an input log (~/Library/Logs/MarkdownEngineNative-input.log) through the engine from an
//! empty document, reporting where the engine's marked text differs from what the log recorded
//! and any panic. Skipped unless IME_LOG names the file (IME_SPACING=0: without the CJK–Latin gap):
//!   IME_LOG=~/Library/Logs/MarkdownEngineNative-input.log cargo test --release --test ime_replay -- --nocapture
use std::panic::{AssertUnwindSafe, catch_unwind};
use mdcore::Engine;
use mdcore::edit::cmd;

fn unquote(s: &str) -> (String, &str) {
    let b = s.strip_prefix('"').unwrap();
    let mut out = String::new();
    let mut it = b.char_indices();
    while let Some((i, c)) = it.next() {
        match c {
            '"' => return (out, &b[i + 1..]),
            '\\' => match it.next().unwrap().1 {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                '0' => out.push('\0'),
                'u' => {
                    it.next();
                    let mut h = String::new();
                    for (_, c) in it.by_ref() { if c == '}' { break } h.push(c) }
                    out.push(char::from_u32(u32::from_str_radix(&h, 16).unwrap()).unwrap());
                }
                c => out.push(c),
            },
            c => out.push(c),
        }
    }
    panic!("unterminated {s}")
}

fn range(s: &str, key: &str) -> (usize, usize) {
    let r = &s[s.find(key).unwrap() + key.len() + 1..];
    let r = &r[..r.find('}').unwrap()];
    let mut p = r.split(", ").map(|x| x.parse::<usize>().unwrap());
    (p.next().unwrap(), p.next().unwrap())
}

#[test]
fn replay_input_log() {
    let Ok(path) = std::env::var("IME_LOG") else { return };
    let log = std::fs::read_to_string(path).unwrap();
    let mut e = Engine::new(false, 14.0);
    e.editable = true;
    e.set_cjk_spacing(std::env::var("IME_SPACING").map(|v| v != "0").unwrap_or(true));
    e.set_text(String::new());
    e.layout(400.0);
    let repl = |r: (usize, usize)| if r.0 > u32::MAX as usize { None } else { Some(r) };
    for (n, line) in log.lines().enumerate() {
        let Some((_, rest)) = line.split_once(' ') else { continue };
        // Lines from v0.39.1 on name the editor view first ("v6000…").
        let rest = match rest.split_once(' ') {
            Some((v, r)) if v.starts_with('v') && v[1..].bytes().all(|b| b.is_ascii_hexdigit()) => r,
            _ => rest,
        };
        let r = catch_unwind(AssertUnwindSafe(|| {
            if let Some(a) = rest.strip_prefix("insertText ") {
                let (s, tail) = unquote(a);
                e.insert_text(&s, repl(range(tail, "replacement=")));
            } else if let Some(a) = rest.strip_prefix("setMarkedText ") {
                let (s, tail) = unquote(a);
                e.set_marked_text(&s, range(tail, "selected="), repl(range(tail, "replacement=")));
                if !s.is_empty() && e.marked_range_u16().is_none() {
                    println!("line {}: marked lost after {:?}; source tail {:?}", n + 1, s, tail_of(e.source()));
                }
            } else if rest.starts_with("unmarkText") {
                e.unmark_text();
            } else if let Some(c) = rest.strip_prefix("doCommand ") {
                let code = match c {
                    "deleteBackward:" => cmd::DELETE_BACK, "insertNewline:" => cmd::NEWLINE, "moveDown:" => cmd::DOWN,
                    "moveUp:" => cmd::UP, "moveLeft:" => cmd::LEFT, "moveRight:" => cmd::RIGHT,
                    "moveToLeftEndOfLine:" => cmd::LINE_LEFT, "moveToRightEndOfLine:" => cmd::LINE_RIGHT,
                    _ => { println!("line {}: unknown {c}", n + 1); return }
                };
                e.command(code);
            } else if rest.starts_with("keyDown") {
                if rest.ends_with("marked=true") != e.marked_range_u16().is_some() {
                    println!("line {}: log says {rest:?}, engine marked={:?}", n + 1, e.marked_range_u16());
                }
                return;
            }
            e.layout(400.0);
            e.paint(0.0, 1e6);
        }));
        if r.is_err() {
            println!("line {}: PANIC at {line:?}; source tail {:?}", n + 1, tail_of(e.source()));
        }
    }
    println!("final source:\n{}", e.source());
}

fn tail_of(s: &str) -> &str {
    let mut i = s.len().saturating_sub(80);
    while !s.is_char_boundary(i) { i += 1 }
    &s[i..]
}
