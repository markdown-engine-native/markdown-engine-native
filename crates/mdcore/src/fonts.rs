//! Fonts handed to the platform shell, and glyph lookup for RaTeX's KaTeX fonts.
//!
//! Every glyph run in the draw commands names a font by a small id. The shell asks once per id
//! for the font bytes (+ face index + variation settings) and builds its native font object
//! (`CTFont` on Apple), so shaping (here) and rasterising (there) use the very same face.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use parley::FontContext;
use parley::fontique::{Blob, Collection, CollectionOptions, SourceCache, SourceCacheOptions};

use crate::paint::PathOp;
use skrifa::{FontRef, MetadataProvider};

/// A font context for a new engine. The system font scan (30–50 ms on macOS) happens once per
/// process: every engine gets a clone of the same collection (its system font table is shared)
/// and of one shared source cache (font files are read once).
pub fn shared_font_context() -> FontContext {
    let guard = base().lock().unwrap_or_else(|e| e.into_inner());
    FontContext { collection: guard.0.clone(), source_cache: guard.1.clone() }
}

fn base() -> &'static Mutex<(Collection, SourceCache)> {
    static BASE: OnceLock<Mutex<(Collection, SourceCache)>> = OnceLock::new();
    BASE.get_or_init(|| {
        // No system fonts in the browser: there the shell registers every font (`register`).
        let system_fonts = !cfg!(target_arch = "wasm32");
        Mutex::new((Collection::new(CollectionOptions { shared: true, system_fonts }), SourceCache::new(SourceCacheOptions { shared: true })))
    })
}

static GENERATION: AtomicU64 = AtomicU64::new(0);

/// Goes up every time the host registers fonts; engines lay everything out again when it changed.
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

/// A WOFF2 file unpacked to a plain font file in the browser build (web fonts); anything else as
/// it is. None: a WOFF2 file that cannot be unpacked (or WOFF2 outside the browser build).
fn unpack(data: Vec<u8>) -> Option<Vec<u8>> {
    if !data.starts_with(b"wOF2") {
        return Some(data);
    }
    #[cfg(target_arch = "wasm32")]
    {
        wuff::decompress_woff2(&data).ok()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        None
    }
}

/// Adds a font file (TrueType / OpenType, or a collection; WOFF2 in the browser build) for every engine of the process, on top
/// of the system fonts (in the browser, the only fonts there are). Returns the family names of the
/// faces it holds (no duplicates); empty when the data is not a font. Engines pick the new faces up
/// at their next layout: name the family in a family list (`md_theme_set_family`) to use it.
pub fn register(data: Vec<u8>) -> Vec<String> {
    let Some(data) = unpack(data) else { return Vec::new() };
    let blob = Blob::<u8>::new(Arc::new(data));
    let mut guard = base().lock().unwrap_or_else(|e| e.into_inner());
    let added = guard.0.register_fonts(blob, None);
    let mut names: Vec<String> = Vec::new();
    for (family, _) in &added {
        if let Some(name) = guard.0.family_name(*family) {
            if !names.iter().any(|n| n == name) {
                names.push(name.to_string());
            }
        }
    }
    if !added.is_empty() {
        GENERATION.fetch_add(1, Ordering::Relaxed);
    }
    names
}

/// The outline of glyph `gid` of a registered face, in ems (1.0 = the font size), y down, at the
/// face's variation settings; appended to `out`. False when the face or the glyph has none (a
/// space, a bitmap-only emoji).
pub fn glyph_outline(entry: &FontEntry, gid: u16, out: &mut Vec<PathOp>) -> bool {
    use skrifa::GlyphId;
    use skrifa::instance::{LocationRef, Size};
    use skrifa::outline::{DrawSettings, OutlinePen};
    let Ok(font) = FontRef::from_index(entry.data.data(), entry.index) else { return false };
    let Some(glyph) = font.outline_glyphs().get(GlyphId::new(gid as u32)) else { return false };
    let coords: Vec<(skrifa::Tag, f32)> =
        entry.var_tags.iter().zip(&entry.var_values).map(|(t, v)| (skrifa::Tag::from_be_bytes(t.to_be_bytes()), *v)).collect();
    let location = font.axes().location(coords.iter().copied());
    let upem = font.metrics(Size::unscaled(), LocationRef::from(&location)).units_per_em as f32;
    if upem <= 0.0 {
        return false;
    }
    struct Pen<'a> {
        out: &'a mut Vec<PathOp>,
        k: f32,
    }
    impl OutlinePen for Pen<'_> {
        fn move_to(&mut self, x: f32, y: f32) {
            self.out.push(PathOp::Move(x * self.k, -y * self.k));
        }
        fn line_to(&mut self, x: f32, y: f32) {
            self.out.push(PathOp::Line(x * self.k, -y * self.k));
        }
        fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
            self.out.push(PathOp::Quad(cx * self.k, -cy * self.k, x * self.k, -y * self.k));
        }
        fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
            let k = self.k;
            self.out.push(PathOp::Cubic(cx0 * k, -cy0 * k, cx1 * k, -cy1 * k, x * k, -y * k));
        }
        fn close(&mut self) {
            self.out.push(PathOp::Close);
        }
    }
    let start = out.len();
    let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::from(&location));
    let mut pen = Pen { out, k: 1.0 / upem };
    glyph.draw(settings, &mut pen).is_ok() && pen.out.len() > start
}

