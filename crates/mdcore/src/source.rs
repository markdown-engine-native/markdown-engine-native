//! Source mode: the Markdown shown as written — every marker visible, one line after another at
//! the same height, nothing typeset — with its syntax coloured. The colours come from the engine's
//! own parse (the same reading as the live view, dialects included); fenced code is coloured by its
//! language (`highlight.rs`). An HTML note (`Dialect::Html`) is coloured as HTML.
//!
//! Layout uses a plain document (parse.rs `plain_document`: one paragraph per line) so that the
//! caret stops everywhere and nothing is asked of the host (pictures, attachments, custom blocks);
//! `spans` gives each source range its look.

use std::ops::Range;

use crate::highlight::{self, Tok};
use crate::parse::{Block, BlockKind, DelimKind, Doc, HtmlTag, Inline, InlineKind, R};

/// How a source range looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Look {
    /// `#`, `**`, `[`, `](`, `>`, fences, table pipes: the marker colour.
    Marker,
    /// A heading's text (bold, accent colour).
    Heading,
    Strong,
    Emph,
    StrongEmph,
    Strike,
    Highlight,
    /// A link's text, a `[[link]]`, a footnote reference.
    Link,
    /// An address (a link destination, a bare URL, an image source).
    Url,
    /// Inline code and code without a language.
    Code,
    /// `$…$`, `$$…$$`.
    Math,
    /// A list marker (`-`, `1.`) and a task box.
    ListMarker,
    /// HTML tags.
    Html,
    /// `<!-- -->`, `%%…%%`.
    Comment,
    /// An Obsidian `#tag`.
    Tag,
    /// A token of fenced code / HTML / YAML (`highlight::Tok`).
    Syntax(Tok),
}

/// The looks of `text` read as Markdown (`doc`: its parse): (range, look), outer constructs first
/// (a later range drawn over an earlier one), sorted by start.
pub fn spans(text: &str, doc: &Doc) -> Vec<(R, Look)> {
    let mut out = Vec::new();
    blocks(text, &doc.blocks, &mut out);
    out.retain(|(r, _)| r.start < r.end);
    out.sort_by_key(|(r, _)| r.start);
    out
}

/// The looks of an HTML note.
pub fn html_spans(text: &str) -> Vec<(R, Look)> {
    highlight::highlight("html", text).into_iter().map(|(r, t)| (r, Look::Syntax(t))).collect()
}

fn code(text: &str, lang: &str, lines: &[R], out: &mut Vec<(R, Look)>) {
    let Some(first) = lines.first() else { return };
    let last = lines.last().map_or(first.end, |l| l.end);
    if lang.is_empty() {
        for l in lines {
            out.push((l.clone(), Look::Code));
        }
        return;
    }
    // The body as one text (container prefixes between lines included: rare, harmless).
    let body = &text[first.start..last];
    for (r, t) in highlight::highlight(lang, body) {
        out.push((first.start + r.start..first.start + r.end, Look::Syntax(t)));
    }
}

fn blocks(text: &str, list: &[Block], out: &mut Vec<(R, Look)>) {
    for b in list {
        match &b.kind {
            BlockKind::Paragraph(inl) => inlines(text, &inl.nodes, out),
            BlockKind::Heading { marker, content, .. } => {
                out.push((b.range.clone(), Look::Heading));
                out.push((marker.clone(), Look::Marker));
                inlines(text, &content.nodes, out);
            }
            BlockKind::Code { lang, open, close, body } => {
                out.push((open.clone(), Look::Marker));
                if let Some(c) = close {
                    out.push((c.clone(), Look::Marker));
                }
                code(text, lang, body, out);
            }
            BlockKind::Math { lines, .. } => lines.iter().for_each(|l| out.push((l.clone(), Look::Math))),
            BlockKind::Rule { line } => out.push((line.clone(), Look::Marker)),
            BlockKind::FrontMatter { open, body, close } => {
                out.push((open.clone(), Look::Marker));
                out.push((close.clone(), Look::Marker));
                code(text, "yaml", body, out);
            }
            BlockKind::Quote { children } => {
                quote_marks(text, &b.range, out);
                blocks(text, children, out);
            }
            BlockKind::Callout { header, title, children, .. } => {
                quote_marks(text, &b.range, out);
                out.push((header.clone(), Look::Marker));
                inlines(text, &title.nodes, out);
                blocks(text, children, out);
            }
            BlockKind::List { items, .. } => {
                for it in items {
                    out.push((it.marker.clone(), Look::ListMarker));
                    blocks(text, &it.children, out);
                }
            }
            BlockKind::Table { rows, .. } => {
                // The delimiter row: the line after the header (not one of the rows).
                if let Some(h) = rows.first() {
                    let start = (h.line.end + 1).min(text.len());
                    let end = text[start..].find('\n').map_or(text.len(), |i| start + i);
                    out.push((start..end.min(b.range.end), Look::Marker));
                }
                for row in rows {
                    let line = &text[row.line.clone()];
                    // Every pipe.
                    for (i, c) in line.char_indices() {
                        if c == '|' && (i == 0 || line.as_bytes()[i - 1] != b'\\') {
                            out.push((row.line.start + i..row.line.start + i + 1, Look::Marker));
                        }
                    }
                    for c in &row.cells {
                        inlines(text, &c.inlines.nodes, out);
                    }
                }
            }
            BlockKind::Footnote { marker, children, .. } => {
                out.push((marker.clone(), Look::Link));
                blocks(text, children, out);
            }
            BlockKind::LinkDef { label, dest } => {
                out.push((b.range.clone(), Look::Marker));
                out.push((label.clone(), Look::Link));
                out.push((dest.clone(), Look::Url));
            }
            BlockKind::Html { lines, comment } => {
                if *comment {
                    lines.iter().for_each(|l| out.push((l.clone(), Look::Comment)));
                } else {
                    code(text, "html", lines, out);
                }
            }
            BlockKind::Comment { lines } => lines.iter().for_each(|l| out.push((l.clone(), Look::Comment))),
            BlockKind::Blank { .. } => {}
        }
    }
}

