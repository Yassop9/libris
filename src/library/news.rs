//! Whole-library comparison between the Mac and the reader: volumes and chapters that exist on
//! one side only. Read-only; sending or copying is done by the transfer routes.
use super::catalog::{BookCopy, CatalogItem, LibraryCatalog, SourceKind};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize)]
pub struct NewsEntry {
    pub item_id: String,
    pub series: String,
    /// "Tome 3", "Chapitre 12.5", or the file name when the volume has no number.
    pub label: String,
    pub source_id: String,
    pub relative_path: std::path::PathBuf,
    pub size_bytes: u64,
    /// Why this one needs a human look (`None` for the safe ones).
    pub reason: Option<String>,
}

#[derive(Debug, Default, Serialize)]
pub struct News {
    /// On the Mac, nothing equivalent on the reader.
    pub safe: Vec<NewsEntry>,
    /// On the Mac, but the reader holds something close: to validate one by one.
    pub ambiguous: Vec<NewsEntry>,
    /// Manga files that exist on the reader only.
    pub only_on_reader: Vec<NewsEntry>,
}

fn file_stem(copy: &BookCopy) -> String {
    copy.relative_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn is_chapter(copy: &BookCopy) -> bool {
    file_stem(copy).to_lowercase().contains("chap")
}

fn number(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{}", value as i64)
    } else {
        value.to_string()
    }
}

fn label(copy: &BookCopy) -> String {
    match copy.volume_number {
        Some(n) if is_chapter(copy) => format!("Chapitre {}", number(n)),
        Some(n) => format!("Tome {}", number(n)),
        None => file_stem(copy),
    }
}

fn entry(item: &CatalogItem, copy: &BookCopy, reason: Option<String>) -> NewsEntry {
    NewsEntry {
        item_id: item.id.clone(),
        series: item.title.clone(),
        label: label(copy),
        source_id: copy.source_id.clone(),
        relative_path: copy.relative_path.clone(),
        size_bytes: copy.size_bytes,
        reason,
    }
}

/// A volume is its number, or its content when it has none (same rule as the series page).
fn volume_key(copy: &BookCopy) -> String {
    copy.volume_number.map_or_else(
        || format!("c{}", copy.content_id),
        |n| format!("n{}", n.to_bits()),
    )
}

fn natural(entry: &NewsEntry) -> (String, Vec<(bool, String)>) {
    // Digits compare by value: "Chapitre 2" before "Chapitre 15".
    let mut parts: Vec<(bool, String)> = Vec::new();
    for c in entry.label.to_lowercase().chars() {
        let digit = c.is_ascii_digit() || c == '.';
        match parts.last_mut() {
            Some((d, text)) if *d == digit => text.push(c),
            _ => parts.push((digit, c.to_string())),
        }
    }
    let padded = parts
        .into_iter()
        .map(|(d, t)| (d, if d { format!("{:0>12}", t) } else { t }))
        .collect();
    (entry.series.to_lowercase(), padded)
}

