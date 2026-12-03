//! HTML → Markdown. Two uses:
//!
//! - Pasting from a web page, Word, Pages, Notes or Google Docs (`html_to_markdown`).
//! - Showing an HTML block of a document (`<details>`, `<div>`, `<table>` …): it is converted and
//!   the Markdown laid out (`html_block_markdown`).
//!
//! A tolerant tokenizer builds a small tree (unclosed elements are closed where a browser would
//! close them), then every element becomes its Markdown counterpart. What Markdown cannot say is
//! kept as the inline HTML the engine draws (`<u>`, `<sup>`, `<sub>`, `<kbd>`), or dropped
//! (styles, scripts, classes).

use std::ops::Range;

// ---------------------------------------------------------------------------
// Tags (shared with the inline parser, which needs source ranges)
// ---------------------------------------------------------------------------

/// A start or end tag in the source: ranges are absolute offsets into the scanned string.
#[derive(Debug, Clone)]
pub(crate) struct TagScan {
    pub name: Range<usize>,
    pub closing: bool,
    pub self_closing: bool,
    /// Byte past the `>`.
    pub end: usize,
    /// (name, value) ranges; the value excludes its quotes (empty range for a bare attribute).
    pub attrs: Vec<(Range<usize>, Range<usize>)>,
}

impl TagScan {
    /// The value range of attribute `name` (ASCII case-insensitive).
    pub fn attr(&self, s: &str, name: &str) -> Option<Range<usize>> {
        self.attrs.iter().find(|(n, _)| s[n.clone()].eq_ignore_ascii_case(name)).map(|(_, v)| v.clone())
    }
}

/// `<name attr="v" …>`, `</name>` or `<name … />` at byte `i`. None when it is not a tag
/// (then the `<` is ordinary text).
pub(crate) fn scan_tag(s: &str, i: usize) -> Option<TagScan> {
    let b = s.as_bytes();
    if b.get(i) != Some(&b'<') {
        return None;
    }
    let mut j = i + 1;
    let closing = b.get(j) == Some(&b'/');
    if closing {
        j += 1;
    }
    let ns = j;
    if !b.get(j).is_some_and(u8::is_ascii_alphabetic) {
        return None;
    }
    while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'-' || b[j] == b':') {
        j += 1;
    }
    let name = ns..j;
    let mut attrs = Vec::new();
    let mut self_closing = false;
    loop {
        let ws = j;
        while j < b.len() && b[j].is_ascii_whitespace() {
            j += 1;
        }
        match b.get(j) {
            None => return None,
            Some(b'>') => {
                j += 1;
                break;
            }
            Some(b'/') if b.get(j + 1) == Some(&b'>') => {
                self_closing = true;
                j += 2;
                break;
            }
            Some(_) if closing => return None,
            Some(_) => {
                // Attributes are separated from the name and from each other by blanks.
                if j == ws {
                    return None;
                }
                let an = j;
                while j < b.len() && !b[j].is_ascii_whitespace() && !matches!(b[j], b'=' | b'>' | b'/') {
                    if matches!(b[j], b'"' | b'\'' | b'<') {
                        return None;
                    }
                    j += 1;
                }
                if j == an {
                    return None;
                }
                let aname = an..j;
                let mut k = j;
                while k < b.len() && b[k].is_ascii_whitespace() {
                    k += 1;
                }
                let mut value = j..j;
                if b.get(k) == Some(&b'=') {
                    k += 1;
                    while k < b.len() && b[k].is_ascii_whitespace() {
                        k += 1;
                    }
                    match b.get(k) {
                        Some(&q @ (b'"' | b'\'')) => {
                            let close = s[k + 1..].find(q as char)?;
                            value = k + 1..k + 1 + close;
                            k = k + 1 + close + 1;
                        }
                        Some(_) => {
                            let vs = k;
                            while k < b.len() && !b[k].is_ascii_whitespace() && b[k] != b'>' {
                                if matches!(b[k], b'"' | b'\'' | b'<' | b'=' | b'`') {
                                    return None;
                                }
                                k += 1;
                            }
                            if k == vs {
                                return None;
                            }
                            value = vs..k;
                        }
                        None => return None,
                    }
                    j = k;
                }
                attrs.push((aname, value));
            }
        }
    }
    Some(TagScan { name, closing, self_closing, end: j, attrs })
}

/// The position of `needle` (ASCII, lower case) in `s` from `from`, ignoring ASCII case.
pub(crate) fn find_ci(s: &str, from: usize, needle: &str) -> Option<usize> {
    let hay = s.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || from > hay.len() {
        return None;
    }
    (from..=hay.len().saturating_sub(n.len())).find(|&p| hay[p..p + n.len()].eq_ignore_ascii_case(n))
}

