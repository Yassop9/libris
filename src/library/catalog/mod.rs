mod cache;
mod dedupe;
mod entries;
mod grouping;
mod progress;
mod sources;
#[cfg(test)]
mod tests;
mod text;
mod volume;

use super::fingerprint::full_hash;
use super::scanner::{scan_directory, ScanIssue};
use super::RootKind;
use crate::config::AppConfig;
use crate::device::progress::ReadingProgress;
use crate::platform::Canonical;
use cache::{carry_over_unscanned, load_catalog_cache, save_catalog_cache};
use entries::{describe_entry, CatalogEntry};
use grouping::group_books;
use serde::Serialize;
use sources::BookSource;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use text::encode_query_component;

pub(crate) use entries::{is_comic, is_light_novel_path};
pub(crate) use sources::source_id;
pub(crate) use volume::parse_volume_hint;

#[derive(Debug, Clone, Serialize)]
pub struct LibraryCatalog {
    pub sources: Vec<CatalogSource>,
    pub items: Vec<CatalogItem>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CatalogSource {
    pub source_id: String,
    pub name: String,
    pub source_kind: SourceKind,
    pub available: bool,
    pub issue_count: usize,
    pub issues: Vec<ScanIssue>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    Local,
    External,
    Vivlio,
}

#[derive(Debug, Clone, Serialize)]
pub struct CatalogItem {
    pub id: String,
    pub title: String,
    pub series: Option<String>,
    pub author: Option<String>,
    pub formats: Vec<String>,
    pub content_kind: String,
    pub conflict: bool,
    pub size_bytes: u64,
    pub copies: Vec<BookCopy>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<ReadingProgress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover_url: Option<String>,
    /// Set when other catalog entries hold byte-identical files (see `DuplicateInfo`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duplicates: Option<DuplicateInfo>,
}

/// One catalog entry of a group of entries sharing identical files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DuplicateCard {
    pub id: String,
    pub title: String,
    pub file_count: usize,
    pub places: Vec<String>,
}

/// Entries sharing identical files. In "all" mode they stay separate items (`hidden` is 0);
/// otherwise they were folded into `principal` and `hidden` counts the folded entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DuplicateInfo {
    pub group: String,
    pub principal: String,
    pub hidden: usize,
    pub cards: Vec<DuplicateCard>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BookCopy {
    pub source_id: String,
    pub source_name: String,
    pub source_kind: SourceKind,
    pub relative_path: PathBuf,
    pub size_bytes: u64,
    pub modified_unix: u64,
    pub content_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume_number: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<ReadingProgress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub isbn: Option<String>,
    /// For an optimised copy Libris sent to the reader: content id of its Mac original.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_content_id: Option<String>,
}

impl BookCopy {
    /// Content this copy stands for: an optimised reader copy counts as its original.
    pub fn same_content(&self) -> &str {
        self.original_content_id
            .as_deref()
            .unwrap_or(&self.content_id)
    }
}

/// Path of a reader copy as the reader knows it (`Livres/…`).
fn reader_path(relative: &Path) -> String {
    crate::platform::slash_path(&Path::new("Livres").join(relative))
}

/// An optimised copy sent to the reader is the same book as its Mac original: it joins the
/// original's work and remembers which content it stands for. `originals` is keyed by reader path.
fn link_optimized(books: &mut [CatalogEntry], originals: &HashMap<String, String>) {
    let work_of: HashMap<String, String> = books
        .iter()
        .filter(|b| b.copy.source_kind != SourceKind::Vivlio)
        .map(|b| (b.copy.content_id.clone(), b.group_key.clone()))
        .collect();
    for book in books
        .iter_mut()
        .filter(|b| b.copy.source_kind == SourceKind::Vivlio)
    {
        let Some(original) = originals.get(&reader_path(&book.copy.relative_path)) else {
            continue;
        };
        if let Some(key) = work_of.get(original) {
            book.group_key = key.clone();
        }
        book.copy.original_content_id = Some(original.clone());
    }
}

/// Builds the public catalog from configured folders and an optional Vivlio mount.
/// Where the running catalog build is, for the "Lecture du catalogue…" messages: source name, files
/// done, files found (0 while the folder is still being listed). `None` when no build runs.
static PROGRESS: std::sync::Mutex<Option<(String, usize, usize)>> = std::sync::Mutex::new(None);

pub fn progress() -> Option<(String, usize, usize)> {
    PROGRESS.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

fn set_progress(value: Option<(String, usize, usize)>) {
    *PROGRESS.lock().unwrap_or_else(|p| p.into_inner()) = value;
}

pub fn build(config: &AppConfig, vivlio: Option<&Path>) -> LibraryCatalog {
    build_with(config, vivlio, &super::overrides::load())
}

/// Same as `build` with explicit logical overrides (tests, previews).
pub fn build_with(
    config: &AppConfig,
    vivlio: Option<&Path>,
    overrides: &super::overrides::Overrides,
) -> LibraryCatalog {
    #[cfg(test)]
    let data: Option<PathBuf> = None;
    #[cfg(not(test))]
    let data = crate::config::config_path()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf));
    build_in(config, vivlio, overrides, data.as_deref())
}

