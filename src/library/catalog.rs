use super::fingerprint::{full_hash, quick_hash};
use super::metadata;
use super::scanner::{scan_directory, BookFile, ScanIssue};
use super::RootKind;
use crate::config::AppConfig;
use crate::device::progress::{self, ProgressState, ReadingProgress};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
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
    pub volume_number: Option<f64>,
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
    volume_number: Option<f64>,
    copy_title_key: String,
    fingerprint_path: PathBuf,
    quick_fingerprint: String,
    cache_key: String,
    cache_record: CachedBook,
    copy: BookCopy,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedBook {
    #[serde(default)]
    schema_version: u8,
    size_bytes: u64,
    modified_unix_nanos: u128,
    quick_fingerprint: String,
    content_id: String,
    metadata: metadata::BookMetadata,
}

const CATALOG_CACHE_VERSION: u8 = 2;

/// Builds the public catalog from configured folders and an optional Vivlio mount.
pub fn build(config: &AppConfig, vivlio: Option<&Path>) -> LibraryCatalog {
    let mut books = Vec::new();
    let mut sources = Vec::new();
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
        for file in scan.files {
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
        let updated = books
            .iter()
            .map(|book| (book.cache_key.clone(), book.cache_record.clone()))
            .collect();
        save_catalog_cache(cache_path, &updated);
    }
    let books: Vec<CatalogEntry> = books
        .into_iter()
        .enumerate()
        .filter_map(|(index, book)| (!unreadable.contains(&index)).then_some(book))
        .collect();
    let books = super::overrides::apply(
        &super::overrides::load(),
        books,
        |book| (&book.copy.source_id, &book.copy.relative_path),
        |book| &mut book.group_key,
    );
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

fn load_catalog_cache(path: &Path) -> HashMap<String, CachedBook> {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save_catalog_cache(path: &Path, entries: &HashMap<String, CachedBook>) {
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

fn describe_entry(
    source: &BookSource,
    source_root: &Path,
    file: &BookFile,
    cache_key: String,
    cached: Option<CachedBook>,
    issues: &mut Vec<ScanIssue>,
) -> Option<CatalogEntry> {
    let absolute_path = source_root.join(&file.relative_path);
    let (quick_fingerprint, content_id, metadata) = match cached {
        Some(entry) if entry.schema_version == CATALOG_CACHE_VERSION => {
            (entry.quick_fingerprint, entry.content_id, entry.metadata)
        }
        Some(entry) => (
            entry.quick_fingerprint,
            entry.content_id,
            metadata::read(&absolute_path),
        ),
        None => {
            let quick_fingerprint = match quick_hash(&absolute_path) {
                Ok(hash) => hash,
                Err(error) => {
                    issues.push(ScanIssue {
                        relative_path: file.relative_path.clone(),
                        message: error.to_string(),
                    });
                    return None;
                }
            };
            let metadata = metadata::read(&absolute_path);
            (quick_fingerprint.clone(), quick_fingerprint, metadata)
        }
    };
    let cache_record = CachedBook {
        schema_version: CATALOG_CACHE_VERSION,
        size_bytes: file.size_bytes,
        modified_unix_nanos: file.modified_unix_nanos,
        quick_fingerprint: quick_fingerprint.clone(),
        content_id: content_id.clone(),
        metadata: metadata.clone(),
    };

    let title = nonempty(&metadata.title).unwrap_or_else(|| file.title.clone());
    let title_number = parse_volume_hint(&title);
    let file_number = parse_volume_hint(&file.title);
    let mut series = metadata
        .series
        .as_deref()
        .and_then(nonempty)
        .or_else(|| file_number.as_ref().and_then(|(series, _)| series.clone()))
        .or_else(|| title_number.as_ref().and_then(|(series, _)| series.clone()))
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
    let content_kind = if is_comic(&file.extension) || is_manga_path(&file.relative_path) {
        "manga"
    } else if is_light_novel_path(&file.relative_path) {
        "light_novel"
    } else {
        "book"
    }
    .to_owned();
    let volume_number = metadata
        .volume_number
        .as_deref()
        .and_then(parse_number)
        .or_else(|| {
            (content_kind == "manga")
                .then(|| metadata.number.as_deref().and_then(parse_number))
                .flatten()
        })
        .or_else(|| title_number.map(|(_, number)| number))
        .or_else(|| file_number.map(|(_, number)| number));
    let series_group = content_kind == "manga"
        || metadata.series_is_explicit
        || volume_number.is_some()
            && series
                .as_deref()
                .is_some_and(|value| !is_generic_folder(value));
    let group_key = if series_group {
        format!("series:{}", normalize(series.as_deref().unwrap_or(&title)))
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
        title: if series_group {
            series.clone().unwrap_or(title.clone())
        } else {
            title.clone()
        },
        series,
        author,
        format,
        content_kind,
        volume_number,
        copy_title_key: normalize(&title),
        fingerprint_path: absolute_path,
        quick_fingerprint,
        cache_key,
        cache_record,
        copy: BookCopy {
            source_id: source.id.clone(),
            source_name: source.name.clone(),
            source_kind: source.kind,
            relative_path: file.relative_path.clone(),
            size_bytes: file.size_bytes,
            modified_unix,
            content_id,
            volume_number,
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
                compare_volume(left.volume_number, right.volume_number)
                    .then_with(|| {
                        left.copy
                            .source_name
                            .to_lowercase()
                            .cmp(&right.copy.source_name.to_lowercase())
                    })
                    .then_with(|| left.copy.relative_path.cmp(&right.copy.relative_path))
            });
            let title = group[0].title.clone();
            let series = group[0].series.clone();
            let author = group[0].author.clone();
            let content_kind = if group.iter().any(|entry| entry.content_kind == "manga") {
                "manga".to_owned()
            } else if group
                .iter()
                .any(|entry| entry.content_kind == "light_novel")
            {
                "light_novel".to_owned()
            } else {
                "book".to_owned()
            };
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
                compare_volume(left.volume_number, right.volume_number)
                    .then_with(|| {
                        left.source_name
                            .to_lowercase()
                            .cmp(&right.source_name.to_lowercase())
                    })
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
    let mut progress_by_content = HashMap::new();
    for copy in copies {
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
    // Volumes without a known state (local-only copies, hash-mode metadata) must not hide
    // the progress of the volumes KOReader does know about.
    let progresses: Vec<_> = progress_by_content
        .values()
        .filter(|progress| progress.state != ProgressState::Unknown)
        .collect();
    if progresses.is_empty() {
        return Some(ReadingProgress {
            state: ProgressState::Unknown,
            percent: None,
            last_read_unix,
            partial_md5: None,
        });
    }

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
        partial_md5: None,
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
    let mut normalized = String::new();
    for character in value.to_lowercase().chars() {
        match character {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => normalized.push('a'),
            'ç' => normalized.push('c'),
            'è' | 'é' | 'ê' | 'ë' => normalized.push('e'),
            'ì' | 'í' | 'î' | 'ï' => normalized.push('i'),
            'ñ' => normalized.push('n'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => normalized.push('o'),
            'ù' | 'ú' | 'û' | 'ü' => normalized.push('u'),
            'ý' | 'ÿ' => normalized.push('y'),
            'æ' => normalized.push_str("ae"),
            'œ' => normalized.push_str("oe"),
            value if value.is_alphanumeric() => normalized.push(value),
            _ => {}
        }
    }
    normalized
}

fn compare_volume(left: Option<f64>, right: Option<f64>) -> std::cmp::Ordering {
    match (left, right) {
        (Some(left), Some(right)) => left.total_cmp(&right),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    }
}

fn parse_number(value: &str) -> Option<f64> {
    let value = value.trim().replace(',', ".");
    let number = value.parse::<f64>().ok()?;
    number.is_finite().then_some(number)
}

pub(crate) fn parse_volume_hint(title: &str) -> Option<(Option<String>, f64)> {
    let normalized_title = normalize(title);
    if [
        "horsserie",
        "horssérie",
        "special",
        "spécial",
        "extra",
        "artbook",
        "guide",
    ]
    .iter()
    .any(|marker| normalized_title.contains(marker))
    {
        return None;
    }
    let lower = title.to_ascii_lowercase();
    const MARKERS: &[&str] = &[
        "chapter", "chapitre", "episode", "volume", "numéro", "numero", "issue", "nº", "n°", "no.",
        "vol.", "tome", "chap.", "ep.", "chap", "vol", "ep", "ch.", "t.", "ch", "t", "v",
    ];
    for (index, _) in lower.match_indices(|character: char| character.is_ascii_alphanumeric()) {
        for marker in MARKERS {
            if !lower[index..].starts_with(marker) {
                continue;
            }
            if index > 0
                && title[..index]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_alphanumeric)
            {
                continue;
            }
            let mut cursor = index + marker.len();
            let rest = &title[cursor..];
            cursor += rest
                .char_indices()
                .take_while(|(_, character)| {
                    character.is_whitespace()
                        || matches!(character, '.' | '#' | ':' | '_' | '-' | '°' | 'º')
                })
                .map(|(_, character)| character.len_utf8())
                .sum::<usize>();
            let Some(end) = numeric_end(&title[cursor..]) else {
                continue;
            };
            let Some(number) = parse_number(&title[cursor..cursor + end]) else {
                continue;
            };
            let series = title[..index]
                .trim_matches(|character: char| {
                    character.is_whitespace()
                        || matches!(
                            character,
                            '-' | '_' | '.' | '#' | ':' | '[' | ']' | '(' | ')'
                        )
                })
                .trim();
            return Some(((!series.is_empty()).then(|| series.to_owned()), number));
        }
    }

    for (index, character) in title.char_indices() {
        if !character.is_ascii_digit()
            || (index > 0
                && title[..index]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_alphanumeric))
        {
            continue;
        }
        let Some(end) = numeric_end(&title[index..]) else {
            continue;
        };
        let after = title[index + end..].trim_start_matches(|character: char| {
            character.is_whitespace() || matches!(character, ']' | ')')
        });
        if !after.is_empty() && !after.starts_with('-') {
            continue;
        }
        let prefix = title[..index]
            .trim_matches(|character: char| {
                character.is_whitespace()
                    || matches!(
                        character,
                        '-' | '_' | '.' | '#' | ':' | '[' | ']' | '(' | ')'
                    )
            })
            .trim();
        if prefix.is_empty() {
            continue;
        }
        if let Some(number) = parse_number(&title[index..index + end]) {
            return Some((Some(prefix.to_owned()), number));
        }
    }
    None
}

fn numeric_end(value: &str) -> Option<usize> {
    let mut end = 0;
    let mut decimal = false;
    for (index, character) in value.char_indices() {
        if character.is_ascii_digit() {
            end = index + character.len_utf8();
        } else if matches!(character, '.' | ',') && !decimal && end > 0 {
            decimal = true;
            end = index + character.len_utf8();
        } else {
            break;
        }
    }
    (end > 0 && !matches!(value.as_bytes().get(end.wrapping_sub(1)), Some(b'.' | b',')))
        .then_some(end)
}

fn is_generic_folder(value: &str) -> bool {
    matches!(
        normalize(value).as_str(),
        "bibliotheque"
            | "livres"
            | "mangas"
            | "manga"
            | "romans"
            | "documents"
            | "lightnovels"
            | "bdetcomics"
            | "webtoons"
    )
}

fn nonempty(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

pub(crate) fn is_comic(extension: &str) -> bool {
    matches!(extension, "cbz" | "cbr" | "cb7" | "zip")
}

fn is_manga_path(path: &Path) -> bool {
    path.components().any(|component| {
        matches!(
            normalize(&component.as_os_str().to_string_lossy()).as_str(),
            "manga" | "mangas" | "bdetcomics" | "webtoons" | "rakuyomi" | "suwayomi"
        )
    })
}

/// Light novels are recognised by where they are filed or by the tool that made them
/// (Yarashii and LNReader exports), never by having a series: most novels have one.
pub(crate) fn is_light_novel_path(path: &Path) -> bool {
    let in_light_novel_folder = path.parent().is_some_and(|parent| {
        parent.components().any(|component| {
            matches!(
                normalize(&component.as_os_str().to_string_lossy()).as_str(),
                "lightnovel" | "lightnovels" | "lnreader" | "yarashii"
            )
        })
    });
    let file_name = path.file_name().unwrap_or_default().to_string_lossy();
    in_light_novel_folder || file_name.to_lowercase().starts_with("[yarashii]")
}

#[cfg(test)]
mod tests {
    use super::{build, is_light_novel_path, CatalogItem};
    use crate::config::AppConfig;
    use crate::library::fingerprint::{quick_hash, same_content};
    use crate::library::{LibraryRoot, RootKind};
    use std::fs;
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    static NEXT_TEMP_ID: AtomicUsize = AtomicUsize::new(0);

    #[test]
    fn light_novels_come_from_their_folder_or_tool_not_from_having_a_series() {
        assert!(is_light_novel_path(Path::new(
            "Light Novels/Overlord/Tome 1.epub"
        )));
        assert!(is_light_novel_path(Path::new(
            "[Yarashii] The Empty Box, Vol. 1.epub"
        )));
        assert!(!is_light_novel_path(Path::new(
            "Romans/Chair de poule/Tome 2.epub"
        )));
        assert!(!is_light_novel_path(Path::new("Yarashii.epub")));
    }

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

    fn write_epub(path: &PathBuf, title: &str) {
        let mut archive = ZipWriter::new(fs::File::create(path).unwrap());
        archive
            .start_file("META-INF/container.xml", SimpleFileOptions::default())
            .unwrap();
        archive
            .write_all(br#"<container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#)
            .unwrap();
        archive
            .start_file("OEBPS/content.opf", SimpleFileOptions::default())
            .unwrap();
        write!(
            archive,
            "<package xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><metadata><dc:title>{title}</dc:title></metadata></package>"
        )
        .unwrap();
        archive.finish().unwrap();
    }

    fn write_epub_series(path: &PathBuf, title: &str, series: &str, volume: &str) {
        let mut archive = ZipWriter::new(fs::File::create(path).unwrap());
        archive
            .start_file("META-INF/container.xml", SimpleFileOptions::default())
            .unwrap();
        archive
            .write_all(br#"<container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#)
            .unwrap();
        archive
            .start_file("OEBPS/content.opf", SimpleFileOptions::default())
            .unwrap();
        write!(
            archive,
            "<package xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><metadata><dc:title>{title}</dc:title><meta name=\"calibre:series\" content=\"{series}\"/><meta name=\"calibre:series_index\" content=\"{volume}\"/></metadata></package>"
        )
        .unwrap();
        archive.finish().unwrap();
    }

    fn write_epub_series_author(
        path: &PathBuf,
        title: &str,
        series: &str,
        volume: &str,
        author: &str,
    ) {
        let mut archive = ZipWriter::new(fs::File::create(path).unwrap());
        archive
            .start_file("META-INF/container.xml", SimpleFileOptions::default())
            .unwrap();
        archive
            .write_all(br#"<container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#)
            .unwrap();
        archive
            .start_file("OEBPS/content.opf", SimpleFileOptions::default())
            .unwrap();
        write!(
            archive,
            "<package xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><metadata><dc:title>{title}</dc:title><dc:creator>{author}</dc:creator><meta name=\"calibre:series\" content=\"{series}\"/><meta name=\"calibre:series_index\" content=\"{volume}\"/></metadata></package>"
        )
        .unwrap();
        archive.finish().unwrap();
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
            suwayomi_url: None,
            suwayomi_downloads: None,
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
            suwayomi_url: None,
            suwayomi_downloads: None,
        };

        let catalog = build(&config, None);

        assert_eq!(catalog.items.len(), 2);
        assert_ne!(catalog.items[0].series, catalog.items[1].series);
    }

    #[test]
    fn groups_series_names_with_precomposed_and_decomposed_accents() {
        let temp = TempDir::new();
        let first = temp.0.join("source-one/Détective Conan");
        let second = temp.0.join("source-two/De\u{301}tective Conan");
        fs::create_dir_all(&first).unwrap();
        fs::create_dir_all(&second).unwrap();
        fs::write(first.join("Tome 1.cbz"), b"volume one").unwrap();
        fs::write(second.join("Tome 2.cbz"), b"volume two").unwrap();
        let config = AppConfig {
            library_roots: vec![
                root(temp.0.join("source-one")),
                root(temp.0.join("source-two")),
            ],
            vivlio_path: None,
            suwayomi_url: None,
            suwayomi_downloads: None,
        };

        let catalog = build(&config, None);

        assert_eq!(catalog.items.len(), 1);
        assert_eq!(catalog.items[0].copies.len(), 2);
    }

    #[test]
    fn groups_numbered_book_files_as_one_series_work() {
        let temp = TempDir::new();
        let root_path = temp.0.join("Library");
        let series = root_path.join("Romans/Chair de poule");
        fs::create_dir_all(&series).unwrap();
        for (filename, title) in [
            ("Chair de poule - T10 - La colo.epub", "La colo de la peur"),
            ("Chair de poule - T2 - La nuit.epub", "La nuit des pantins"),
            (
                "Chair de poule - T1 - La malédiction.epub",
                "La malédiction",
            ),
        ] {
            write_epub(&series.join(filename), title);
        }
        let config = AppConfig {
            library_roots: vec![root(root_path)],
            vivlio_path: None,
            suwayomi_url: None,
            suwayomi_downloads: None,
        };

        let catalog = build(&config, None);

        assert_eq!(catalog.items.len(), 1);
        assert_eq!(catalog.items[0].title, "Chair de poule");
        assert_eq!(catalog.items[0].copies.len(), 3);
        assert_eq!(
            catalog.items[0]
                .copies
                .iter()
                .map(|copy| copy.volume_number.unwrap())
                .collect::<Vec<_>>(),
            [1.0, 2.0, 10.0]
        );
        assert!(catalog.items[0]
            .cover_url
            .as_deref()
            .unwrap()
            .contains("T1%20"));
    }

    #[test]
    fn groups_series_names_with_issue_and_bracket_number_styles() {
        let temp = TempDir::new();
        let root_path = temp.0.join("Library");
        let series = root_path.join("Romans/Chair de poule");
        fs::create_dir_all(&series).unwrap();
        for title in [
            "Chair de Poule 07- Baignade interdite.epub",
            "Chair de poule [14] - Le Pantin Maléfique.epub",
            "Chair de poule - N° 38 - Des appels monstrueux.epub",
        ] {
            fs::write(series.join(title), title.as_bytes()).unwrap();
        }
        let config = AppConfig {
            library_roots: vec![root(root_path)],
            vivlio_path: None,
            suwayomi_url: None,
            suwayomi_downloads: None,
        };

        let catalog = build(&config, None);

        assert_eq!(catalog.items.len(), 1);
        assert_eq!(super::normalize(&catalog.items[0].title), "chairdepoule");
        assert_eq!(
            catalog.items[0]
                .copies
                .iter()
                .map(|copy| copy.volume_number.unwrap())
                .collect::<Vec<_>>(),
            [7.0, 14.0, 38.0]
        );
    }

    #[test]
    fn keeps_hors_series_out_of_the_numbered_volume_group() {
        let temp = TempDir::new();
        let root_path = temp.0.join("Library");
        let series = root_path.join("Romans/Chair de poule");
        fs::create_dir_all(&series).unwrap();
        fs::write(
            series.join("Chair de poule - T001 - Tome régulier.epub"),
            b"regular volume",
        )
        .unwrap();
        fs::write(
            series.join("Chair de poule Hors-série T001.epub"),
            b"special volume",
        )
        .unwrap();
        let config = AppConfig {
            library_roots: vec![root(root_path)],
            vivlio_path: None,
            suwayomi_url: None,
            suwayomi_downloads: None,
        };

        let catalog = build(&config, None);

        assert_eq!(catalog.items.len(), 2);
        assert_eq!(
            catalog
                .items
                .iter()
                .filter(|item| item.title == "Chair de poule")
                .count(),
            1
        );
    }

    #[test]
    fn groups_epubs_from_explicit_series_metadata() {
        let temp = TempDir::new();
        let root_path = temp.0.join("Library");
        let folder = root_path.join("Romans");
        fs::create_dir_all(&folder).unwrap();
        write_epub_series(
            &folder.join("Premier.epub"),
            "La maison",
            "Chair de poule",
            "1",
        );
        write_epub_series(
            &folder.join("Second.epub"),
            "Le masque",
            "Chair de poule",
            "2",
        );
        let config = AppConfig {
            library_roots: vec![root(root_path)],
            vivlio_path: None,
            suwayomi_url: None,
            suwayomi_downloads: None,
        };

        let catalog = build(&config, None);

        assert_eq!(catalog.items.len(), 1);
        assert_eq!(catalog.items[0].title, "Chair de poule");
        assert_eq!(
            catalog.items[0]
                .copies
                .iter()
                .map(|copy| copy.volume_number.unwrap())
                .collect::<Vec<_>>(),
            [1.0, 2.0]
        );
    }

    #[test]
    fn explicit_series_groups_volumes_with_different_author_metadata() {
        let temp = TempDir::new();
        let root_path = temp.0.join("Library");
        let folder = root_path.join("Romans/Chair de poule");
        fs::create_dir_all(&folder).unwrap();
        write_epub_series_author(
            &folder.join("Premier.epub"),
            "La maison",
            "Chair de poule",
            "1",
            "R. L. Stine",
        );
        write_epub_series_author(
            &folder.join("Second.epub"),
            "Le masque",
            "Chair de poule",
            "2",
            "Robert Stine",
        );
        let config = AppConfig {
            library_roots: vec![root(root_path)],
            vivlio_path: None,
            suwayomi_url: None,
            suwayomi_downloads: None,
        };

        let catalog = build(&config, None);

        assert_eq!(catalog.items.len(), 1);
        assert_eq!(catalog.items[0].copies.len(), 2);
    }

    #[test]
    fn groups_mixed_comic_and_pdf_volumes_together() {
        let temp = TempDir::new();
        let root_path = temp.0.join("Library");
        let series = root_path.join("Mangas/Detective Conan");
        fs::create_dir_all(&series).unwrap();
        fs::write(series.join("Detective Conan - T005.cbz"), b"comic").unwrap();
        fs::write(series.join("Detective Conan - T006.pdf"), b"pdf volume").unwrap();
        let config = AppConfig {
            library_roots: vec![root(root_path)],
            vivlio_path: None,
            suwayomi_url: None,
            suwayomi_downloads: None,
        };

        let catalog = build(&config, None);

        assert_eq!(catalog.items.len(), 1);
        assert_eq!(catalog.items[0].copies.len(), 2);
        assert_eq!(catalog.items[0].content_kind, "manga");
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
            suwayomi_url: None,
            suwayomi_downloads: None,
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
            suwayomi_url: None,
            suwayomi_downloads: None,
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
            suwayomi_url: None,
            suwayomi_downloads: None,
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
            suwayomi_url: None,
            suwayomi_downloads: None,
        };

        let catalog = build(&config, None);
        let value = serde_json::to_value(catalog).unwrap();

        assert_eq!(value["sources"][0]["available"], false);
        assert_eq!(value["sources"][0]["issue_count"], 1);
    }

    #[test]
    fn series_progress_ignores_volumes_without_known_state() {
        use super::{aggregate_progress, BookCopy, SourceKind};
        use crate::device::progress::{ProgressState, ReadingProgress};

        let copy = |id: &str, progress: Option<ReadingProgress>| BookCopy {
            source_id: "source".into(),
            source_name: "Source".into(),
            source_kind: SourceKind::Vivlio,
            relative_path: PathBuf::from(format!("{id}.epub")),
            size_bytes: 1,
            modified_unix: 1,
            content_id: id.into(),
            volume_number: None,
            progress,
        };
        let state = |state, percent, last| ReadingProgress {
            state,
            percent,
            last_read_unix: last,
            partial_md5: None,
        };
        let copies = [
            copy(
                "t1",
                Some(state(ProgressState::Finished, Some(1.0), Some(10))),
            ),
            copy(
                "t2",
                Some(state(ProgressState::Reading, Some(0.5), Some(20))),
            ),
            copy("t3", Some(state(ProgressState::Unread, Some(0.0), None))),
            copy("local-only", None),
            copy("hash-mode", Some(state(ProgressState::Unknown, None, None))),
        ];

        let progress = aggregate_progress(&copies).unwrap();
        assert_eq!(progress.state, ProgressState::Reading);
        assert_eq!(progress.percent, Some(0.5));
        assert_eq!(progress.last_read_unix, Some(20));

        let unknown = aggregate_progress(&copies[3..]).unwrap();
        assert_eq!(unknown.state, ProgressState::Unknown);
    }
}
