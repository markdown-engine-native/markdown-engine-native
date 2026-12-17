//! Text helpers: UTF-8 ↔ UTF-16 offsets, grapheme-cluster and word stepping.
//!
//! Platforms speak UTF-16 at the input-method boundary (NSTextInputClient, Android
//! InputConnection, Windows TSF), so every position crossing the C interface is UTF-16; the core
//! works in UTF-8 byte offsets. The conversions scan from the start: fine for a demo, a rope
//! with per-chunk UTF-16 counts is the real answer.

pub fn u8_to_u16(s: &str, u8_pos: usize) -> usize {
    let p = floor_boundary(s, u8_pos.min(s.len()));
    s[..p].chars().map(char::len_utf16).sum()
}

/// UTF-16 offsets for many ascending UTF-8 offsets in one pass.
pub fn u8_to_u16_sorted(s: &str, positions: &[usize]) -> Vec<usize> {
    let mut out = Vec::with_capacity(positions.len());
    let mut n16 = 0;
    let mut chars = s.char_indices().peekable();
    for &p in positions {
        while let Some(&(i, c)) = chars.peek() {
            if i >= p {
                break;
            }
            n16 += c.len_utf16();
            chars.next();
        }
        out.push(n16);
    }
    out
}

pub fn u16_to_u8(s: &str, u16_pos: usize) -> usize {
    let mut n = 0;
    for (i, c) in s.char_indices() {
        if n >= u16_pos {
            return i;
        }
        n += c.len_utf16();
    }
    s.len()
}

/// UTF-8 offsets for UTF-16 `start` and `end` (`start <= end`) in one pass, each as
/// `u16_to_u8` gives it.
pub fn u16_span_to_u8(s: &str, start: usize, end: usize) -> (usize, usize) {
    let mut n = 0;
    let mut a = None;
    for (i, c) in s.char_indices() {
        if a.is_none() && n >= start {
            a = Some(i);
        }
        if n >= end {
            return (a.unwrap_or(i), i);
        }
        n += c.len_utf16();
    }
    (a.unwrap_or(s.len()), s.len())
}

pub fn len_u16(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

pub fn floor_boundary(s: &str, mut p: usize) -> usize {
    p = p.min(s.len());
    while !s.is_char_boundary(p) {
        p -= 1;
    }
    p
}

/// Characters that attach to the previous one (combining marks, variation selectors, emoji
/// modifiers, tags, zero-width joiner).
fn extends(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F
        | 0xFE00..=0xFE0F | 0x200D | 0x1F3FB..=0x1F3FF | 0xE0020..=0xE007F | 0xE0100..=0xE01EF
        | 0x3099..=0x309A)
}

fn regional(c: char) -> bool {
    (0x1F1E6..=0x1F1FF).contains(&(c as u32))
}

/// Byte offset of the next grapheme-cluster boundary after `p` (an approximation of UAX #29
/// good enough for combining marks, emoji ZWJ sequences, modifiers and flags).
pub fn next_grapheme(s: &str, p: usize) -> usize {
    let mut it = s[p..].char_indices().peekable();
    let Some((_, first)) = it.next() else { return s.len() };
    let mut end = p + first.len_utf8();
    let mut prev = first;
    while let Some(&(i, c)) = it.peek() {
        let join = extends(c) || prev == '\u{200D}' || (regional(prev) && regional(c) && regional(first) && i + p == p + first.len_utf8());
        if !join {
            break;
        }
        end = p + i + c.len_utf8();
        prev = c;
        it.next();
    }
    end
}

pub fn prev_grapheme(s: &str, p: usize) -> usize {
    let mut q = p;
    let mut chars = s[..p].char_indices().rev().peekable();
    while let Some((i, c)) = chars.next() {
        q = i;
        let before = chars.peek().map(|x| x.1);
        let joined = extends(c) || before == Some('\u{200D}');
        if !joined {
            // A pair of regional indicators is one flag.
            if regional(c) && before.is_some_and(regional) {
                if let Some((j, _)) = chars.next() {
                    q = j;
                }
            }
            break;
        }
    }
    q
}

#[derive(PartialEq, Clone, Copy)]
enum Class {
    Space,
    Punct,
    Cjk,
    Word,
}

fn class(c: char) -> Class {
    if c.is_whitespace() {
        Class::Space
    } else if matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F)
        // Thai, Lao, Burmese, Khmer: also written without spaces between words.
        || matches!(c as u32, 0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF | 0x19E0..=0x19FF)
    {
        Class::Cjk
    } else if c.is_alphanumeric() || c == '_' {
        Class::Word
    } else {
        Class::Punct
    }
}

/// The run of characters of class `k` around byte `p` (`p` itself or the character before it is
/// in it).
fn run_around(s: &str, p: usize, k: Class) -> (usize, usize) {
    let mut start = p;
    for (i, ch) in s[..p].char_indices().rev() {
        if class(ch) != k {
            break;
        }
        start = i;
    }
    let mut end = p;
    for (i, ch) in s[p..].char_indices() {
        if class(ch) != k {
            break;
        }
        end = p + i + ch.len_utf8();
    }
    (start, end.max(start))
}

/// Word boundaries in a run of Chinese / Japanese characters (also Thai, Lao, Burmese, Khmer: ICU4X's
/// small models for those) (byte offsets in the run, 0 and its
/// length included), from ICU4X's dictionary (as Android's own text fields have it): 「社会主义初级
/// 阶段」 → 社会 / 主义 / 初级 / 阶段.
fn cjk_breaks(run: &str) -> Vec<usize> {
    let seg = icu_segmenter::WordSegmenter::new_auto(Default::default());
    let mut b: Vec<usize> = seg.segment_str(run).collect();
    if b.first() != Some(&0) {
        b.insert(0, 0);
    }
    if b.last() != Some(&run.len()) {
        b.push(run.len());
    }
    b
}

