//! The clipboard history. This module only keeps it in memory; `store.rs`
//! saves it to disk, encrypted, and loads it back at launch.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use serde::Serialize;

/// Text sent to the menu is cut to this many characters. The full text stays
/// here and is what gets pasted; the cut only bounds the IPC payload.
const VIEW_TEXT_LIMIT: usize = 2_000;

/// An image's encoded bytes: in memory, or kept on disk and read each time
/// they are needed. Saved screenshots are kept on disk: there can be
/// hundreds, each several megabytes, and holding them all would make
/// Copycat as heavy as all of them together.
#[derive(Clone)]
pub enum Pixels {
    Memory(Arc<Vec<u8>>),
    Disk { len: usize, read: Arc<dyn Fn() -> Option<Vec<u8>> + Send + Sync> },
}

impl Pixels {
    pub fn len(&self) -> usize {
        match self {
            Pixels::Memory(b) => b.len(),
            Pixels::Disk { len, .. } => *len,
        }
    }

    /// The bytes; read from disk for an image kept there (`None` if that fails).
    pub fn get(&self) -> Option<Arc<Vec<u8>>> {
        match self {
            Pixels::Memory(b) => Some(b.clone()),
            Pixels::Disk { read, .. } => read().map(Arc::new),
        }
    }

    pub fn on_disk(&self) -> bool {
        matches!(self, Pixels::Disk { .. })
    }
}

impl From<Vec<u8>> for Pixels {
    fn from(bytes: Vec<u8>) -> Self {
        Pixels::Memory(Arc::new(bytes))
    }
}

impl std::fmt::Debug for Pixels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let place = if self.on_disk() { "on disk" } else { "in memory" };
        write!(f, "Pixels({} bytes {place})", self.len())
    }
}

impl PartialEq for Pixels {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Pixels::Memory(a), Pixels::Memory(b)) => a == b,
            (Pixels::Disk { read: a, .. }, Pixels::Disk { read: b, .. }) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub bytes: Pixels,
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
            // An image kept on disk has no fingerprint in memory; it is never
            // taken for a new copy.
            (Content::Image(a), Content::Image(b)) => {
                !a.bytes.on_disk() && !b.bytes.on_disk() && a.hash == b.hash && a.bytes.len() == b.bytes.len()
            }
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
    /// Taken with Copycat's own capture, not copied from an app.
    pub screenshot: bool,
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
    pub screenshot: bool,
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
            screenshot: self.screenshot,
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
                format!("{} ({}×{})", if self.screenshot { "Screenshot" } else { "Image" }, i.width, i.height),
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
    /// How long unpinned screenshots are kept, in seconds; `None` keeps
    /// them until deleted. Screenshots have no count cap.
    screenshot_age: Option<u64>,
}

impl History {
    pub fn new(max: usize, max_images: usize) -> Self {
        Self { entries: Vec::new(), next_id: 1, max, max_images, screenshot_age: None }
    }

    /// How long unpinned screenshots are kept, in seconds (`None`: until
    /// deleted). Takes effect at the next `expire_screenshots`.
    pub fn set_screenshot_age(&mut self, age: Option<u64>) {
        self.screenshot_age = age;
    }

    /// Removes unpinned screenshots taken longer ago than they are kept.
    /// Returns how many went.
    pub fn expire_screenshots(&mut self, now: u64) -> usize {
        let Some(age) = self.screenshot_age else { return 0 };
        let before = self.entries.len();
        self.entries.retain(|e| !e.screenshot || e.pinned || e.copied_at.saturating_add(age) > now);
        before - self.entries.len()
    }

    /// Swaps the in-memory bytes of images for ones read from disk, for
    /// each entry `disk` has a copy of (screenshots, once saved).
    pub fn move_to_disk(&mut self, disk: impl Fn(u64) -> Option<Pixels>) {
        for e in &mut self.entries {
            if let Content::Image(i) = &mut e.content {
                if !i.bytes.on_disk() {
                    if let Some(pixels) = disk(e.id) {
                        i.bytes = pixels;
                    }
                }
            }
        }
    }

