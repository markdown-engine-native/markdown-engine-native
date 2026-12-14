//! Markdown → HTML, for the clipboard: copying a table puts HTML next to the Markdown so that
//! Numbers, Excel and Word paste a real table. Formulas keep their TeX source; front matter is
//! left out.

use crate::parse::{Align, Block, BlockKind, DelimKind, Doc, Inline, InlineKind, parse_document};

pub fn to_html(src: &str) -> String {
    let doc = parse_document(src);
    let mut out = String::from("<meta charset=\"utf-8\">");
    blocks(src, &doc, &doc.blocks, &mut out, false);
    out
}

fn esc(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
}

fn blocks(src: &str, doc: &Doc, bs: &[Block], out: &mut String, tight: bool) {
    for b in bs {
        block(src, doc, b, out, tight);
    }
}

fn block(src: &str, doc: &Doc, b: &Block, out: &mut String, tight: bool) {
    match &b.kind {
        BlockKind::Paragraph(i) => {
            if !tight {
                out.push_str("<p>");
            }
            inlines(src, doc, &i.nodes, out);
            if !tight {
                out.push_str("</p>");
            }
        }
        BlockKind::Heading { level, content, .. } => {
            out.push_str(&format!("<h{level}>"));
            inlines(src, doc, &content.nodes, out);
            out.push_str(&format!("</h{level}>"));
        }
        BlockKind::Code { lang, body, .. } => {
            out.push_str("<pre><code");
            if !lang.is_empty() {
                out.push_str(" class=\"language-");
                esc(lang, out);
                out.push('"');
            }
            out.push('>');
            let code = body.iter().map(|l| &src[l.clone()]).collect::<Vec<_>>().join("\n");
            esc(&code, out);
            out.push_str("</code></pre>");
        }
        BlockKind::Math { tex, .. } => {
            out.push_str("<p class=\"math\">$$");
            esc(tex, out);
            out.push_str("$$</p>");
        }
        BlockKind::Rule { .. } => out.push_str("<hr>"),
        BlockKind::FrontMatter { .. } | BlockKind::Blank { .. } | BlockKind::LinkDef { .. } | BlockKind::Comment { .. } => {}
        BlockKind::Html { lines, .. } => {
            for l in lines {
                out.push_str(&src[l.clone()]);
                out.push('\n');
            }
        }
        BlockKind::Footnote { label, children, .. } => {
            out.push_str("<div class=\"footnote\"><sup>");
            esc(&src[label.clone()], out);
            out.push_str("</sup> ");
            blocks(src, doc, children, out, true);
            out.push_str("</div>");
        }
        BlockKind::Quote { children } => {
            out.push_str("<blockquote>");
            blocks(src, doc, children, out, false);
            out.push_str("</blockquote>");
        }
        BlockKind::Callout { kind, title, children, .. } => {
            out.push_str("<blockquote data-callout=\"");
            esc(kind, out);
            out.push_str("\"><p><strong>");
            if title.nodes.is_empty() {
                esc(kind, out);
            } else {
                inlines(src, doc, &title.nodes, out);
            }
            out.push_str("</strong></p>");
            blocks(src, doc, children, out, false);
            out.push_str("</blockquote>");
        }
        BlockKind::List { ordered, start, items } => {
            if *ordered {
                if *start == 1 {
                    out.push_str("<ol>");
                } else {
                    out.push_str(&format!("<ol start=\"{start}\">"));
                }
            } else {
                out.push_str("<ul>");
            }
            for it in items {
                out.push_str("<li>");
                if let Some((checked, _)) = it.task {
                    out.push_str(if checked { "<input type=\"checkbox\" checked disabled> " } else { "<input type=\"checkbox\" disabled> " });
                }
                // A single paragraph stays inline (tight list).
                let single = it.children.iter().filter(|c| !matches!(c.kind, BlockKind::Blank { .. })).count() <= 1;
                blocks(src, doc, &it.children, out, single);
                out.push_str("</li>");
            }
            out.push_str(if *ordered { "</ol>" } else { "</ul>" });
        }
        BlockKind::Table { aligns, nowrap, rows } => {
            let spans = crate::parse::table_spans(rows, aligns.len(), None);
            out.push_str("<table>");
            for (r, row) in rows.iter().enumerate() {
                if r == 0 {
                    out.push_str("<thead>");
                } else if r == 1 {
                    out.push_str("<tbody>");
                }
                out.push_str("<tr>");
                let tag = if r == 0 { "th" } else { "td" };
                for (c, cell) in row.cells.iter().enumerate() {
                    let (cs, rs) = spans[r].get(c).copied().unwrap_or((1, 1));
                    if cs == 0 {
                        continue;
                    }
                    let mut span = String::new();
                    if cs > 1 {
                        span.push_str(&format!(" colspan=\"{cs}\""));
                    }
                    if rs > 1 {
                        span.push_str(&format!(" rowspan=\"{rs}\""));
                    }
                    let mut style = match aligns.get(c) {
                        Some(Align::Left) => "text-align:left".to_string(),
                        Some(Align::Center) => "text-align:center".to_string(),
                        Some(Align::Right) => "text-align:right".to_string(),
                        _ => String::new(),
                    };
                    // A column written `:==` …: its cells on one line.
                    if nowrap.get(c).copied().unwrap_or(false) {
                        style.push_str(if style.is_empty() { "white-space:nowrap" } else { ";white-space:nowrap" });
                    }
                    let align = if style.is_empty() { String::new() } else { format!(" style=\"{style}\"") };
                    out.push_str(&format!("<{tag}{span}{align}>"));
                    inlines(src, doc, &cell.inlines.nodes, out);
                    out.push_str(&format!("</{tag}>"));
                }
                out.push_str("</tr>");
                if r == 0 {
                    out.push_str("</thead>");
                }
            }
            if rows.len() > 1 {
                out.push_str("</tbody>");
            }
            out.push_str("</table>");
        }
    }
}