/// Same, with Libris's data folder (where the optimised sends are recorded) given explicitly.
fn build_in(
    config: &AppConfig,
    vivlio: Option<&Path>,
    overrides: &super::overrides::Overrides,
    data: Option<&Path>,
) -> LibraryCatalog {
    let mut books = Vec::new();
    let mut sources = Vec::new();
    let device = vivlio;
    #[cfg(test)]
    let cache_path: Option<PathBuf> = None;
    #[cfg(not(test))]
    let cache_path = crate::config::config_path().ok().and_then(|path| {
        path.parent()
            .map(|parent| parent.join("cache/catalog.json"))
    });
    let cached_books = cache_path
        .as_deref()
        .map(load_catalog_cache)
        .unwrap_or_default();

    let configured = config.library_roots.iter().map(|root| BookSource {
        id: source_id(&root.path),
        name: root.name.clone(),
        kind: match root.kind {
            RootKind::Local => SourceKind::Local,
            RootKind::External => SourceKind::External,
        },
        scan_root: root.path.clone(),
    });
    let vivlio = vivlio.map(|path| BookSource {
        id: source_id(path),
        name: "Vivlio".to_owned(),
        kind: SourceKind::Vivlio,
        scan_root: path.join("Livres"),
    });

    for source in configured.chain(vivlio) {
        set_progress(Some((source.name.clone(), 0, 0)));
        let scan = match scan_directory(&source.scan_root) {
            Ok(scan) => scan,
            Err(error) => {
                let issue = ScanIssue {
                    relative_path: PathBuf::new(),
                    message: error.to_string(),
                };
                sources.push(CatalogSource {
                    source_id: source.id,
                    name: source.name,
                    source_kind: source.kind,
                    available: false,
                    issue_count: 1,
                    issues: vec![issue],
                });
                continue;
            }
        };

        let source_root = source
            .scan_root
            .canonical()
            .unwrap_or(source.scan_root.clone());
        let mut issues = scan.issues;
        let total = scan.files.len();
        for (done, file) in scan.files.into_iter().enumerate() {
            if done % 25 == 0 {
                set_progress(Some((source.name.clone(), done, total)));
            }
            let cache_key = format!("{}\0{}", source.id, file.relative_path.to_string_lossy());
            let cached = cached_books
                .get(&cache_key)
                .filter(|entry| {
                    entry.size_bytes == file.size_bytes
                        && entry.modified_unix_nanos == file.modified_unix_nanos
                })
                .cloned();
            match describe_entry(&source, &source_root, &file, cache_key, cached, &mut issues) {
                Some(book) => books.push(book),
                None => continue,
            }
        }

        let issue_count = issues.len();
        sources.push(CatalogSource {
            source_id: source.id,
            name: source.name,
            source_kind: source.kind,
            available: true,
            issue_count,
            issues,
        });
    }

    set_progress(Some(("comparaison des fichiers".to_owned(), 0, 0)));
    let mut quick_groups: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, book) in books.iter().enumerate() {
        quick_groups
            .entry(book.quick_fingerprint.clone())
            .or_default()
            .push(index);
    }
    let mut unreadable = HashSet::new();
    for indices in quick_groups.values().filter(|indices| indices.len() > 1) {
        for &index in indices {
            let entry = &mut books[index];
            if entry.cache_record.content_id != entry.quick_fingerprint {
                entry.copy.content_id = entry.cache_record.content_id.clone();
                continue;
            }
            match full_hash(&entry.fingerprint_path) {
                Ok(content_id) => {
                    entry.copy.content_id = content_id.clone();
                    entry.cache_record.content_id = content_id;
                }
                Err(error) => {
                    if let Some(source) = sources
                        .iter_mut()
                        .find(|source| source.source_id == entry.copy.source_id)
                    {
                        source.issue_count += 1;
                        source.issues.push(ScanIssue {
                            relative_path: entry.copy.relative_path.clone(),
                            message: error.to_string(),
                        });
                    }
                    unreadable.insert(index);
                }
            }
        }
    }
    if let Some(cache_path) = cache_path.as_deref() {
        let mut updated = books
            .iter()
            .map(|book| (book.cache_key.clone(), book.cache_record.clone()))
            .collect();
        let scanned = sources
            .iter()
            .filter(|source| source.available)
            .map(|source| source.source_id.clone())
            .collect();
        carry_over_unscanned(&mut updated, &cached_books, &scanned);
        save_catalog_cache(cache_path, &updated);
    }
    let books: Vec<CatalogEntry> = books
        .into_iter()
        .enumerate()
        .filter_map(|(index, book)| (!unreadable.contains(&index)).then_some(book))
        .collect();
    let mut books = super::overrides::apply(
        overrides,
        books,
        |book| (&book.copy.source_id, &book.copy.relative_path),
        |book| &mut book.group_key,
    );
    if let (Some(device), Some(data)) = (device, data) {
        let reader: HashMap<String, String> = books
            .iter()
            .filter(|b| b.copy.source_kind == SourceKind::Vivlio)
            .map(|b| {
                (
                    reader_path(&b.copy.relative_path),
                    b.copy.content_id.clone(),
                )
            })
            .collect();
        let originals = crate::device::transfer::sent::originals(data, device, &reader);
        link_optimized(&mut books, &originals);
    }
    // A fusion shows the title of the copy the user chose as principal.
    let leads = overrides.lead_locators();
    for book in &mut books {
        book.lead = leads.contains(&(
            book.copy.source_id.as_str(),
            book.copy.relative_path.as_path(),
        ));
    }
    let groups = dedupe::resolve(&mut books, overrides.duplicate_mode, &overrides.principals);
    let mut items = group_books(books);
    dedupe::attach(&mut items, groups);
    for item in &mut items {
        item.cover_url = item.copies.iter().find_map(|copy| {
            let extension = copy
                .relative_path
                .extension()
                .and_then(|value| value.to_str())?
                .to_ascii_lowercase();
            matches!(extension.as_str(), "epub" | "cbz" | "zip" | "pdf").then(|| {
                format!(
                    "/api/library/cover?source_id={}&path={}",
                    copy.source_id,
                    encode_query_component(&crate::platform::slash_path(&copy.relative_path))
                )
            })
        });
    }
    set_progress(None);
    LibraryCatalog { sources, items }
}
