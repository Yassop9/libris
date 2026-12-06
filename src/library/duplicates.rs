//! Duplicate detection over the Mac copies of the catalog. Read-only: acting on a duplicate
//! only records a logical override (see `overrides`), files are never moved or deleted.
use super::catalog::{BookCopy, CatalogItem, DuplicateCard, LibraryCatalog, SourceKind};
use super::fingerprint::{full_hash, quick_hash};
use super::overrides::Locator;
use crate::device::progress::{ProgressState, ReadingProgress};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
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

#[derive(Debug, Default, Serialize)]
pub struct Report {
    pub identical: Vec<Vec<Entry>>,
    pub same_volume: Vec<VolumeGroup>,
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

/// Lower-case letters and digits only, accents folded ("Émile" and "Emile" compare equal).
fn title_key(title: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let folded: String = title
        .nfd()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
        .collect();
    crate::device::transfer::naming::key(&folded)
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

    Report {
        identical,
        same_volume,
    }
}

/// Why two catalog entries may be the same work, from the surest to the most doubtful.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Same ISBN in the metadata, different files.
    SameIsbn,
    /// Same title, same author and same volume number, different files (another edition).
    Editions,
    /// Same normalised title only: probably not the same book.
    CloseNames,
}

#[derive(Debug, Clone, Serialize)]
pub struct Suggestion {
    pub reason: Reason,
    pub items: Vec<DuplicateCard>,
}

fn card(item: &CatalogItem) -> DuplicateCard {
    let places: BTreeSet<String> = item
        .copies
        .iter()
        .map(|c| {
            if c.source_kind == SourceKind::Vivlio {
                "Vivlio".to_owned()
            } else {
                c.source_name.clone()
            }
        })
        .collect();
    DuplicateCard {
        id: item.id.clone(),
        title: item.title.clone(),
        file_count: item.copies.len(),
        places: places.into_iter().collect(),
    }
}

/// Pairs of entries that may be one work. Entries already grouped by identical files are
/// skipped (see `CatalogItem::duplicates`). Nothing is ever merged on a close name alone.
pub fn suggest(catalog: &LibraryCatalog) -> Vec<Suggestion> {
    // shortcut: buckets above this size are generic titles (e.g. "Livre"), not duplicates.
    const MAX_BUCKET: usize = 40;
    let items: Vec<&CatalogItem> = catalog
        .items
        .iter()
        .filter(|i| !i.copies.is_empty())
        .collect();
    let volumes = |item: &CatalogItem| -> BTreeSet<Option<u64>> {
        item.copies
            .iter()
            .map(|c| c.volume_number.map(f64::to_bits))
            .collect()
    };
    let mut by_isbn: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut by_title: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, item) in items.iter().enumerate() {
        for isbn in item
            .copies
            .iter()
            .filter_map(|c| c.isbn.as_deref())
            .collect::<BTreeSet<_>>()
        {
            by_isbn.entry(isbn).or_default().push(index);
        }
        let key = title_key(&item.title);
        if !key.is_empty() {
            by_title.entry(key).or_default().push(index);
        }
    }
    let mut found: BTreeMap<(usize, usize), Reason> = BTreeMap::new();
    let mut pairs = |bucket: &[usize], reason: &dyn Fn(usize, usize) -> Reason| {
        if bucket.len() > MAX_BUCKET {
            return;
        }
        for (n, &a) in bucket.iter().enumerate() {
            for &b in &bucket[n + 1..] {
                let same_group = items[a].duplicates.as_ref().is_some_and(|d| {
                    items[b]
                        .duplicates
                        .as_ref()
                        .is_some_and(|e| d.group == e.group)
                });
                if !same_group {
                    let r = reason(a, b);
                    found
                        .entry((a, b))
                        .and_modify(|old| *old = (*old).min(r))
                        .or_insert(r);
                }
            }
        }
    };
    for bucket in by_isbn.values() {
        pairs(bucket, &|_, _| Reason::SameIsbn);
    }
    for bucket in by_title.values() {
        pairs(bucket, &|a, b| {
            let author = |i: usize| {
                items[i]
                    .author
                    .as_deref()
                    .map(title_key)
                    .unwrap_or_default()
            };
            if !author(a).is_empty()
                && author(a) == author(b)
                && !volumes(items[a]).is_disjoint(&volumes(items[b]))
            {
                Reason::Editions
            } else {
                Reason::CloseNames
            }
        });
    }
    let mut out: Vec<Suggestion> = found
        .into_iter()
        .map(|((a, b), reason)| Suggestion {
            reason,
            items: vec![card(items[a]), card(items[b])],
        })
        .collect();
    out.sort_by_key(|s| (s.reason, s.items[0].title.to_lowercase()));
    out
}

