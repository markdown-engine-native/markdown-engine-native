//! Runs every editing scenario in `tests/editing/*.cases` (repository root) through the engine,
//! checking the result and the invariants after every key (see `mdcore::testkit`).

#[test]
fn editing_scenarios() {
    // MD_ROOT: the repository copied elsewhere (on an Android device, scripts/test-android.sh).
    let root = std::env::var("MD_ROOT").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../..").to_string());
    let dir = std::path::Path::new(&root).join("tests/editing");
    let (pass, fail, report) = mdcore::testkit::run_dir(&dir);
    println!("{report}");
    println!("editing scenarios: {pass} passed, {fail} failed");
    assert_eq!(fail, 0, "{fail} editing scenario(s) failed:\n{}", report.lines().filter(|l| !l.starts_with('✓')).collect::<Vec<_>>().join("\n"));
    assert!(pass > 0, "no scenarios found in {}", dir.display());
}
