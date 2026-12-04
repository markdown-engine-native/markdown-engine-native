//! Images. The engine does not read files or decode pictures: the host does (it knows where the
//! document lives, may fetch from the network, and has the platform's decoders). Layout asks
//! for every image source it meets; the host answers with the picture's size; paint emits an
//! image command with the source's id and the rectangle, and the host draws its decoded copy.
//!
//! ```text
//! layout ──▶ next_request() → (id, "img/cat.png") ──▶ host loads ──▶ set_size(id, w, h) ──▶ layout
//! paint  ──▶ CMD_IMAGE { font: id, x, y, w, h } ──▶ host draws its picture for `id`
//! ```

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ImageState {
    /// Not answered yet: drawn as a small placeholder with the alternative text.
    Pending,
    /// Natural size in pixels (drawn 1 px = 1 pt, as browsers and Obsidian do).
    Ready(f32, f32),
    /// Missing or undecodable: drawn like the placeholder.
    Failed,
}

impl Hash for ImageState {
    fn hash<H: Hasher>(&self, h: &mut H) {
        match *self {
            ImageState::Pending => 0u8.hash(h),
            ImageState::Ready(w, hh) => (1u8, w.to_bits(), hh.to_bits()).hash(h),
            ImageState::Failed => 2u8.hash(h),
        }
    }
}

pub struct ImageEntry {
    pub url: String,
    pub state: ImageState,
    requested: bool,
}

/// Image sources by id. Ids stay valid until `reset`.
#[derive(Default)]
pub struct ImageStore {
    entries: Vec<ImageEntry>,
    ids: HashMap<String, u32>,
}

impl ImageStore {
    pub fn id(&mut self, url: &str) -> u32 {
        if let Some(&id) = self.ids.get(url) {
            return id;
        }
        let id = self.entries.len() as u32;
        self.entries.push(ImageEntry { url: url.to_string(), state: ImageState::Pending, requested: false });
        self.ids.insert(url.to_string(), id);
        id
    }

    pub fn state(&self, id: u32) -> ImageState {
        self.entries.get(id as usize).map_or(ImageState::Failed, |e| e.state)
    }

    pub fn url(&self, id: u32) -> Option<&str> {
        self.entries.get(id as usize).map(|e| e.url.as_str())
    }

    /// The next source layout has met that the host has not been asked about yet.
    pub fn next_request(&mut self) -> Option<(u32, &str)> {
        let i = self.entries.iter().position(|e| !e.requested && e.state == ImageState::Pending)?;
        self.entries[i].requested = true;
        Some((i as u32, self.entries[i].url.as_str()))
    }

    /// The host's answer: natural size in pixels, or `w <= 0` when it could not be loaded.
    /// Blocks showing the image are laid out again by the next `layout`.
    pub fn set_size(&mut self, id: u32, w: f32, h: f32) {
        if let Some(e) = self.entries.get_mut(id as usize) {
            e.state = if w > 0.0 && h > 0.0 { ImageState::Ready(w, h) } else { ImageState::Failed };
            e.requested = true;
        }
    }

    /// Asks the host again for `url` (its picture changed or has arrived): drawn as a placeholder
    /// until answered, keeping its id. None when no image shows `url`.
    pub fn reload(&mut self, url: &str) -> Option<u32> {
        let id = *self.ids.get(url)?;
        let e = &mut self.entries[id as usize];
        e.state = ImageState::Pending;
        e.requested = false;
        Some(id)
    }

    /// Forgets every source (another document, whose relative paths mean something else).
    pub fn reset(&mut self) {
        self.entries.clear();
        self.ids.clear();
    }

    /// Hash of the states of `ids`: a cached block is stale when this changes.
    pub fn signature(&self, ids: &[u32]) -> u64 {
        let mut h = std::hash::DefaultHasher::new();
        for &id in ids {
            (id, self.state(id)).hash(&mut h);
        }
        h.finish()
    }
}

/// Size on screen: the natural size, or the one written in the source (`|300`, `|300x200`; one
/// number keeps the proportions), shrunk to `max_w` keeping the proportions.
pub fn display_size(natural: (f32, f32), written: (u32, u32), max_w: f32) -> (f32, f32) {
    let (nw, nh) = natural;
    let (mut w, mut h) = match written {
        (0, _) => (nw, nh),
        (w, 0) => (w as f32, w as f32 * nh / nw.max(1.0)),
        (w, h) => (w as f32, h as f32),
    };
    if max_w > 0.0 && w > max_w {
        h *= max_w / w;
        w = max_w;
    }
    (w.max(1.0), h.max(1.0))
}

/// The text a placeholder shows: the alternative text, else the file name, else `fallback`.
pub fn placeholder_label(alt: &str, url: &str, fallback: &str) -> String {
    let alt = alt.trim();
    if !alt.is_empty() {
        return alt.to_string();
    }
    let path = url.split(['?', '#']).next().unwrap_or(url).trim_end_matches('/');
    let name = path.rsplit('/').next().unwrap_or(path).trim();
    if name.is_empty() { fallback.to_string() } else { name.to_string() }
}