/// `&amp;`, `&#39;`, `&#x4E2D;`, `&nbsp;` … decoded; unknown entities stay as written.
pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        let r = &rest[p..];
        let semi = r.char_indices().take(12).find(|(_, c)| *c == ';').map(|(k, _)| k);
        match semi.and_then(|e| entity(&r[1..e]).map(|c| (c, e))) {
            Some((c, e)) => {
                out.push(c);
                rest = &r[e + 1..];
            }
            None => {
                out.push('&');
                rest = &r[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn entity(name: &str) -> Option<char> {
    if let Some(n) = name.strip_prefix('#') {
        let v = match n.strip_prefix(['x', 'X']) {
            Some(h) => u32::from_str_radix(h, 16).ok()?,
            None => n.parse().ok()?,
        };
        return char::from_u32(v).filter(|c| *c != '\0');
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "ensp" | "emsp" | "thinsp" => ' ',
        "shy" => '\u{ad}',
        "mdash" => '—',
        "ndash" => '–',
        "hellip" => '…',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "laquo" => '«',
        "raquo" => '»',
        "ldquo" => '“',
        "rdquo" => '”',
        "lsquo" => '‘',
        "rsquo" => '’',
        "middot" => '·',
        "bull" => '•',
        "times" => '×',
        "divide" => '÷',
        "deg" => '°',
        "plusmn" => '±',
        "larr" => '←',
        "rarr" => '→',
        "uarr" => '↑',
        "darr" => '↓',
        "yen" => '¥',
        "euro" => '€',
        "pound" => '£',
        "cent" => '¢',
        "sect" => '§',
        "para" => '¶',
        "zwj" => '\u{200d}',
        "zwnj" => '\u{200c}',
        _ => return None,
    })
}

/// A CSS colour as 0xRRGGBBAA: `#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb(…)` / `rgba(…)` or a
/// common colour name. None for anything else (and for `transparent`).
pub(crate) fn css_color(s: &str) -> Option<u32> {
    let s = s.trim().trim_end_matches("!important").trim().to_ascii_lowercase();
    if let Some(h) = s.strip_prefix('#') {
        let v = u32::from_str_radix(h, 16).ok()?;
        return match h.len() {
            3 => {
                let (r, g, b) = ((v >> 8) & 0xF, (v >> 4) & 0xF, v & 0xF);
                Some((r * 17) << 24 | (g * 17) << 16 | (b * 17) << 8 | 0xFF)
            }
            6 => Some(v << 8 | 0xFF),
            8 => Some(v),
            _ => None,
        };
    }
    if let Some(args) = s.strip_prefix("rgba(").or(s.strip_prefix("rgb(")).and_then(|a| a.strip_suffix(')')) {
        let parts: Vec<&str> = args.split([',', ' ', '/']).filter(|p| !p.is_empty()).collect();
        if parts.len() < 3 {
            return None;
        }
        let ch = |p: &str| -> Option<u32> {
            match p.strip_suffix('%') {
                Some(pc) => pc.parse::<f32>().ok().map(|v| (v.clamp(0.0, 100.0) * 2.55).round() as u32),
                None => p.parse::<f32>().ok().map(|v| v.clamp(0.0, 255.0).round() as u32),
            }
        };
        let a = parts.get(3).map_or(Some(255), |p| match p.strip_suffix('%') {
            Some(pc) => pc.parse::<f32>().ok().map(|v| (v.clamp(0.0, 100.0) * 2.55).round() as u32),
            None => p.parse::<f32>().ok().map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u32),
        })?;
        return Some(ch(parts[0])? << 24 | ch(parts[1])? << 16 | ch(parts[2])? << 8 | a);
    }
    let rgb: u32 = match s.as_str() {
        "black" => 0x000000,
        "white" => 0xFFFFFF,
        "red" => 0xFF0000,
        "green" => 0x008000,
        "blue" => 0x0000FF,
        "yellow" => 0xFFFF00,
        "orange" => 0xFFA500,
        "purple" => 0x800080,
        "gray" | "grey" => 0x808080,
        "pink" => 0xFFC0CB,
        "brown" => 0xA52A2A,
        "cyan" | "aqua" => 0x00FFFF,
        "magenta" | "fuchsia" => 0xFF00FF,
        "navy" => 0x000080,
        "teal" => 0x008080,
        "maroon" => 0x800000,
        "olive" => 0x808000,
        "lime" => 0x00FF00,
        "silver" => 0xC0C0C0,
        "gold" => 0xFFD700,
        "crimson" => 0xDC143C,
        "darkred" => 0x8B0000,
        "darkgreen" => 0x006400,
        "darkblue" => 0x00008B,
        "darkorange" => 0xFF8C00,
        "orangered" => 0xFF4500,
        "violet" => 0xEE82EE,
        "indigo" => 0x4B0082,
        "tomato" => 0xFF6347,
        "royalblue" => 0x4169E1,
        "dodgerblue" => 0x1E90FF,
        "seagreen" => 0x2E8B57,
        "forestgreen" => 0x228B22,
        "deeppink" => 0xFF1493,
        "hotpink" => 0xFF69B4,
        "skyblue" => 0x87CEEB,
        "steelblue" => 0x4682B4,
        "slategray" | "slategrey" => 0x708090,
        "darkgray" | "darkgrey" => 0xA9A9A9,
        "lightgray" | "lightgrey" => 0xD3D3D3,
        _ => return None,
    };
    Some(rgb << 8 | 0xFF)
}

// ---------------------------------------------------------------------------
// Tree
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum Node {
    Text(String),
    El {
        name: String,
        attrs: Vec<(String, String)>,
        kids: Vec<Node>,
        /// A block element, or one with a block inside (`<b>` wrapping paragraphs in Google Docs).
        blocky: bool,
    },
}

const VOID: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];
/// Elements whose content is not shown.
const DROP: &[&str] = &[
    "script", "style", "head", "title", "noscript", "template", "svg", "math", "iframe", "object", "canvas", "button", "select",
    "textarea", "video", "audio",
];
const BLOCK: &[&str] = &[
    "address", "article", "aside", "blockquote", "body", "caption", "center", "dd", "details", "dialog", "dir", "div", "dl", "dt",
    "fieldset", "figcaption", "figure", "footer", "form", "h1", "h2", "h3", "h4", "h5", "h6", "header", "hgroup", "hr", "html",
    "li", "main", "menu", "nav", "ol", "p", "pre", "section", "summary", "table", "tbody", "td", "tfoot", "th", "thead", "tr", "ul",
];
/// Starting one of these closes an open `<p>` (HTML's implied end tags).
const CLOSES_P: &[&str] = &[
    "address", "article", "aside", "blockquote", "details", "div", "dl", "fieldset", "figcaption", "figure", "footer", "form", "h1",
    "h2", "h3", "h4", "h5", "h6", "header", "hr", "main", "menu", "nav", "ol", "p", "pre", "section", "table", "ul",
];

