//! Fonts handed to the platform shell, and glyph lookup for RaTeX's KaTeX fonts.
//!
//! Every glyph run in the draw commands names a font by a small id. The shell asks once per id
//! for the font bytes (+ face index + variation settings) and builds its native font object
//! (`CTFont` on Apple), so shaping (here) and rasterising (there) use the very same face.

use std::collections::HashMap;
use std::sync::Arc;

use parley::FontContext;
use parley::fontique::Blob;
use skrifa::{FontRef, MetadataProvider};

/// A font context for a new engine. The system font scan (30–50 ms on macOS) happens once per
/// process: every engine gets a clone of the same collection (its system font table is shared)
/// and of one shared source cache (font files are read once).
pub fn shared_font_context() -> FontContext {
    use parley::fontique::{Collection, CollectionOptions, SourceCache, SourceCacheOptions};
    use std::sync::{Mutex, OnceLock};
    static BASE: OnceLock<Mutex<(Collection, SourceCache)>> = OnceLock::new();
    let base = BASE.get_or_init(|| {
        Mutex::new((Collection::new(CollectionOptions { shared: true, system_fonts: true }), SourceCache::new(SourceCacheOptions { shared: true })))
    });
    let guard = base.lock().unwrap_or_else(|e| e.into_inner());
    FontContext { collection: guard.0.clone(), source_cache: guard.1.clone() }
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

fn glyph_in(data: &[u8], index: u32, ch: u32) -> Option<u16> {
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

const FALLBACK_FAMILIES: &[&str] = &[
    "PingFang SC",
    "Hiragino Sans GB",
    "Noto Sans CJK SC",
    "Source Han Sans SC",
    "Microsoft YaHei",
    "Helvetica Neue",
    "Arial Unicode MS",
];

impl MathFonts {
    pub fn glyph(&mut self, reg: &mut FontRegistry, fcx: &mut FontContext, font: &str, ch: u32) -> Option<(u32, u16)> {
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
            let fallback = self.fallback.get_or_insert_with(|| load_fallback(fcx));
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

fn load_fallback(fcx: &mut FontContext) -> Vec<(Blob<u8>, u32)> {
    let mut out = Vec::new();
    for name in FALLBACK_FAMILIES {
        let Some(family) = fcx.collection.family_by_name(name) else { continue };
        let Some(font) = family.default_font() else { continue };
        if let Some(blob) = font.load(Some(&mut fcx.source_cache)) {
            out.push((blob, font.index()));
        }
    }
    out
}
