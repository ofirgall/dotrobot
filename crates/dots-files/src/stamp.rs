//! The metadata cache behind cheap drift checks (ARCHITECTURE 6.6): `status` stats every
//! deployed file and hashes only those whose size or modification time moved since the last
//! time they were hashed. The cache lives in `<state>/stat-cache.json`; it is only ever a
//! shortcut, so losing it (or a concurrent write winning) costs a re-hash and nothing else.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::fsops::{atomic_write, sha256_hex};

/// A file whose modification time is this close to "now" may still change within the same
/// timestamp tick without changing its stamp (git's "racily clean" problem), so its hash is
/// not cached.
const RACY_WINDOW_NS: i128 = 2_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    pub size: u64,
    pub mtime_ns: i128,
    /// Inode (unix); 0 elsewhere. A rename over the file changes it.
    #[serde(default)]
    pub ino: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    stamp: Stamp,
    sha256: String,
}

/// Size, modification time and inode of the file at `p` (following symlinks).
pub fn stamp_of(p: &Path) -> Option<Stamp> {
    let m = fs::metadata(p).ok()?;
    if !m.is_file() {
        return None;
    }
    let mtime = m.modified().ok()?;
    let mtime_ns = match mtime.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_nanos() as i128,
        Err(e) => -(e.duration().as_nanos() as i128),
    };
    #[cfg(unix)]
    let ino = std::os::unix::fs::MetadataExt::ino(&m);
    #[cfg(not(unix))]
    let ino = 0;
    Some(Stamp {
        size: m.len(),
        mtime_ns,
        ino,
    })
}

fn settled(s: &Stamp) -> bool {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as i128);
    now - s.mtime_ns > RACY_WINDOW_NS
}

/// The shared, lazily loaded cache of one state directory.
#[derive(Debug)]
pub struct StatCache {
    path: PathBuf,
    inner: Mutex<Inner>,
    hashed: AtomicUsize,
}

#[derive(Debug, Default)]
struct Inner {
    loaded: bool,
    dirty: bool,
    entries: BTreeMap<String, Entry>,
}

impl StatCache {
    pub fn new(state: &Path) -> Self {
        StatCache {
            path: state.join("stat-cache.json"),
            inner: Mutex::new(Inner::default()),
            hashed: AtomicUsize::new(0),
        }
    }

    /// How many files this cache has had to read and hash so far. Tests use it to show that
    /// an unchanged tree is not re-hashed.
    pub fn hashed(&self) -> usize {
        self.hashed.load(Ordering::Relaxed)
    }

    fn with<R>(&self, f: impl FnOnce(&mut Inner) -> R) -> R {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if !g.loaded {
            g.loaded = true;
            g.entries = fs::read(&self.path)
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default();
        }
        f(&mut g)
    }

    /// The sha256 of the content at `p` (following symlinks); `None` when it is not a
    /// readable file. Reuses the cached hash while the file's stamp is unchanged.
    pub fn hash(&self, p: &Path) -> Option<String> {
        let stamp = stamp_of(p);
        let key = p.display().to_string();
        if let Some(s) = stamp {
            let hit = self.with(|i| {
                i.entries
                    .get(&key)
                    .filter(|e| e.stamp == s)
                    .map(|e| e.sha256.clone())
            });
            if hit.is_some() {
                return hit;
            }
        }
        let bytes = fs::read(p).ok()?;
        self.hashed.fetch_add(1, Ordering::Relaxed);
        let h = sha256_hex(&bytes);
        // Stamp the bytes just read, not a later state of the file.
        if let Some(s) = stamp_of(p).filter(|s| Some(*s) == stamp && settled(s)) {
            self.with(|i| {
                i.entries.insert(
                    key,
                    Entry {
                        stamp: s,
                        sha256: h.clone(),
                    },
                );
                i.dirty = true;
            });
        }
        Some(h)
    }

    /// Persist new entries (best effort).
    pub fn flush(&self) {
        let text = self.with(|i| {
            if !i.dirty {
                return None;
            }
            i.dirty = false;
            serde_json::to_string(&i.entries).ok()
        });
        if let Some(t) = text {
            if let Some(dir) = self.path.parent() {
                let _ = fs::create_dir_all(dir);
            }
            let _ = atomic_write(&self.path, t.as_bytes());
        }
    }
}