struct Open {
    name: String,
    attrs: Vec<(String, String)>,
    kids: Vec<Node>,
}

fn close_top(stack: &mut Vec<Open>) {
    let o = stack.pop().expect("an open element");
    let blocky = BLOCK.contains(&o.name.as_str()) || o.kids.iter().any(|k| matches!(k, Node::El { blocky: true, .. }));
    stack.last_mut().expect("the root").kids.push(Node::El { name: o.name, attrs: o.attrs, kids: o.kids, blocky });
}

/// Closes what starting `name` implicitly ends (`<li>` an open `<li>` of the same list, a block
/// an open `<p>`, …).
fn auto_close(stack: &mut Vec<Open>, name: &str) {
    let (ends, stop): (&[&str], &[&str]) = match name {
        "li" => (&["li"], &["ul", "ol", "menu", "dir"]),
        "dt" | "dd" => (&["dt", "dd"], &["dl"]),
        "tr" => (&["tr", "td", "th"], &["table", "thead", "tbody", "tfoot"]),
        "td" | "th" => (&["td", "th"], &["tr", "table"]),
        "thead" | "tbody" | "tfoot" => (&["thead", "tbody", "tfoot", "tr", "td", "th"], &["table"]),
        "option" => (&["option"], &["select"]),
        _ if CLOSES_P.contains(&name) => {
            // Only when the `<p>` is the nearest block (inline elements in between are closed too).
            if let Some(k) = (1..stack.len()).rev().find(|&k| BLOCK.contains(&stack[k].name.as_str())) {
                if stack[k].name == "p" {
                    while stack.len() > k {
                        close_top(stack);
                    }
                }
            }
            return;
        }
        _ => return,
    };
    for k in (1..stack.len()).rev() {
        let n = stack[k].name.as_str();
        if stop.contains(&n) {
            break;
        }
        if ends.contains(&n) {
            while stack.len() > k {
                close_top(stack);
            }
            break;
        }
    }
}

fn build(s: &str) -> Vec<Node> {
    let mut stack = vec![Open { name: "#root".into(), attrs: Vec::new(), kids: Vec::new() }];
    let push_text = |stack: &mut Vec<Open>, from: usize, to: usize| {
        if to > from {
            stack.last_mut().expect("the root").kids.push(Node::Text(decode_entities(&s[from..to])));
        }
    };
    let (mut i, mut text_from) = (0, 0);
    while let Some(off) = s[i..].find('<') {
        let at = i + off;
        let rest = &s[at..];
        let skip_to = if rest.starts_with("<!--") {
            Some(s[at + 4..].find("-->").map_or(s.len(), |e| at + 4 + e + 3))
        } else if rest.starts_with("<!") || rest.starts_with("<?") {
            Some(s[at..].find('>').map_or(s.len(), |e| at + e + 1))
        } else {
            None
        };
        if let Some(end) = skip_to {
            push_text(&mut stack, text_from, at);
            i = end;
            text_from = end;
            continue;
        }
        let Some(t) = scan_tag(s, at) else {
            i = at + 1;
            continue;
        };
        push_text(&mut stack, text_from, at);
        i = t.end;
        text_from = t.end;
        let name = s[t.name.clone()].to_ascii_lowercase();
        if t.closing {
            if name == "br" {
                stack.last_mut().expect("the root").kids.push(Node::El { name, attrs: Vec::new(), kids: Vec::new(), blocky: false });
            } else if let Some(k) = stack.iter().rposition(|o| o.name == name).filter(|&k| k > 0) {
                while stack.len() > k {
                    close_top(&mut stack);
                }
            }
            continue;
        }
        if DROP.contains(&name.as_str()) && !t.self_closing {
            let end = find_ci(s, t.end, &format!("</{name}")).map_or(s.len(), |p| s[p..].find('>').map_or(s.len(), |q| p + q + 1));
            i = end;
            text_from = end;
            continue;
        }
        auto_close(&mut stack, &name);
        let attrs = t.attrs.iter().map(|(n, v)| (s[n.clone()].to_ascii_lowercase(), decode_entities(&s[v.clone()]))).collect();
        if VOID.contains(&name.as_str()) || t.self_closing {
            let blocky = name == "hr";
            stack.last_mut().expect("the root").kids.push(Node::El { name, attrs, kids: Vec::new(), blocky });
        } else {
            stack.push(Open { name, attrs, kids: Vec::new() });
        }
    }
    push_text(&mut stack, text_from, s.len());
    while stack.len() > 1 {
        close_top(&mut stack);
    }
    stack.pop().map(|o| o.kids).unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Markdown
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Default)]
struct Cx {
    /// Showing an HTML block (keeps colours, marks `<summary>`); otherwise pasting.
    display: bool,
    table: bool,
    link: bool,
    bold: bool,
    italic: bool,
    strike: bool,
}

/// HTML from the clipboard as Markdown. None when plain text is the better paste: nothing
/// left after conversion, or a code editor's copy (lines styled `white-space: pre`).
pub fn html_to_markdown(html: &str) -> Option<String> {
    let nodes = build(html);
    if code_editor_copy(&nodes, 0) {
        return None;
    }
    let md = render_blocks(&nodes, Cx::default()).join("\n\n");
    (!md.trim().is_empty()).then_some(md)
}

/// An HTML block of the document as Markdown to lay out (empty when nothing would show, as for
/// a comment or a lone closing tag).
pub(crate) fn html_block_markdown(html: &str) -> String {
    render_blocks(&build(html), Cx { display: true, ..Cx::default() }).join("\n\n")
}

