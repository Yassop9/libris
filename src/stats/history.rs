//! Libris's own archive of KOReader page views, so reading history survives a reset of the
//! reader's statistics. Tables mirror KOReader's names so the same queries read both.

use rusqlite::Connection;
use std::path::Path;

const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS book (
        id INTEGER PRIMARY KEY, key TEXT NOT NULL UNIQUE, title TEXT NOT NULL,
        authors TEXT NOT NULL, series TEXT NOT NULL, md5 TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS page_stat_data (
        id_book INTEGER NOT NULL, page INTEGER NOT NULL, start_time INTEGER NOT NULL,
        duration INTEGER NOT NULL, PRIMARY KEY (id_book, page, start_time));
    CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value INTEGER NOT NULL);";

/// Merges a KOReader database copy into the archive; returns the number of new page views.
/// Idempotent: a page view is identified by (book md5, page, start time), and a duration
/// seen again keeps the larger value instead of being added.
pub fn merge(
    history: &Path,
    snapshot: &Path,
    max_page_seconds: Option<u64>,
) -> rusqlite::Result<usize> {
    if let Some(parent) = history.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
    }
    let mut db = Connection::open(history)?;
    db.execute_batch(SCHEMA)?;
    db.execute("ATTACH DATABASE ?1 AS src", [snapshot.to_string_lossy()])?;
    let count = |db: &Connection| {
        db.query_row("SELECT COUNT(*) FROM main.page_stat_data", [], |row| {
            row.get::<_, i64>(0)
        })
    };
    let before = count(&db)?;
    let tx = db.transaction()?;
    // Books without md5 (rare) fall back to title + authors.
    tx.execute_batch(
        "CREATE TEMP TABLE keys AS
           SELECT id,
                  CASE WHEN COALESCE(md5, '') <> '' THEN 'md5:' || LOWER(md5)
                       ELSE 'title:' || COALESCE(title, '') || '|' || COALESCE(authors, '') END AS key,
                  COALESCE(title, '') AS title, COALESCE(authors, '') AS authors,
                  COALESCE(series, '') AS series, LOWER(COALESCE(md5, '')) AS md5
           FROM src.book;
         INSERT INTO main.book (key, title, authors, series, md5)
           SELECT key, title, authors, series, md5 FROM temp.keys WHERE true
           ON CONFLICT(key) DO UPDATE SET title = excluded.title, authors = excluded.authors,
                                          series = excluded.series;
         INSERT INTO main.page_stat_data (id_book, page, start_time, duration)
           SELECT b.id, p.page, p.start_time, MAX(p.duration, 0)
           FROM src.page_stat_data p JOIN temp.keys k ON k.id = p.id_book
           JOIN main.book b ON b.key = k.key WHERE true
           ON CONFLICT DO UPDATE SET duration = MAX(duration, excluded.duration);
         DROP TABLE temp.keys;",
    )?;
    if let Some(seconds) = max_page_seconds {
        tx.execute(
            "INSERT INTO meta VALUES ('max_sec', ?1) ON CONFLICT DO UPDATE SET value = excluded.value",
            [seconds as i64],
        )?;
    }
    tx.commit()?;
    Ok((count(&db)? - before) as usize)
}

/// `max_sec` last read from the reader's settings, if any.
pub fn max_page_seconds(db: &Connection) -> Option<u64> {
    db.query_row("SELECT value FROM meta WHERE key = 'max_sec'", [], |row| {
        row.get::<_, i64>(0)
    })
    .ok()
    .and_then(|value| u64::try_from(value).ok())
    .filter(|value| *value > 0)
}

#[cfg(test)]
mod tests {
    use super::merge;
    use rusqlite::Connection;
    use std::fs;
    use std::path::{Path, PathBuf};

    fn temp_dir() -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "libris-history-{}-{}",
            std::process::id(),
            crate::store::new_id()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn koreader_db(path: &Path, md5: &str, rows: &[(i64, i64, i64)]) {
        let db = Connection::open(path).unwrap();
        db.execute_batch(
            "CREATE TABLE book (id INTEGER PRIMARY KEY, title TEXT, authors TEXT, series TEXT, md5 TEXT);
             CREATE TABLE page_stat_data (id_book INTEGER, page INTEGER, start_time INTEGER, duration INTEGER, total_pages INTEGER);",
        )
        .unwrap();
        // A reset reader gives the same book another local id.
        db.execute(
            "INSERT INTO book VALUES (?1, 'Livre', 'A', '', ?2)",
            (rows.len() as i64 + 1, md5),
        )
        .unwrap();
        for (page, start, duration) in rows {
            db.execute(
                "INSERT INTO page_stat_data VALUES (?1, ?2, ?3, ?4, 100)",
                (rows.len() as i64 + 1, page, start, duration),
            )
            .unwrap();
        }
    }

    #[test]
    fn merge_is_idempotent_and_keeps_history_after_a_reset() {
        let dir = temp_dir();
        let history = dir.join("history.sqlite3");
        let old = dir.join("old.sqlite3");
        koreader_db(&old, "ABC", &[(1, 1000, 30), (2, 1100, 40)]);
        assert_eq!(merge(&history, &old, Some(90)).unwrap(), 2);
        assert_eq!(merge(&history, &old, None).unwrap(), 0);

        // After a KOReader reset only the new page view remains on the reader.
        let new = dir.join("new.sqlite3");
        koreader_db(&new, "abc", &[(2, 1100, 45), (3, 5000, 20)]);
        assert_eq!(merge(&history, &new, None).unwrap(), 1);

        let db = Connection::open(&history).unwrap();
        let (books, rows, total): (i64, i64, i64) = db
            .query_row(
                "SELECT (SELECT COUNT(*) FROM book), COUNT(*), SUM(duration) FROM page_stat_data",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!((books, rows, total), (1, 3, 30 + 45 + 20));
        assert_eq!(super::max_page_seconds(&db), Some(90));
        drop(db);
        fs::remove_dir_all(dir).unwrap();
    }
}
