//! Timing without the UI: `mdbench <file.md> [width] [repeat]`.
//!
//! Reports font discovery, parse, cold layout, warm layout (same width), width change
//! (re-break only), painting the whole document, and which fonts the shaper picked.

use std::time::Instant;

use mdcore::Engine;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(path) = args.first() else {
        eprintln!("usage: mdbench <file.md> [width=720] [repeat=1]");
        std::process::exit(2);
    };
    let width: f32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(720.0);
    let repeat: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let one = std::fs::read_to_string(path).expect("read markdown file");
    let text = mdcore::sample::repeat_varied(&one, repeat);

    let mut e = Engine::new(false, 15.0);
    println!("font discovery        {:8.2} ms", e.stats.init_ms);

    e.set_text(text.clone());
    println!("parse                 {:8.2} ms   ({} chars, {} blocks)", e.stats.parse_ms, e.stats.chars, e.stats.blocks);

    let h = e.layout(width);
    report("layout (cold)", &e);
    println!("                                   document height {h:.0} pt");
    e.layout(width);
    report("layout (same width)", &e);
    e.layout(width - 37.0);
    report("layout (width - 37)", &e);
    e.layout(width);
    report("layout (width again)", &e);

    // A one-character edit in the middle: only the touched block is laid out again.
    let mid = text.len() / 2;
    let at = (mid..text.len()).find(|&i| text.is_char_boundary(i)).unwrap_or(mid);
    let mut edited = text.clone();
    edited.insert(at, 'x');
    let t0 = Instant::now();
    e.set_text(edited);
    e.layout(width);
    println!(
        "edit 1 char + relayout{:8.2} ms   (parse {:.2} + layout {:.2}; blocks reused {}/{})",
        t0.elapsed().as_secs_f64() * 1000.0,
        e.stats.parse_ms,
        e.stats.layout_ms,
        e.stats.blocks_reused,
        e.stats.blocks
    );

    // Typing in editing mode: each keystroke = edit + parse + layout (caret block revealed).
    e.editable = true;
    e.set_text(text.clone());
    e.layout(width);
    let mid = e.source().len() / 2;
    let mid = (mid..e.source().len()).find(|&i| e.source().is_char_boundary(i)).unwrap_or(0);
    e.set_selection(mid, mid);
    let t0 = Instant::now();
    let n = 40;
    for k in 0..n {
        e.insert_text(if k % 2 == 0 { "字" } else { "a" }, None);
    }
    let per = t0.elapsed().as_secs_f64() * 1000.0 / n as f64;
    println!(
        "typing (editing mode)  {per:8.2} ms / keystroke   (last: parse {:.2} + layout {:.2}; blocks reused {}/{})",
        e.stats.parse_ms, e.stats.layout_ms, e.stats.blocks_reused, e.stats.blocks
    );
    let t0 = Instant::now();
    for _ in 0..n {
        e.command(mdcore::edit::cmd::LEFT);
    }
    println!("caret move (relayout)  {:8.2} ms / move", t0.elapsed().as_secs_f64() * 1000.0 / n as f64);

    // MDBENCH_SPIN=typing|caret: keep doing it for 6 s (to attach a sampling profiler).
    if let Ok(what) = std::env::var("MDBENCH_SPIN") {
        let t0 = Instant::now();
        let mut k = 0usize;
        while t0.elapsed().as_secs() < 6 {
            match what.as_str() {
                "typing" => e.insert_text(if k % 2 == 0 { "字" } else { "a" }, None),
                _ => e.command(if k % 2 == 0 { mdcore::edit::cmd::LEFT } else { mdcore::edit::cmd::RIGHT }),
            }
            k += 1;
        }
        println!("spun {what}: {k} times, {:.3} ms each", 6000.0 / k as f64);
    }

    e.paint(0.0, f32::MAX);
    println!(
        "paint whole document  {:8.2} ms   ({} commands, {} glyphs)",
        e.stats.paint_ms, e.stats.cmds, e.stats.glyphs
    );
    e.paint(0.0, 900.0);
    println!("paint first screen    {:8.2} ms   ({} commands, {} glyphs)", e.stats.paint_ms, e.stats.cmds, e.stats.glyphs);

    println!("\nfonts used (variation values passed to the platform):");
    for (i, f) in e.fonts.entries().iter().enumerate() {
        let vars: Vec<String> = f
            .var_tags
            .iter()
            .zip(&f.var_values)
            .map(|(t, v)| format!("{}={v}", String::from_utf8_lossy(&t.to_be_bytes())))
            .collect();
        println!("  #{i:<2} {:<36} face {} {}", f.name, f.index, vars.join(" "));
    }
}

fn report(label: &str, e: &Engine) {
    let s = &e.stats;
    println!(
        "{label:<22}{:8.2} ms   (paragraphs shaped {}, re-broken {}; formulas typeset {}; blocks reused {}/{})",
        s.layout_ms, s.paras_shaped, s.paras_rebroken, s.maths_typeset, s.blocks_reused, s.blocks
    );
}
