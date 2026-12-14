//! The web app embedded by `build.rs`: an archive of `web/dist/` (format in `build.rs`) and a hash
//! of its content. Empty when `web_not_built` is set.

// Consumed by the `dots web` launcher.
#![allow(dead_code)]

/// Whether this binary carries the web app.
pub const BUILT: bool = cfg!(not(web_not_built));

/// The archive: per file, a `u32` LE path length, the path, a `u64` LE length, the content.
pub const ARCHIVE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/web-bundle.bin"));

/// Content hash of [`ARCHIVE`] (16 hex digits).
pub const HASH: &str = include_str!(concat!(env!("OUT_DIR"), "/web-bundle.hash"));
