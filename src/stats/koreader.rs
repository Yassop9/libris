use rusqlite::{backup::Backup, Connection, OpenFlags};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Serialize)]
pub struct StatsSnapshot {
    pub total_seconds: u64,
    pub total_pages: usize,
    pub books: Vec<BookStats>,
    pub days: Vec<DayStats>,
}

#[derive(Debug, Serialize)]
pub struct BookStats {
    pub title: String,
    pub authors: String,
    pub series: String,
    pub seconds: u64,
    pub pages: usize,
}

#[derive(Debug, Serialize)]
pub struct DayStats {
    pub date: String,
    pub seconds: u64,
    pub pages: usize,
}

pub fn read_snapshot(source: &Path, cache: &Path) -> rusqlite::Result<StatsSnapshot> {
    let snapshot_path = make_snapshot(source, cache)?;
    let connection = Connection::open_with_flags(&snapshot_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;

    let mut books = BTreeMap::<i64, BookStats>::new();
    {
        let mut query = connection.prepare(
            "SELECT id, COALESCE(title, ''), COALESCE(authors, ''), COALESCE(series, '') FROM book",
        )?;
        let rows = query.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                BookStats {
                    title: row.get(1)?,
                    authors: row.get(2)?,
                    series: row.get(3)?,
                    seconds: 0,
                    pages: 0,
                },
            ))
        })?;
        for row in rows {
            let (id, book) = row?;
            books.insert(id, book);
        }
    }

    let mut days = BTreeMap::<String, (u64, BTreeSet<(i64, i64)>)>::new();
    let mut seen_pages = BTreeSet::new();
    let mut total_seconds = 0u64;
    {
        let mut query = connection.prepare(
            "SELECT id_book, page, start_time, duration FROM page_stat_data ORDER BY start_time",
        )?;
        let rows = query.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })?;
        for row in rows {
            let (book_id, page, timestamp, duration) = row?;
            let seconds = duration.max(0) as u64;
            total_seconds = total_seconds.saturating_add(seconds);
            if let Some(book) = books.get_mut(&book_id) {
                book.seconds = book.seconds.saturating_add(seconds);
                if page > 0 && seen_pages.insert((book_id, page)) {
                    book.pages += 1;
                }
            }
            let day = unix_date(timestamp);
            let entry = days.entry(day).or_default();
            entry.0 = entry.0.saturating_add(seconds);
            if page > 0 {
                entry.1.insert((book_id, page));
            }
        }
    }

    let total_pages = seen_pages.len();
    let mut day_stats = days
        .into_iter()
        .map(|(date, (seconds, pages))| DayStats {
            date,
            seconds,
            pages: pages.len(),
        })
        .collect::<Vec<_>>();
    day_stats.sort_by(|left, right| right.date.cmp(&left.date));
    let mut book_stats = books.into_values().collect::<Vec<_>>();
    book_stats.sort_by(|left, right| {
        right
            .seconds
            .cmp(&left.seconds)
            .then_with(|| left.title.cmp(&right.title))
    });

    Ok(StatsSnapshot {
        total_seconds,
        total_pages,
        books: book_stats,
        days: day_stats,
    })
}

fn make_snapshot(source: &Path, cache: &Path) -> rusqlite::Result<PathBuf> {
    if let Some(parent) = cache.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
    }
    let source_uri = format!("file:{}?immutable=1", sqlite_uri_path(source));
    let source_connection = Connection::open_with_flags(
        source_uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )?;
    let mut destination = Connection::open(cache)?;
    Backup::new(&source_connection, &mut destination)?.run_to_completion(
        128,
        std::time::Duration::from_millis(10),
        None,
    )?;
    destination.close().map_err(|(_, error)| error)?;
    Ok(cache.to_path_buf())
}

fn sqlite_uri_path(path: &Path) -> String {
    path.to_string_lossy()
        .replace('%', "%25")
        .replace('?', "%3f")
        .replace('#', "%23")
}

fn unix_date(timestamp: i64) -> String {
    let days = timestamp.div_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::read_snapshot;
    use rusqlite::Connection;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir() -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("libris-stats-{}-{nonce}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn snapshot_aggregates_pages_and_preserves_the_source_database() {
        let dir = temp_dir();
        let source = dir.join("statistics.sqlite3");
        let cache = dir.join("cache/statistics.sqlite3");
        let connection = Connection::open(&source).unwrap();
        connection.execute_batch(
            "CREATE TABLE book (id INTEGER PRIMARY KEY, title TEXT, authors TEXT, series TEXT, md5 TEXT, total_read_time INTEGER, total_read_pages INTEGER);
             CREATE TABLE page_stat_data (id_book INTEGER, page INTEGER, start_time INTEGER, duration INTEGER, total_pages INTEGER);
             INSERT INTO book VALUES (1, 'Livre test', 'Auteur', 'Série', '', 90, 3);
             INSERT INTO page_stat_data VALUES (1, 1, 1800000000, 30, 10);
             INSERT INTO page_stat_data VALUES (1, 1, 1800000030, 20, 10);
             INSERT INTO page_stat_data VALUES (1, 2, 1800000900, 40, 10);",
        ).unwrap();
        drop(connection);
        let original = fs::read(&source).unwrap();

        let stats = read_snapshot(&source, &cache).unwrap();

        assert_eq!(stats.total_seconds, 90);
        assert_eq!(stats.total_pages, 2);
        assert_eq!(stats.books.len(), 1);
        assert_eq!(stats.books[0].title, "Livre test");
        assert_eq!(stats.days.len(), 1);
        assert_eq!(stats.days[0].seconds, 90);
        assert_eq!(stats.days[0].pages, 2);
        assert!(cache.is_file());
        assert_eq!(fs::read(&source).unwrap(), original);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[ignore = "requires a Vivlio mounted over USB; set LIBRIS_VIVLIO_PATH"]
    fn reads_the_mounted_vivlio_without_changing_its_data() {
        let root = PathBuf::from(std::env::var("LIBRIS_VIVLIO_PATH").expect("LIBRIS_VIVLIO_PATH"));
        let database = root.join("applications/koreader/settings/statistics.sqlite3");
        let cache_dir = temp_dir();
        let cache = cache_dir.join("statistics.sqlite3");
        let original = fs::read(&database).unwrap();

        let stats = read_snapshot(&database, &cache).unwrap();
        let plugins =
            crate::device::plugins::list_plugins(&root.join("applications/koreader")).unwrap();

        assert!(!stats.books.is_empty());
        assert!(!plugins.is_empty());
        assert!(plugins
            .iter()
            .any(|plugin| plugin.name == "hello" && !plugin.enabled));
        assert!(plugins
            .iter()
            .any(|plugin| plugin.name == "autodim" && plugin.enabled));
        assert!(plugins.iter().any(|plugin| plugin.name == "suwayomi"
            && plugin.repository.as_deref() == Some("https://github.com/LK4D4/suwayomi.koplugin")));
        assert_eq!(fs::read(&database).unwrap(), original);
        fs::remove_dir_all(cache_dir).unwrap();
    }
}
