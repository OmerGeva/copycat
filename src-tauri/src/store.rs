//! Saves the history to disk, encrypted, and loads it back at launch.
//!
//! Layout, in `~/Library/Application Support/<bundle id>/`:
//! - `history.bin`: every entry's text and details (one sealed blob)
//! - `images/<entry id>.bin`: one sealed blob per copied image
//!
//! Each blob is a random 24-byte nonce followed by XChaCha20-Poly1305
//! ciphertext. The 32-byte key lives in the login Keychain, never on disk.
//! The folder is readable by this user only and left out of Time Machine.

use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use chacha20poly1305::aead::{Aead, AeadCore, KeyInit, OsRng};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};

use crate::history::{hash_bytes, Content, Entry, Image, Source};

const KEYCHAIN_SERVICE: &str = "Copycat history";
const KEYCHAIN_ACCOUNT: &str = "encryption key";
const NONCE_LEN: usize = 24;
const FORMAT: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Saved {
    format: u32,
    entries: Vec<SavedEntry>,
}

#[derive(Serialize, Deserialize)]
struct SavedEntry {
    id: u64,
    /// Set for text; `None` for an image, whose bytes are in `images/`.
    text: Option<String>,
    image: Option<SavedImage>,
    app: Option<String>,
    app_id: Option<String>,
    copied_at: u64,
    times_copied: u32,
    pinned: bool,
    #[serde(default)]
    screenshot: bool,
}

#[derive(Serialize, Deserialize)]
struct SavedImage {
    uti: String,
    width: u32,
    height: u32,
}

pub struct Store {
    dir: PathBuf,
    cipher: XChaCha20Poly1305,
    /// Image files known to be on disk, so each is written once.
    images_on_disk: HashSet<u64>,
}

impl Store {
    /// Opens the store for `bundle_id`, creating the folder and the Keychain
    /// key the first time. `None` when the Keychain refuses: then nothing is
    /// saved, and nothing on disk is touched.
    pub fn open(bundle_id: &str) -> Option<Store> {
        Store::open_in(bundle_id, "")
    }

    /// Like `open`, in a subfolder (screenshots are kept apart from copies).
    pub fn open_in(bundle_id: &str, sub: &str) -> Option<Store> {
        let mut dir = dirs_home()?.join("Library/Application Support").join(bundle_id);
        if !sub.is_empty() {
            dir = dir.join(sub);
        }
        let key = keychain_key()?;
        Some(Store::with_key(dir, &key))
    }

    pub fn with_key(dir: PathBuf, key: &[u8; 32]) -> Store {
        let new_folder = !dir.exists();
        let _ = fs::create_dir_all(dir.join("images"));
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
        if new_folder {
            // A sticky "never back up" flag on the folder; no admin needed.
            let _ = std::process::Command::new("/usr/bin/tmutil").arg("addexclusion").arg(&dir).output();
        }
        let images_on_disk = fs::read_dir(dir.join("images"))
            .map(|files| {
                files
                    .filter_map(|f| f.ok()?.file_name().to_str()?.strip_suffix(".bin")?.parse().ok())
                    .collect()
            })
            .unwrap_or_default();
        Store { dir, cipher: XChaCha20Poly1305::new(Key::from_slice(key)), images_on_disk }
    }

    fn seal(&self, plain: &[u8]) -> Vec<u8> {
        let nonce = XChaCha20Poly1305::generate_nonce(&mut OsRng);
        let mut out = nonce.to_vec();
        out.extend(self.cipher.encrypt(&nonce, plain).expect("encrypting in memory cannot fail"));
        out
    }

    fn unseal(&self, sealed: &[u8]) -> Option<Vec<u8>> {
        if sealed.len() < NONCE_LEN {
            return None;
        }
        let (nonce, body) = sealed.split_at(NONCE_LEN);
        self.cipher.decrypt(XNonce::from_slice(nonce), body).ok()
    }

    fn index_path(&self) -> PathBuf {
        self.dir.join("history.bin")
    }

    fn image_path(&self, id: u64) -> PathBuf {
        self.dir.join("images").join(format!("{id}.bin"))
    }

    /// The saved history, newest first. Empty on first launch. A file this
    /// key cannot open (the key was lost or replaced) is moved aside, never
    /// overwritten, and the history starts empty.
    pub fn load(&mut self) -> Vec<Entry> {
        let Ok(sealed) = fs::read(self.index_path()) else { return Vec::new() };
        let saved = self
            .unseal(&sealed)
            .and_then(|plain| serde_json::from_slice::<Saved>(&plain).ok())
            .filter(|s| s.format == FORMAT);
        let Some(saved) = saved else {
            let _ = fs::rename(&self.dir, aside_path(&self.dir));
            let _ = fs::create_dir_all(self.dir.join("images"));
            self.images_on_disk.clear();
            return Vec::new();
        };
        saved.entries.into_iter().filter_map(|e| self.to_entry(e)).collect()
    }

    fn to_entry(&self, e: SavedEntry) -> Option<Entry> {
        let content = match (e.text, e.image) {
            (Some(text), _) => Content::Text(text),
            (None, Some(img)) => {
                // An image whose file is missing or unreadable is dropped.
                let bytes = self.unseal(&fs::read(self.image_path(e.id)).ok()?)?;
                Content::Image(Image {
                    hash: hash_bytes(&bytes),
                    bytes: Arc::new(bytes),
                    uti: img.uti,
                    width: img.width,
                    height: img.height,
                })
            }
            (None, None) => return None,
        };
        let source = e.app.map(|name| Source { name, id: e.app_id });
        Some(Entry {
            id: e.id,
            content,
            source,
            copied_at: e.copied_at,
            times_copied: e.times_copied,
            pinned: e.pinned,
            screenshot: e.screenshot,
        })
    }