/// End of the word at or after `p` (whitespace and punctuation are skipped first). In Chinese /
/// Japanese text a word is what the dictionary says (`cjk_breaks`).
pub fn next_word(s: &str, p: usize) -> usize {
    let mut it = s[p..].char_indices().peekable();
    while let Some(&(_, c)) = it.peek() {
        if matches!(class(c), Class::Space | Class::Punct) {
            it.next();
        } else {
            break;
        }
    }
    let Some(&(i0, c0)) = it.peek() else { return s.len() };
    let k = class(c0);
    if k == Class::Cjk {
        let q = p + i0;
        let (rs, re) = run_around(s, q, k);
        return cjk_breaks(&s[rs..re]).into_iter().map(|b| rs + b).find(|&b| b > q).unwrap_or(re);
    }
    while let Some(&(i, c)) = it.peek() {
        if class(c) != k {
            return p + i;
        }
        it.next();
    }
    s.len()
}

pub fn prev_word(s: &str, p: usize) -> usize {
    let mut it = s[..p].char_indices().rev().peekable();
    while let Some(&(_, c)) = it.peek() {
        if matches!(class(c), Class::Space | Class::Punct) {
            it.next();
        } else {
            break;
        }
    }
    let Some(&(i0, c0)) = it.peek() else { return 0 };
    let k = class(c0);
    if k == Class::Cjk {
        let q = i0 + c0.len_utf8();
        let (rs, re) = run_around(s, q, k);
        return cjk_breaks(&s[rs..re]).into_iter().rev().map(|b| rs + b).find(|&b| b < q).unwrap_or(rs);
    }
    let mut start = p;
    while let Some(&(i, c)) = it.peek() {
        if class(c) != k {
            break;
        }
        start = i;
        it.next();
    }
    start
}

/// The word (or run of whitespace / punctuation) around `p`, for double-click and long press. In
/// Chinese / Japanese text, the dictionary's word (`cjk_breaks`), not the whole run.
pub fn word_at(s: &str, p: usize) -> (usize, usize) {
    let p = floor_boundary(s, p);
    let c = s[p..].chars().next().or_else(|| s[..p].chars().next_back());
    let Some(c) = c else { return (p, p) };
    let k = class(c);
    let (start, end) = run_around(s, p, k);
    if k != Class::Cjk {
        return (start, end);
    }
    let b = cjk_breaks(&s[start..end]);
    let at = p - start;
    // The word holding the character at `p` (at the run's end: the last word).
    let i = b.partition_point(|&x| x <= at).clamp(1, b.len() - 1);
    (start + b[i - 1], start + b[i])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_round_trip() {
        let s = "a中😀b";
        assert_eq!(len_u16(s), 5);
        assert_eq!(u8_to_u16(s, 4), 2); // after 中
        assert_eq!(u16_to_u8(s, 4), 8); // after 😀
        assert_eq!(u16_to_u8(s, 99), s.len());
        // One pass gives what two calls give, inside a surrogate pair and past the end too.
        for a in 0..8 {
            for b in a..8 {
                assert_eq!(u16_span_to_u8(s, a, b), (u16_to_u8(s, a), u16_to_u8(s, b)), "{a}..{b}");
            }
        }
    }

    #[test]
    fn graphemes() {
        let s = "e\u{301}x👍🏽y";
        assert_eq!(next_grapheme(s, 0), 3);
        assert_eq!(prev_grapheme(s, 3), 0);
        let thumbs = 4;
        assert_eq!(next_grapheme(s, thumbs), thumbs + 8);
        assert_eq!(prev_grapheme(s, thumbs + 8), thumbs);
    }

    #[test]
    fn words() {
        let s = "hello, 中文 world";
        assert_eq!(next_word(s, 0), 5);
        assert_eq!(next_word(s, 5), 13);
        assert_eq!(prev_word(s, s.len()), 14);
        assert_eq!(word_at(s, 8), (7, 13));
    }

    #[test]
    fn thai_words_from_the_model() {
        let s = "ภาษาไทยไม่มีการเว้นวรรค";
        let (a, b) = word_at(s, 0);
        assert!(a == 0 && b > 0 && b < s.len(), "one word, not the whole run: {}", &s[a..b]);
        assert!(next_word(s, 0) < s.len());
    }

    #[test]
    fn chinese_words_from_the_dictionary() {
        let s = "社会主义初级阶段的基本路线 Rust 已经有了空格";
        let word = |p: usize| {
            let (a, b) = word_at(s, p);
            &s[a..b]
        };
        assert_eq!(word(0), "社会");
        assert_eq!(word(s.find("义").unwrap()), "主义");
        assert_eq!(word(s.find("阶").unwrap()), "阶段");
        assert_eq!(word(s.find("空").unwrap()), "空格");
        // At the end of a run (before the space): its last word.
        let end = s.find(" Rust").unwrap();
        assert_eq!(word_at(s, end - "线".len()), (s.find("路线").unwrap(), end));
        // Moving by words stops between them.
        assert_eq!(&s[..next_word(s, 0)], "社会");
        assert_eq!(&s[..next_word(s, next_word(s, 0))], "社会主义");
        assert_eq!(&s[prev_word(s, end)..end], "路线");
        assert_eq!(&s[next_word(s, end - "线".len())..], " Rust 已经有了空格");
        // Latin text: as before.
        assert_eq!(word_at("snake_case word", 3), (0, 10));
    }
}
