//! The clipboard history. This module only keeps it in memory; `store.rs`
//! saves it to disk, encrypted, and loads it back at launch.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use serde::Serialize;

/// Text sent to the menu is cut to this many characters. The full text stays
/// here and is what gets pasted; the cut only bounds the IPC payload.
const VIEW_TEXT_LIMIT: usize = 2_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub bytes: Arc<Vec<u8>>,
    /// Pasteboard type the bytes are in ("public.png" or "public.tiff").
    pub uti: String,
    pub width: u32,
    pub height: u32,
    pub hash: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Text(String),
    Image(Image),
}

/// Fingerprint used to spot the same image copied twice (in memory only).
pub fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

impl Content {
    fn same_as(&self, other: &Content) -> bool {
        match (self, other) {
            (Content::Text(a), Content::Text(b)) => a == b,
            (Content::Image(a), Content::Image(b)) => a.hash == b.hash && a.bytes.len() == b.bytes.len(),
            _ => false,
        }
    }
}

/// The app a copy came from.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub name: String,
    /// Bundle identifier, e.g. "com.google.Chrome"; used to fetch its icon.
    pub id: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: u64,
    pub content: Content,
    /// The app that was in front when it was last copied.
    pub source: Option<Source>,
    /// Unix seconds of the latest copy.
    pub copied_at: u64,
    pub times_copied: u32,
    /// Pinned entries are never pushed out by new copies.
    pub pinned: bool,
}

/// What the menu and full-text panel receive.
#[derive(Clone, Debug, Serialize)]
pub struct EntryView {
    pub id: u64,
    pub kind: &'static str,
    pub text: String,
    /// Full length in characters (text) or bytes (image).
    pub size: usize,
    pub lines: usize,
    pub width: u32,
    pub height: u32,
    pub app: Option<String>,
    pub app_id: Option<String>,
    pub copied_at: u64,
    pub times_copied: u32,
    pub pinned: bool,
}

impl Entry {
    pub fn view(&self) -> EntryView {
        let base = |kind, text: String, size, lines, width, height| EntryView {
            id: self.id,
            kind,
            text,
            size,
            lines,
            width,
            height,
            app: self.source.as_ref().map(|s| s.name.clone()),
            app_id: self.source.as_ref().and_then(|s| s.id.clone()),
            copied_at: self.copied_at,
            times_copied: self.times_copied,
            pinned: self.pinned,
        };
        match &self.content {
            Content::Text(t) => base(
                "text",
                t.chars().take(VIEW_TEXT_LIMIT).collect(),
                t.chars().count(),
                t.lines().count().max(1),
                0,
                0,
            ),
            Content::Image(i) => base(
                "image",
                format!("Image ({}×{})", i.width, i.height),
                i.bytes.len(),
                0,
                i.width,
                i.height,
            ),
        }
    }
}

pub struct History {
    /// Newest first.
    entries: Vec<Entry>,
    next_id: u64,
    /// Cap on unpinned entries.
    max: usize,
    /// Cap on unpinned images, which are far bigger than text.
    max_images: usize,
}

impl History {
    pub fn new(max: usize, max_images: usize) -> Self {
        Self { entries: Vec::new(), next_id: 1, max, max_images }
    }

    /// Records a copy. Copying the same thing again moves it to the top and
    /// counts it instead of adding a duplicate. Returns false for blank text.
    pub fn push(&mut self, content: Content, source: Option<Source>, copied_at: u64) -> bool {
        if let Content::Text(t) = &content {
            if t.trim().is_empty() {
                return false;
            }
        }
        let entry = match self.entries.iter().position(|e| e.content.same_as(&content)) {
            Some(i) => {
                let mut e = self.entries.remove(i);
                e.times_copied += 1;
                e.copied_at = copied_at;
                e.source = source.or(e.source);
                e
            }
            None => {
                self.next_id += 1;
                Entry { id: self.next_id - 1, content, source, copied_at, times_copied: 1, pinned: false }
            }
        };
        self.entries.insert(0, entry);
        self.drop_oldest_unpinned();
        true
    }

    fn drop_oldest_unpinned(&mut self) {
        let (mut all, mut images) = (0, 0);
        let (max, max_images) = (self.max, self.max_images);
        self.entries.retain(|e| {
            if e.pinned {
                return true;
            }
            all += 1;
            if matches!(e.content, Content::Image(_)) {
                images += 1;
                if images > max_images {
                    return false;
                }
            }
            all <= max
        });
    }

