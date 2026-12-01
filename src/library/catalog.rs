use super::fingerprint::{full_hash, quick_hash, same_content};
use super::metadata;
use super::scanner::{scan_directory, BookFile, ScanIssue};
use super::RootKind;
use crate::config::AppConfig;
use crate::device::progress::{self, ProgressState, ReadingProgress};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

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
    pub progress: Option<ReadingProgress>,
}

#[derive(Debug)]
struct BookSource {
    id: String,
    name: String,
    kind: SourceKind,
    scan_root: PathBuf,
}

#[derive(Debug)]
struct CatalogEntry {
    group_key: String,
    title: String,
    series: Option<String>,
    author: Option<String>,
    format: String,
    content_kind: String,
    copy_title_key: String,
    copy: BookCopy,
}

/// Builds the public catalog from configured folders and an optional Vivlio mount.
pub fn build(config: &AppConfig, vivlio: Option<&Path>) -> LibraryCatalog {
    let mut books = Vec::new();
    let mut sources = Vec::new();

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
            .canonicalize()
            .unwrap_or(source.scan_root.clone());
        let mut issues = scan.issues;
        let mut quick_candidates: HashMap<String, Vec<(PathBuf, String)>> = HashMap::new();
        for file in scan.files {
            match describe_entry(
                &source,
                &source_root,
                &file,
                &mut quick_candidates,
                &mut issues,
            ) {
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

    let mut items = group_books(books);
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
                    encode_query_component(&copy.relative_path.to_string_lossy())
                )
            })
        });
    }
    LibraryCatalog { sources, items }
}

fn describe_entry(
    source: &BookSource,
    source_root: &Path,
    file: &BookFile,
    quick_candidates: &mut HashMap<String, Vec<(PathBuf, String)>>,
    issues: &mut Vec<ScanIssue>,
) -> Option<CatalogEntry> {
    let absolute_path = source_root.join(&file.relative_path);
    let quick = match quick_hash(&absolute_path) {
        Ok(hash) => hash,
        Err(error) => {
            issues.push(ScanIssue {
                relative_path: file.relative_path.clone(),
                message: error.to_string(),
            });
            return None;
        }
    };
    let candidates = quick_candidates.entry(quick.clone()).or_default();
    let content_id = match candidates
        .iter()
        .find(|(candidate, _)| same_content(candidate, &absolute_path).unwrap_or(false))
    {
        Some((_, id)) => id.clone(),
        None => match full_hash(&absolute_path) {
            Ok(id) => {
                candidates.push((absolute_path.clone(), id.clone()));
                id
            }
            Err(error) => {
                issues.push(ScanIssue {
                    relative_path: file.relative_path.clone(),
                    message: error.to_string(),
                });
                return None;
            }
        },
    };

    let metadata = metadata::read(&absolute_path);
    let title = nonempty(&metadata.title).unwrap_or_else(|| file.title.clone());
    let mut series = metadata
        .series
        .as_deref()
        .and_then(nonempty)
        .or_else(|| nonempty(&file.series));
    let is_at_root = file
        .relative_path
        .parent()
        .map_or(true, |parent| parent.as_os_str().is_empty());
    let root_folder = source
        .scan_root
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if is_at_root
        && series
            .as_deref()
            .is_some_and(|value| normalize(value) == normalize(root_folder))
    {
        series = None;
    }
    let author = metadata.author.as_deref().and_then(nonempty);
    let format = file.extension.to_ascii_uppercase();
    let content_kind = if is_comic(&file.extension) {
        "manga"
    } else if series.is_some() && file.extension == "epub" {
        "light_novel"
    } else {
        "book"
    }
    .to_owned();
    let group_key = if content_kind == "manga" {
        format!("manga:{}", normalize(series.as_deref().unwrap_or(&title)))
    } else {
        format!(
            "book:{}:{}:{}",
            normalize(&title),
            normalize(author.as_deref().unwrap_or_default()),
            normalize(series.as_deref().unwrap_or_default())
        )
    };

    let modified_unix = std::fs::metadata(&absolute_path)
        .ok()
        .and_then(|metadata| metadata.modified().ok())
        .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |duration| duration.as_secs());
    Some(CatalogEntry {
        group_key,
        title: if content_kind == "manga" {
            series.clone().unwrap_or(title.clone())
        } else {
            title.clone()
        },
        series,
        author,
        format,
        content_kind,
        copy_title_key: normalize(&title),
        copy: BookCopy {
            source_id: source.id.clone(),
            source_name: source.name.clone(),
            source_kind: source.kind,
            relative_path: file.relative_path.clone(),
            size_bytes: file.size_bytes,
            modified_unix,
            content_id,
            progress: source_progress(source, file),
        },
    })
}

