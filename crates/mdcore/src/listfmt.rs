//! Formatting list indentation (`Engine::format_lists`).
//!
//! A list whose first item is indented four columns or more (written with tabs in another editor,
//! often with tabs and spaces mixed) is not a list in Markdown: the parser shows it as a paragraph
//! of `- item` lines. Instead of guessing a structure at every parse, the host can have such lists
//! rewritten once in the standard form, the way the editor's Tab writes it: a child item indented
//! with spaces to its parent's text (`- ` two columns, `1. ` three). Then the file is a proper
//! nested list everywhere (Obsidian, GitHub).
//!
//! The nesting follows the user's previous editor (swift-markdown-engine): a tab counts as two
//! spaces, and an item indented deeper than the one above it is its child. With
//!
//! ```text
//! ⇥- 政治权力
//! ··········- 选举权
//! ····- 表达权
//! ⇥⇥- 民主管理权
//! ⇥- 人身权利
//! ```
//!
//! 选举权, 表达权 and 民主管理权 are children of 政治权力, and 人身权利 is its sibling. Only such
//! lists change (top level, outside quotes); lists that already parse as lists stay as written.

use std::ops::Range;

use crate::layout::Engine;
use crate::parse::{BlockKind, parse_document};

/// Leading whitespace: (tabs, spaces, bytes).
fn lead(s: &str) -> (usize, usize, usize) {
    let (mut tabs, mut spaces, mut n) = (0, 0, 0);
    for b in s.bytes() {
        match b {
            b'\t' => tabs += 1,
            b' ' => spaces += 1,
            _ => break,
        }
        n += 1;
    }
    (tabs, spaces, n)
}

/// Columns of leading whitespace as Markdown counts them (a tab to the next multiple of 4).
fn columns(s: &str) -> usize {
    let mut cols = 0;
    for b in s.bytes() {
        match b {
            b'\t' => cols += 4 - cols % 4,
            b' ' => cols += 1,
            _ => break,
        }
    }
    cols
}

/// A list marker at the start of `t` (after the indentation): the marker (`-`, `*`, `+`, `12.`,
/// `3)`) and the rest of the line after it and its blanks.
fn marker(t: &str) -> Option<(&str, &str)> {
    let b = t.as_bytes();
    let n = if matches!(b.first(), Some(b'-' | b'*' | b'+')) {
        1
    } else {
        let d = b.iter().take_while(|c| c.is_ascii_digit()).count();
        if d == 0 || d > 9 || !matches!(b.get(d), Some(b'.' | b')')) {
            return None;
        }
        d + 1
    };
    match b.get(n) {
        None => Some((&t[..n], "")),
        Some(b' ' | b'\t') => Some((&t[..n], t[n..].trim_start_matches([' ', '\t']))),
        _ => None,
    }
}

/// `text` with every such list re-indented, or None when there is none.
pub fn format_lists(text: &str) -> Option<String> {
    let doc = parse_document(text);
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for b in &doc.blocks {
        let BlockKind::Paragraph(inl) = &b.kind else { continue };
        // The paragraph's whole source lines (its ranges start after the indentation).
        let lines: Vec<Range<usize>> = inl
            .lines
            .iter()
            .map(|r| {
                let s = text[..r.start].rfind('\n').map_or(0, |i| i + 1);
                s..text[s..].find('\n').map_or(text.len(), |i| s + i)
            })
            .collect();
        // From the first line that is an item indented four columns or more (the lines before
        // it are ordinary text) to the end of the paragraph.
        let Some(k0) = lines.iter().position(|l| {
            let line = &text[l.clone()];
            columns(line) >= 4 && marker(&line[lead(line).2..]).is_some()
        }) else {
            continue;
        };
        // (level of the item, column its text starts at in the result)
        let mut stack: Vec<(usize, usize)> = Vec::new();
        let mut out = String::new();
        for (k, l) in lines.iter().enumerate().skip(k0) {
            let line = &text[l.clone()];
            let (tabs, spaces, n) = lead(line);
            let body = &line[n..];
            if k > k0 {
                out.push('\n');
            }
            match marker(body) {
                Some((m, rest)) => {
                    let level = 2 * tabs + spaces;
                    while stack.last().is_some_and(|&(l, _)| l >= level) {
                        stack.pop();
                    }
                    let at = stack.last().map_or(0, |&(_, c)| c);
                    out.push_str(&" ".repeat(at));
                    out.push_str(m);
                    if !rest.is_empty() {
                        out.push(' ');
                        out.push_str(rest);
                    }
                    stack.push((level, at + m.len() + 1));
                }
                // Text continuing an item: under the item's text.
                None => {
                    out.push_str(&" ".repeat(stack.last().map_or(0, |&(_, c)| c)));
                    out.push_str(body);
                }
            }
        }
        let range = lines[k0].start..lines[lines.len() - 1].end;
        if text[range.clone()] != out {
            edits.push((range, out));
        }
    }
    if edits.is_empty() {
        return None;
    }
    let mut s = text.to_string();
    for (r, with) in edits.into_iter().rev() {
        s.replace_range(r, &with);
    }
    Some(s)
}

