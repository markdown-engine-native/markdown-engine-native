//! `[[…]]` links resolved by the host. The engine does not know the host's notes, books or
//! pages: it hands every target it meets to the host, which says whether it exists (missing
//! targets are drawn grey, as broken links), what to show instead of the target when no alias is
//! written (`[[书名#page=152]]` → `p.152`), and a hover text.
//!
//! ```text
//! layout ──▶ next_request() → (id, "书名#page=152") ──▶ host ──▶ set(id, exists, display, tooltip) ──▶ layout
//! ```
//! Unanswered targets are drawn as ordinary links. `reset` asks again for everything (notes were
//! created, renamed or deleted).

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum WikiState {
    Pending,
    Resolved { exists: bool, display: Option<String>, tooltip: Option<String> },
}

pub struct WikiEntry {
    pub target: String,
    pub state: WikiState,
    requested: bool,
}

#[derive(Default)]
pub struct WikiStore {
    entries: Vec<WikiEntry>,
    ids: HashMap<String, u32>,
}

impl WikiStore {
    pub fn id(&mut self, target: &str) -> u32 {
        if let Some(&id) = self.ids.get(target) {
            return id;
        }
        let id = self.entries.len() as u32;
        self.entries.push(WikiEntry { target: target.to_string(), state: WikiState::Pending, requested: false });
        self.ids.insert(target.to_string(), id);
        id
    }

    pub fn state(&self, id: u32) -> Option<&WikiState> {
        self.entries.get(id as usize).map(|e| &e.state)
    }

    pub fn by_target(&self, target: &str) -> Option<&WikiState> {
        self.ids.get(target).and_then(|&id| self.state(id))
    }

    pub fn next_request(&mut self) -> Option<(u32, &str)> {
        let i = self.entries.iter().position(|e| !e.requested && e.state == WikiState::Pending)?;
        self.entries[i].requested = true;
        Some((i as u32, self.entries[i].target.as_str()))
    }

    /// The host's answer. Empty `display` / `tooltip` mean none.
    pub fn set(&mut self, id: u32, exists: bool, display: &str, tooltip: &str) {
        if let Some(e) = self.entries.get_mut(id as usize) {
            let opt = |s: &str| (!s.is_empty()).then(|| s.to_string());
            e.state = WikiState::Resolved { exists, display: opt(display), tooltip: opt(tooltip) };
            e.requested = true;
        }
    }

    pub fn reset(&mut self) {
        self.entries.clear();
        self.ids.clear();
    }

    pub fn signature(&self, ids: &[u32]) -> u64 {
        let mut h = std::hash::DefaultHasher::new();
        for &id in ids {
            (id, self.state(id)).hash(&mut h);
        }
        h.finish()
    }
}

/// The target of a wiki link's source (`[[name#heading|alias]]` → `name#heading`; `![[…]]` too).
pub fn wiki_target(source: &str) -> &str {
    let inner = source.trim_start_matches('!').trim_start_matches("[[").trim_end_matches("]]");
    inner.split('|').next().unwrap_or(inner).trim()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_and_answers() {
        assert_eq!(wiki_target("[[Note#Part|alias]]"), "Note#Part");
        assert_eq!(wiki_target("![[a.pdf]]"), "a.pdf");
        let mut s = WikiStore::default();
        let a = s.id("书名#page=152");
        assert_eq!(s.next_request(), Some((a, "书名#page=152")));
        assert_eq!(s.next_request(), None);
        let before = s.signature(&[a]);
        s.set(a, true, "p.152", "书名 · 第 152 页");
        assert_ne!(s.signature(&[a]), before);
        assert_eq!(
            s.by_target("书名#page=152"),
            Some(&WikiState::Resolved { exists: true, display: Some("p.152".into()), tooltip: Some("书名 · 第 152 页".into()) })
        );
    }
}