/// The alignment an element asks for: `<center>`, `align="center"`, `style="text-align: right"` …
fn el_align(n: &Node) -> crate::parse::Align {
    use crate::parse::Align;
    let Node::El { name, attrs, .. } = n else { return Align::None };
    if name == "center" {
        return Align::Center;
    }
    match attr(attrs, "align").or(style(attrs, "text-align")).map(|a| a.trim().to_ascii_lowercase()).as_deref() {
        Some("center") => Align::Center,
        Some("right") => Align::Right,
        _ => Align::None,
    }
}

/// The alignment an HTML block asks for as a whole (every element it holds asks for the same:
/// a README's `<p align="center">` logo and `<h1 align="center">` title), and the name of its
/// first element when the block leaves that element open (`<div align="center">` alone: the
/// Markdown blocks up to its `</div>` are aligned too).
pub(crate) fn html_block_align(html: &str) -> (crate::parse::Align, Option<String>) {
    use crate::parse::Align;
    let nodes = build(html);
    let els: Vec<&Node> = nodes.iter().filter(|n| !matches!(n, Node::Text(t) if t.trim().is_empty())).collect();
    let Some(first) = els.first() else { return (Align::None, None) };
    let a = el_align(first);
    if a == Align::None || els.iter().any(|n| el_align(n) != a) {
        return (Align::None, None);
    }
    let Node::El { name, .. } = first else { return (a, None) };
    let low = html.to_ascii_lowercase();
    let open = low.matches(&format!("<{name}")).count() > low.matches(&format!("</{name}")).count();
    (a, open.then(|| name.clone()))
}

fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
}

/// The value of CSS property `prop` in a `style` attribute.
fn style<'a>(attrs: &'a [(String, String)], prop: &str) -> Option<&'a str> {
    attr(attrs, "style")?.split(';').find_map(|d| {
        let (k, v) = d.split_once(':')?;
        k.trim().eq_ignore_ascii_case(prop).then(|| v.trim())
    })
}

fn code_editor_copy(nodes: &[Node], depth: usize) -> bool {
    depth < 4
        && nodes.iter().any(|n| match n {
            Node::El { attrs, kids, .. } => {
                style(attrs, "white-space").is_some_and(|v| v.starts_with("pre")) || code_editor_copy(kids, depth + 1)
            }
            Node::Text(_) => false,
        })
}

fn render_blocks(nodes: &[Node], cx: Cx) -> Vec<String> {
    let mut out = Vec::new();
    let mut inl = String::new();
    for n in nodes {
        match n {
            Node::El { blocky: true, .. } => {
                flush(&mut inl, &mut out);
                block(n, cx, &mut out);
            }
            _ => inline(n, cx, &mut inl),
        }
    }
    flush(&mut inl, &mut out);
    out
}

/// Ends a paragraph: lines trimmed, at most one empty line in a row, line starts that would be
/// read as Markdown blocks escaped.
fn flush(inl: &mut String, out: &mut Vec<String>) {
    let mut lines: Vec<String> = Vec::new();
    for l in inl.split('\n') {
        let l = l.trim_matches(|c: char| c == ' ' || c == '\t');
        if l.is_empty() && lines.last().is_none_or(|p: &String| p.is_empty()) {
            continue;
        }
        lines.push(escape_line_start(l));
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    inl.clear();
    if !lines.is_empty() {
        // An empty line inside (`<br><br>`) starts a new paragraph.
        out.extend(lines.split(String::is_empty).filter(|p| !p.is_empty()).map(|p| p.join("\n")));
    }
}

fn escape_line_start(l: &str) -> String {
    let digits = l.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=9).contains(&digits) && matches!(l.as_bytes().get(digits), Some(b'.' | b')')) && matches!(l.as_bytes().get(digits + 1), None | Some(b' ')) {
        return format!("{}\\{}", &l[..digits], &l[digits..]);
    }
    let rule = l.len() >= 3 && l.bytes().all(|b| b == b'-' || b == b' ') && l.bytes().filter(|&b| b == b'-').count() >= 3;
    if l.starts_with('#') || l.starts_with('>') || l.starts_with("- ") || l == "-" || l.starts_with("+ ") || l.starts_with("~~~") || l.starts_with("$$") || rule {
        format!("\\{l}")
    } else {
        l.to_string()
    }
}

/// Text as Markdown: blanks collapsed, characters that would start markup escaped.
fn text(t: &str, cx: Cx, out: &mut String) {
    // A blank at the start is kept (`<b>a</b><span> and</span>`); paragraph ends are trimmed later.
    let mut prev_space = out.ends_with([' ', '\n']);
    let mut collapsed = String::with_capacity(t.len());
    for c in t.chars() {
        if c.is_ascii_whitespace() {
            if !prev_space {
                collapsed.push(' ');
                prev_space = true;
            }
            continue;
        }
        prev_space = false;
        collapsed.push(if c == '\u{a0}' { ' ' } else { c });
    }
    let chars: Vec<char> = collapsed.chars().collect();
    for (k, &c) in chars.iter().enumerate() {
        let prev = if k > 0 { Some(chars[k - 1]) } else { out.chars().next_back() };
        let next = chars.get(k + 1).copied();
        let escape = match c {
            '\\' => next.is_some_and(|n| n.is_ascii_punctuation()),
            '*' | '`' => true,
            '_' => !(prev.is_some_and(char::is_alphanumeric) && next.is_some_and(char::is_alphanumeric)),
            '[' => cx.link || matches!(next, Some('[' | '^')),
            ']' => cx.link,
            '<' => next.is_some_and(|n| n.is_ascii_alphabetic() || matches!(n, '/' | '!' | '?')),
            '|' => cx.table,
            '~' | '=' => next == Some(c),
            _ => false,
        };
        if escape {
            out.push('\\');
        }
        out.push(c);
    }
}

