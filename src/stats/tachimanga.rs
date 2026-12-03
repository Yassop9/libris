//! Lecture seule des sauvegardes Tachimanga (.tmb = zip { meta.json, contents.zip { tachimanga.db } }).
//!
//! Jour : on garde le jour tel que Tachimanga le stocke (entier AAAAMMJJ dans `Stats.day`, déjà calculé
//! dans le fuseau de l'iPhone) ; aucune conversion d'horodatage n'est faite, donc rien ne dépend du Mac.
//! Quantité : secondes de lecture par (œuvre, jour), comme l'ancien outil ; les chapitres lus ne sont
//! connus qu'en cumul par œuvre (Tachimanga ne les date pas par jour).

pub mod covers;
mod folder;
mod matching;
mod store;
#[cfg(test)]
mod tests;

use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

pub use folder::{import_folder, FolderReport};
pub use matching::{match_works, Candidate, Match, MatchKind, UserLinks};
#[cfg(test)]
pub use store::WorkTotal;
pub use store::{
    import, import_legacy, is_imported, latest_backup, remove_link, set_link, set_settings,
    settings, summary, works, Summary,
};

const MAX_DB_BYTES: u64 = 1 << 30;
// Tachiyomi tracker ids shared by Tachimanga.
const SYNC_MAL: i64 = 1;
const SYNC_ANILIST: i64 = 2;

/// Une œuvre ; `id` = "<source>|<url>", identifiant stable chez la source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Work {
    pub id: String,
    pub title: String,
    pub source_id: String,
    pub source_name: String,
    pub url: String,
    pub anilist_id: Option<i64>,
    pub mal_id: Option<i64>,
    pub chapters_read: u32,
    /// Adresse https de la couverture chez la source (jamais ouverte sans le client réseau protégé).
    #[serde(default)]
    pub cover_url: Option<String>,
    /// Cumul affiché par l'app (sans date) : ne s'additionne jamais entre sauvegardes.
    pub total_seconds: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayReading {
    pub work_id: String,
    /// AAAA-MM-JJ
    pub day: String,
    pub seconds: u64,
}

#[derive(Debug, Clone, Default)]
pub struct Backup {
    pub created_at: i64,
    pub works: Vec<Work>,
    pub days: Vec<DayReading>,
}

/// SHA-256 du fichier .tmb, à passer à [`import`].
pub fn file_checksum(path: &Path) -> Result<String, String> {
    crate::library::fingerprint::full_hash(path)
        .map_err(|error| format!("Lecture de la sauvegarde impossible : {error}"))
}

pub fn read_backup(path: &Path) -> Result<Backup, String> {
    let dir = TempDir::new()?;
    let created_at = read_created_at(path)?;
    let db_path = extract_db(path, &dir.0)?;
    let uri = format!("file:{}?immutable=1", db_path.display());
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI;
    let db = Connection::open_with_flags(uri, flags).map_err(db_error)?;
    let mut backup = read_db(&db).map_err(db_error)?;
    backup.created_at = created_at;
    Ok(backup)
}

fn db_error(error: rusqlite::Error) -> String {
    format!("Base Tachimanga illisible : {error}")
}

fn zip_error(error: impl std::fmt::Display) -> String {
    format!("Archive Tachimanga invalide : {error}")
}

fn read_created_at(path: &Path) -> Result<i64, String> {
    let file = File::open(path).map_err(zip_error)?;
    let mut zip = zip::ZipArchive::new(file).map_err(zip_error)?;
    let mut text = String::new();
    let mut meta = zip.by_name("meta.json").map_err(zip_error)?;
    meta.read_to_string(&mut text).map_err(zip_error)?;
    let json: serde_json::Value = serde_json::from_str(&text).map_err(zip_error)?;
    json["createAt"]
        .as_i64()
        .ok_or_else(|| zip_error("meta.json incomplet"))
}

fn extract_db(path: &Path, dir: &Path) -> Result<PathBuf, String> {
    let inner_path = dir.join("contents.zip");
    let mut outer =
        zip::ZipArchive::new(File::open(path).map_err(zip_error)?).map_err(zip_error)?;
    copy_entry(&mut outer, "contents.zip", &inner_path)?;
    let mut inner =
        zip::ZipArchive::new(File::open(&inner_path).map_err(zip_error)?).map_err(zip_error)?;
    let db_path = dir.join("tachimanga.db");
    copy_entry(&mut inner, "tachimanga.db", &db_path)?;
    Ok(db_path)
}

fn copy_entry(zip: &mut zip::ZipArchive<File>, name: &str, target: &Path) -> Result<(), String> {
    let entry = zip.by_name(name).map_err(zip_error)?;
    if entry.size() > MAX_DB_BYTES {
        return Err(zip_error(format!("{name} trop volumineux")));
    }
    let mut out = File::create(target).map_err(zip_error)?;
    io::copy(&mut entry.take(MAX_DB_BYTES), &mut out).map_err(zip_error)?;
    Ok(())
}

fn has_table(db: &Connection, name: &str) -> bool {
    db.query_row(
        "SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1",
        [name],
        |_| Ok(()),
    )
    .is_ok()
}

