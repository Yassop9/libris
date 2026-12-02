use super::entries::CatalogEntry;
use super::progress::{aggregate_progress, prefer_progress};
use super::text::to_hex;
use super::volume::compare_volume;
use super::CatalogItem;
use crate::device::progress::ReadingProgress;
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};

pub(super) fn group_books(books: Vec<CatalogEntry>) -> Vec<CatalogItem> {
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

pub(super) fn find_group(parents: &mut HashMap<String, String>, group: &str) -> String {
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

pub(super) fn unite(parents: &mut HashMap<String, String>, left: &str, right: &str) {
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
