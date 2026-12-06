use super::entries::CatalogEntry;
use super::progress::{aggregate_progress, prefer_progress};
use super::text::to_hex;
use super::volume::compare_volume;
use super::CatalogItem;
use crate::device::progress::ReadingProgress;
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};

pub(super) fn group_books(books: Vec<CatalogEntry>) -> Vec<CatalogItem> {
    // Entries sharing a file were already folded together by `dedupe::resolve` when the
    // duplicate mode asks for it, so the group key alone decides the item.
    let mut groups: HashMap<String, Vec<CatalogEntry>> = HashMap::new();
    for book in books {
        groups.entry(book.group_key.clone()).or_default().push(book);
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
            let lead = group.iter().find(|entry| entry.lead).unwrap_or(&group[0]);
            let title = lead.title.clone();
            let series = lead.series.clone();
            let author = lead.author.clone();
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
                    .insert(entry.copy.same_content().to_owned());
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
            CatalogItem {
                id: work_id(&key),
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
                duplicates: None,
            }
        })
        .collect();
    items.sort_by_key(|item| item.title.to_lowercase());
    items
}

pub(super) fn work_id(group_key: &str) -> String {
    let digest = Sha256::digest(group_key.as_bytes());
    format!("work-{}", to_hex(&digest[12..]))
}