fn source_progress(source: &BookSource, file: &BookFile) -> Option<ReadingProgress> {
    if source.kind != SourceKind::Vivlio {
        return None;
    }
    let mount = source.scan_root.parent()?;
    let koreader_root = mount.join("applications/koreader");
    let relative_path = Path::new("Livres").join(&file.relative_path);
    progress::read(&koreader_root, &relative_path)
        .ok()
        .flatten()
}

fn group_books(books: Vec<CatalogEntry>) -> Vec<CatalogItem> {
    let mut parents: HashMap<String, String> = HashMap::new();
    let mut content_groups: HashMap<String, String> = HashMap::new();
    for book in &books {
        parents
            .entry(book.group_key.clone())
            .or_insert_with(|| book.group_key.clone());
        if let Some(previous_group) = content_groups.get(&book.copy.content_id).cloned() {
            unite(&mut parents, &previous_group, &book.group_key);
        } else {
            content_groups.insert(book.copy.content_id.clone(), book.group_key.clone());
        }
    }

    let mut groups: HashMap<String, Vec<CatalogEntry>> = HashMap::new();
    for book in books {
        let group = find_group(&mut parents, &book.group_key);
        groups.entry(group).or_default().push(book);
    }

    let mut items: Vec<_> = groups
        .into_iter()
        .map(|(key, mut group)| {
            group.sort_by(|left, right| {
                left.copy
                    .source_name
                    .to_lowercase()
                    .cmp(&right.copy.source_name.to_lowercase())
                    .then_with(|| left.copy.relative_path.cmp(&right.copy.relative_path))
            });
            let title = group[0].title.clone();
            let series = group[0].series.clone();
            let author = group[0].author.clone();
            let content_kind = group[0].content_kind.clone();
            let mut formats = BTreeSet::new();
            let mut size_bytes = 0;
            let mut titles: HashMap<String, BTreeSet<String>> = HashMap::new();
            let mut progress_by_content: HashMap<String, ReadingProgress> = HashMap::new();
            for entry in &group {
                if let Some(progress) = &entry.copy.progress {
                    match progress_by_content.get(&entry.copy.content_id) {
                        Some(current) if !prefer_progress(current, progress) => {}
                        _ => {
                            progress_by_content
                                .insert(entry.copy.content_id.clone(), progress.clone());
                        }
                    }
                }
            }
            let mut copies = Vec::with_capacity(group.len());
            for entry in group {
                formats.insert(entry.format);
                size_bytes += entry.copy.size_bytes;
                titles
                    .entry(entry.copy_title_key)
                    .or_default()
                    .insert(entry.copy.content_id.clone());
                let mut copy = entry.copy;
                copy.progress = progress_by_content.get(&copy.content_id).cloned();
                copies.push(copy);
            }
            copies.sort_by(|left, right| {
                left.source_name
                    .to_lowercase()
                    .cmp(&right.source_name.to_lowercase())
                    .then_with(|| left.relative_path.cmp(&right.relative_path))
            });
            let digest = Sha256::digest(key.as_bytes());
            let id = format!("work-{}", to_hex(&digest[12..]));
            CatalogItem {
                id,
                title,
                series,
                author,
                formats: formats.into_iter().collect(),
                content_kind,
                conflict: titles.values().any(|contents| contents.len() > 1),
                size_bytes,
                progress: aggregate_progress(&copies),
                copies,
                cover_url: None,
            }
        })
        .collect();
    items.sort_by(|left, right| left.title.to_lowercase().cmp(&right.title.to_lowercase()));
    items
}

fn prefer_progress(current: &ReadingProgress, candidate: &ReadingProgress) -> bool {
    if current.state == ProgressState::Unknown && candidate.state != ProgressState::Unknown {
        return true;
    }
    candidate.last_read_unix.unwrap_or_default() > current.last_read_unix.unwrap_or_default()
}