fn kids_inline(kids: &[Node], cx: Cx) -> String {
    let mut s = String::new();
    for k in kids {
        inline(k, cx, &mut s);
    }
    s
}

/// `d` + inner + `d`, with blanks at either end moved outside (`** a**` is not bold).
fn wrap(open: &str, close: &str, inner: &str, out: &mut String) {
    let core = inner.trim_matches([' ', '\n']);
    if core.is_empty() {
        out.push_str(inner);
        return;
    }
    let lead = &inner[..inner.len() - inner.trim_start_matches([' ', '\n']).len()];
    let trail = &inner[inner.trim_end_matches([' ', '\n']).len()..];
    out.push_str(lead);
    out.push_str(open);
    out.push_str(core);
    out.push_str(close);
    out.push_str(trail);
}

fn inline(n: &Node, cx: Cx, out: &mut String) {
    let Node::El { name, attrs, kids, .. } = n else {
        if let Node::Text(t) = n {
            text(t, cx, out);
        }
        return;
    };
    match name.as_str() {
        "br" => out.push_str(if cx.table { "<br>" } else { "\n" }),
        "wbr" => {}
        "img" => image(attrs, out),
        "a" => link(attrs, kids, cx, out),
        "code" | "tt" | "samp" => code_span(&plain(kids), out),
        "input" if attr(attrs, "type").is_some_and(|t| t.eq_ignore_ascii_case("checkbox")) => {
            out.push_str(if attr(attrs, "checked").is_some() { "[x] " } else { "[ ] " });
        }
        "b" | "strong" if !cx.bold && !weight_normal(attrs) => wrap("**", "**", &kids_inline(kids, Cx { bold: true, ..cx }), out),
        "i" | "em" | "cite" | "dfn" | "var" if !cx.italic => wrap("*", "*", &kids_inline(kids, Cx { italic: true, ..cx }), out),
        "s" | "del" | "strike" if !cx.strike => wrap("~~", "~~", &kids_inline(kids, Cx { strike: true, ..cx }), out),
        "mark" => wrap("==", "==", &kids_inline(kids, cx), out),
        "u" | "ins" => wrap("<u>", "</u>", &kids_inline(kids, cx), out),
        "sup" | "sub" | "kbd" => wrap(&format!("<{name}>"), &format!("</{name}>"), &kids_inline(kids, cx), out),
        "span" | "font" => styled(attrs, kids, cx, out),
        "p" | "div" if !cx.table => {
            // Inline here only inside a paragraph of a cell; elsewhere blocks come through `block`.
            out.push_str(&kids_inline(kids, cx));
        }
        _ => out.push_str(&kids_inline(kids, cx)),
    }
}

fn weight_normal(attrs: &[(String, String)]) -> bool {
    style(attrs, "font-weight").is_some_and(|w| matches!(w, "normal" | "lighter" | "100" | "200" | "300" | "400"))
}

/// Google Docs and Word say bold / italic / struck through with styles on spans.
fn styled(attrs: &[(String, String)], kids: &[Node], cx: Cx, out: &mut String) {
    let bold = !cx.bold && style(attrs, "font-weight").is_some_and(|w| w == "bold" || w == "bolder" || w.parse::<u32>().is_ok_and(|n| n >= 600));
    let italic = !cx.italic && style(attrs, "font-style").is_some_and(|s| s == "italic" || s == "oblique");
    let strike = !cx.strike && style(attrs, "text-decoration").or(style(attrs, "text-decoration-line")).is_some_and(|d| d.contains("line-through"));
    // Word's list bullets and numbers, written as text in a span the browser would not show.
    if style(attrs, "mso-list").is_some_and(|v| v.eq_ignore_ascii_case("ignore")) {
        return;
    }
    let inner = kids_inline(kids, Cx { bold: cx.bold || bold, italic: cx.italic || italic, strike: cx.strike || strike, ..cx });
    let mut s = inner;
    if strike {
        let mut t = String::new();
        wrap("~~", "~~", &s, &mut t);
        s = t;
    }
    if italic {
        let mut t = String::new();
        wrap("*", "*", &s, &mut t);
        s = t;
    }
    if bold {
        let mut t = String::new();
        wrap("**", "**", &s, &mut t);
        s = t;
    }
    let color = if cx.display { style(attrs, "color").or(attr(attrs, "color")) } else { None };
    match color.filter(|c| css_color(c).is_some()) {
        Some(c) => wrap(&format!("<span style=\"color:{c}\">"), "</span>", &s, out),
        None => out.push_str(&s),
    }
}

/// Text content only (code spans, code blocks): no escaping, `<br>` and blocks as line breaks.
fn plain(kids: &[Node]) -> String {
    fn walk(n: &Node, out: &mut String) {
        match n {
            Node::Text(t) => out.push_str(t),
            Node::El { name, kids, blocky, .. } => {
                if name == "br" {
                    out.push('\n');
                    return;
                }
                if *blocky && !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                kids.iter().for_each(|k| walk(k, out));
                if *blocky && !out.ends_with('\n') {
                    out.push('\n');
                }
            }
        }
    }
    let mut s = String::new();
    kids.iter().for_each(|k| walk(k, &mut s));
    s.replace('\u{a0}', " ")
}

fn code_span(t: &str, out: &mut String) {
    let t: String = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.is_empty() {
        return;
    }
    let mut longest = 0;
    let mut run = 0;
    for c in t.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let fence = "`".repeat(longest + 1);
    let pad = if t.starts_with('`') || t.ends_with('`') { " " } else { "" };
    out.push_str(&format!("{fence}{pad}{t}{pad}{fence}"));
}

/// A destination as Markdown writes it: in `<…>` when it has blanks or parentheses.
fn destination(url: &str) -> String {
    let url = url.trim();
    if url.contains([' ', '(', ')']) { format!("<{}>", url.replace('>', "%3E")) } else { url.to_string() }
}

