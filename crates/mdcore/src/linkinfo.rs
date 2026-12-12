//! Ordinary links (`[text](address)`, `<address>`) described by the host. Like `[[…]]` (wiki.rs)
//! the engine hands every address it meets to the host, which says whether the target exists
//! (missing ones are drawn grey), a hover text, and whether to draw an icon of its own in front
//! of the link's text (an exercise link: done right, done wrong, not done yet). The engine only
//! leaves a square for the icon (`Item::Icon`, `MD_CMD_ICON` with the address's id); the host
//! draws it, so each platform uses its own symbols.
//!
//! ```text
//! layout ──▶ next_request() → (id, "unireader://open?…") ──▶ host ──▶ set(id, exists, icon, tooltip) ──▶ layout
//! ```
//! Unanswered addresses are drawn as ordinary links. `reset` asks again for everything (the
//! host's state changed: an exercise was done).

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LinkInfoState {
    Pending,
    Resolved { exists: bool, icon: bool, tooltip: Option<String> },
}

struct Entry {
    target: String,
    state: LinkInfoState,
    requested: bool,
}

#[derive(Default)]
pub struct LinkInfoStore {
    entries: Vec<Entry>,
    ids: HashMap<String, u32>,
    /// Off until the host says it answers (`md_set_link_info`): nothing is asked, no icon is drawn.
    pub on: bool,
}

impl LinkInfoStore {
    pub fn id(&mut self, target: &str) -> u32 {
        if let Some(&id) = self.ids.get(target) {
            return id;
        }
        let id = self.entries.len() as u32;
        self.entries.push(Entry { target: target.to_string(), state: LinkInfoState::Pending, requested: false });
        self.ids.insert(target.to_string(), id);
        id
    }

    pub fn state(&self, id: u32) -> Option<&LinkInfoState> {
        self.entries.get(id as usize).map(|e| &e.state)
    }

    pub fn by_target(&self, target: &str) -> Option<&LinkInfoState> {
        self.ids.get(target).and_then(|&id| self.state(id))
    }

    /// The address with id `id`.
    pub fn target(&self, id: u32) -> Option<&str> {
        self.entries.get(id as usize).map(|e| e.target.as_str())
    }

    pub fn next_request(&mut self) -> Option<(u32, &str)> {
        let i = self.entries.iter().position(|e| !e.requested && e.state == LinkInfoState::Pending)?;
        self.entries[i].requested = true;
        Some((i as u32, self.entries[i].target.as_str()))
    }

    /// The host's answer. An empty `tooltip` means none.
    pub fn set(&mut self, id: u32, exists: bool, icon: bool, tooltip: &str) {
        if let Some(e) = self.entries.get_mut(id as usize) {
            e.state = LinkInfoState::Resolved { exists, icon, tooltip: (!tooltip.is_empty()).then(|| tooltip.to_string()) };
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_once_and_keeps_the_answer() {
        let mut s = LinkInfoStore::default();
        let a = s.id("unireader://open?ex=1");
        assert_eq!(s.id("unireader://open?ex=1"), a);
        assert_eq!(s.next_request(), Some((a, "unireader://open?ex=1")));
        assert_eq!(s.next_request(), None);
        let before = s.signature(&[a]);
        s.set(a, true, true, "做对了");
        assert_ne!(s.signature(&[a]), before);
        assert_eq!(s.by_target("unireader://open?ex=1"), Some(&LinkInfoState::Resolved { exists: true, icon: true, tooltip: Some("做对了".into()) }));
        s.reset();
        assert_eq!(s.by_target("unireader://open?ex=1"), None);
    }
}