fn inlines(src: &str, doc: &Doc, nodes: &[Inline], out: &mut String) {
    for n in nodes {
        let r = n.range.clone();
        match &n.kind {
            InlineKind::Text => esc(&src[r], out),
            InlineKind::Escape => esc(&src[r.start + 1..r.end], out),
            // A reference the engine knows: valid HTML as written.
            InlineKind::Entity => out.push_str(&src[r]),
            InlineKind::SoftBreak | InlineKind::HardBreak => out.push_str("<br>"),
            InlineKind::Code { inner } => {
                out.push_str("<code>");
                esc(&src[inner.clone()], out);
                out.push_str("</code>");
            }
            InlineKind::Math { inner } => {
                out.push_str("<span class=\"math\">$");
                esc(&src[inner.clone()], out);
                out.push_str("$</span>");
            }
            InlineKind::Delim { kind, children, .. } => {
                let (open, close) = match kind {
                    DelimKind::Strong => ("<strong>", "</strong>"),
                    DelimKind::Emph => ("<em>", "</em>"),
                    DelimKind::StrongEmph => ("<strong><em>", "</em></strong>"),
                    DelimKind::Strike => ("<del>", "</del>"),
                    DelimKind::Highlight => ("<mark>", "</mark>"),
                };
                out.push_str(open);
                inlines(src, doc, children, out);
                out.push_str(close);
            }
            InlineKind::Link { text, children } => {
                let dest = crate::links::link_dest(src, doc, &r, text).unwrap_or(0..0);
                out.push_str("<a href=\"");
                esc(&src[dest], out);
                out.push_str("\">");
                inlines(src, doc, children, out);
                out.push_str("</a>");
            }
            InlineKind::FootnoteRef { label } => {
                out.push_str("<sup>");
                esc(&src[label.clone()], out);
                out.push_str("</sup>");
            }
            // The document's own HTML, as written.
            InlineKind::Html { open, close, children, .. } => {
                out.push_str(&src[open.clone()]);
                inlines(src, doc, children, out);
                if let Some(c) = close {
                    out.push_str(&src[c.clone()]);
                }
            }
            InlineKind::Comment => {}
            InlineKind::Spoiler { children, .. } => {
                out.push_str("<span class=\"spoiler\">");
                inlines(src, doc, children, out);
                out.push_str("</span>");
            }
            InlineKind::Checkbox { checked } => {
                out.push_str(if *checked { "<input type=\"checkbox\" checked disabled>" } else { "<input type=\"checkbox\" disabled>" });
            }
            InlineKind::Tag => {
                out.push_str("<span class=\"tag\">");
                esc(&src[r], out);
                out.push_str("</span>");
            }
            InlineKind::AutoLink { url } => {
                let u = &src[url.clone()];
                let href = if u.len() > 4 && u[..4].eq_ignore_ascii_case("www.") {
                    format!("http://{u}")
                } else if url.start > r.start && !u.contains(':') && u.contains('@') {
                    format!("mailto:{u}")
                } else {
                    u.to_string()
                };
                out.push_str("<a href=\"");
                esc(&href, out);
                out.push_str("\">");
                esc(u, out);
                out.push_str("</a>");
            }
            InlineKind::Wiki { display } => esc(&src[display.clone()], out),
            InlineKind::Image { alt, src: dest, .. } => {
                out.push_str("<img src=\"");
                esc(&src[dest.clone()], out);
                out.push_str("\" alt=\"");
                esc(&src[alt.clone()], out);
                out.push_str("\">");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_with_inline_formatting() {
        let h = to_html("| 名称 | 值 |\n|:---|---:|\n| **粗** [链](https://e.com) | ==亮== $x<1$ |\n");
        assert_eq!(
            h,
            "<meta charset=\"utf-8\"><table><thead><tr><th style=\"text-align:left\">名称</th><th style=\"text-align:right\">值</th></tr></thead>\
             <tbody><tr><td style=\"text-align:left\"><strong>粗</strong> <a href=\"https://e.com\">链</a></td>\
             <td style=\"text-align:right\"><mark>亮</mark> <span class=\"math\">$x&lt;1$</span></td></tr></tbody></table>"
        );
    }

    #[test]
    fn merged_table_cells() {
        let h = to_html("| a | < |\n|---|---|\n| x | y |\n| ^ | z |\n| \\< | ^ |\n");
        assert_eq!(
            h,
            "<meta charset=\"utf-8\"><table><thead><tr><th colspan=\"2\">a</th></tr></thead><tbody><tr><td rowspan=\"2\">x</td><td>y</td></tr>\
             <tr><td rowspan=\"2\">z</td></tr><tr><td>&lt;</td></tr></tbody></table>"
        );
    }

    #[test]
    fn blocks_and_lists() {
        let h = to_html("---\nt: 1\n---\n# 标题\n\n- [x] 完成\n- 项\n\n```rs\nlet a = 1 < 2;\n```\n");
        assert_eq!(
            h,
            "<meta charset=\"utf-8\"><h1>标题</h1><ul><li><input type=\"checkbox\" checked disabled> 完成</li><li>项</li></ul>\
             <pre><code class=\"language-rs\">let a = 1 &lt; 2;</code></pre>"
        );
    }
}