/// The `>` (nested: `> >`) starting each line of a quote.
fn quote_marks(text: &str, range: &R, out: &mut Vec<(R, Look)>) {
    let mut at = range.start;
    for line in text[range.clone()].split('\n') {
        let b = line.as_bytes();
        let mut i = 0;
        let mut end = 0;
        while i < b.len() && (b[i] == b' ' || b[i] == b'\t' || b[i] == b'>') {
            if b[i] == b'>' {
                end = i + 1;
            }
            i += 1;
        }
        if end > 0 {
            out.push((at..at + end, Look::Marker));
        }
        at += line.len() + 1;
    }
}

fn inlines(text: &str, nodes: &[Inline], out: &mut Vec<(R, Look)>) {
    for n in nodes {
        let r = n.range.clone();
        match &n.kind {
            InlineKind::Text | InlineKind::SoftBreak | InlineKind::HardBreak => {}
            InlineKind::Escape | InlineKind::Entity => out.push((r.start..r.start + 1, Look::Marker)),
            InlineKind::Code { .. } => out.push((r, Look::Code)),
            InlineKind::Math { .. } => out.push((r, Look::Math)),
            InlineKind::Delim { kind, marker, children } => {
                let look = match kind {
                    DelimKind::Strong => Look::Strong,
                    DelimKind::Emph => Look::Emph,
                    DelimKind::StrongEmph => Look::StrongEmph,
                    DelimKind::Strike => Look::Strike,
                    DelimKind::Highlight => Look::Highlight,
                };
                out.push((r.clone(), look));
                inlines(text, children, out);
                out.push((r.start..r.start + marker, Look::Marker));
                out.push((r.end.saturating_sub(*marker)..r.end, Look::Marker));
            }
            InlineKind::Link { text: t, children } => {
                out.push((r.clone(), Look::Marker));
                out.push((t.clone(), Look::Link));
                inlines(text, children, out);
                // The destination (or reference) after the text.
                if t.end + 2 <= r.end {
                    out.push((t.end + 2..r.end.saturating_sub(1).max(t.end + 2), Look::Url));
                }
            }
            InlineKind::Image { alt, src, .. } => {
                out.push((r.clone(), Look::Marker));
                out.push((alt.clone(), Look::Link));
                out.push((src.clone(), Look::Url));
            }
            InlineKind::Wiki { .. } | InlineKind::FootnoteRef { .. } => out.push((r, Look::Link)),
            InlineKind::AutoLink { .. } => out.push((r, Look::Url)),
            InlineKind::Html { tag, open, close, children } => {
                out.push((open.clone(), Look::Html));
                if let Some(c) = close {
                    out.push((c.clone(), Look::Html));
                }
                if *tag != HtmlTag::Img {
                    inlines(text, children, out);
                }
            }
            InlineKind::Comment => out.push((r, Look::Comment)),
            InlineKind::Tag => out.push((r, Look::Tag)),
            InlineKind::Checkbox { .. } => out.push((r, Look::Marker)),
            InlineKind::Spoiler { marker, children } => {
                inlines(text, children, out);
                out.push((r.start..r.start + marker, Look::Marker));
                out.push((r.end - marker..r.end, Look::Marker));
            }
        }
    }
}

/// The looks over `line` (a source range): (range, look) cut to the line, in drawing order.
pub fn on_line(spans: &[(R, Look)], line: &Range<usize>) -> Vec<(R, Look)> {
    // Spans are sorted by start; a long one (a code block) may start well before the line.
    let mut out = Vec::new();
    for (r, l) in spans {
        if r.start >= line.end {
            break;
        }
        if r.end > line.start {
            out.push((r.start.max(line.start)..r.end.min(line.end), *l));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn looks(src: &str) -> Vec<(String, Look)> {
        let doc = crate::parse::parse_document(src);
        spans(src, &doc).into_iter().map(|(r, l)| (src[r].to_string(), l)).collect()
    }

    #[test]
    fn markdown_is_coloured_by_its_parse() {
        let l = looks("# Title\n\nSome **bold** and [link](https://a.com) `code`\n\n- item\n> quote\n\n```rust\nfn x() {}\n```\n");
        let has = |s: &str, k: Look| l.iter().any(|(t, x)| t == s && *x == k);
        assert!(has("# Title", Look::Heading) && has("# ", Look::Marker), "{l:?}");
        assert!(has("**bold**", Look::Strong) && has("**", Look::Marker));
        assert!(has("link", Look::Link) && has("https://a.com", Look::Url));
        assert!(has("`code`", Look::Code));
        assert!(has("- ", Look::ListMarker));
        assert!(l.iter().any(|(t, x)| t.contains('>') && *x == Look::Marker), "{l:?}");
        assert!(has("```rust", Look::Marker) && has("fn", Look::Syntax(Tok::Keyword)), "{l:?}");
        let t = looks("| a | b |\n|---|:-:|\n| 1 | 2 |\n");
        assert!(t.contains(&("|---|:-:|".to_string(), Look::Marker)), "{t:?}");
    }

    #[test]
    fn html_notes_are_coloured_as_html() {
        let s = "<p class=\"a\">x</p>";
        let l: Vec<(String, Look)> = html_spans(s).into_iter().map(|(r, l)| (s[r].to_string(), l)).collect();
        assert!(l.contains(&("p".to_string(), Look::Syntax(Tok::Tag))), "{l:?}");
    }
}