    /// An id for an entry that will be added shortly (`push_screenshot_as`),
    /// so its thumbnail can show while its picture is still being encoded.
    pub fn reserve_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id - 1
    }

    /// Adds a screenshot as the newest entry and returns its id.
    pub fn push_screenshot(&mut self, image: Image, taken_at: u64) -> u64 {
        let id = self.reserve_id();
        self.push_screenshot_as(id, image, taken_at);
        id
    }

    /// Adds a screenshot under an id from `reserve_id`.
    pub fn push_screenshot_as(&mut self, id: u64, image: Image, taken_at: u64) {
        let source = Source { name: "Screenshot".into(), id: None };
        self.entries.insert(
            0,
            Entry { id, content: Content::Image(image), source: Some(source), copied_at: taken_at, times_copied: 1, pinned: false, screenshot: true },
        );
        self.drop_oldest_unpinned();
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
                Entry { id: self.next_id - 1, content, source, copied_at, times_copied: 1, pinned: false, screenshot: false }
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
            // Screenshots are kept by age (`expire_screenshots`), not count.
            if e.pinned || e.screenshot {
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

    /// Brings in the entries loaded from disk. They load in the background
    /// after launch, so anything copied meanwhile is already here: it stays
    /// on top, as the newer copy. New ids continue after the highest one
    /// loaded, and the early entries are renumbered into that range.
    pub fn restore(&mut self, loaded: Vec<Entry>) {
        let early = std::mem::replace(&mut self.entries, loaded);
        self.next_id = self.entries.iter().map(|e| e.id).max().unwrap_or(0) + 1;
        for mut e in early.into_iter().rev() {
            if let Some(i) = self.entries.iter().position(|x| x.content.same_as(&e.content)) {
                let before = self.entries.remove(i);
                e.times_copied += before.times_copied;
                e.pinned |= before.pinned;
            }
            e.id = self.reserve_id();
            self.entries.insert(0, e);
        }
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

    /// Replaces an image entry's picture, keeping its place, date and pin.
    /// The entry gets a new id (returned), so nothing that cached the old
    /// picture by id, on disk or in memory, can show it again.
    pub fn replace_image(&mut self, id: u64, image: Image) -> Option<u64> {
        let entry = self.entries.iter_mut().find(|e| e.id == id && matches!(e.content, Content::Image(_)))?;
        entry.content = Content::Image(image);
        entry.id = self.next_id;
        self.next_id += 1;
        Some(entry.id)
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
            bytes: vec![seed; 4].into(),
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
    fn an_edited_screenshot_keeps_its_place_under_a_new_id() {
        let mut h = History::new(10, 10);
        let Content::Image(first) = image(1) else { unreachable!() };
        let Content::Image(edited) = image(9) else { unreachable!() };
        let id = h.push_screenshot(first, 100);
        h.push(text("copied later"), None, 200);
        h.toggle_pin(id);

        let new_id = h.replace_image(id, edited).expect("the screenshot is there");
        assert_ne!(new_id, id);
        assert!(h.get(id).is_none());
        let entry = h.get(new_id).unwrap();
        assert!(entry.pinned && entry.screenshot);
        assert_eq!(entry.copied_at, 100);
        assert_eq!(h.image(new_id).unwrap().hash, 9);
        assert_eq!(h.entries().len(), 2);
        // Text entries and unknown ids are left alone.
        let Content::Image(other) = image(3) else { unreachable!() };
        assert!(h.replace_image(999, other).is_none());
    }

    #[test]
    fn copies_made_while_the_history_loads_stay_on_top() {
        let mut saved = History::new(10, 10);
        saved.push(text("old"), None, 1);
        saved.push(text("again"), None, 2);
        saved.toggle_pin(saved.entries()[0].id);

        let mut h = History::new(10, 10);
        h.push(text("early"), None, 10);
        h.push(text("again"), None, 11);
        h.restore(saved.entries().to_vec());

        assert_eq!(texts(&h), ["again", "early", "old"]);
        let again = &h.entries()[0];
        assert!(again.pinned, "the pin on the saved copy is kept");
        assert_eq!(again.times_copied, 2);
        let mut ids: Vec<u64> = h.entries().iter().map(|e| e.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 3, "no id means two things");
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
    fn screenshots_are_kept_by_age_not_count() {
        let mut h = History::new(2, 2);
        for i in 0..5u8 {
            let Content::Image(img) = image(i) else { unreachable!() };
            h.push_screenshot(img, 100 + i as u64);
        }
        h.push(text("t"), None, 9);
        let shots = |h: &History| h.views().iter().filter(|e| e.screenshot).count();
        assert_eq!(shots(&h), 5, "no count cap, even past the history's own caps");

        let oldest = h.entries().iter().rev().find(|e| e.screenshot).unwrap().id;
        h.toggle_pin(oldest);
        assert_eq!(h.expire_screenshots(1_000), 0, "kept forever until an age is set");
        h.set_screenshot_age(Some(898));
        // Taken at 100..=104; at 1000 the ones older than 898 s (102 and before) go.
        assert_eq!(h.expire_screenshots(1_000), 2);
        let v = h.views();
        assert_eq!(shots(&h), 3, "two newest, and the pinned oldest");
        assert!(v.iter().any(|e| e.id == oldest), "pinned screenshots never expire");
        assert_eq!(v.iter().filter(|e| !e.screenshot).count(), 1, "copies are not affected");
    }

    #[test]
    fn saved_images_move_to_disk_and_are_read_from_there() {
        let mut h = History::new(10, 10);
        let Content::Image(img) = image(7) else { unreachable!() };
        let id = h.push_screenshot(img, 1);
        h.move_to_disk(|i| (i == id).then(|| Pixels::Disk { len: 4, read: Arc::new(|| Some(vec![7; 4])) }));
        let pixels = h.image(id).unwrap().bytes;
        assert!(pixels.on_disk());
        assert_eq!(pixels.len(), 4);
        assert_eq!(*pixels.get().unwrap(), vec![7; 4]);
        // An image on disk is never taken for a new copy of the same bytes.
        assert!(h.push(image(7), None, 2));
        assert_eq!(h.views().len(), 2);
    }

    #[test]
    fn blank_text_is_ignored() {
        let mut h = History::new(10, 2);
        assert!(!h.push(text("  \n"), None, 1));
        assert!(h.views().is_empty());
    }
}
