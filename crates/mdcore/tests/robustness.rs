//! Random text made of Markdown markers mixed with Chinese, full-width punctuation and emoji:
//! parsing, layout and editing must never panic (a panic crossing the C interface aborts the host).

use std::panic::{AssertUnwindSafe, catch_unwind};

use mdcore::Engine;
use mdcore::edit::cmd;

const FRAGMENTS: &[&str] = &[
    "h", "w", "ww", "www.", "http", "https://", "http://", "链", "接", "，", "。", "（", "）", "「", "」", "😀", "é", "ﬁ",
    "$", "$$", "\\", "[", "]", "[[", "]]", "(", ")", "!", "*", "**", "_", "~~", "==", "`", "```", "|", "<", ">", "#",
    "## ", "- ", "1. ", "> ", "> [!note] ", "> [!hide] ", "||", "- [ ] ", "---", "\n", "\n\n", " ", "  ", "\t", "a", "x", "Ab", "12",
    "https://a.b/c", "www.x.cn", "<a@b.c>", "<http://e.f>", "![", "](", ":", "%", "&", ";", "｜", "＄", "：", "@", "^",
    "{", "}", "\\frac{1}{2}", "x^2", "![[a.png|30]]", "[[笔记#标题|别名]]", "| a | b |\n|---|---|\n", "```rust\n",
    "    ", "\r\n", "—", "…", "〔", "〕", "\u{200b}", "\u{fffc}",
    // Footnotes, link references, HTML.
    "[^1]", "[^1]: ", "[^x]:", "[a]: https://e.com", "[t][a]", "[a][]", "<b>", "</b>", "<br>", "<br/>",
    "<img src=\"a.png\" width=9>", "<!--", "-->", "<div>", "</div>", "<details>", "<summary>", "</summary>",
    "<span style=\"color:red\">", "</span>", "<u>", "</u>", "<p>", "<table><tr><td>", "&amp;", "<pre>", "</pre>",
    "<a href=\"x\">", "</a>", "<sup>", "</sup>",
    // Obsidian tags and comments, setext underlines.
    "#tag", "#标签/子", " #1", "%%", "%% c %%", "\n%%\n", "\n===", "\n---", "===\n", "--- ",
];

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize
    }
}

fn text(rng: &mut Lcg) -> String {
    let n = 1 + rng.next() % 40;
    (0..n).map(|_| FRAGMENTS[rng.next() % FRAGMENTS.len()]).collect()
}

fn floor_char(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

#[test]
fn random_markdown_never_panics() {
    use std::sync::{Arc, Mutex};
    let last = Arc::new(Mutex::new(String::new()));
    let sink = last.clone();
    std::panic::set_hook(Box::new(move |info| {
        *sink.lock().unwrap() = format!("{}: {}", info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default(), info.payload_as_str().unwrap_or(""));
    }));
    let mut rng = Lcg(0x5eed);
    let mut e = Engine::new(false, 14.0);
    e.editable = true;
    let mut failures: Vec<(usize, String, String)> = Vec::new();
    for round in 0..12_000 {
        let t = text(&mut rng);
        let laid = round % 4 == 0;
        let edits: Vec<(usize, usize, &str)> =
            (0..3).map(|_| (rng.next(), rng.next(), FRAGMENTS[rng.next() % FRAGMENTS.len()])).collect();
        let step = catch_unwind(AssertUnwindSafe(|| {
            // Half the rounds with the CJK–Latin gap.
            if round % 500 == 0 {
                e.set_cjk_spacing(round % 1000 == 0);
            }
            // Some stretches with links' addresses and long formulas collapsed (every formula).
            if round % 700 == 0 {
                e.set_collapse_long_math(round % 1400 == 0, 0);
                e.set_collapse_link_urls(round % 2100 == 0);
                e.set_hide(round % 1400 != 0);
            }
            // A sixth of the rounds in source mode (switched back and forth), some as HTML notes.
            if round % 6 == 5 {
                e.set_source_mode(round % 12 == 5);
                e.set_html_note(round % 60 == 11);
            }
            e.set_text(t.clone());
            if laid {
                e.layout(300.0);
                e.paint(0.0, 1e6);
            }
            // Edits at random places (snapped to characters), typing and deleting.
            if round % 3 == 0 {
                e.layout(260.0);
                // Some rounds edit with every heading folded.
                if round % 2 == 0 {
                    e.fold_all(true);
                }
                for &(a, b, frag) in &edits {
                    let src = e.source().to_string();
                    let (a, b) = (floor_char(&src, a % (src.len() + 1)), floor_char(&src, b % (src.len() + 1)));
                    e.set_selection(a.min(b), a.max(b));
                    e.insert_text(frag, None);
                    e.command(cmd::DELETE_BACK);
                    e.command(cmd::NEWLINE);
                    e.command(cmd::TAB);
                    e.command(cmd::BACKTAB);
                    e.command(cmd::LEFT | cmd::EXTEND);
                    e.command(cmd::RIGHT);
                    e.command(cmd::DELETE_FORWARD);
                    if let Some((m, _)) = e.selected_math() {
                        e.replace_math(m.range.start, "a\nb");
                    }
                    e.command(cmd::DOWN);
                    if b % 3 == 0 {
                        e.toggle_hide(a.min(b));
                        e.set_hide_all(a % 2 == 0);
                    }
                    e.fold_at_caret(a % 2 == 0);
                    e.paint(0.0, 1e6);
                }
            }
        }));
        if step.is_err() {
            failures.push((round, t, last.lock().unwrap().clone()));
            e = Engine::new(false, 14.0);
            e.editable = true;
        }
    }
    let _ = std::panic::take_hook();
    let mut places: Vec<String> = failures.iter().map(|f| f.2.split(": ").next().unwrap_or("").to_string()).collect();
    places.sort();
    places.dedup();
    assert!(failures.is_empty(), "{} inputs panicked at {places:?}; first ones: {:#?}", failures.len(), &failures[..failures.len().min(4)]);
}
