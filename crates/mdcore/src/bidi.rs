//! Text direction. Each paragraph, heading, list item, quote and table takes its direction from
//! its first strong letter (as HTML `dir="auto"` does, and GitHub and Obsidian for each block):
//! Arabic, Hebrew, Persian, Urdu… right to left, everything else left to right. A block without a
//! letter (empty, digits only) takes the direction around it, at the top the document's default
//! (`Engine::set_default_rtl`). Inside a paragraph the Unicode bidirectional algorithm (parley)
//! orders mixed text; code and formulas stay left to right.

use icu_properties::CodePointMapData;
use icu_properties::props::BidiClass;

/// Some(true) for a right-to-left letter, Some(false) for a left-to-right one, None otherwise
/// (digits, punctuation, spaces, combining marks).
pub fn strong(c: char) -> Option<bool> {
    if c.is_ascii() {
        return c.is_ascii_alphabetic().then_some(false);
    }
    match CodePointMapData::<BidiClass>::new().get(c) {
        BidiClass::LeftToRight => Some(false),
        BidiClass::RightToLeft | BidiClass::ArabicLetter => Some(true),
        _ => None,
    }
}

/// The direction of the first strong letter of `s` (true: right to left).
pub fn first_strong(s: &str) -> Option<bool> {
    s.chars().find_map(strong)
}

/// Whether `s` holds any right-to-left letter (most text has none: everything stays as it was).
pub fn has_rtl(s: &str) -> bool {
    s.chars().any(|c| (c as u32) >= 0x0590 && strong(c) == Some(true))
}

/// The direction of Markdown source as it reads: the first strong letter that is shown, skipping
/// link and image destinations `](…)`, HTML tags `<…>`, inline code and `[[target|` of wiki links.
pub fn source_dir(s: &str) -> Option<bool> {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b']' if b.get(i + 1) == Some(&b'(') => {
                i = s[i..].find(')').map_or(b.len(), |k| i + k + 1);
                continue;
            }
            b'<' => {
                if let Some(k) = s[i..].find('>')
                    && !s[i..i + k].contains('\n')
                {
                    i += k + 1;
                    continue;
                }
            }
            b'`' => {
                let run = s[i..].bytes().take_while(|&c| c == b'`').count();
                let fence = &s[i..i + run];
                i = s[i + run..].find(fence).map_or(i + run, |k| i + run + k + run);
                continue;
            }
            b'[' if b.get(i + 1) == Some(&b'[') => {
                if let Some(k) = s[i..].find("]]")
                    && let Some(bar) = s[i..i + k].find('|')
                {
                    i += bar + 1;
                    continue;
                }
            }
            _ => {}
        }
        let c = s[i..].chars().next().unwrap_or(' ');
        if let Some(d) = strong(c) {
            return Some(d);
        }
        i += c.len_utf8();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directions_from_the_first_strong_letter() {
        assert_eq!(first_strong("123 مرحبا hello"), Some(true));
        assert_eq!(first_strong("- שלום"), Some(true));
        assert_eq!(first_strong("hello مرحبا"), Some(false));
        assert_eq!(first_strong("中文 مرحبا"), Some(false));
        assert_eq!(first_strong("۱۲۳ ٤٥"), None, "Persian and Arabic digits are not letters");
        assert_eq!(first_strong("12 !?"), None);
        assert!(has_rtl("abc ی") && !has_rtl("abc 中文 Ελληνικά"));
        assert_eq!(source_dir("[](https://x.com) عربي"), Some(true));
        assert_eq!(source_dir("<span class=\"a\">עברית</span>"), Some(true));
        assert_eq!(source_dir("`code` عربي"), Some(true));
        assert_eq!(source_dir("[[Note|ملاحظة]]"), Some(true));
        assert_eq!(source_dir("**bold** عربي"), Some(false));
    }
}
