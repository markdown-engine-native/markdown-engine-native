//! The properties panel (YAML front matter): rows with their source ranges, and the edits its
//! buttons make (add a row, delete a row). Values written on the key's own line
//! (`title: 笔记`) are edited right in the panel; anything else (lists, nested maps, block
//! scalars) by opening the YAML source.

use std::ops::Range;

use crate::layout::Engine;
use crate::parse::BlockKind;

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub key: String,
    /// As shown: list items joined with commas, quotes removed.
    pub value: String,
    /// From the start of the key's line to the end of the row's last line.
    pub lines: Range<usize>,
    /// The value's text in the source when it can be edited in place (quotes excluded); an empty
    /// range after `key: ` for an empty value.
    pub value_src: Option<Range<usize>>,
}

fn unquote(s: &str) -> &str {
    let s = s.trim();
    let q = s.len() >= 2 && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')));
    if q { &s[1..s.len() - 1] } else { s }
}

fn shown(v: &str) -> String {
    let v = v.trim();
    match v.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
        Some(items) => items.split(',').map(unquote).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "),
        None => unquote(v).to_string(),
    }
}

/// The rows of front matter `body` lines. Comments and blank lines are skipped.
pub fn rows(src: &str, body: &[Range<usize>]) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    for l in body {
        let t = &src[l.clone()];
        let tt = t.trim();
        if tt.is_empty() || tt.starts_with('#') {
            continue;
        }
        let item = tt.strip_prefix("- ").or((tt == "-").then_some(""));
        if t.starts_with([' ', '\t']) || item.is_some() {
            if let Some(last) = rows.last_mut() {
                let piece = item.map_or_else(|| tt.to_string(), |i| unquote(i).to_string());
                if !last.value.is_empty() {
                    last.value.push_str(if item.is_some() { ", " } else { " " });
                }
                last.value.push_str(&piece);
                last.lines.end = l.end;
                last.value_src = None; // continued on further lines: edit as YAML
                continue;
            }
        }
        match t.find(':') {
            Some(c) => {
                let key = t[..c].trim().to_string();
                let after = &t[c + 1..];
                rows.push(Row { key, value: shown(after), lines: l.clone(), value_src: value_range(l.start + c + 1, after) });
            }
            None => rows.push(Row { key: String::new(), value: tt.to_string(), lines: l.clone(), value_src: None }),
        }
    }
    rows
}

/// Where a single-line value can be edited: after `: `, quotes excluded; not lists, maps, block
/// scalars or values with a comment.
fn value_range(at: usize, after: &str) -> Option<Range<usize>> {
    let lead = after.len() - after.trim_start().len();
    if lead == 0 && !after.is_empty() {
        return None; // `key:value` is not a mapping
    }
    if after.trim().is_empty() {
        return after.starts_with(' ').then(|| at + after.len()..at + after.len());
    }
    let v = after.trim_end();
    let body = &v[lead..];
    if body.starts_with(['[', '{', '|', '>', '&', '*', '!']) || body.contains(" #") {
        return None;
    }
    let start = at + lead;
    let end = at + v.len();
    let quoted = body.len() >= 2 && ((body.starts_with('"') && body.ends_with('"')) || (body.starts_with('\'') && body.ends_with('\'')));
    Some(if quoted { start + 1..end - 1 } else { start..end })
}

/// Button codes on the panel (targets) and in the C interface.
pub mod button {
    pub const TOGGLE: u32 = 1;
    pub const ADD: u32 = 2;
    /// DELETE + row index.
    pub const DELETE: u32 = 100;
}

impl Engine {
    /// The front matter block's range, its body lines and its rows; None without front matter.
    pub(crate) fn front_matter_rows(&self) -> Option<(Range<usize>, Vec<Range<usize>>, Range<usize>, Vec<Row>)> {
        let b = self.doc.blocks.first()?;
        let BlockKind::FrontMatter { open, body, .. } = &b.kind else { return None };
        Some((b.range.clone(), body.clone(), open.clone(), rows(&self.text, body)))
    }

    /// The in-place value holding `p`, if the panel is open for editing: (row index, value range).
    pub(crate) fn property_value_at(&self, p: usize) -> Option<(usize, Range<usize>)> {
        if !self.editable || self.properties_collapsed {
            return None;
        }
        let (_, _, _, rows) = self.front_matter_rows()?;
        rows.iter().enumerate().find_map(|(i, r)| r.value_src.clone().filter(|v| v.start <= p && p <= v.end).map(|v| (i, v)))
    }

    /// What a panel button does. Collapsing works in read-only views too; adding and deleting
    /// change the text (one undo step each).
    pub fn properties_button(&mut self, code: u32) -> bool {
        match code {
            button::TOGGLE => {
                self.properties_collapsed = !self.properties_collapsed;
                self.relayout();
                true
            }
            button::ADD => self.add_property(),
            c if c >= button::DELETE => self.delete_property((c - button::DELETE) as usize),
            _ => false,
        }
    }

    /// A new empty line in the front matter, or a new front matter block when there is none;
    /// the caret goes there (the YAML source opens to type `key: value`).
    pub fn add_property(&mut self) -> bool {
        if !self.editable {
            return false;
        }
        self.properties_collapsed = false;
        match self.front_matter_rows() {
            Some((_, body, open, _)) => {
                let at = body.last().map_or(open.end, |l| l.end);
                self.replace_range(at..at, "\n");
            }
            None => {
                let sep = if self.text.is_empty() || self.text.starts_with('\n') { "" } else { "\n" };
                self.replace_range(0..0, &format!("---\n\n---\n{sep}"));
                self.set_selection(4, 4);
            }
        }
        true
    }

