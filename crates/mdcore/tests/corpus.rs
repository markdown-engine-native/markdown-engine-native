//! Replays real documents through the engine: whole texts, streamed prefixes (a reply arriving
//! piece by piece) and a few edits, collecting every panic instead of stopping at the first.
//!
//! By default the corpus is this repository's own Markdown (docs, samples, README). A host can
//! replay its documents too: MD_CORPUS names a file of texts separated by U+001E.
//!
//!     cargo test --release -p markdown-engine-native --test corpus -- --nocapture
//!     MD_CORPUS=path/to/texts cargo test --release -p markdown-engine-native --test corpus -- --nocapture

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};

use mdcore::Engine;
use mdcore::edit::cmd;

fn floor_char(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn corpus() -> Vec<String> {
    if let Ok(path) = std::env::var("MD_CORPUS") {
        let all = std::fs::read_to_string(&path).expect("MD_CORPUS file");
        return all.split('\u{1e}').filter(|t| !t.is_empty()).map(str::to_string).collect();
    }
    // MD_ROOT: the repository copied elsewhere (on an Android device, scripts/test-android.sh).
    let root = std::path::PathBuf::from(std::env::var("MD_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../..").to_string()));
    let mut files = vec![root.join("README.md"), root.join("DEV.md")];
    for dir in ["samples", "docs", "tests/editing"] {
        if let Ok(rd) = std::fs::read_dir(root.join(dir)) {
            let mut v: Vec<_> = rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x == "md" || x == "cases")).collect();
            v.sort();
            files.extend(v);
        }
    }
    let mut texts = Vec::new();
    for f in files {
        let Ok(t) = std::fs::read_to_string(&f) else { continue };
        // Whole files, and each section (short texts like chat replies).
        for part in t.split("\n## ") {
            texts.push(part.to_string());
        }
        texts.push(t);
    }
    texts
}

#[test]
fn corpus_never_panics() {
    let texts = corpus();
    let last = Arc::new(Mutex::new(String::new()));
    let sink = last.clone();
    std::panic::set_hook(Box::new(move |info| {
        *sink.lock().unwrap() = format!("{}: {}", info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default(), info.payload_as_str().unwrap_or(""));
    }));
    let mut failures: Vec<(usize, &str, String)> = Vec::new();
    let t0 = std::time::Instant::now();
    let mut prefixes = 0;
    for (k, text) in texts.iter().enumerate() {
        // 1. The whole text in a new engine, at two widths (opening a history).
        let ok = catch_unwind(AssertUnwindSafe(|| {
            let mut e = Engine::new(false, 14.0);
            // Every other text with the CJK–Latin gap.
            e.set_cjk_spacing(k % 2 == 0);
            e.set_text(text.clone());
            e.layout(560.0);
            e.paint(0.0, 1e7);
            e.layout(240.0);
            e.paint(0.0, 1e7);
        }));
        if ok.is_err() {
            failures.push((k, "whole text", last.lock().unwrap().clone()));
        }
        // 2. Streamed: growing prefixes into one engine (a reply arriving).
        let step = (text.chars().count() / 150).max(2);
        let ok = catch_unwind(AssertUnwindSafe(|| {
            let mut e = Engine::new(false, 14.0);
            let ends: Vec<usize> = text.char_indices().map(|(i, _)| i).chain([text.len()]).collect();
            let mut n = 0;
            while n < ends.len() {
                e.set_text(text[..ends[n]].to_string());
                e.layout(480.0);
                n += step;
                prefixes += 1;
            }
            e.paint(0.0, 1e7);
        }));
        if ok.is_err() {
            failures.push((k, "streamed prefixes", last.lock().unwrap().clone()));
        }
        // 3. Editing: typing, deleting and moving at a few places, then undoing everything.
        let ok = catch_unwind(AssertUnwindSafe(|| {
            let mut e = Engine::new(false, 14.0);
            e.editable = true;
            e.set_cjk_spacing(k % 2 == 1);
            e.set_text(text.clone());
            e.layout(500.0);
            e.fold_all(true);
            e.layout(500.0);
            for j in 0..6 {
                let src = e.source().to_string();
                let p = floor_char(&src, (src.len() * (j * 2 + 1)) / 12);
                e.set_selection(p, p);
                e.insert_text(["x", "，", "\n", "*", "$", "链"][j], None);
                e.command(cmd::NEWLINE);
                e.command(cmd::DELETE_BACK);
                e.command(cmd::DOWN | cmd::EXTEND);
                e.command(cmd::TAB);
                e.command(cmd::SELECT_ALL);
                e.command(cmd::RIGHT);
                e.fold_at_caret(j % 2 == 1);
            }
            while e.undo() {}
            e.paint(0.0, 1e7);
        }));
        if ok.is_err() {
            failures.push((k, "editing", last.lock().unwrap().clone()));
        }
    }
    let _ = std::panic::take_hook();
    println!("{} texts, {prefixes} streamed prefixes, {:.1} s, {} failures", texts.len(), t0.elapsed().as_secs_f64(), failures.len());
    for f in failures.iter().take(10) {
        println!("  text {} ({}): {}", f.0, f.1, f.2);
    }
    assert!(failures.is_empty());
}
