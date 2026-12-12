//! Input-method composition in random documents: every non-empty marked text must stay marked, and
//! nothing may panic (a caught panic in the C interface leaves the pinyin in the text, unmarked).

use std::panic::{AssertUnwindSafe, catch_unwind};

use mdcore::Engine;
use mdcore::edit::cmd;

const DOCS: &[&str] = &[
    "", "始终", "这是一个答案", "答：多对多的关系", "第一段\n\n第二段", "- 列表项\n- 第二项", "1. 一\n2. 二",
    "> 引用里的话", "**加粗**的字", "`代码`和中文", "有 English 混排", "$x^2$ 公式后", "# 标题\n正文",
    "| a | b |\n|---|---|\n| 中 | 文 |", "句子。", "（括号）", "a中b", "数字123中文", "😀表情",
];
const FRAGMENTS: &[&str] = &[
    "链", "接", "，", "。", "（", "）", "「", "」", "😀", "é", "$", "$$", "\\", "[", "]", "[[", "]]", "(", ")", "!", "*",
    "**", "_", "~~", "==", "`", "```", "|", "<", ">", "#", "## ", "- ", "1. ", "> ", "- [ ] ", "---", "\n", "\n\n", " ",
    "  ", "\t", "a", "x", "12", "https://a.b/c", "![", "](", ":", "%%", "^", "{", "}", "x^2", "[[笔记#标题|别名]]",
    "| a | b |\n|---|---|\n", "    ", "—", "…", "[^1]", "[^1]: ", "<b>", "</b>", "<br>", "#tag", "\n===", "\n---",
    "答", "多对多", "始终", "节点", "了解", "中文", "Ab", "www.x.cn", "\u{200b}",
];
const PINYIN: &[&str] = &["g", "ge", "d", "d d", "d d d", "shi", "shi zhong", "l", "l jie", "l jie dian", "zong", "zong d", "j", "jie"];
const COMMIT: &[&str] = &["个", "多对多", "始终", "了解", "节点", "总", "", "ge", "，", "。"];

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize
    }
}

#[test]
fn composition_stays_marked() {
    use std::sync::{Arc, Mutex};
    let last = Arc::new(Mutex::new(String::new()));
    let sink = last.clone();
    std::panic::set_hook(Box::new(move |info| {
        *sink.lock().unwrap() = format!(
            "{}: {}",
            info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default(),
            info.payload_as_str().unwrap_or("")
        );
    }));
    let rounds: usize = std::env::var("IME_FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(4000);
    let mut rng = Lcg(std::env::var("IME_FUZZ_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(0x1e5));
    let mut failures: Vec<String> = Vec::new();
    for round in 0..rounds {
        let mut e = Engine::new(false, 14.0);
        e.editable = true;
        e.set_cjk_spacing(round % 4 != 3);
        let random: String;
        let doc = if round % 2 == 0 {
            DOCS[rng.next() % DOCS.len()]
        } else {
            let n = 1 + rng.next() % 30;
            random = (0..n).map(|_| FRAGMENTS[rng.next() % FRAGMENTS.len()]).collect();
            &random
        };
        e.set_text(doc.into());
        e.layout(200.0 + (rng.next() % 300) as f32);
        e.paint(0.0, 1e6);
        if round % 4 == 0 {
            e.command(cmd::DOC_END);
        } else {
            let n = e.source().encode_utf16().count();
            e.set_selected_range_u16(rng.next() % (n + 1), 0);
        }
        let mut trace = vec![format!("doc {doc:?} sel {:?}", e.selected_range_u16())];
        for _ in 0..6 {
            let word = PINYIN[rng.next() % PINYIN.len()];
            // The input method sends the pinyin a letter at a time (or a deletion, or a move inside).
            let mut steps: Vec<(String, usize)> = (1..=word.len()).map(|i| (word[..i].to_string(), i)).collect();
            if rng.next() % 3 == 0 {
                let n = word.len();
                steps.push((word.to_string(), n.saturating_sub(1)));
                steps.push((word.to_string(), n));
            }
            let mut bad = None;
            for (s, c) in &steps {
                trace.push(format!("mark {s:?} {c}"));
                let r = catch_unwind(AssertUnwindSafe(|| {
                    e.set_marked_text(s, (*c, 0), None);
                    e.layout(300.0);
                    e.paint(0.0, 1e6);
                }));
                if r.is_err() {
                    bad = Some(format!("panic: {}", last.lock().unwrap()));
                } else if e.marked_range_u16().is_none() {
                    bad = Some("marked lost".into());
                }
                if bad.is_some() {
                    break;
                }
            }
            if bad.is_none() {
                let c = COMMIT[rng.next() % COMMIT.len()];
                trace.push(format!("commit {c:?}"));
                let r = catch_unwind(AssertUnwindSafe(|| {
                    if c.is_empty() { e.unmark_text() } else { e.insert_text(c, None) }
                    e.layout(300.0);
                    e.paint(0.0, 1e6);
                }));
                if r.is_err() {
                    bad = Some(format!("panic: {}", last.lock().unwrap()));
                }
            }
            if let Some(b) = bad {
                failures.push(format!("{b}\n    {}\n    now {:?}", trace.join(" | "), e.source()));
                break;
            }
        }
    }
    let _ = std::panic::take_hook();
    for f in failures.iter().take(8) {
        println!("{f}");
    }
    assert!(failures.is_empty(), "{} rounds failed", failures.len());
}
