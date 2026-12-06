use super::cache::{CachedBook, CATALOG_CACHE_VERSION};
use super::sources::{source_progress, BookSource};
use super::text::{nonempty, normalize, parse_number};
use super::volume::{is_generic_folder, parse_volume_hint};
use super::BookCopy;
use crate::library::fingerprint::quick_hash;
use crate::library::metadata;
use crate::library::scanner::{BookFile, ScanIssue};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Debug)]
pub(super) struct CatalogEntry {
    pub(super) group_key: String,
    pub(super) title: String,
    pub(super) series: Option<String>,
    pub(super) author: Option<String>,
    pub(super) format: String,
    pub(super) content_kind: String,
    pub(super) volume_number: Option<f64>,
    pub(super) copy_title_key: String,
    pub(super) fingerprint_path: PathBuf,
    pub(super) quick_fingerprint: String,
    pub(super) cache_key: String,
    pub(super) cache_record: CachedBook,
    pub(super) copy: BookCopy,
    /// Chosen to give its title to the merged item (fusion or duplicate principal).
    pub(super) lead: bool,
}

pub(super) fn describe_entry(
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
        .is_none_or(|parent| parent.as_os_str().is_empty());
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
            isbn: metadata.isbn.clone(),
            original_content_id: None,
        },
        lead: false,
    })
}

pub(crate) fn is_comic(extension: &str) -> bool {
    matches!(extension, "cbz" | "cbr" | "cb7" | "zip")
}

pub(super) fn is_manga_path(path: &Path) -> bool {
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
