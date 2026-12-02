//! Every function the C interface exports is declared in include/mdcore.h (hosts only see the header).

#[test]
fn every_exported_function_is_in_the_header() {
    let ffi = include_str!("../src/ffi.rs");
    let header = include_str!("../include/mdcore.h");
    let mut missing = Vec::new();
    for line in ffi.lines() {
        let Some(rest) = line.trim_start().strip_prefix("pub unsafe extern \"C\" fn ") else { continue };
        let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        if !header.contains(&format!("{name}(")) {
            missing.push(name);
        }
    }
    assert!(missing.is_empty(), "not declared in include/mdcore.h: {missing:?}");
}
