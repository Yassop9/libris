use super::super::metadata;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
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