fn aggregate_progress(copies: &[BookCopy]) -> Option<ReadingProgress> {
    let mut content_ids = HashSet::new();
    let mut progress_by_content = HashMap::new();
    for copy in copies {
        content_ids.insert(copy.content_id.as_str());
        if let Some(progress) = &copy.progress {
            match progress_by_content.get(&copy.content_id) {
                Some(current) if !prefer_progress(current, progress) => {}
                _ => {
                    progress_by_content.insert(copy.content_id.clone(), progress.clone());
                }
            }
        }
    }
    if progress_by_content.is_empty() {
        return None;
    }
    let last_read_unix = progress_by_content
        .values()
        .filter_map(|progress| progress.last_read_unix)
        .max();
    if progress_by_content.len() != content_ids.len()
        || progress_by_content
            .values()
            .any(|progress| progress.state == ProgressState::Unknown)
    {
        return Some(ReadingProgress {
            state: ProgressState::Unknown,
            percent: None,
            last_read_unix,
        });
    }

    let progresses: Vec<_> = progress_by_content.values().collect();
    let state = if progresses
        .iter()
        .all(|progress| progress.state == ProgressState::Finished)
    {
        ProgressState::Finished
    } else if progresses
        .iter()
        .all(|progress| progress.state == ProgressState::Unread)
    {
        ProgressState::Unread
    } else {
        ProgressState::Reading
    };
    let percent = progresses
        .iter()
        .filter_map(|progress| progress.percent)
        .sum::<f64>()
        / progresses.len() as f64;
    Some(ReadingProgress {
        state,
        percent: Some(percent),
        last_read_unix,
    })
}

fn find_group(parents: &mut HashMap<String, String>, group: &str) -> String {
    let parent = parents
        .get(group)
        .cloned()
        .unwrap_or_else(|| group.to_owned());
    if parent == group {
        return parent;
    }
    let root = find_group(parents, &parent);
    parents.insert(group.to_owned(), root.clone());
    root
}

fn unite(parents: &mut HashMap<String, String>, left: &str, right: &str) {
    let left_root = find_group(parents, left);
    let right_root = find_group(parents, right);
    if left_root != right_root {
        let (root, child) = if left_root < right_root {
            (left_root, right_root)
        } else {
            (right_root, left_root)
        };
        parents.insert(child, root);
    }
}

pub(crate) fn source_id(path: &Path) -> String {
    let digest = Sha256::digest(path.to_string_lossy().as_bytes());
    format!("source-{}", to_hex(&digest[..12]))
}

fn to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(HEX[(byte >> 4) as usize] as char);
        output.push(HEX[(byte & 0x0f) as usize] as char);
    }
    output
}