impl crate::layout::Engine {
    /// The picture under document point (x, y): its id and rectangle (document points). Only
    /// pictures that are drawn (not placeholders); a table scrolled sideways moves them.
    pub fn image_at(&self, x: f32, y: f32) -> Option<(u32, (f32, f32, f32, f32))> {
        let i = self.placed.partition_point(|p| p.y + p.block.height < y);
        let p = self.placed.get(i)?;
        let (bx, by) = (x - self.content_x, y - p.y);
        p.block.items.iter().rev().find_map(|it| match *it {
            crate::paint::Item::Image { id, x, y, w, h } if bx >= x && bx <= x + w && by >= y && by <= y + h => Some((id, (self.content_x + x, p.y + y, w, h))),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_under_a_point() {
        let mut e = crate::layout::Engine::new(false, 15.0);
        e.set_text("前\n\n![猫](cat.png)\n\n后\n".into());
        e.layout(600.0);
        assert_eq!(e.image_at(e.content_x + 10.0, 60.0), None, "a placeholder is not a picture");
        let (id, _) = e.images.next_request().map(|(i, u)| (i, u.to_string())).unwrap();
        e.images.set_size(id, 200.0, 100.0);
        e.layout(600.0);
        let p = e.placed.iter().find(|p| p.block.items.iter().any(|it| matches!(it, crate::paint::Item::Image { .. }))).unwrap();
        let (px, py) = (e.content_x + 50.0, p.y + 50.0);
        let (got, r) = e.image_at(px, py).expect("the picture");
        assert_eq!(got, id);
        assert!((r.2 - 200.0).abs() < 0.5 && (r.3 - 100.0).abs() < 0.5, "{r:?}");
        assert_eq!(e.image_at(e.content_x + 400.0, py), None, "beside it");
    }

    /// Hosts whose `![[…]]` always name pictures (Perch: `![[name|uuid]]`, `![[name|uuid|300]]`).
    #[test]
    fn wiki_embeds_as_images() {
        let src = "![[image.png|A1]]\n\n![[image.png|B2|120]]\n\n![[Demo image|C3]]\n\n文字\n";
        let mut e = crate::layout::Engine::new(false, 15.0);
        e.editable = true;
        e.set_text(src.into());
        e.layout(600.0);
        assert_eq!(e.images.next_request().map(|(i, u)| (i, u.to_string())), Some((0, "image.png".into())), "off: as before");
        e.set_wiki_images(true);
        e.images.reset();
        e.layout(600.0);
        let mut asked = Vec::new();
        while let Some((id, u)) = e.images.next_request() {
            asked.push((id, u.to_string()));
        }
        assert_eq!(asked.iter().map(|(_, u)| u.as_str()).collect::<Vec<_>>(), ["image.png|A1", "image.png|B2", "Demo image|C3"]);
        for (id, _) in &asked {
            e.images.set_size(*id, 400.0, 200.0);
        }
        e.layout(600.0);
        let drawn: Vec<(u32, f32)> = e
            .placed
            .iter()
            .flat_map(|p| p.block.items.iter())
            .filter_map(|it| match *it {
                crate::paint::Item::Image { id, w, .. } => Some((id, w)),
                _ => None,
            })
            .collect();
        assert_eq!(drawn.len(), 3, "{drawn:?}");
        assert!(drawn.iter().any(|&(id, w)| id == asked[1].0 && (w - 120.0).abs() < 0.5), "the width written: {drawn:?}");
        assert!(drawn.iter().any(|&(id, w)| id == asked[2].0 && (w - 400.0).abs() < 0.5), "no extension: {drawn:?}");

        // One picture arrives late: asked again alone, under the same id.
        assert_eq!(e.images.reload("Demo image|C3"), Some(asked[2].0));
        assert_eq!(e.images.reload("nothing"), None);
        assert_eq!(e.images.next_request().map(|(i, u)| (i, u.to_string())), Some((asked[2].0, "Demo image|C3".into())));
        assert_eq!(e.images.next_request(), None);
        e.images.set_size(asked[2].0, 300.0, 100.0);
        e.layout(600.0);
        let w = e.placed.iter().flat_map(|p| p.block.items.iter()).find_map(|it| match *it {
            crate::paint::Item::Image { id, w, .. } if id == asked[2].0 => Some(w),
            _ => None,
        });
        assert_eq!(w, Some(300.0));

        // Typing in a paragraph (parsed again on its own) keeps reading them as pictures; debug
        // builds check that against a whole parse.
        let at = src.find("文字").unwrap();
        e.set_selection(at, at);
        e.insert_text("新", None);
        let at = src.find("C3").unwrap();
        e.set_selection(at, at);
        e.insert_text("x", None);
        // (The caret on it shows its source; elsewhere it is a picture again.)
        let end = e.text.len();
        e.set_selection(end, end);
        e.layout(600.0);
        assert_eq!(e.images.next_request().map(|(_, u)| u.to_string()), Some("Demo image|xC3".into()));
        e.set_wiki_images(false);
        e.layout(600.0);
        // Off again: as before (`image.png` by its extension; `Demo image` is a link).
        assert_eq!(e.images.next_request().map(|(_, u)| u.to_string()), Some("image.png".into()));
        assert!(e.images.next_request().is_none());
    }

    #[test]
    fn sizes() {
        assert_eq!(display_size((400.0, 200.0), (0, 0), 600.0), (400.0, 200.0));
        assert_eq!(display_size((1200.0, 600.0), (0, 0), 600.0), (600.0, 300.0));
        assert_eq!(display_size((400.0, 200.0), (100, 0), 600.0), (100.0, 50.0));
        assert_eq!(display_size((400.0, 200.0), (100, 80), 600.0), (100.0, 80.0));
        assert_eq!(placeholder_label("", "https://e.com/a/b.png?x=1", ""), "b.png");
    }

    #[test]
    fn requests() {
        let mut s = ImageStore::default();
        let a = s.id("a.png");
        assert_eq!(s.id("a.png"), a);
        let b = s.id("b.png");
        assert_eq!(s.next_request(), Some((a, "a.png")));
        assert_eq!(s.next_request(), Some((b, "b.png")));
        assert_eq!(s.next_request(), None);
        let before = s.signature(&[a]);
        s.set_size(a, 10.0, 5.0);
        assert_ne!(s.signature(&[a]), before);
        assert_eq!(s.state(a), ImageState::Ready(10.0, 5.0));
    }
}