fn image(attrs: &[(String, String)], out: &mut String) {
    let Some(src) = attr(attrs, "src").map(str::trim).filter(|s| !s.is_empty() && !s.starts_with("data:")) else { return };
    let alt = attr(attrs, "alt").unwrap_or("").replace(['[', ']', '\n'], " ");
    let alt = alt.trim();
    let width = attr(attrs, "width").and_then(|w| w.trim().trim_end_matches("px").parse::<u32>().ok()).filter(|w| *w > 0);
    match width {
        Some(w) => out.push_str(&format!("![{alt}|{w}]({})", destination(src))),
        None => out.push_str(&format!("![{alt}]({})", destination(src))),
    }
}

fn link(attrs: &[(String, String)], kids: &[Node], cx: Cx, out: &mut String) {
    let href = attr(attrs, "href").map(str::trim).unwrap_or("");
    let inner = kids_inline(kids, Cx { link: true, ..cx });
    if href.is_empty() || href.to_ascii_lowercase().starts_with("javascript:") || inner.trim().is_empty() {
        out.push_str(&inner);
        return;
    }
    if inner.trim() == href && href.contains("://") && !href.contains([' ', '<', '>']) {
        out.push_str(&format!("<{href}>"));
        return;
    }
    let mut t = String::new();
    wrap("[", &format!("]({})", destination(href)), &inner.replace('\n', " "), &mut t);
    out.push_str(&t);
}

fn heading_level(name: &str) -> Option<usize> {
    let n = name.strip_prefix('h')?.parse::<usize>().ok()?;
    (1..=6).contains(&n).then_some(n)
}

fn block(n: &Node, cx: Cx, out: &mut Vec<String>) {
    let Node::El { name, attrs, kids, .. } = n else { return };
    if let Some(level) = heading_level(name) {
        let t = kids_inline(kids, cx).replace('\n', " ");
        let t = t.trim();
        if !t.is_empty() {
            out.push(format!("{} {t}", "#".repeat(level)));
        }
        return;
    }
    match name.as_str() {
        "hr" => out.push("---".into()),
        "pre" => code_block(attrs, kids, out),
        "blockquote" => {
            let inner = render_blocks(kids, cx).join("\n\n");
            if !inner.is_empty() {
                out.push(inner.lines().map(|l| if l.is_empty() { ">".to_string() } else { format!("> {l}") }).collect::<Vec<_>>().join("\n"));
            }
        }
        "ul" | "ol" | "menu" | "dir" => list(name == "ol", attrs, kids, cx, out),
        "li" => list(false, &[], std::slice::from_ref(n), cx, out),
        "table" => table(kids, cx, out),
        "summary" | "dt" => {
            let t = kids_inline(kids, cx).replace('\n', " ");
            let t = t.trim();
            if !t.is_empty() {
                let marker = if cx.display && name == "summary" { "▾ " } else { "" };
                let mut s = String::new();
                if cx.bold {
                    s.push_str(marker);
                    s.push_str(t);
                } else {
                    wrap(&format!("**{marker}"), "**", t, &mut s);
                }
                out.push(s);
            }
        }
        "p" if attr(attrs, "class").is_some_and(|c| c.starts_with("MsoListParagraph")) => {
            // Word: a list item is a paragraph whose number or bullet is a hidden span.
            let numbered = kids.iter().any(|k| mso_bullet(k).is_some_and(|b| b.chars().any(|c| c.is_ascii_digit())));
            let blocks = render_blocks(kids, cx);
            if let Some(first) = blocks.first() {
                out.push(format!("{}{first}", if numbered { "1. " } else { "- " }));
                out.extend(blocks[1..].iter().cloned());
            }
        }
        _ => out.extend(render_blocks(kids, cx)),
    }
}

fn mso_bullet(n: &Node) -> Option<String> {
    let Node::El { attrs, kids, .. } = n else { return None };
    if style(attrs, "mso-list").is_some_and(|v| v.eq_ignore_ascii_case("ignore")) {
        return Some(plain(kids));
    }
    kids.iter().find_map(mso_bullet)
}

fn code_block(attrs: &[(String, String)], kids: &[Node], out: &mut Vec<String>) {
    let class_of = |a: &[(String, String)]| {
        attr(a, "class").and_then(|c| c.split_whitespace().find_map(|w| w.strip_prefix("language-").or(w.strip_prefix("lang-")).map(str::to_string)))
    };
    let mut lang = class_of(attrs).or_else(|| attr(attrs, "lang").map(str::to_string));
    if lang.is_none() {
        lang = kids.iter().find_map(|k| match k {
            Node::El { name, attrs, .. } if name == "code" => class_of(attrs),
            _ => None,
        });
    }
    let code = plain(kids);
    let code = code.strip_prefix('\n').unwrap_or(&code).trim_end_matches(['\n', ' ']);
    let mut longest = 0;
    for l in code.lines() {
        longest = longest.max(l.trim_start().bytes().take_while(|&b| b == b'`').count());
    }
    let fence = "`".repeat((longest + 1).max(3));
    out.push(format!("{fence}{}\n{code}\n{fence}", lang.unwrap_or_default()));
}