    /// Removes row `i` (its lines); the whole block when it was the last row.
    pub fn delete_property(&mut self, i: usize) -> bool {
        if !self.editable {
            return false;
        }
        let Some((block, _, _, rows)) = self.front_matter_rows() else { return false };
        let Some(row) = rows.get(i) else { return false };
        let range = if rows.len() == 1 {
            // The block, its line break and one blank line after it.
            let mut end = (block.end + 1).min(self.text.len());
            if self.text[end..].starts_with('\n') {
                end += 1;
            }
            block.start..end
        } else {
            row.lines.start..(row.lines.end + 1).min(self.text.len())
        };
        let caret = self.ed.focus;
        self.replace_range(range.clone(), "");
        let p = if caret >= range.end { caret - range.len() } else { caret.min(range.start) };
        let p = self.snap(p, 1);
        self.set_selection(p, p);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src_rows(src: &str) -> Vec<Row> {
        let doc = crate::parse::parse_document(src);
        let BlockKind::FrontMatter { body, .. } = &doc.blocks[0].kind else { panic!() };
        rows(src, body)
    }

    #[test]
    fn rows_and_editable_values() {
        let src = "---\ntitle: 笔记\nquoted: \"a b\"\nempty: \nbare:\ntags:\n  - x\n  - y\nlist: [1, 2]\nc: v # note\n---\n";
        let r = src_rows(src);
        let shown: Vec<(&str, &str)> = r.iter().map(|r| (r.key.as_str(), r.value.as_str())).collect();
        assert_eq!(shown, [("title", "笔记"), ("quoted", "a b"), ("empty", ""), ("bare", ""), ("tags", "x, y"), ("list", "1, 2"), ("c", "v # note")]);
        let editable: Vec<Option<&str>> = r.iter().map(|r| r.value_src.clone().map(|v| &src[v])).collect();
        assert_eq!(editable, [Some("笔记"), Some("a b"), Some(""), None, None, None, None]);
    }

    /// Centre of panel button `code` in document coordinates.
    fn button_point(e: &Engine, code: u32) -> (f32, f32) {
        let p = &e.placed[0];
        let t = p.block.targets.iter().find(|t| t.kind == crate::layout::TargetKind::Button(code)).expect("button");
        (e.content_x + t.x + t.w / 2.0, p.y + t.y + t.h / 2.0)
    }

    #[test]
    fn buttons_collapse_add_and_delete() {
        let mut e = Engine::new(false, 15.0);
        e.editable = true;
        e.set_text("---\na: 1\nb: 2\n---\n\n# H\n".into());
        let open_h = e.layout(600.0);
        let (x, y) = button_point(&e, button::TOGGLE);
        e.mouse_down(x, y, 1, false);
        assert!(e.properties_collapsed);
        assert!(e.layout(600.0) < open_h, "collapsed to the header");
        let (x, y) = button_point(&e, button::TOGGLE);
        e.mouse_down(x, y, 1, false);
        assert!(!e.properties_collapsed);
        e.layout(600.0);
        let (x, y) = button_point(&e, button::DELETE);
        e.mouse_down(x, y, 1, false);
        assert_eq!(e.source(), "---\nb: 2\n---\n\n# H\n");
        e.layout(600.0);
        let (x, y) = button_point(&e, button::ADD);
        e.mouse_down(x, y, 1, false);
        assert_eq!(e.source(), "---\nb: 2\n\n---\n\n# H\n");
        // Read-only: collapsing works, there is no add / delete button.
        e.editable = false;
        e.layout(600.0);
        assert!(e.placed[0].block.targets.iter().all(|t| !matches!(t.kind, crate::layout::TargetKind::Button(c) if c != button::TOGGLE)));
        // No front matter, with the empty bar: its add button makes one.
        e.editable = true;
        e.properties_bar = true;
        e.set_text("# H\n".into());
        e.layout(600.0);
        let (_, _, targets) = e.bar.as_ref().expect("bar");
        let t = targets.iter().find(|t| t.kind == crate::layout::TargetKind::Button(button::ADD)).unwrap();
        let (x, y) = (e.content_x + t.x + t.w / 2.0, e.bar_y + t.y + t.h / 2.0);
        e.mouse_down(x, y, 1, false);
        assert_eq!(e.source(), "---\n\n---\n\n# H\n");
        // Now there is a panel: the empty bar goes away (not two panels).
        e.layout(600.0);
        assert!(e.bar.is_none(), "empty bar shown above a properties panel");
        e.set_text("---\na: 1\n---\n\n# H\n".into());
        e.layout(600.0);
        assert!(e.bar.is_none(), "empty bar shown above a properties panel");
        assert_eq!(e.placed[0].y, e.theme.base_size * 1.6, "the panel is the first thing on the page");
    }

    #[test]
    fn add_and_delete() {
        let mut e = Engine::new(false, 15.0);
        e.editable = true;
        e.set_text("# H\n".into());
        e.layout(600.0);
        assert!(e.add_property());
        assert_eq!(e.source(), "---\n\n---\n\n# H\n");
        assert_eq!(e.ed.focus, 4);
        e.insert_text("a: 1", None);
        e.set_text("---\na: 1\nb: 2\n---\n\n# H\n".into());
        e.layout(600.0);
        assert!(e.delete_property(0));
        assert_eq!(e.source(), "---\nb: 2\n---\n\n# H\n");
        assert!(e.delete_property(0));
        assert_eq!(e.source(), "# H\n");
        assert!(e.undo());
        assert_eq!(e.source(), "---\nb: 2\n---\n\n# H\n");
        e.layout(600.0);
        assert!(e.add_property());
        assert_eq!(e.source(), "---\nb: 2\n\n---\n\n# H\n");
    }
}
