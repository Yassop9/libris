//! Covers of Tachimanga works that are not linked to a library book. The address comes from the
//! backup (data we do not control), so the download goes through a `Transport`: in production the
//! protected HTTPS client (public hosts only, size cap), in tests a local server. The bytes must
//! really be an image (checked by content, never by name or header) before they are cached.
use crate::connectors::{download::Transport, http};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::Path;
use std::sync::Mutex;

pub const MAX_COVER: u64 = 5 * 1024 * 1024;

/// Production transport for covers.
pub struct Images;

impl Transport for Images {
    fn allowed(&self, url: &str) -> bool {
        http::url_allowed(url)
    }
    fn get(&self, url: &str, max: u64) -> Result<Vec<u8>, String> {
        let host = url
            .strip_prefix("https://")
            .and_then(|r| r.split('/').next());
        let referer = host.map(|h| format!("https://{h}/"));
        http::get_with_referer(url, max, 10, "image/*", referer.as_deref())
    }
}

/// Addresses refused or unreachable during this run: not retried on every page view.
fn failed() -> &'static Mutex<HashSet<String>> {
    static SET: std::sync::OnceLock<Mutex<HashSet<String>>> = std::sync::OnceLock::new();
    SET.get_or_init(Default::default)
}

fn same_title(a: &str, b: &str) -> bool {
    let key = |t: &str| {
        t.to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
    };
    !key(a).is_empty() && key(a) == key(b)
}

fn cache_file(dir: &Path, url: &str) -> std::path::PathBuf {
    let hash: String = Sha256::digest(url.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    dir.join(format!("{hash}.img"))
}

/// Cover of a work: cached copy, else downloaded once. When the work's own site refuses, the cover
/// of the same title from another source is used (display only: reading times are never merged).
/// `Ok(None)` = no cover available.
pub fn cover(
    store: &Path,
    dir: &Path,
    work_id: &str,
    transport: &dyn Transport,
) -> Result<Option<(Vec<u8>, &'static str)>, String> {
    let works = super::works(store)?;
    let Some(work) = works.iter().find(|w| w.id == work_id) else {
        return Ok(None);
    };
    let urls = work.cover_url.iter().chain(
        works
            .iter()
            .filter(|w| w.id != work.id && same_title(&w.title, &work.title))
            .filter_map(|w| w.cover_url.as_ref()),
    );
    for url in urls {
        let file = cache_file(dir, url);
        if let Ok(bytes) = std::fs::read(&file) {
            if let Some(mime) = crate::library::reader::sniff_image(&bytes) {
                return Ok(Some((bytes, mime)));
            }
        }
        let refused = || {
            failed()
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .contains(url)
        };
        if !transport.allowed(url) || refused() {
            continue;
        }
        let image = transport
            .get(url, MAX_COVER)
            .ok()
            .filter(|bytes| bytes.len() as u64 <= MAX_COVER)
            .and_then(|bytes| {
                crate::library::reader::sniff_image(&bytes).map(|mime| (bytes, mime))
            });
        match image {
            Some((bytes, mime)) => {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
                crate::store::write_atomic(&file, &bytes)?;
                return Ok(Some((bytes, mime)));
            }
            None => {
                failed()
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .insert(url.clone());
            }
        }
    }
    Ok(None)
}