fn list(ordered: bool, attrs: &[(String, String)], kids: &[Node], cx: Cx, out: &mut Vec<String>) {
    let mut num: u64 = attr(attrs, "start").and_then(|s| s.trim().parse().ok()).unwrap_or(1);
    let mut items: Vec<String> = Vec::new();
    for k in kids {
        match k {
            Node::El { name, kids: lk, .. } if name == "li" => {
                let marker = if ordered { format!("{num}. ") } else { "- ".to_string() };
                num += 1;
                let blocks = render_blocks(lk, cx);
                let mut body = String::new();
                for (j, b) in blocks.iter().enumerate() {
                    if j > 0 {
                        // A nested list hangs right under the line above; paragraphs get an empty line.
                        let nested = b.starts_with("- ") || b.split_once(". ").is_some_and(|(d, _)| !d.is_empty() && d.bytes().all(|c| c.is_ascii_digit()));
                        body.push_str(if nested { "\n" } else { "\n\n" });
                    }
                    body.push_str(b);
                }
                let indent = " ".repeat(marker.len());
                let body = body.lines().enumerate().map(|(j, l)| if j == 0 || l.is_empty() { l.to_string() } else { format!("{indent}{l}") }).collect::<Vec<_>>().join("\n");
                items.push(format!("{marker}{body}").trim_end().to_string());
            }
            Node::El { name, .. } if matches!(name.as_str(), "ul" | "ol") => {
                // A list right inside a list (not in an item): under the previous item.
                let mut nested = Vec::new();
                block(k, cx, &mut nested);
                let indent = if ordered { "   " } else { "  " };
                let text = nested.join("\n").lines().map(|l| format!("{indent}{l}")).collect::<Vec<_>>().join("\n");
                match items.last_mut() {
                    Some(last) => {
                        last.push('\n');
                        last.push_str(&text);
                    }
                    None => items.push(text),
                }
            }
            Node::Text(t) if t.trim().is_empty() => {}
            other => {
                let mut s = String::new();
                inline(other, cx, &mut s);
                let s = s.trim();
                if !s.is_empty() {
                    items.push(format!("- {s}"));
                }
            }
        }
    }
    if !items.is_empty() {
        out.push(items.join("\n"));
    }
}

