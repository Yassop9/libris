//! Disk space used around the library: one entry per disk, and the heaviest works.
use super::catalog::{LibraryCatalog, SourceKind};
use serde::Serialize;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct DiskUsage {
    pub name: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub used_bytes: u64,
}

/// Space of each disk holding a library folder (and the reader), once per disk.
pub fn disks(places: &[(String, PathBuf)]) -> Vec<DiskUsage> {
    let mut out: Vec<DiskUsage> = Vec::new();
    let mut seen = Vec::new();
    for (name, path) in places {
        let (Ok(total), Ok(free), Some(disk)) = (
            fs2::total_space(path),
            fs2::available_space(path),
            disk_id(path),
        ) else {
            continue;
        };
        if seen.contains(&disk) {
            continue;
        }
        seen.push(disk);
        out.push(DiskUsage {
            name: name.clone(),
            total_bytes: total,
            free_bytes: free,
            used_bytes: total.saturating_sub(free),
        });
    }
    out
}

/// Folders linked from inside a library folder (e.g. `~/Mangas/Bibliotheque -> /Volumes/SSD/Mangas`):
/// their disk holds books too. Named after the volume when the link leads to `/Volumes/<name>`.
pub fn linked_places(root: &std::path::Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_symlink()))
        .filter_map(|e| {
            let target = std::fs::canonicalize(e.path())
                .ok()
                .filter(|t| t.is_dir())?;
            let mut parts = target.components().skip(1);
            let volume = match (parts.next(), parts.next()) {
                (Some(first), Some(name)) if first.as_os_str() == "Volumes" => {
                    name.as_os_str().to_string_lossy().into_owned()
                }
                _ => e.file_name().to_string_lossy().into_owned(),
            };
            Some((volume, target))
        })
        .collect()
}

/// Identifies the volume holding `path`: the device number on Unix, the drive root on Windows.
#[cfg(unix)]
fn disk_id(path: &std::path::Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).ok().map(|m| m.dev().to_string())
}

#[cfg(not(unix))]
fn disk_id(path: &std::path::Path) -> Option<String> {
    use crate::platform::Canonical;
    let full = path.canonical().ok()?;
    full.components()
        .next()
        .map(|c| c.as_os_str().to_string_lossy().to_uppercase())
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Heavy {
    pub item_id: String,
    pub title: String,
    pub size_bytes: u64,
    pub reader_bytes: u64,
}

/// The `limit` works taking the most room, by total size and by size on the reader.
/// Copies identical on both sides count on both (each disk really holds them).
pub fn heaviest(catalog: &LibraryCatalog, limit: usize) -> (Vec<Heavy>, Vec<Heavy>) {
    let all: Vec<Heavy> = catalog
        .items
        .iter()
        .map(|item| {
            let sum = |reader: bool| -> u64 {
                item.copies
                    .iter()
                    .filter(|c| (c.source_kind == SourceKind::Vivlio) == reader)
                    .map(|c| c.size_bytes)
                    .sum()
            };
            Heavy {
                item_id: item.id.clone(),
                title: item.title.clone(),
                size_bytes: sum(false) + sum(true),
                reader_bytes: sum(true),
            }
        })
        .collect();
    let top = |mut list: Vec<Heavy>, key: fn(&Heavy) -> u64| {
        list.retain(|h| key(h) > 0);
        list.sort_by(|a, b| key(b).cmp(&key(a)).then_with(|| a.title.cmp(&b.title)));
        list.truncate(limit);
        list
    };
    (
        top(all.clone(), |h| h.size_bytes),
        top(all, |h| h.reader_bytes),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::test_dir;

    #[test]
    fn real_folders_give_one_entry_per_disk_and_missing_ones_are_skipped() {
        let dir = test_dir("storage");
        let places = vec![
            ("A".to_owned(), dir.clone()),
            ("B".to_owned(), dir.clone()),
            ("Absent".to_owned(), dir.join("nope")),
        ];
        let found = disks(&places);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "A");
        assert_eq!(
            found[0].used_bytes,
            found[0].total_bytes - found[0].free_bytes
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn links_to_other_folders_are_followed() {
        let dir = crate::store::test_dir("storage-links");
        let target = dir.join("ailleurs");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::create_dir_all(dir.join("root/Normal")).unwrap();
        std::os::unix::fs::symlink(&target, dir.join("root/Bibliotheque")).unwrap();
        let places = linked_places(&dir.join("root"));
        assert_eq!(
            places,
            [(
                "Bibliotheque".to_string(),
                std::fs::canonicalize(&target).unwrap()
            )]
        );
        assert!(linked_places(&dir.join("absent")).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn heaviest_orders_by_size_and_reader_size() {
        use crate::library::catalog::{BookCopy, CatalogItem};
        let copy = |kind, size| BookCopy {
            source_id: "s".into(),
            source_name: "S".into(),
            source_kind: kind,
            relative_path: "x.cbz".into(),
            size_bytes: size,
            modified_unix: 0,
            content_id: "c".into(),
            volume_number: None,
            progress: None,
            isbn: None,
            original_content_id: None,
        };
        let item = |title: &str, copies| CatalogItem {
            id: title.into(),
            title: title.into(),
            series: None,
            author: None,
            formats: vec![],
            content_kind: "manga".into(),
            conflict: false,
            size_bytes: 0,
            copies,
            progress: None,
            cover_url: None,
            duplicates: None,
        };
        let catalog = LibraryCatalog {
            sources: vec![],
            items: vec![
                item("Gros", vec![copy(SourceKind::Local, 900)]),
                item(
                    "Moyen",
                    vec![copy(SourceKind::Local, 100), copy(SourceKind::Vivlio, 300)],
                ),
                item("Petit", vec![copy(SourceKind::Vivlio, 50)]),
            ],
        };
        let (total, reader) = heaviest(&catalog, 2);
        assert_eq!(
            total.iter().map(|h| h.title.as_str()).collect::<Vec<_>>(),
            ["Gros", "Moyen"]
        );
        assert_eq!(
            reader
                .iter()
                .map(|h| (h.title.as_str(), h.reader_bytes))
                .collect::<Vec<_>>(),
            [("Moyen", 300), ("Petit", 50)]
        );
    }
}