pub fn compute(catalog: &LibraryCatalog) -> News {
    let mut news = News::default();
    for item in &catalog.items {
        let on_reader = |c: &&BookCopy| c.source_kind == SourceKind::Vivlio;
        let reader: Vec<&BookCopy> = item.copies.iter().filter(on_reader).collect();
        let mac: Vec<&BookCopy> = item.copies.iter().filter(|c| !on_reader(c)).collect();
        let mut volumes: BTreeMap<String, (Vec<&BookCopy>, Vec<&BookCopy>)> = BTreeMap::new();
        for copy in &reader {
            volumes.entry(volume_key(copy)).or_default().0.push(copy);
        }
        for copy in &mac {
            volumes.entry(volume_key(copy)).or_default().1.push(copy);
        }
        if item.content_kind == "manga" {
            for (reader, _) in volumes.values().filter(|(_, mac)| mac.is_empty()) {
                news.only_on_reader.push(entry(item, reader[0], None));
            }
        }
        // Only series already on the reader are worth completing, and only numbered ones.
        let numbered =
            item.content_kind == "manga" || item.copies.iter().any(|c| c.volume_number.is_some());
        if reader.is_empty() || mac.is_empty() || !numbered {
            continue;
        }
        let kinds: BTreeSet<bool> = reader
            .iter()
            .filter(|c| c.volume_number.is_some())
            .map(|c| is_chapter(c))
            .collect();
        for (reader_copies, mac_copies) in volumes.values().filter(|(_, mac)| !mac.is_empty()) {
            let first = mac_copies[0];
            let kind = if is_chapter(first) {
                "chapitre"
            } else {
                "tome"
            };
            let contents: BTreeSet<&str> =
                mac_copies.iter().map(|c| c.content_id.as_str()).collect();
            let reason = if !reader_copies.is_empty() {
                // Same number on both sides: fine when a file is identical, else another version.
                if reader_copies
                    .iter()
                    .any(|c| contents.contains(c.same_content()))
                {
                    continue;
                }
                Some(format!(
                    "{} déjà sur la Vivlio, dans une autre version.",
                    label(first)
                ))
            } else if first.volume_number.is_none() {
                Some("Aucun numéro de chapitre ou de tome reconnu dans le nom.".to_owned())
            } else if !kinds.is_empty() && !kinds.contains(&is_chapter(first)) {
                Some(
                    if kind == "tome" {
                        "Tome complet, alors que la Vivlio contient des chapitres."
                    } else {
                        "Chapitre, alors que la Vivlio contient des tomes."
                    }
                    .to_owned(),
                )
            } else if contents.len() > 1 {
                Some(format!("Plusieurs versions de ce {kind} sur le Mac."))
            } else {
                None
            };
            let target = if reason.is_some() {
                &mut news.ambiguous
            } else {
                &mut news.safe
            };
            target.push(entry(item, first, reason));
        }
    }
    for list in [
        &mut news.safe,
        &mut news.ambiguous,
        &mut news.only_on_reader,
    ] {
        list.sort_by_key(natural);
    }
    news
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy(kind: SourceKind, path: &str, volume: Option<f64>, content: &str) -> BookCopy {
        BookCopy {
            source_id: if kind == SourceKind::Vivlio {
                "viv"
            } else {
                "mac"
            }
            .into(),
            source_name: "S".into(),
            source_kind: kind,
            relative_path: path.into(),
            size_bytes: 10,
            modified_unix: 0,
            content_id: content.into(),
            volume_number: volume,
            progress: None,
            isbn: None,
            original_content_id: None,
        }
    }

    fn item(title: &str, kind: &str, copies: Vec<BookCopy>) -> CatalogItem {
        CatalogItem {
            id: format!("id-{title}"),
            title: title.into(),
            series: None,
            author: None,
            formats: vec![],
            content_kind: kind.into(),
            conflict: false,
            size_bytes: 0,
            copies,
            progress: None,
            cover_url: None,
            duplicates: None,
        }
    }

    fn names(list: &[NewsEntry]) -> Vec<String> {
        list.iter()
            .map(|e| format!("{} {}", e.series, e.label))
            .collect()
    }

    #[test]
    fn splits_safe_and_ambiguous_news_and_reader_only_files() {
        use SourceKind::{Local, Vivlio};
        let catalog = LibraryCatalog {
            sources: vec![],
            items: vec![
                item(
                    "Berserk",
                    "manga",
                    vec![
                        copy(Vivlio, "Berserk - Chapitre 001.cbz", Some(1.0), "a"),
                        copy(Vivlio, "Berserk - Chapitre 002.cbz", Some(2.0), "b"),
                        copy(Vivlio, "Berserk - Chapitre 009.cbz", Some(9.0), "z"),
                        copy(Local, "Berserk - Chapitre 001.cbz", Some(1.0), "a"),
                        copy(Local, "Berserk - Chapitre 002.cbz", Some(2.0), "other"),
                        copy(Local, "Berserk - Chapitre 003.cbz", Some(3.0), "c"),
                        copy(Local, "Berserk - Chapitre 015.cbz", Some(15.0), "d"),
                        copy(Local, "Berserk - Chapitre 004.cbz", Some(4.0), "e1"),
                        copy(Local, "Berserk - Chapitre 004 (2).cbz", Some(4.0), "e2"),
                        copy(Local, "Berserk Tome 02.cbz", Some(2.5), "t"),
                        copy(Local, "Berserk spécial.cbz", None, "s"),
                    ],
                ),
                item("Roman", "book", vec![copy(Local, "Roman.epub", None, "r")]),
                item(
                    "Solo",
                    "manga",
                    vec![
                        copy(Local, "Solo Tome 1.cbz", Some(1.0), "q"),
                        copy(Local, "Solo Tome 2.cbz", Some(2.0), "q2"),
                    ],
                ),
            ],
        };
        let news = compute(&catalog);
        assert_eq!(
            names(&news.safe),
            ["Berserk Chapitre 3", "Berserk Chapitre 15"]
        );
        let ambiguous: Vec<_> = news
            .ambiguous
            .iter()
            .map(|e| (e.label.as_str(), e.reason.as_deref().unwrap()))
            .collect();
        assert!(ambiguous.contains(&(
            "Chapitre 2",
            "Chapitre 2 déjà sur la Vivlio, dans une autre version."
        )));
        assert!(ambiguous.contains(&(
            "Chapitre 4",
            "Plusieurs versions de ce chapitre sur le Mac."
        )));
        assert!(ambiguous
            .iter()
            .any(|(l, r)| *l == "Berserk spécial" && r.starts_with("Aucun numéro")));
        assert!(ambiguous
            .iter()
            .any(|(l, r)| *l == "Tome 2.5" && r.starts_with("Tome complet")));
        assert_eq!(ambiguous.len(), 4);
        // Series that are not on the reader at all are not "news", and neither are plain books.
        assert!(news.safe.iter().all(|e| e.series == "Berserk"));
        assert_eq!(names(&news.only_on_reader), ["Berserk Chapitre 9"]);
    }
}
