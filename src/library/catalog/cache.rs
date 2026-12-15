use super::super::metadata;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct CachedBook {
    #[serde(default)]
    pub(super) schema_version: u8,
    pub(super) size_bytes: u64,
    pub(super) modified_unix_nanos: u128,
    pub(super) quick_fingerprint: String,
    pub(super) content_id: String,
    pub(super) metadata: metadata::BookMetadata,
}

pub(super) const CATALOG_CACHE_VERSION: u8 = 3;

pub(super) fn load_catalog_cache(path: &Path) -> HashMap<String, CachedBook> {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Keeps in `updated` what `cached` knew about sources that were not scanned this time (the reader
/// is unplugged): its files are hashed over USB, so forgetting them makes the next connection
/// re-read the whole reader.
// shortcut: entries of a source that is gone for good are never dropped, they are small.
pub(super) fn carry_over_unscanned(
    updated: &mut HashMap<String, CachedBook>,
    cached: &HashMap<String, CachedBook>,
    scanned: &HashSet<String>,
) {
    for (key, book) in cached {
        let source = key.split('\0').next().unwrap_or_default();
        if !scanned.contains(source) {
            updated.entry(key.clone()).or_insert_with(|| book.clone());
        }
    }
}

pub(super) fn save_catalog_cache(path: &Path, entries: &HashMap<String, CachedBook>) {
    let Some(parent) = path.parent() else { return };
    if fs::create_dir_all(parent).is_err() {
        return;
    }
    let Ok(bytes) = serde_json::to_vec(entries) else {
        return;
    };
    let temporary = path.with_extension("json.tmp");
    if fs::write(&temporary, bytes).is_err() {
        return;
    }
    // The catalog cache can be rebuilt, so a failed replace should not affect the library.
    let _ = fs::remove_file(path);
    let _ = fs::rename(temporary, path);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(content: &str) -> CachedBook {
        CachedBook {
            schema_version: CATALOG_CACHE_VERSION,
            size_bytes: 1,
            modified_unix_nanos: 1,
            quick_fingerprint: "q".into(),
            content_id: content.into(),
            metadata: Default::default(),
        }
    }

    #[test]
    fn an_unplugged_reader_keeps_its_cached_hashes() {
        let cached: HashMap<_, _> = [
            ("mac\0a.cbz".to_owned(), book("old-a")),
            ("mac\0gone.cbz".to_owned(), book("gone")),
            ("reader\0b.cbz".to_owned(), book("hash-b")),
        ]
        .into();
        // This build scanned "mac" only: a.cbz changed, gone.cbz was deleted.
        let mut updated: HashMap<_, _> = [("mac\0a.cbz".to_owned(), book("new-a"))].into();
        carry_over_unscanned(&mut updated, &cached, &HashSet::from(["mac".to_owned()]));
        assert_eq!(updated["mac\0a.cbz"].content_id, "new-a");
        assert!(!updated.contains_key("mac\0gone.cbz"));
        assert_eq!(updated["reader\0b.cbz"].content_id, "hash-b");
    }
}
