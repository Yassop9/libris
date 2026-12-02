//! Duplicate detection over the Mac copies of the catalog. Read-only: acting on a duplicate
//! only records a logical override (see `overrides`), files are never moved or deleted.
use super::catalog::{BookCopy, CatalogItem, LibraryCatalog, SourceKind};
use super::fingerprint::{full_hash, quick_hash};
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    pub item_id: String,
    pub item_title: String,
    pub source_id: String,
    pub source_name: String,
    pub relative_path: PathBuf,
    pub size_bytes: u64,
    pub format: String,
}

#[derive(Debug, Serialize)]
pub struct VolumeGroup {
    pub title: String,
    pub volume: Option<f64>,
    pub copies: Vec<Entry>,
}

/// Two catalog items that look like the same work; `a`/`b` are the copies that identify them.
#[derive(Debug, Serialize)]
pub struct MergeCandidate {
    pub title: String,
    pub items: Vec<Entry>,
}

#[derive(Debug, Default, Serialize)]
pub struct Report {
    pub identical: Vec<Vec<Entry>>,
    pub same_volume: Vec<VolumeGroup>,
    pub merge_candidates: Vec<MergeCandidate>,
}

/// Groups files with identical content: by size, then quick hash, then a full SHA-256
/// confirmation, so only files that already look alike are read in full (no pairwise scan).
/// Unreadable files are left out.
pub fn identical_groups(files: &[(PathBuf, u64)]) -> Vec<Vec<usize>> {
    let mut by_size: HashMap<u64, Vec<usize>> = HashMap::new();
    for (index, (_, size)) in files.iter().enumerate() {
        by_size.entry(*size).or_default().push(index);
    }
    let mut confirmed = Vec::new();
    for same_size in by_size.into_values().filter(|group| group.len() > 1) {
        let mut by_quick: HashMap<String, Vec<usize>> = HashMap::new();
        for index in same_size {
            if let Ok(hash) = quick_hash(&files[index].0) {
                by_quick.entry(hash).or_default().push(index);
            }
        }
        for candidates in by_quick.into_values().filter(|group| group.len() > 1) {
            let mut by_full: HashMap<String, Vec<usize>> = HashMap::new();
            for index in candidates {
                if let Ok(hash) = full_hash(&files[index].0) {
                    by_full.entry(hash).or_default().push(index);
                }
            }
            confirmed.extend(by_full.into_values().filter(|group| group.len() > 1));
        }
    }
    for group in &mut confirmed {
        group.sort_unstable();
    }
    confirmed.sort();
    confirmed
}

fn entry(item: &CatalogItem, copy: &BookCopy) -> Entry {
    Entry {
        item_id: item.id.clone(),
        item_title: item.title.clone(),
        source_id: copy.source_id.clone(),
        source_name: copy.source_name.clone(),
        relative_path: copy.relative_path.clone(),
        size_bytes: copy.size_bytes,
        format: copy
            .relative_path
            .extension()
            .map(|e| e.to_string_lossy().to_uppercase())
            .unwrap_or_default(),
    }
}

fn title_key(title: &str) -> String {
    crate::device::transfer::naming::key(title)
}

/// `roots` maps a source id to its folder; copies of other sources (the reader) are ignored.
pub fn find(catalog: &LibraryCatalog, roots: &HashMap<String, PathBuf>) -> Report {
    let aligned: Vec<(&CatalogItem, &BookCopy)> = catalog
        .items
        .iter()
        .flat_map(|item| item.copies.iter().map(move |copy| (item, copy)))
        .filter(|(_, copy)| copy.source_kind != SourceKind::Vivlio)
        .filter(|(_, copy)| roots.contains_key(&copy.source_id))
        .collect();
    let files: Vec<(PathBuf, u64)> = aligned
        .iter()
        .map(|(_, copy)| {
            (
                roots[&copy.source_id].join(&copy.relative_path),
                copy.size_bytes,
            )
        })
        .collect();
    let identical_sets = identical_groups(&files);
    let mut in_identical: HashMap<(&str, &PathBuf), usize> = HashMap::new();
    let identical: Vec<Vec<Entry>> = identical_sets
        .iter()
        .enumerate()
        .map(|(group, indices)| {
            indices
                .iter()
                .map(|&i| {
                    let (item, copy) = aligned[i];
                    in_identical.insert((&copy.source_id, &copy.relative_path), group);
                    entry(item, copy)
                })
                .collect()
        })
        .collect();

    let mut same_volume = Vec::new();
    for item in &catalog.items {
        let mut by_volume: HashMap<Option<u64>, Vec<&BookCopy>> = HashMap::new();
        for copy in item
            .copies
            .iter()
            .filter(|copy| copy.source_kind != SourceKind::Vivlio)
        {
            by_volume
                .entry(copy.volume_number.map(f64::to_bits))
                .or_default()
                .push(copy);
        }
        for (volume, copies) in by_volume {
            let groups: Vec<_> = copies
                .iter()
                .map(|c| in_identical.get(&(c.source_id.as_str(), &c.relative_path)))
                .collect();
            // Already reported as byte-identical files: nothing more to say.
            if copies.len() < 2 || (groups[0].is_some() && groups.iter().all(|g| *g == groups[0])) {
                continue;
            }
            same_volume.push(VolumeGroup {
                title: item.title.clone(),
                volume: volume.map(f64::from_bits),
                copies: copies.into_iter().map(|c| entry(item, c)).collect(),
            });
        }
    }
    same_volume.sort_by(|a, b| {
        a.title.to_lowercase().cmp(&b.title.to_lowercase()).then(
            a.volume
                .partial_cmp(&b.volume)
                .unwrap_or(std::cmp::Ordering::Equal),
        )
    });

    let mut by_title: HashMap<String, Vec<&CatalogItem>> = HashMap::new();
    for item in &catalog.items {
        let key = title_key(&item.title);
        if !key.is_empty() && !item.copies.is_empty() {
            by_title.entry(key).or_default().push(item);
        }
    }
    let mut merge_candidates: Vec<_> = by_title
        .into_values()
        .filter(|items| items.len() > 1)
        .map(|items| MergeCandidate {
            title: items[0].title.clone(),
            items: items.iter().map(|i| entry(i, &i.copies[0])).collect(),
        })
        .collect();
    merge_candidates.sort_by_key(|c| c.title.to_lowercase());

    Report {
        identical,
        same_volume,
        merge_candidates,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::test_dir;
    use std::fs;

    #[test]
    fn same_size_different_content_is_not_identical() {
        let dir = test_dir("dups");
        // Differ only in the middle of a large file: size and both sampled ends match.
        let mut a = vec![7u8; 900 * 1024];
        let b = a.clone();
        a[450 * 1024] = 9;
        let write = |name: &str, data: &[u8]| {
            let path = dir.join(name);
            fs::write(&path, data).unwrap();
            (path, data.len() as u64)
        };
        let files = vec![
            write("one.cbz", &a),
            write("two.cbz", &b),
            write("three.cbz", &b),
            write("tiny-a.epub", b"aaaa"),
            write("tiny-b.epub", b"bbbb"),
            write("unique.pdf", b"different size"),
        ];
        let groups = identical_groups(&files);
        assert_eq!(groups, vec![vec![1, 2]]);
        fs::remove_dir_all(dir).unwrap();
    }
}