pub struct FontEntry {
    pub data: Blob<u8>,
    pub index: u32,
    pub var_tags: Vec<u32>,
    pub var_values: Vec<f32>,
    pub name: String,
}

#[derive(Default)]
pub struct FontRegistry {
    entries: Vec<FontEntry>,
    index: HashMap<(u64, u32, Vec<(u32, u32)>), u32>,
    axes: HashMap<(u64, u32), Vec<(u32, f32)>>,
}

pub const OPSZ: u32 = u32::from_be_bytes(*b"opsz");

impl FontRegistry {
    /// The face's variation axes as (tag, default value); empty for a static font.
    pub fn axes(&mut self, data: &Blob<u8>, index: u32) -> &[(u32, f32)] {
        self.axes.entry((data.id(), index)).or_insert_with(|| {
            FontRef::from_index(data.data(), index)
                .map(|f| {
                    f.axes()
                        .iter()
                        .map(|a| (u32::from_be_bytes(a.tag().to_be_bytes()), a.default_value()))
                        .collect()
                })
                .unwrap_or_default()
        })
    }

    /// Full variation settings for drawing: every axis of the face gets an explicit value (the
    /// shaper's setting if it made one, otherwise the axis default), so the platform cannot pick
    /// a different instance than the one the glyphs were shaped with. `opsz` follows `size`.
    pub fn instance(&mut self, data: &Blob<u8>, index: u32, set: &[(u32, f32)], size: f32) -> Vec<(u32, f32)> {
        self.axes(data, index)
            .iter()
            .map(|&(tag, default)| {
                let v = if tag == OPSZ { size } else { set.iter().find(|s| s.0 == tag).map_or(default, |s| s.1) };
                (tag, v)
            })
            .collect()
    }

    pub fn intern(&mut self, data: &Blob<u8>, index: u32, vars: &[(u32, f32)]) -> u32 {
        let key = (data.id(), index, vars.iter().map(|(t, v)| (*t, v.to_bits())).collect::<Vec<_>>());
        if let Some(&id) = self.index.get(&key) {
            return id;
        }
        let id = self.entries.len() as u32;
        self.entries.push(FontEntry {
            data: data.clone(),
            index,
            var_tags: vars.iter().map(|v| v.0).collect(),
            var_values: vars.iter().map(|v| v.1).collect(),
            name: postscript_name(data.data(), index).unwrap_or_else(|| "?".into()),
        });
        self.index.insert(key, id);
        id
    }

    pub fn get(&self, id: u32) -> Option<&FontEntry> {
        self.entries.get(id as usize)
    }

    pub fn entries(&self) -> &[FontEntry] {
        &self.entries
    }
}

fn postscript_name(data: &[u8], index: u32) -> Option<String> {
    let font = FontRef::from_index(data, index).ok()?;
    let name = font.localized_strings(skrifa::string::StringId::POSTSCRIPT_NAME).english_or_first()?;
    Some(name.to_string())
}

pub(crate) fn glyph_in(data: &[u8], index: u32, ch: u32) -> Option<u16> {
    let font = FontRef::from_index(data, index).ok()?;
    let gid = font.charmap().map(ch)?;
    u16::try_from(gid.to_u32()).ok().filter(|&g| g != 0)
}