/// Progress of one copy, shown before a fusion so nothing is merged blind.
#[derive(Debug, Serialize)]
pub struct CopyProgress {
    pub source_name: String,
    pub relative_path: std::path::PathBuf,
    pub progress: Option<ReadingProgress>,
}

#[derive(Debug, Serialize)]
pub struct MemberView {
    pub id: String,
    pub title: String,
    pub progress: Option<ReadingProgress>,
    pub copies: Vec<CopyProgress>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Confirm {
    /// A member shares no file with the first one: another edition, not a mere copy.
    DifferentFiles,
    /// Members were read to different points: the merged work shows only one of them.
    DifferentProgress,
}

#[derive(Debug)]
pub struct MergePlan {
    pub lead: Locator,
    pub others: Vec<Locator>,
    pub confirm: Vec<Confirm>,
    pub members: Vec<MemberView>,
}

fn locator_of(item: &CatalogItem) -> Option<Locator> {
    let copy = item
        .copies
        .iter()
        .find(|c| c.source_kind != SourceKind::Vivlio)
        .or(item.copies.first())?;
    Some(Locator {
        source_id: copy.source_id.clone(),
        relative_path: copy.relative_path.clone(),
    })
}

/// Checks a fusion of catalog entries `members` under `principal`, without applying it.
pub fn plan_merge(
    catalog: &LibraryCatalog,
    members: &[String],
    principal: &str,
) -> Result<MergePlan, String> {
    let mut ids: Vec<&str> = Vec::new();
    for id in members {
        if !ids.contains(&id.as_str()) {
            ids.push(id);
        }
    }
    let invalid = || "Choisis au moins deux entrées de la bibliothèque, dont l’entrée principale.";
    if ids.len() < 2 || !ids.contains(&principal) {
        return Err(invalid().into());
    }
    let mut found: Vec<&CatalogItem> = Vec::new();
    for id in &ids {
        found.push(
            catalog
                .items
                .iter()
                .find(|i| i.id == *id)
                .ok_or_else(invalid)?,
        );
    }
    let lead_item = found[ids.iter().position(|id| *id == principal).unwrap_or(0)];
    let lead = locator_of(lead_item).ok_or_else(invalid)?;
    let others = found
        .iter()
        .filter(|i| i.id != lead_item.id)
        .filter_map(|i| locator_of(i))
        .collect();
    let contents = |item: &CatalogItem| -> BTreeSet<String> {
        item.copies.iter().map(|c| c.content_id.clone()).collect()
    };
    let first = contents(found[0]);
    let mut confirm = Vec::new();
    if found[1..].iter().any(|i| contents(i).is_disjoint(&first)) {
        confirm.push(Confirm::DifferentFiles);
    }
    let mut started = found
        .iter()
        .filter_map(|i| i.progress.as_ref())
        .filter(|p| !matches!(p.state, ProgressState::Unread | ProgressState::Unknown));
    let key = |p: &ReadingProgress| (p.state, p.percent.map(|v| (v * 100.0).round() as i64));
    if let Some(first) = started.next().map(key) {
        if started.any(|p| key(p) != first) {
            confirm.push(Confirm::DifferentProgress);
        }
    }
    let members = found
        .iter()
        .map(|item| MemberView {
            id: item.id.clone(),
            title: item.title.clone(),
            progress: item.progress.clone(),
            copies: item
                .copies
                .iter()
                .map(|c| CopyProgress {
                    source_name: c.source_name.clone(),
                    relative_path: c.relative_path.clone(),
                    progress: c.progress.clone(),
                })
                .collect(),
        })
        .collect();
    Ok(MergePlan {
        lead,
        others,
        confirm,
        members,
    })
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

    fn copy(
        path: &str,
        volume: Option<f64>,
        isbn: Option<&str>,
        content: &str,
        progress: Option<ReadingProgress>,
    ) -> BookCopy {
        BookCopy {
            source_id: "mac".into(),
            source_name: "Mac".into(),
            source_kind: SourceKind::Local,
            relative_path: path.into(),
            size_bytes: 1,
            modified_unix: 0,
            content_id: content.into(),
            volume_number: volume,
            progress,
            isbn: isbn.map(str::to_owned),
            original_content_id: None,
        }
    }

    fn item(id: &str, title: &str, author: Option<&str>, copies: Vec<BookCopy>) -> CatalogItem {
        CatalogItem {
            id: id.into(),
            title: title.into(),
            series: None,
            author: author.map(str::to_owned),
            formats: vec![],
            content_kind: "book".into(),
            conflict: false,
            size_bytes: 0,
            progress: copies.iter().find_map(|c| c.progress.clone()),
            copies,
            cover_url: None,
            duplicates: None,
        }
    }

    fn catalog(items: Vec<CatalogItem>) -> LibraryCatalog {
        LibraryCatalog {
            sources: vec![],
            items,
        }
    }

    fn reading(percent: f64) -> ReadingProgress {
        ReadingProgress {
            state: ProgressState::Reading,
            percent: Some(percent),
            last_read_unix: None,
            partial_md5: None,
        }
    }

    #[test]
    fn suggestions_rank_isbn_then_editions_then_close_names() {
        let items = vec![
            item(
                "a",
                "Dune",
                Some("Frank Herbert"),
                vec![copy("a.epub", None, Some("9782266320481"), "c1", None)],
            ),
            item(
                "b",
                "Dune (poche)",
                Some("F. Herbert"),
                vec![copy("b.epub", None, Some("9782266320481"), "c2", None)],
            ),
            item(
                "c",
                "Émile",
                Some("Rousseau"),
                vec![copy("c.epub", Some(1.0), None, "c3", None)],
            ),
            item(
                "d",
                "Emile",
                Some("Rousseau"),
                vec![copy("d.epub", Some(1.0), None, "c4", None)],
            ),
            item(
                "e",
                "Persépolis",
                Some("Satrapi"),
                vec![copy("e.epub", Some(1.0), None, "c5", None)],
            ),
            item(
                "f",
                "Persepolis",
                Some("Autre"),
                vec![copy("f.epub", Some(2.0), None, "c6", None)],
            ),
            item(
                "g",
                "Seul",
                None,
                vec![copy("g.epub", None, None, "c7", None)],
            ),
        ];
        let found = suggest(&catalog(items));
        let summary: Vec<_> = found
            .iter()
            .map(|s| (s.reason, s.items[0].id.as_str(), s.items[1].id.as_str()))
            .collect();
        assert_eq!(
            summary,
            [
                (Reason::SameIsbn, "a", "b"),
                (Reason::Editions, "c", "d"),
                (Reason::CloseNames, "e", "f"),
            ]
        );
    }

    #[test]
    fn suggestions_skip_entries_already_grouped_by_identical_files() {
        use crate::library::catalog::DuplicateInfo;
        let info = |id: &str| DuplicateInfo {
            group: "a|b".into(),
            principal: id.into(),
            hidden: 0,
            cards: vec![],
        };
        let mut a = item(
            "a",
            "Dune",
            None,
            vec![copy("a.epub", None, None, "same", None)],
        );
        let mut b = item(
            "b",
            "Dune",
            None,
            vec![copy("b.epub", None, None, "same", None)],
        );
        a.duplicates = Some(info("a"));
        b.duplicates = Some(info("a"));
        assert!(suggest(&catalog(vec![a, b])).is_empty());
    }

    #[test]
    fn merge_plan_asks_confirmation_for_different_files_and_progress() {
        let cat = catalog(vec![
            item(
                "a",
                "Dune",
                None,
                vec![copy("a.epub", None, None, "c1", Some(reading(0.2)))],
            ),
            item(
                "b",
                "Dune bis",
                None,
                vec![copy("b.epub", None, None, "c2", Some(reading(0.7)))],
            ),
            item(
                "c",
                "Dune ter",
                None,
                vec![copy("c.epub", None, None, "c1", None)],
            ),
        ]);
        let ids = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();

        let plan = plan_merge(&cat, &ids(&["a", "b"]), "b").unwrap();
        assert_eq!(
            plan.confirm,
            [Confirm::DifferentFiles, Confirm::DifferentProgress]
        );
        assert_eq!(plan.lead.relative_path, std::path::PathBuf::from("b.epub"));
        assert_eq!(plan.others.len(), 1);
        assert_eq!(plan.members.len(), 2);
        assert_eq!(
            plan.members[0].copies[0].progress.as_ref().unwrap().percent,
            Some(0.2)
        );

        // Same file on both sides and a single started member: nothing to confirm.
        let plan = plan_merge(&cat, &ids(&["a", "c"]), "a").unwrap();
        assert!(plan.confirm.is_empty());

        assert!(plan_merge(&cat, &ids(&["a"]), "a").is_err());
        assert!(plan_merge(&cat, &ids(&["a", "b"]), "c").is_err());
        assert!(plan_merge(&cat, &ids(&["a", "nope"]), "a").is_err());
    }
}
