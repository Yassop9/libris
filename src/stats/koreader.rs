use super::summary::{summarize, Book, PageView, StatsSnapshot};
use rusqlite::{Connection, OpenFlags};
use std::fs;
use std::path::{Path, PathBuf};

/// KOReader's default for the statistics plugin's `max_sec` setting.
const DEFAULT_MAX_PAGE_SECONDS: u64 = 120;

/// Copies the reader's database, merges it into Libris's archive, then reads the archive.
pub fn read_snapshot(
    source: &Path,
    cache: &Path,
    history: &Path,
) -> rusqlite::Result<StatsSnapshot> {
    let max_page_seconds = max_page_seconds(source);
    let snapshot_path = make_snapshot(source, cache)?;
    super::history::merge(history, &snapshot_path, Some(max_page_seconds))?;
    read_history(history)
}

/// Merges another KOReader database copy (e.g. the old app's) without changing it.
pub fn import_copy(source: &Path, cache: &Path, history: &Path) -> rusqlite::Result<usize> {
    let snapshot_path = make_snapshot(source, cache)?;
    super::history::merge(history, &snapshot_path, None)
}

/// Statistics from the archive alone, e.g. while the reader is unplugged.
pub fn read_history(history: &Path) -> rusqlite::Result<StatsSnapshot> {
    let connection = Connection::open_with_flags(history, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let max_page_seconds =
        super::history::max_page_seconds(&connection).unwrap_or(DEFAULT_MAX_PAGE_SECONDS);

    let books = connection
        .prepare(
            "SELECT id, COALESCE(title, ''), COALESCE(authors, ''), COALESCE(series, ''),
                    LOWER(COALESCE(md5, '')) FROM book",
        )?
        .query_map([], |row| {
            Ok(Book {
                id: row.get(0)?,
                title: row.get(1)?,
                authors: row.get(2)?,
                series: row.get(3)?,
                md5: row.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    // Dates, hours and weekdays follow the Mac's local time zone (DST included), not UTC.
    let views = connection
        .prepare(
            "SELECT id_book, page, start_time, duration,
                    date(start_time, 'unixepoch', 'localtime'),
                    CAST(julianday(date(start_time, 'unixepoch', 'localtime')) AS INTEGER),
                    CAST(strftime('%H', start_time, 'unixepoch', 'localtime') AS INTEGER),
                    (CAST(strftime('%w', start_time, 'unixepoch', 'localtime') AS INTEGER) + 6) % 7
             FROM page_stat_data ORDER BY start_time",
        )?
        .query_map([], |row| {
            Ok(PageView {
                book_id: row.get(0)?,
                page: row.get(1)?,
                start_unix: row.get(2)?,
                seconds: (row.get::<_, i64>(3)?.max(0) as u64).min(max_page_seconds),
                date: row.get(4)?,
                day_number: row.get(5)?,
                hour: row.get(6)?,
                weekday: row.get(7)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let today = connection.query_row(
        "SELECT CAST(julianday(date('now', 'localtime')) AS INTEGER)",
        [],
        |row| row.get(0),
    )?;

    Ok(summarize(&views, books, today, max_page_seconds))
}

/// Copies the database and its WAL journal, so recent reading is included and the
/// reader's files are never opened by SQLite.
fn make_snapshot(source: &Path, cache: &Path) -> rusqlite::Result<PathBuf> {
    let io = |error: std::io::Error| rusqlite::Error::ToSqlConversionFailure(Box::new(error));
    if let Some(parent) = cache.parent() {
        fs::create_dir_all(parent).map_err(io)?;
    }
    for suffix in ["", "-wal", "-shm"] {
        match fs::remove_file(with_suffix(cache, suffix)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(io(error)),
            _ => {}
        }
    }
    fs::copy(source, cache).map_err(io)?;
    let wal = with_suffix(source, "-wal");
    if wal.is_file() {
        fs::copy(&wal, with_suffix(cache, "-wal")).map_err(io)?;
    }
    let connection = Connection::open(cache)?;
    connection.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
    Ok(cache.to_path_buf())
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Reads `max_sec` from KOReader's `settings.reader.lua`, next to the `settings` folder.
fn max_page_seconds(database: &Path) -> u64 {
    database
        .parent()
        .and_then(Path::parent)
        .and_then(|root| fs::read_to_string(root.join("settings.reader.lua")).ok())
        .and_then(|settings| {
            let after = settings.split("[\"max_sec\"]").nth(1)?;
            let value = after.trim_start().strip_prefix('=')?.trim_start();
            let digits: String = value.chars().take_while(char::is_ascii_digit).collect();
            digits.parse().ok()
        })
        .filter(|seconds| *seconds > 0)
        .unwrap_or(DEFAULT_MAX_PAGE_SECONDS)
}

#[cfg(test)]
mod tests {
    use super::read_snapshot;
    use rusqlite::Connection;
    use std::fs;
    use std::path::PathBuf;

    fn temp_dir() -> PathBuf {
        let nonce = crate::store::new_id();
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

        let stats = read_snapshot(&source, &cache, &dir.join("history.sqlite3")).unwrap();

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

    const SCHEMA: &str = "CREATE TABLE book (id INTEGER PRIMARY KEY, title TEXT, authors TEXT, series TEXT, md5 TEXT);
         CREATE TABLE page_stat_data (id_book INTEGER, page INTEGER, start_time INTEGER, duration INTEGER, total_pages INTEGER);
         INSERT INTO book VALUES (1, 'Livre', 'Auteur', '', '');";

    #[test]
    fn snapshot_includes_reading_still_in_the_wal_journal() {
        let dir = temp_dir();
        let source = dir.join("statistics.sqlite3");
        let connection = Connection::open(&source).unwrap();
        connection
            .execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;")
            .unwrap();
        connection.execute_batch(SCHEMA).unwrap();
        connection
            .execute(
                "INSERT INTO page_stat_data VALUES (1, 1, 1800000000, 30, 10)",
                [],
            )
            .unwrap();
        assert!(dir.join("statistics.sqlite3-wal").is_file());
        let original = fs::read(&source).unwrap();

        let stats = read_snapshot(
            &source,
            &dir.join("cache/copy.sqlite3"),
            &dir.join("history.sqlite3"),
        )
        .unwrap();

        assert_eq!(stats.total_seconds, 30);
        assert_eq!(fs::read(&source).unwrap(), original);
        drop(connection);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn days_split_at_local_midnight_and_long_pages_are_capped() {
        let dir = temp_dir();
        fs::create_dir_all(dir.join("settings")).unwrap();
        fs::write(
            dir.join("settings.reader.lua"),
            "return {\n    [\"statistics\"] = {\n        [\"max_sec\"] = 60,\n    },\n}\n",
        )
        .unwrap();
        let source = dir.join("settings/statistics.sqlite3");
        let connection = Connection::open(&source).unwrap();
        connection.execute_batch(SCHEMA).unwrap();
        let midnight: i64 = connection
            .query_row(
                "SELECT CAST(strftime('%s', date('now', 'localtime'), 'utc') AS INTEGER)",
                [],
                |row| row.get(0),
            )
            .unwrap();
        connection
            .execute(
                "INSERT INTO page_stat_data VALUES (1, 1, ?1, 900, 10), (1, 2, ?2, 20, 10)",
                [midnight - 1800, midnight + 1800],
            )
            .unwrap();
        drop(connection);

        let stats = read_snapshot(
            &source,
            &dir.join("cache/copy.sqlite3"),
            &dir.join("history.sqlite3"),
        )
        .unwrap();

        assert_eq!(stats.max_page_seconds, 60);
        assert_eq!(stats.total_seconds, 80);
        assert_eq!(stats.days.len(), 2);
        assert_eq!(stats.days[0].seconds, 20);
        assert_eq!(stats.days[1].seconds, 60);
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

        let stats = read_snapshot(&database, &cache, &cache_dir.join("history.sqlite3")).unwrap();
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