/// Resolves RaTeX glyphs (`font` like "Main-Regular", a Unicode code point) to (font id, glyph id).
#[derive(Default)]
pub struct MathFonts {
    slots: HashMap<String, usize>,
    katex: Vec<Option<Blob<u8>>>,
    cache: HashMap<(usize, u32), Option<(u32, u16)>>,
    fallback: Option<Vec<(Blob<u8>, u32)>>,
}

/// Family names in a CSS-style list (`"Noto Sans SC", Inter, sans-serif` → the two names).
fn family_names(list: &str) -> impl Iterator<Item = &str> {
    list.split(',').map(|n| n.trim().trim_matches(['"', '\'']).trim()).filter(|n| !n.is_empty())
}

const FALLBACK_FAMILIES: &[&str] = &[
    "PingFang SC",
    "Hiragino Sans GB",
    "Noto Sans CJK SC",
    "Source Han Sans SC",
    "Noto Sans SC",
    "Microsoft YaHei",
    "Helvetica Neue",
    "Arial Unicode MS",
];

/// Symbol fonts tried after every text family list (built-in or the host's): arrows like ⟹ ⟸ ⟺,
/// math and technical signs that the text fonts lack (SF, SF Mono, Menlo, PingFang have no ⟹).
/// Families a platform does not have are skipped. Apple: Apple Symbols, STIX Two Math; Windows:
/// Segoe UI Symbol, Cambria Math; Android / Linux: Noto Sans Math / Symbols, DejaVu Sans.
pub const SYMBOL_FAMILIES: &str =
    "\"Apple Symbols\", \"STIX Two Math\", \"Segoe UI Symbol\", \"Cambria Math\", \"Noto Sans Math\", \"Noto Sans Symbols\", \"Noto Sans Symbols 2\", \"DejaVu Sans\"";

/// A family list with the symbol fonts appended (`SYMBOL_FAMILIES`).
pub fn with_symbols(list: &str) -> String {
    format!("{list}, {SYMBOL_FAMILIES}")
}

impl MathFonts {
    /// `body_family`: the text's family list, tried first for characters KaTeX's fonts lack (Chinese).
    pub fn glyph(&mut self, reg: &mut FontRegistry, fcx: &mut FontContext, font: &str, ch: u32, body_family: &str) -> Option<(u32, u16)> {
        let slot = match self.slots.get(font) {
            Some(&s) => s,
            None => {
                let s = self.katex.len();
                self.slots.insert(font.to_string(), s);
                let blob = if font.starts_with("CJK") {
                    None
                } else {
                    ratex_katex_fonts::ttf_bytes(&format!("KaTeX_{font}.ttf")).map(|bytes| match bytes {
                        std::borrow::Cow::Borrowed(b) => Blob::<u8>::new(Arc::new(b)),
                        std::borrow::Cow::Owned(v) => Blob::<u8>::new(Arc::new(v)),
                    })
                };
                self.katex.push(blob);
                s
            }
        };
        if let Some(hit) = self.cache.get(&(slot, ch)) {
            return *hit;
        }
        let mut found = None;
        if let Some(blob) = &self.katex[slot] {
            if let Some(gid) = glyph_in(blob.data(), 0, ch) {
                found = Some((reg.intern(blob, 0, &[]), gid));
            }
        }
        if found.is_none() {
            let fallback = self.fallback.get_or_insert_with(|| load_fallback(fcx, body_family));
            for (blob, index) in fallback.iter() {
                if let Some(gid) = glyph_in(blob.data(), *index, ch) {
                    found = Some((reg.intern(blob, *index, &[]), gid));
                    break;
                }
            }
        }
        self.cache.insert((slot, ch), found);
        found
    }
}

fn load_fallback(fcx: &mut FontContext, body_family: &str) -> Vec<(Blob<u8>, u32)> {
    let mut out = Vec::new();
    let generic = ["system-ui", "sans-serif", "serif", "monospace", "ui-sans-serif", "ui-monospace"];
    let body = family_names(body_family).filter(|n| !generic.contains(n));
    for name in body.chain(FALLBACK_FAMILIES.iter().copied()).chain(family_names(SYMBOL_FAMILIES)) {
        let Some(family) = fcx.collection.family_by_name(name) else { continue };
        let Some(font) = family.default_font() else { continue };
        if let Some(blob) = font.load(Some(&mut fcx.source_cache)) {
            out.push((blob, font.index()));
        }
    }
    out
}