type Trackers = BTreeMap<i64, (Option<i64>, Option<i64>)>;

fn read_db(db: &Connection) -> rusqlite::Result<Backup> {
    let mut seconds_by_manga: BTreeMap<i64, BTreeMap<String, u64>> = BTreeMap::new();
    if has_table(db, "Stats") {
        read_stats(db, &mut seconds_by_manga)?;
    }
    let history = if has_table(db, "History") {
        read_history(db)?
    } else {
        BTreeMap::new()
    };
    let trackers = if has_table(db, "TrackRecord") {
        read_trackers(db)?
    } else {
        Trackers::new()
    };
    let mut ids = seconds_by_manga
        .keys()
        .chain(history.keys())
        .copied()
        .collect::<Vec<_>>();
    ids.sort_unstable();
    ids.dedup();
    let mut backup = Backup::default();
    for manga_id in ids {
        let Some(mut work) = read_work(db, manga_id)? else {
            continue;
        };
        work.total_seconds = history.get(&manga_id).copied().unwrap_or(0);
        (work.mal_id, work.anilist_id) = trackers.get(&manga_id).copied().unwrap_or_default();
        for (day, seconds) in seconds_by_manga.remove(&manga_id).unwrap_or_default() {
            backup.days.push(DayReading {
                work_id: work.id.clone(),
                day,
                seconds,
            });
        }
        backup.works.push(work);
    }
    Ok(backup)
}

fn read_stats(
    db: &Connection,
    out: &mut BTreeMap<i64, BTreeMap<String, u64>>,
) -> rusqlite::Result<()> {
    let mut stmt = db.prepare(
        "SELECT manga_id, day, SUM(read_duration) FROM Stats
         WHERE is_delete=0 AND read_duration>0 GROUP BY manga_id, day",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
        ))
    })?;
    for row in rows {
        let (manga_id, day, seconds) = row?;
        if let Some(day) = format_day(day) {
            out.entry(manga_id).or_default().insert(day, seconds as u64);
        }
    }
    Ok(())
}

fn format_day(day: i64) -> Option<String> {
    let text = day.to_string();
    (text.len() == 8).then(|| format!("{}-{}-{}", &text[..4], &text[4..6], &text[6..]))
}

fn read_history(db: &Connection) -> rusqlite::Result<BTreeMap<i64, u64>> {
    let mut stmt = db.prepare("SELECT manga_id, read_duration FROM History WHERE is_delete=0")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
    rows.map(|row| row.map(|(id, seconds)| (id, seconds.max(0) as u64)))
        .collect()
}

/// (mal_id, anilist_id) per manga.
fn read_trackers(db: &Connection) -> rusqlite::Result<Trackers> {
    let mut stmt =
        db.prepare("SELECT manga_id, sync_id, remote_id FROM TrackRecord WHERE is_delete=0")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
        ))
    })?;
    let mut out = Trackers::new();
    for row in rows {
        let (manga_id, sync, remote) = row?;
        let entry = out.entry(manga_id).or_default();
        match sync {
            SYNC_MAL => entry.0 = Some(remote),
            SYNC_ANILIST => entry.1 = Some(remote),
            _ => {}
        }
    }
    Ok(out)
}

fn has_column(db: &Connection, table: &str, column: &str) -> bool {
    db.prepare(&format!("PRAGMA table_info({table})"))
        .and_then(|mut stmt| {
            let names = stmt.query_map([], |r| r.get::<_, String>(1))?;
            Ok(names.flatten().any(|name| name == column))
        })
        .unwrap_or(false)
}

fn read_work(db: &Connection, manga_id: i64) -> rusqlite::Result<Option<Work>> {
    let thumbnail = if has_column(db, "Manga", "thumbnail_url") {
        "COALESCE(m.thumbnail_url, '')"
    } else {
        "''"
    };
    let mut stmt = db.prepare(&format!(
        "SELECT m.source, m.url, m.title, COALESCE(s.name, ''),
                (SELECT COUNT(*) FROM Chapter c WHERE c.manga=m.id AND c.read=1), {thumbnail}
         FROM Manga m LEFT JOIN Source s ON s.id=m.source WHERE m.id=?1"
    ))?;
    let mut rows = stmt.query_map([manga_id], |r| {
        let source: i64 = r.get(0)?;
        let url: String = r.get(1)?;
        Ok(Work {
            id: format!("{source}|{url}"),
            title: r.get(2)?,
            source_id: source.to_string(),
            source_name: r.get(3)?,
            url,
            anilist_id: None,
            mal_id: None,
            chapters_read: r.get::<_, i64>(4)?.max(0) as u32,
            cover_url: Some(r.get::<_, String>(5)?).filter(|u| u.starts_with("https://")),
            total_seconds: 0,
        })
    })?;
    rows.next().transpose()
}

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Result<Self, String> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir =
            std::env::temp_dir().join(format!("libris-tachimanga-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("Dossier temporaire impossible : {e}"))?;
        Ok(Self(dir))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