fn encode_query_component(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

fn normalize(value: &str) -> String {
    value
        .chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn nonempty(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn is_comic(extension: &str) -> bool {
    matches!(extension, "cbz" | "cbr" | "cb7" | "zip")
}

#[cfg(test)]
mod tests {
    use super::{build, CatalogItem};
    use crate::config::AppConfig;
    use crate::library::fingerprint::{quick_hash, same_content};
    use crate::library::{LibraryRoot, RootKind};
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_TEMP_ID: AtomicUsize = AtomicUsize::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let nonce = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("libris-catalog-{}-{nonce}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn root(path: PathBuf) -> LibraryRoot {
        LibraryRoot {
            id: path.to_string_lossy().into_owned(),
            name: path.file_name().unwrap().to_string_lossy().into_owned(),
            path,
            kind: RootKind::External,
        }
    }

    #[test]
    fn groups_exact_copies_across_sources() {
        let temp = TempDir::new();
        let first = temp.0.join("Mac");
        let second = temp.0.join("Disque");
        fs::create_dir_all(&first).unwrap();
        fs::create_dir_all(&second).unwrap();
        fs::write(first.join("Saga Tome 1.epub"), b"identical book content").unwrap();
        fs::write(second.join("renamed-copy.epub"), b"identical book content").unwrap();
        let config = AppConfig {
            library_roots: vec![root(first), root(second)],
            vivlio_path: None,
        };

        let catalog = build(&config, None);

        assert_eq!(catalog.items.len(), 1);
        let item: &CatalogItem = &catalog.items[0];
        assert_eq!(item.copies.len(), 2);
        assert_eq!(item.copies[0].content_id, item.copies[1].content_id);
        assert!(!item.conflict);
    }

    #[test]
    fn keeps_same_title_in_different_series_separate() {
        let temp = TempDir::new();
        let root_path = temp.0.join("Library");
        let first = root_path.join("Series One");
        let second = root_path.join("Series Two");
        fs::create_dir_all(&first).unwrap();
        fs::create_dir_all(&second).unwrap();
        fs::write(first.join("Book.epub"), b"first book").unwrap();
        fs::write(second.join("Book.epub"), b"second book").unwrap();
        let config = AppConfig {
            library_roots: vec![root(root_path)],
            vivlio_path: None,
        };

        let catalog = build(&config, None);

        assert_eq!(catalog.items.len(), 2);
        assert_ne!(catalog.items[0].series, catalog.items[1].series);
    }

    #[test]
    fn catalog_generates_an_opaque_cover_url_for_unicode_paths() {
        let temp = TempDir::new();
        let root_path = temp.0.join("Library");
        let folder = root_path.join("été");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("Book.epub"), b"not an epub").unwrap();
        let config = AppConfig {
            library_roots: vec![root(root_path.clone())],
            vivlio_path: None,
        };

        let catalog = build(&config, None);
        let url = catalog.items[0].cover_url.as_deref().unwrap();

        assert!(url.contains("source_id=source-"));
        assert!(url.contains("path=%C3%A9t%C3%A9%2FBook.epub"));
        assert!(!url.contains(&root_path.to_string_lossy().to_string()));
    }

    #[test]
    fn copies_vivlio_progress_to_identical_local_copy() {
        use crate::device::progress::ProgressState;

        let temp = TempDir::new();
        let local = temp.0.join("Mac");
        let vivlio = temp.0.join("Vivlio");
        fs::create_dir_all(&local).unwrap();
        fs::create_dir_all(vivlio.join("Livres/Book.sdr")).unwrap();
        fs::create_dir_all(vivlio.join("applications/koreader")).unwrap();
        fs::write(local.join("Book.epub"), b"same exact book").unwrap();
        fs::write(vivlio.join("Livres/Book.epub"), b"same exact book").unwrap();
        fs::write(
            vivlio.join("applications/koreader/settings.reader.lua"),
            "return { [\"document_metadata_folder\"] = \"doc\" }",
        )
        .unwrap();
        fs::write(
            vivlio.join("Livres/Book.sdr/metadata.epub.lua"),
            "    [\"percent_finished\"] = 0.5,\n    [\"summary\"] = {\n        [\"status\"] = \"abandoned\",\n        [\"modified\"] = \"2024-06-05\",\n    },\n",
        )
        .unwrap();
        let config = AppConfig {
            library_roots: vec![LibraryRoot {
                id: "local".into(),
                name: "Mac".into(),
                path: local,
                kind: RootKind::Local,
            }],
            vivlio_path: Some(vivlio.clone()),
        };

        let catalog = build(&config, Some(&vivlio));

        let item = &catalog.items[0];
        assert_eq!(item.copies.len(), 2);
        assert_eq!(
            item.progress.as_ref().unwrap().state,
            ProgressState::Reading
        );
        assert_eq!(item.progress.as_ref().unwrap().percent, Some(0.5));
        assert!(item
            .copies
            .iter()
            .all(|copy| copy.progress.as_ref().unwrap().percent == Some(0.5)));
    }

    #[test]
    fn quick_hash_collision_does_not_merge_different_files() {
        let temp = TempDir::new();
        let left_root = temp.0.join("left");
        let right_root = temp.0.join("right");
        fs::create_dir_all(&left_root).unwrap();
        fs::create_dir_all(&right_root).unwrap();
        let left = left_root.join("Book.epub");
        let right = right_root.join("Book.epub");
        let mut left_bytes = vec![b'a'; 768 * 1024];
        let mut right_bytes = left_bytes.clone();
        left_bytes[300 * 1024] = b'b';
        right_bytes[300 * 1024] = b'c';
        fs::write(&left, left_bytes).unwrap();
        fs::write(&right, right_bytes).unwrap();

        assert_eq!(quick_hash(&left).unwrap(), quick_hash(&right).unwrap());
        assert!(!same_content(&left, &right).unwrap());

        let config = AppConfig {
            library_roots: vec![root(left_root), root(right_root)],
            vivlio_path: None,
        };
        let catalog = build(&config, None);

        assert_eq!(catalog.items.len(), 1);
        assert_eq!(catalog.items[0].copies.len(), 2);
        assert_ne!(
            catalog.items[0].copies[0].content_id,
            catalog.items[0].copies[1].content_id
        );
        assert!(catalog.items[0].conflict);
    }

    #[test]
    fn reports_unavailable_roots() {
        let temp = TempDir::new();
        let missing = root(temp.0.join("missing"));
        let config = AppConfig {
            library_roots: vec![missing],
            vivlio_path: None,
        };

        let catalog = build(&config, None);
        let value = serde_json::to_value(catalog).unwrap();

        assert_eq!(value["sources"][0]["available"], false);
        assert_eq!(value["sources"][0]["issue_count"], 1);
    }
}