    /// Writes the history: new images once each, the index every time, and
    /// removes image files whose entry is gone.
    pub fn save(&mut self, entries: &[Entry]) -> std::io::Result<()> {
        let mut keep = HashSet::new();
        let mut saved = Vec::with_capacity(entries.len());
        for e in entries {
            let (text, image) = match &e.content {
                Content::Text(t) => (Some(t.clone()), None),
                Content::Image(i) => {
                    keep.insert(e.id);
                    if !self.images_on_disk.contains(&e.id) {
                        write_private(&self.image_path(e.id), &self.seal(&i.bytes))?;
                        self.images_on_disk.insert(e.id);
                    }
                    (None, Some(SavedImage { uti: i.uti.clone(), width: i.width, height: i.height }))
                }
            };
            saved.push(SavedEntry {
                id: e.id,
                text,
                image,
                app: e.source.as_ref().map(|s| s.name.clone()),
                app_id: e.source.as_ref().and_then(|s| s.id.clone()),
                copied_at: e.copied_at,
                times_copied: e.times_copied,
                pinned: e.pinned,
                screenshot: e.screenshot,
            });
        }
        let plain = serde_json::to_vec(&Saved { format: FORMAT, entries: saved })?;
        write_private(&self.index_path(), &self.seal(&plain))?;

        let gone: Vec<u64> = self.images_on_disk.difference(&keep).copied().collect();
        for id in gone {
            let _ = fs::remove_file(self.image_path(id));
            self.images_on_disk.remove(&id);
        }
        Ok(())
    }
}

/// Writes to a temporary file and renames it over the target, so a crash
/// mid-write never leaves half a file. Readable by this user only.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    let mut f = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    fs::rename(tmp, path)
}

/// Where an unreadable history is moved: a sibling folder, never deleted.
fn aside_path(dir: &Path) -> PathBuf {
    let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("copycat");
    dir.with_file_name(format!("{name}.unreadable-{}", std::process::id()))
}

fn dirs_home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// The key and how long the Keychain took to hand it over. Asked once per
/// run: each read can take seconds, and both stores use the same key.
static KEY: OnceLock<(Option<[u8; 32]>, Duration)> = OnceLock::new();

/// The history key from the login Keychain, created on first use.
fn keychain_key() -> Option<[u8; 32]> {
    KEY.get_or_init(|| {
        let t = Instant::now();
        (read_keychain_key(), t.elapsed())
    })
    .0
}

/// How long the Keychain took (zero before it has been asked).
pub fn key_wait() -> Duration {
    KEY.get().map(|k| k.1).unwrap_or_default()
}

fn read_keychain_key() -> Option<[u8; 32]> {
    use security_framework::passwords::{get_generic_password, set_generic_password};
    const NOT_FOUND: i32 = -25300; // errSecItemNotFound

    match get_generic_password(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT) {
        Ok(bytes) => bytes.try_into().ok(),
        Err(e) if e.code() == NOT_FOUND => {
            let key: [u8; 32] = XChaCha20Poly1305::generate_key(&mut OsRng).into();
            set_generic_password(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT, &key).ok()?;
            Some(key)
        }
        // Denied, locked, or anything else: save nothing, touch nothing.
        Err(e) => {
            crate::log_line(&format!("the Keychain did not give the history key (error {})", e.code()));
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::History;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("copycat-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn sample() -> History {
        let mut h = History::new(10, 5);
        h.push(Content::Text("ssh deploy@example.com".into()), Some(Source { name: "Terminal".into(), id: Some("com.apple.Terminal".into()) }), 1);
        let png = vec![0x89, b'P', b'N', b'G', 1, 2, 3];
        h.push(
            Content::Image(Image { hash: hash_bytes(&png), bytes: Arc::new(png), uti: "public.png".into(), width: 2, height: 1 }),
            None,
            2,
        );
        let id = h.views()[1].id;
        h.toggle_pin(id);
        h
    }

    #[test]
    fn text_and_images_survive_a_restart() {
        let dir = temp_dir("roundtrip");
        let key = [7u8; 32];
        let h = sample();
        Store::with_key(dir.clone(), &key).save(h.entries()).unwrap();

        let loaded = Store::with_key(dir.clone(), &key).load();
        assert_eq!(loaded, h.entries());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn nothing_is_readable_on_disk() {
        let dir = temp_dir("sealed");
        Store::with_key(dir.clone(), &[7u8; 32]).save(sample().entries()).unwrap();
        for path in [dir.join("history.bin"), dir.join("images/2.bin")] {
            let raw = fs::read(&path).unwrap();
            assert!(!raw.windows(6).any(|w| w == b"deploy"), "{path:?} holds plain text");
            assert!(!raw.windows(3).any(|w| w == b"PNG"), "{path:?} holds plain image bytes");
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn deleting_an_image_deletes_its_file() {
        let dir = temp_dir("delete");
        let mut store = Store::with_key(dir.clone(), &[7u8; 32]);
        let mut h = sample();
        store.save(h.entries()).unwrap();
        assert!(dir.join("images/2.bin").exists());
        h.remove(2);
        store.save(h.entries()).unwrap();
        assert!(!dir.join("images/2.bin").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_wrong_key_moves_the_file_aside_instead_of_overwriting_it() {
        let dir = temp_dir("wrongkey");
        Store::with_key(dir.clone(), &[7u8; 32]).save(sample().entries()).unwrap();
        let loaded = Store::with_key(dir.clone(), &[8u8; 32]).load();
        assert!(loaded.is_empty());
        let aside = aside_path(&dir);
        assert!(aside.join("history.bin").exists(), "the old file was kept");
        let _ = fs::remove_dir_all(dir);
        let _ = fs::remove_dir_all(aside);
    }
}
