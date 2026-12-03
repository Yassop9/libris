//! Reading time per work (œuvre), all devices together: KOReader books and Tachimanga works of the
//! same library item are one line. Two measures that are never added to each other:
//! the dated time (day by day) and the history (reader + Tachimanga's own cumulative total, which
//! already contains the dated Tachimanga time).
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};

pub struct KoBook<'a> {
    pub title: &'a str,
    pub series: &'a str,
    pub seconds: u64,
    pub pages: usize,
    pub item_id: Option<&'a str>,
}

pub struct TmWork<'a> {
    pub work_id: &'a str,
    pub title: &'a str,
    /// Dated seconds (sum of the days).
    pub dated: u64,
    /// The app's cumulative total.
    pub cumulative: u64,
    /// Library item it is linked to (suggestions excluded).
    pub item_id: Option<&'a str>,
    pub has_cover: bool,
}

#[derive(Debug, Default, Serialize, PartialEq, Eq)]
pub struct WorkLine {
    pub key: String,
    pub name: String,
    /// Library item, when the work is linked to one (opens its page, gives its cover).
    pub item_id: Option<String>,
    /// Tachimanga work whose cover stands in when there is no library item.
    pub cover_work: Option<String>,
    /// Dated reading, reader + Tachimanga.
    pub seconds: u64,
    pub koreader: u64,
    pub tachimanga: u64,
    pub pages: usize,
    pub books: usize,
    pub tachimanga_cumulative: u64,
    /// Reader time + Tachimanga cumulative total.
    pub history: u64,
    /// Part of the cumulative total with no date.
    pub undated: u64,
    /// Dated Tachimanga time missing from the cumulative total (flagged, never corrected).
    pub dated_beyond_cumulative: u64,
}

#[derive(Debug, Default, Serialize, PartialEq, Eq)]
pub struct Breakdown {
    pub works: Vec<WorkLine>,
    pub dated_total: u64,
    pub history_total: u64,
    pub undated_total: u64,
}

fn line<'a>(
    lines: &'a mut BTreeMap<String, WorkLine>,
    key: String,
    name: String,
    item: Option<&str>,
) -> &'a mut WorkLine {
    lines.entry(key.clone()).or_insert_with(|| WorkLine {
        key,
        name,
        item_id: item.map(str::to_string),
        ..Default::default()
    })
}

fn clean_series(series: &str, title: &str) -> String {
    let name = series.split(" #").next().unwrap_or("").trim();
    // KOReader writes "N/A" for a missing series or author.
    if name.is_empty() || name == "N/A" {
        title.to_string()
    } else {
        name.to_string()
    }
}

pub fn build(books: &[KoBook], tm: &[TmWork], item_titles: &HashMap<String, String>) -> Breakdown {
    let mut lines: BTreeMap<String, WorkLine> = BTreeMap::new();
    for book in books.iter().filter(|b| b.seconds > 0) {
        let (key, name) = match book.item_id {
            Some(id) => (
                id.to_string(),
                item_titles
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| clean_series(book.series, book.title)),
            ),
            None => {
                let name = clean_series(book.series, book.title);
                (format!("ko:{name}"), name)
            }
        };
        let entry = line(&mut lines, key, name, book.item_id);
        entry.koreader += book.seconds;
        entry.seconds += book.seconds;
        entry.pages += book.pages;
        entry.books += 1;
    }
    for work in tm.iter().filter(|w| w.dated > 0 || w.cumulative > 0) {
        let (key, name) = match work.item_id {
            Some(id) => (
                id.to_string(),
                item_titles
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| work.title.to_string()),
            ),
            None => (format!("tm:{}", work.work_id), work.title.to_string()),
        };
        let entry = line(&mut lines, key, name, work.item_id);
        entry.tachimanga += work.dated;
        entry.seconds += work.dated;
        entry.tachimanga_cumulative += work.cumulative;
        if work.has_cover && entry.cover_work.is_none() {
            entry.cover_work = Some(work.work_id.to_string());
        }
    }
    let mut works: Vec<WorkLine> = lines.into_values().collect();
    for w in &mut works {
        w.history = w.koreader + w.tachimanga_cumulative;
        w.undated = w.tachimanga_cumulative.saturating_sub(w.tachimanga);
        w.dated_beyond_cumulative = w.tachimanga.saturating_sub(w.tachimanga_cumulative);
    }
    works.sort_by(|a, b| b.seconds.cmp(&a.seconds).then_with(|| a.key.cmp(&b.key)));
    Breakdown {
        dated_total: works.iter().map(|w| w.seconds).sum(),
        history_total: works.iter().map(|w| w.history).sum(),
        undated_total: works.iter().map(|w| w.undated).sum(),
        works,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book<'a>(
        title: &'a str,
        series: &'a str,
        seconds: u64,
        item: Option<&'a str>,
    ) -> KoBook<'a> {
        KoBook {
            title,
            series,
            seconds,
            pages: 10,
            item_id: item,
        }
    }

    #[test]
    fn merges_by_library_item_series_and_keeps_history_apart_from_dated_time() {
        let titles = HashMap::from([("i1".to_string(), "Alpha".to_string())]);
        let books = [
            book("Alpha T1", "Alpha #1", 600, Some("i1")),
            book("Beta T1", "Beta #1", 300, None),
            book("Beta T2", "Beta #2", 300, None),
            book("Gamma", "N/A", 100, None),
        ];
        let tm = [
            TmWork {
                work_id: "w1",
                title: "Alpha (src)",
                dated: 1000,
                cumulative: 4000,
                item_id: Some("i1"),
                has_cover: true,
            },
            TmWork {
                work_id: "w2",
                title: "Delta",
                dated: 50,
                cumulative: 20,
                item_id: None,
                has_cover: true,
            },
            TmWork {
                work_id: "w3",
                title: "Old",
                dated: 0,
                cumulative: 900,
                item_id: None,
                has_cover: false,
            },
        ];
        let out = build(&books, &tm, &titles);
        let by = |k: &str| out.works.iter().find(|w| w.key == k).unwrap();
        let alpha = by("i1");
        assert_eq!(
            (
                alpha.name.as_str(),
                alpha.seconds,
                alpha.koreader,
                alpha.tachimanga
            ),
            ("Alpha", 1600, 600, 1000)
        );
        // History = reader + cumulative, never + dated.
        assert_eq!((alpha.history, alpha.undated), (4600, 3000));
        let beta = by("ko:Beta");
        assert_eq!((beta.seconds, beta.books, beta.pages), (600, 2, 20));
        assert!(out.works.iter().any(|w| w.key == "ko:Gamma"));
        let delta = by("tm:w2");
        assert_eq!(
            (delta.dated_beyond_cumulative, delta.cover_work.as_deref()),
            (30, Some("w2"))
        );
        assert_eq!(by("tm:w3").history, 900, "cumulative-only work is kept");
        assert_eq!(out.dated_total, 1600 + 600 + 100 + 50);
        assert_eq!(out.history_total, 4600 + 600 + 100 + 20 + 900);
        assert_eq!(out.works[0].key, "i1", "most read first");
    }
}