impl Engine {
    /// Rewrites the indentation of lists Markdown does not see as lists (see the module notes) as
    /// one undoable change; the caret keeps its place in the text. False when there is none (or
    /// the engine is read-only).
    pub fn format_lists(&mut self) -> bool {
        if !self.editable {
            return false;
        }
        let Some(new) = format_lists(&self.text) else { return false };
        let old = self.text.as_str();
        // Replace only the part that differs.
        let mut a = old.bytes().zip(new.bytes()).take_while(|(x, y)| x == y).count();
        while !old.is_char_boundary(a) {
            a -= 1;
        }
        let max_b = old.len().min(new.len()) - a;
        let mut b = old.bytes().rev().zip(new.bytes().rev()).take(max_b).take_while(|(x, y)| x == y).count();
        while !old.is_char_boundary(old.len() - b) {
            b -= 1;
        }
        let (old_end, new_end) = (old.len() - b, new.len() - b);
        let f = self.ed.focus;
        let caret = if f <= a {
            f
        } else if f >= old_end {
            f - old_end + new_end
        } else {
            new_end
        };
        self.replace_range(a..old_end, &new[a..new_end]);
        self.set_selection(caret, caret);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The user's note (UniReader, 2026-12-02): lists right under headings, indented with tabs,
    /// 4 and 10 spaces mixed in.
    const NOTE: &str = "### 宪法规定的权利\n\t- 政治权力\n          - 选举权\n    - ==表达权==\n\t\t- 民主管理权\n\t\t- 监督权\n\t- ==人身权利==\n\t\t- 生命健康权\n\t\t- 人身自由权\n\t- 财产权利\n\t\t- 私有财产权\n\n后面的段落\n";

    #[test]
    fn tab_indented_lists_get_standard_indentation() {
        let out = format_lists(NOTE).expect("formatted");
        assert_eq!(
            out,
            "### 宪法规定的权利\n- 政治权力\n  - 选举权\n  - ==表达权==\n  - 民主管理权\n  - 监督权\n- ==人身权利==\n  - 生命健康权\n  - 人身自由权\n- 财产权利\n  - 私有财产权\n\n后面的段落\n"
        );
        // Now a nested list: three items, the first with four children.
        let doc = parse_document(&out);
        let BlockKind::List { items, .. } = &doc.blocks[1].kind else { panic!("{:?}", doc.blocks[1].kind) };
        assert_eq!(items.len(), 3);
        let BlockKind::List { items: kids, .. } = &items[0].children.last().unwrap().kind else { panic!() };
        assert_eq!(kids.len(), 4);
        // Formatting again changes nothing.
        assert_eq!(format_lists(&out), None);
    }

    #[test]
    fn only_lists_markdown_does_not_see_change() {
        // After a line of text, ordered markers keep their numbers; continuation text goes under its item.
        assert_eq!(
            format_lists("特点：\n\t1. 一是\n\t\t第二行\n\t2. 二是\n").as_deref(),
            Some("特点：\n1. 一是\n   第二行\n2. 二是\n")
        );
        // Lists that already are lists, code, quotes: as written.
        for src in ["- a\n\t- b\n    - c\n", "1. a\n    - b\n", "```\n    - code\n```\n", "> \t- quoted\n", "a\n\n    plain indented text\n"] {
            assert_eq!(format_lists(src), None, "{src:?}");
        }
    }

    #[test]
    fn the_engine_formats_as_one_undoable_change() {
        let mut e = Engine::new(false, 15.0);
        e.editable = true;
        e.set_text(NOTE.into());
        e.layout(600.0);
        let at = NOTE.find("后面").unwrap();
        e.set_selection(at, at);
        assert!(e.format_lists());
        let moved = e.source().find("后面").unwrap();
        assert_eq!(e.ed.focus, moved, "the caret stays before 后面");
        assert!(!e.format_lists(), "nothing left to format");
        assert!(e.undo());
        assert_eq!(e.source(), NOTE);
        // Read-only: nothing changes.
        let mut r = Engine::new(false, 15.0);
        r.set_text(NOTE.into());
        assert!(!r.format_lists());
    }
}
