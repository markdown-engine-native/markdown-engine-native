//! Large test documents made of `n` copies of a sample.
//!
//! Plain repetition would let the caches share every paragraph between copies, which never
//! happens in a real document and would make the timings look better than they are. So every
//! text line of copy k > 0 gets "〔k〕" inserted after its block markers: each copy's
//! paragraphs, headings, list items and quotes are reshaped from scratch. (Formulas keep their
//! source, so RaTeX output is still shared; `Stats::maths_typeset` shows how many were typeset.)

pub fn repeat_varied(text: &str, n: usize) -> String {
    let mut out = String::with_capacity(text.len() * n.max(1) + n * 32);
    for k in 0..n.max(1) {
        if k == 0 {
            out.push_str(text);
            continue;
        }
        out.push_str("\n\n");
        let mut in_fence = false;
        let mut in_math = false;
        for line in text.lines() {
            let t = line.trim_start();
            let indent = &line[..line.len() - t.len()];
            let bare = t.trim_start_matches(['>', ' ']);
            let verbatim = if bare.starts_with("```") || bare.starts_with("~~~") {
                in_fence = !in_fence;
                true
            } else if !in_fence && bare.starts_with("$$") {
                let single = bare.trim_end().len() >= 4 && bare.trim_end().ends_with("$$");
                if !single {
                    in_math = !in_math;
                }
                true
            } else {
                in_fence || in_math || t.is_empty() || is_table_delim(t) || is_rule(t)
            };
            if verbatim {
                out.push_str(line);
            } else {
                let m = marker_len(t);
                out.push_str(indent);
                out.push_str(&t[..m]);
                out.push_str(&format!("〔{k}〕"));
                out.push_str(&t[m..]);
            }
            out.push('\n');
        }
    }
    out
}

fn is_table_delim(t: &str) -> bool {
    t.starts_with('|') && t.contains('-') && t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

fn is_rule(t: &str) -> bool {
    let s: String = t.chars().filter(|c| !c.is_whitespace()).collect();
    s.len() >= 3 && (s.chars().all(|c| c == '-') || s.chars().all(|c| c == '*') || s.chars().all(|c| c == '_'))
}

/// Byte length of the block markers at the start of `t` (quote `>`, heading `#`, list marker,
/// task box, callout `[!type]`, table pipe).
fn marker_len(t: &str) -> usize {
    let mut i = 0;
    while t[i..].starts_with('>') {
        i += 1;
        if t[i..].starts_with(' ') {
            i += 1;
        }
    }
    let rest = &t[i..];
    if rest.starts_with('#') {
        i += rest.bytes().take_while(|&c| c == b'#').count();
        if t[i..].starts_with(' ') {
            i += 1;
        }
        return i;
    }
    if rest.starts_with("[!") {
        return i + rest.find(']').map_or(0, |p| p + 1);
    }
    if rest.starts_with("| ") {
        return i + 2;
    }
    if rest.starts_with("- ") || rest.starts_with("* ") || rest.starts_with("+ ") {
        i += 2;
    } else {
        let d = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
        if d > 0 && rest[d..].starts_with(". ") {
            i += d + 2;
        }
    }
    for task in ["[ ] ", "[x] ", "[X] "] {
        if t[i..].starts_with(task) {
            i += task.len();
            break;
        }
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_differ_but_keep_structure() {
        let src = "# 标题\n\n- [x] 任务\n\n> [!note] 说明\n> 正文\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n$$\nx^2\n$$\n\n```\ncode\n```\n";
        let out = repeat_varied(src, 2);
        let second = out.split_once("\n\n\n").map(|x| x.1).unwrap_or(&out);
        assert!(second.contains("# 〔1〕标题"));
        assert!(second.contains("- [x] 〔1〕任务"));
        assert!(second.contains("> [!note]〔1〕 说明"));
        assert!(second.contains("|---|---|"));
        assert!(second.contains("$$\nx^2\n$$"));
        assert!(second.contains("```\ncode\n```"));
    }
}