fn table(kids: &[Node], cx: Cx, out: &mut Vec<String>) {
    fn rows<'a>(nodes: &'a [Node], out: &mut Vec<&'a [Node]>, caption: &mut Vec<&'a [Node]>) {
        for n in nodes {
            if let Node::El { name, kids, .. } = n {
                match name.as_str() {
                    "tr" => out.push(kids),
                    "thead" | "tbody" | "tfoot" => rows(kids, out, caption),
                    "caption" => caption.push(kids),
                    _ => {}
                }
            }
        }
    }
    let mut trs = Vec::new();
    let mut caption = Vec::new();
    rows(kids, &mut trs, &mut caption);
    for c in caption {
        out.extend(render_blocks(c, cx));
    }
    let tcx = Cx { table: true, ..cx };
    let mut aligns = Vec::new();
    // Cells placed by row and column; `colspan` / `rowspan` fill the cells they cover with `<` /
    // `^` (merged cells, see parse::table_spans). The header row does not reach into the body.
    let mut grid: Vec<Vec<Option<String>>> = Vec::new();
    for (ri, tr) in trs.iter().enumerate() {
        if grid.len() <= ri {
            grid.resize(ri + 1, Vec::new());
        }
        let mut col = 0;
        for c in tr.iter() {
            let Node::El { name, attrs, kids, .. } = c else { continue };
            if name != "td" && name != "th" {
                continue;
            }
            while grid[ri].get(col).is_some_and(Option::is_some) {
                col += 1;
            }
            let mut cell = render_blocks(kids, tcx).join("<br>").replace('\n', "<br>");
            if cell == "<" || cell == "^" {
                cell.insert(0, '\\');
            }
            let num = |k: &str| attr(attrs, k).and_then(|s| s.trim().parse::<usize>().ok()).unwrap_or(1).clamp(1, 50);
            let (cs, rs) = (num("colspan"), if ri == 0 { 1 } else { num("rowspan").min(trs.len() - ri) });
            if ri == 0 {
                let a = attr(attrs, "align").or(style(attrs, "text-align")).unwrap_or("").to_ascii_lowercase();
                let a = match a.as_str() {
                    "center" => ":---:",
                    "right" => "---:",
                    "left" => ":---",
                    _ => "---",
                };
                aligns.extend(std::iter::repeat_n(a, cs));
            }
            if grid.len() < ri + rs {
                grid.resize(ri + rs, Vec::new());
            }
            for (j, row) in grid.iter_mut().enumerate().skip(ri).take(rs) {
                if row.len() < col + cs {
                    row.resize(col + cs, None);
                }
                for (k, slot) in row.iter_mut().enumerate().skip(col).take(cs) {
                    *slot = Some(match (j == ri, k == col) {
                        (true, true) => std::mem::take(&mut cell),
                        (false, true) => "^".into(),
                        _ => "<".into(),
                    });
                }
            }
            col += cs;
        }
    }
    let grid: Vec<Vec<String>> =
        grid.into_iter().filter(|r| !r.is_empty()).map(|r| r.into_iter().map(Option::unwrap_or_default).collect()).collect();
    let n = grid.iter().map(Vec::len).max().unwrap_or(0);
    if n == 0 {
        return;
    }
    aligns.resize(n, "---");
    let line = |cells: &[String]| {
        let mut s = String::from("|");
        for k in 0..n {
            let c = cells.get(k).map_or("", String::as_str);
            s.push_str(if c.is_empty() { "  |" } else { " " });
            if !c.is_empty() {
                s.push_str(c);
                s.push_str(" |");
            }
        }
        s
    };
    let mut t = vec![line(&grid[0]), format!("| {} |", aligns.join(" | "))];
    t.extend(grid[1..].iter().map(|r| line(r)));
    out.push(t.join("\n"));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn md(h: &str) -> String {
        html_to_markdown(h).unwrap_or_default()
    }

    #[test]
    fn tags_and_entities() {
        let s = r#"x <a href="u" title='t'>y</a> <br/> <img src=a.png alt="b c"> </p> <3 <a"#;
        let t = scan_tag(s, 2).unwrap();
        assert_eq!(&s[t.name.clone()], "a");
        assert_eq!(&s[t.attr(s, "HREF").unwrap()], "u");
        assert_eq!(&s[t.attr(s, "title").unwrap()], "t");
        let br = scan_tag(s, s.find("<br").unwrap()).unwrap();
        assert!(br.self_closing && !br.closing);
        let img = scan_tag(s, s.find("<img").unwrap()).unwrap();
        assert_eq!(&s[img.attr(s, "src").unwrap()], "a.png");
        assert!(scan_tag(s, s.find("</p").unwrap()).unwrap().closing);
        assert!(scan_tag(s, s.find("<3").unwrap()).is_none());
        assert!(scan_tag(s, s.rfind("<a").unwrap()).is_none(), "unterminated");
        assert_eq!(decode_entities("a &amp; b &lt;c&gt; &#20013;&#x6587; &nbsp;&bogus; &"), "a & b <c> 中文 \u{a0}&bogus; &");
    }

    #[test]
    fn web_page() {
        let h = r#"<html><head><style>p{}</style></head><body><!--StartFragment--><h2>Title <em>here</em></h2>
            <p>Some <b>bold</b>, <i>italic</i>, <code>a*b</code> and a <a href="https://e.com/x">link</a>.</p>
            <p>Line one<br>line two</p><ul><li>one</li><li>two<ul><li>nested</li></ul></li></ul>
            <ol start="3"><li>three</li></ol><blockquote><p>quoted</p></blockquote>
            <pre><code class="language-rust">fn main() {
    let a = 1 < 2;
}</code></pre><hr><p>2024. year * star _x_ [[w]]</p><!--EndFragment--></body></html>"#;
        assert_eq!(
            md(h),
            "## Title *here*\n\n\
             Some **bold**, *italic*, `a*b` and a [link](https://e.com/x).\n\n\
             Line one\nline two\n\n\
             - one\n- two\n  - nested\n\n\
             3. three\n\n\
             > quoted\n\n\
             ```rust\nfn main() {\n    let a = 1 < 2;\n}\n```\n\n\
             ---\n\n\
             2024\\. year \\* star \\_x\\_ \\[[w]]"
        );
    }

    #[test]
    fn tables_and_tasks() {
        let h = "<table><thead><tr><th align=center>A</th><th>B|C</th></tr></thead><tbody><tr><td>1<br>2</td><td><b>x</b></td></tr><tr><td colspan=2>wide</td></tr></tbody></table>\
                 <ul><li><input type=checkbox checked> done</li><li><input type=checkbox> todo</li></ul>";
        assert_eq!(md(h), "| A | B\\|C |\n| :---: | --- |\n| 1<br>2 | **x** |\n| wide | < |\n\n- [x] done\n- [ ] todo");
        // rowspan: `^` below; a cell holding only `<` is escaped; the header does not reach down.
        let h = "<table><tr><th colspan=2 rowspan=2>H</th><th>c</th></tr><tr><td>1</td><td>2</td><td>3</td></tr>\
                 <tr><td rowspan=2>tall</td><td><</td><td>x</td></tr><tr><td>y</td><td>z</td></tr></table>";
        assert_eq!(md(h), "| H | < | c |\n| --- | --- | --- |\n| 1 | 2 | 3 |\n| tall | \\< | x |\n| ^ | y | z |");
    }

    #[test]
    fn google_docs_and_word() {
        // Google Docs: everything in a <b> that is not bold; bold and italic are span styles.
        let g = r#"<meta charset="utf-8"><b style="font-weight:normal;" id="docs-internal-guid-1"><p dir="ltr"><span style="font-weight:700;">Bold</span><span style="font-weight:400;"> and </span><span style="font-style:italic;">italic</span></p><p><span>Second</span></p></b>"#;
        assert_eq!(md(g), "**Bold** and *italic*\n\nSecond");
        let w = "<p class=MsoListParagraph><span style='mso-list:Ignore'>·<span>&nbsp;&nbsp;</span></span>first</p><p class=MsoNormal>after<o:p></o:p></p>";
        assert_eq!(md(w), "- first\n\nafter");
    }

    #[test]
    fn code_editor_copies_paste_as_plain_text() {
        let vscode = r#"<meta charset="utf-8"><div style="color: #d4d4d4;white-space: pre;"><div><span style="color: #569cd6;">let</span> a = 1;</div></div>"#;
        assert!(html_to_markdown(vscode).is_none());
        assert!(html_to_markdown("<p> </p><!-- x -->").is_none());
    }

    #[test]
    fn unclosed_and_messy() {
        assert_eq!(md("<p>a<p>b<div>c</div>d"), "a\n\nb\n\nc\n\nd");
        assert_eq!(md("<ul><li>a<li>b</ul>"), "- a\n- b");
        assert_eq!(md("x </b> y <unknown>z</unknown>"), "x y z");
        assert_eq!(md("<b> padded </b>end"), "**padded** end");
        assert_eq!(md(r#"<a href="https://e.com">https://e.com</a> <img src="my pic.png" width="120" alt="p"> <a href="javascript:x()">js</a>"#), "<https://e.com> ![p|120](<my pic.png>) js");
    }

    #[test]
    fn html_blocks_for_display() {
        assert_eq!(html_block_markdown("<details>\n<summary>点击展开</summary>"), "**▾ 点击展开**");
        assert_eq!(html_block_markdown("</details>"), "");
        assert_eq!(html_block_markdown("<!-- note -->"), "");
        assert_eq!(html_block_markdown(r#"<div align="center"><img src="logo.png" width="200"><br><span style="color: red">红</span></div>"#), "![|200](logo.png)\n<span style=\"color:red\">红</span>");
    }
}