    /// Every entry, newest first, for saving.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Replaces the history with entries loaded from disk. New ids continue
    /// after the highest one loaded, so an id never means two things.
    pub fn restore(&mut self, entries: Vec<Entry>) {
        self.next_id = entries.iter().map(|e| e.id).max().unwrap_or(0) + 1;
        self.entries = entries;
        self.drop_oldest_unpinned();
    }

    pub fn views(&self) -> Vec<EntryView> {
        self.entries.iter().map(Entry::view).collect()
    }

    pub fn get(&self, id: u64) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    pub fn image(&self, id: u64) -> Option<Image> {
        match self.get(id).map(|e| &e.content) {
            Some(Content::Image(i)) => Some(i.clone()),
            _ => None,
        }
    }

    /// Moves an entry to the top without counting it as a new copy (used
    /// when Copycat itself pastes it).
    pub fn promote(&mut self, id: u64) {
        if let Some(i) = self.entries.iter().position(|e| e.id == id) {
            let e = self.entries.remove(i);
            self.entries.insert(0, e);
        }
    }

    pub fn toggle_pin(&mut self, id: u64) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
            e.pinned = !e.pinned;
        }
        self.drop_oldest_unpinned();
    }

    pub fn remove(&mut self, id: u64) {
        self.entries.retain(|e| e.id != id);
    }

    /// Clears everything except pinned entries.
    pub fn clear(&mut self) {
        self.entries.retain(|e| e.pinned);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Content {
        Content::Text(s.into())
    }

    fn image(seed: u8) -> Content {
        Content::Image(Image {
            bytes: Arc::new(vec![seed; 4]),
            uti: "public.png".into(),
            width: 2,
            height: 1,
            hash: seed as u64,
        })
    }

    fn texts(h: &History) -> Vec<String> {
        h.views().into_iter().map(|e| e.text).collect()
    }

    #[test]
    fn newest_first_and_capped() {
        let mut h = History::new(2, 2);
        h.push(text("a"), None, 1);
        h.push(text("b"), None, 2);
        h.push(text("c"), None, 3);
        assert_eq!(texts(&h), ["c", "b"]);
    }

    #[test]
    fn recopy_moves_to_top_and_counts() {
        let mut h = History::new(10, 2);
        h.push(text("a"), Some(Source { name: "Mail".into(), id: Some("com.apple.mail".into()) }), 1);
        h.push(text("b"), None, 2);
        h.push(text("a"), None, 3);
        assert_eq!(texts(&h), ["a", "b"]);
        let a = &h.views()[0];
        assert_eq!(a.times_copied, 2);
        assert_eq!(a.copied_at, 3);
        assert_eq!(a.app.as_deref(), Some("Mail"));
        assert_eq!(a.app_id.as_deref(), Some("com.apple.mail"));
    }

    #[test]
    fn pinned_entries_survive_the_cap_and_clear() {
        let mut h = History::new(1, 1);
        h.push(text("keep"), None, 1);
        let id = h.views()[0].id;
        h.toggle_pin(id);
        h.push(text("b"), None, 2);
        h.push(text("c"), None, 3);
        assert_eq!(texts(&h), ["c", "keep"]);
        h.clear();
        assert_eq!(texts(&h), ["keep"]);
    }

    #[test]
    fn images_have_their_own_cap_and_dedupe() {
        let mut h = History::new(10, 2);
        h.push(image(1), None, 1);
        h.push(text("t"), None, 2);
        h.push(image(2), None, 3);
        h.push(image(3), None, 4);
        h.push(image(2), None, 5);
        let kinds: Vec<_> = h.views().into_iter().map(|e| (e.kind, e.times_copied)).collect();
        assert_eq!(kinds, [("image", 2), ("image", 1), ("text", 1)]);
    }

    #[test]
    fn view_cuts_long_text_but_reports_full_size() {
        let mut h = History::new(10, 2);
        h.push(text(&"x".repeat(5_000)), None, 1);
        let v = &h.views()[0];
        assert_eq!(v.text.len(), VIEW_TEXT_LIMIT);
        assert_eq!(v.size, 5_000);
    }

    #[test]
    fn restore_continues_ids_after_the_highest() {
        let mut h = History::new(10, 2);
        h.push(text("a"), None, 1);
        h.push(text("b"), None, 2);
        let saved = h.entries().to_vec();
        let mut again = History::new(10, 2);
        again.restore(saved);
        again.push(text("c"), None, 3);
        let ids: Vec<_> = again.views().into_iter().map(|e| e.id).collect();
        assert_eq!(ids, [3, 2, 1]);
    }

    #[test]
    fn blank_text_is_ignored() {
        let mut h = History::new(10, 2);
        assert!(!h.push(text("  \n"), None, 1));
        assert!(h.views().is_empty());
    }
}
