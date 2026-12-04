//! The document as text to read aloud (screen readers: TalkBack, VoiceOver): what is shown,
//! without Markdown's markers. One line per paragraph, heading, list item or table row (a screen
//! reader pauses at line ends): list items keep their bullet or number (☐ / ☑ for tasks), table
//! cells are separated by ", ", code and formulas are read as written; link definitions, comments
//! and rules are left out. An editor reads the source instead (its caret positions are the
//! source's); this is for readers.

use crate::layout::Engine;
use crate::outline::plain_text;
use crate::parse::{Block, BlockKind, parse_document};

thread_local! {
    /// The document's footnote labels in the order of reference (their numbers).
    static NOTES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// `src` as text to read aloud.
pub fn readable_text(src: &str) -> String {
    let doc = parse_document(src);
    let mut lines = Vec::new();
    // (An HTML block's Markdown is read by a nested call: the outer numbers come back after it.)
    let outer = NOTES.with(|n| n.replace(doc.note_order.clone()));
    blocks(src, &doc.blocks, &mut lines);
    NOTES.with(|n| *n.borrow_mut() = outer);
    lines.join("\n")
}

fn push(lines: &mut Vec<String>, s: &str) {
    let s = s.trim();
    if !s.is_empty() {
        lines.push(s.to_string());
    }
}

fn inline(src: &str, nodes: &[crate::parse::Inline]) -> String {
    let mut t = String::new();
    plain_text(src, nodes, &mut t);
    t
}

fn blocks(src: &str, list: &[Block], lines: &mut Vec<String>) {
    for b in list {
        match &b.kind {
            BlockKind::Paragraph(inl) => push(lines, &inline(src, &inl.nodes)),
            BlockKind::Heading { content, .. } => push(lines, &inline(src, &content.nodes)),
            BlockKind::Code { body, .. } => {
                for l in body {
                    push(lines, &src[l.clone()]);
                }
            }
            BlockKind::Math { tex, .. } => push(lines, tex),
            BlockKind::FrontMatter { body, .. } => {
                for r in crate::properties::rows(src, body) {
                    push(lines, &format!("{}: {}", r.key, r.value));
                }
            }
            BlockKind::Quote { children } => blocks(src, children, lines),
            BlockKind::Callout { title, children, .. } => {
                push(lines, &inline(src, &title.nodes));
                blocks(src, children, lines);
            }
            BlockKind::List { items, .. } => {
                for it in items {
                    let mut sub = Vec::new();
                    blocks(src, &it.children, &mut sub);
                    let mark = match (&it.task, it.ordered) {
                        (Some((true, _)), _) => "☑".to_string(),
                        (Some((false, _)), _) => "☐".to_string(),
                        (None, true) => format!("{}.", it.number),
                        (None, false) => "•".to_string(),
                    };
                    match sub.first_mut() {
                        Some(first) => *first = format!("{mark} {first}"),
                        None => sub.push(mark),
                    }
                    lines.extend(sub);
                }
            }
            BlockKind::Table { aligns, rows } => {
                // Cells inside a merged one are not read.
                let spans = crate::parse::table_spans(rows, aligns.len(), None);
                for (row, sp) in rows.iter().zip(&spans) {
                    let cells: Vec<String> =
                        row.cells.iter().zip(sp).filter(|(_, s)| s.0 > 0).map(|(c, _)| inline(src, &c.inlines.nodes).trim().to_string()).collect();
                    push(lines, &cells.join(", "));
                }
            }
            BlockKind::Footnote { label, children, .. } => {
                let mut sub = Vec::new();
                blocks(src, children, &mut sub);
                let l = &src[label.clone()];
                // Read with the number it is shown with.
                let l = &NOTES.with(|n| n.borrow().iter().position(|x| x == l)).map_or_else(|| l.to_string(), |k| (k + 1).to_string());
                match sub.first_mut() {
                    Some(first) => *first = format!("{l} {first}"),
                    None => sub.push(l.to_string()),
                }
                lines.extend(sub);
            }
            BlockKind::Html { lines: ls, comment } => {
                if !comment {
                    let joined: Vec<&str> = ls.iter().map(|l| &src[l.clone()]).collect();
                    let md = crate::html_in::html_block_markdown(&joined.join("\n"));
                    let t = readable_text(&md);
                    if !t.is_empty() {
                        lines.extend(t.lines().map(str::to_string));
                    }
                }
            }
            BlockKind::Rule { .. } | BlockKind::LinkDef { .. } | BlockKind::Comment { .. } | BlockKind::Blank { .. } => {}
        }
    }
}

impl Engine {
    /// The document as text to read aloud (see the module notes).
    pub fn readable_text(&self) -> String {
        crate::parse::with_wiki_images(self.wiki_images, || readable_text(&self.text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn footnotes_are_read_with_their_numbers() {
        assert_eq!(readable_text("甲[^b] 乙[^a]\n\n[^a]: 注 A\n[^b]: 注 B\n"), "甲 乙\n2 注 A\n1 注 B");
    }

    #[test]
    fn what_a_screen_reader_reads() {
        let src = "---\ntitle: 笔记\n---\n\n# 标题\n\n**粗体** 和 [链接](https://e.com) `代码` ==高亮== #标签\n\n- 一\n- [x] 做完了\n  - 子项\n\n3. 第三\n\n> 引用\n\n| 名称 | 说明 |\n|---|---|\n| 甲 | 一 |\n\n```\nlet x = 1\n```\n\n$$\nE=mc^2\n$$\n\n---\n\n[d]: https://e.com\n%%注释%%\n";
        assert_eq!(
            readable_text(src),
            "title: 笔记\n标题\n粗体 和 链接 代码 高亮 #标签\n• 一\n☑ 做完了\n• 子项\n3. 第三\n引用\n名称, 说明\n甲, 一\nlet x = 1\nE=mc^2"
        );
    }
}
