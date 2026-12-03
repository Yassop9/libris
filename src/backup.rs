//! Backups of Libris data files under `<data_dir>/backups/<stamp>-<reason>/` with a SHA-256 manifest.
use crate::store;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Data that cannot be rebuilt: settings, notes, history, shelves, chosen covers, Tachimanga and
/// KOReader statistics, light-novel choices, connector settings. Caches (catalog, covers, integrity
/// hashes), installed plugins and the engine are rebuilt by Libris and left out. Relative names
/// use `/` on every system.
pub const DATA_FILES: [&str; 11] = [
    "config.json",
    "journal.json",
    "notes.json",
    "tachimanga.json",
    "shelves.json",
    "library-overrides.json",
    "cover-overrides.json",
    "suwayomi-access.json",
    "lightnovels/sources.json",
    "connectors/enabled.json",
    // KOReader page views archive (SQLite: copied as a consistent snapshot).
    "koreader-history.sqlite3",
];
/// Folders whose files are all part of a backup (one level): chosen cover images, custom connectors.
const DATA_DIRS: [&str; 2] = ["cover-overrides", "connectors"];
const KEEP_AUTOMATIC: usize = 30;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    Automatic,
    Manual,
    BeforeRestore,
}

impl Reason {
    fn slug(self) -> &'static str {
        match self {
            Reason::Automatic => "automatique",
            Reason::Manual => "manuel",
            Reason::BeforeRestore => "avant-restauration",
        }
    }
    fn keep(self) -> Option<usize> {
        match self {
            Reason::Automatic => Some(KEEP_AUTOMATIC),
            // Kept forever, like manual ones: they are the way back from a restore.
            Reason::BeforeRestore | Reason::Manual => None,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct FileInfo {
    pub size: u64,
    pub sha256: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct BackupInfo {
    pub id: String,
    pub created: u64,
    pub reason: Reason,
    pub files: BTreeMap<String, FileInfo>,
}

fn root(data_dir: &Path) -> PathBuf {
    data_dir.join("backups")
}

fn sha_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// UTC `YYYYMMDD-HHMMSS` (days-to-civil algorithm, no date crate).
pub fn stamp(secs: u64) -> String {
    let (days, rem) = ((secs / 86_400) as i64, secs % 86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

fn dir_of(data_dir: &Path, id: &str) -> Result<PathBuf, String> {
    let ok = !id.is_empty()
        && id.len() <= 64
        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if ok {
        Ok(root(data_dir).join(id))
    } else {
        Err("Identifiant de sauvegarde invalide.".into())
    }
}

/// Whether `name` (as written in a manifest) is something Libris backs up: never a path that
/// could leave the data folder.
fn known_name(name: &str) -> bool {
    if DATA_FILES.contains(&name) {
        return true;
    }
    let mut parts = name.split('/');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(dir), Some(file), None) => {
            DATA_DIRS.contains(&dir)
                && !file.is_empty()
                && !file.starts_with('.')
                && !file.ends_with(".lock")
                && !file.contains(['\\', ':'])
        }
        _ => false,
    }
}

/// Existing files to back up, in a stable order.
fn sources(data_dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = DATA_FILES
        .iter()
        .filter(|name| data_dir.join(name).is_file())
        .map(|name| name.to_string())
        .collect();
    for dir in DATA_DIRS {
        let Ok(entries) = fs::read_dir(data_dir.join(dir)) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = format!("{dir}/{}", entry.file_name().to_string_lossy());
            if entry.path().is_file() && known_name(&name) && !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names.sort();
    names
}

/// JSON stores are written under a lock; images and custom connector files are not.
fn is_locked_store(name: &str) -> bool {
    name.ends_with(".json")
        && (!name.contains('/')
            || name == "connectors/enabled.json"
            || name == "lightnovels/sources.json")
}

/// Consistent bytes of one data file (an SQLite database is snapshotted, WAL included).
fn read_source(data_dir: &Path, name: &str) -> Result<Vec<u8>, String> {
    let src = data_dir.join(name);
    let fail = |e: &dyn std::fmt::Display| format!("Lecture de {name} impossible : {e}");
    if name.ends_with(".sqlite3") {
        let temp = src.with_extension(format!("{}.snapshot", store::new_id()));
        let result = (|| {
            let db = rusqlite::Connection::open_with_flags(
                &src,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )
            .map_err(|e| fail(&e))?;
            db.execute("VACUUM INTO ?1", [temp.to_string_lossy()])
                .map_err(|e| fail(&e))?;
            fs::read(&temp).map_err(|e| fail(&e))
        })();
        let _ = fs::remove_file(&temp);
        return result;
    }
    if is_locked_store(name) {
        store::locked(&src, || fs::read(&src).map_err(|e| fail(&e)))
    } else {
        fs::read(&src).map_err(|e| fail(&e))
    }
}

fn manifest(data_dir: &Path, id: &str) -> Result<BackupInfo, String> {
    let bytes = fs::read(dir_of(data_dir, id)?.join("manifest.json"))
        .map_err(|_| "Sauvegarde introuvable ou sans manifeste.".to_string())?;
    serde_json::from_slice(&bytes).map_err(|_| "Manifeste de sauvegarde illisible.".to_string())
}

fn write_into(base: &Path, name: &str, bytes: &[u8]) -> Result<(), String> {
    let path = base.join(name);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Création de {} impossible : {e}", parent.display()))?;
    }
    store::write_atomic(&path, bytes)
}

pub fn create(data_dir: &Path, reason: Reason) -> Result<BackupInfo, String> {
    let created = store::now_secs();
    let base = format!("{}-{}", stamp(created), reason.slug());
    // Same-second collisions get a numeric suffix, which also keeps (created, id) ordering.
    let (id, dir) = (1..)
        .map(|n| {
            if n == 1 {
                base.clone()
            } else {
                format!("{base}-{n}")
            }
        })
        .map(|id| (root(data_dir).join(&id), id))
        .find(|(dir, _)| !dir.exists())
        .map(|(dir, id)| (id, dir))
        .ok_or("Identifiant indisponible.")?;
    fs::create_dir_all(&dir).map_err(|e| format!("Création de la sauvegarde impossible : {e}"))?;
    let mut files = BTreeMap::new();
    let res = (|| {
        for name in sources(data_dir) {
            let bytes = read_source(data_dir, &name)?;
            write_into(&dir, &name, &bytes)?;
            let info = FileInfo {
                size: bytes.len() as u64,
                sha256: sha_hex(&bytes),
            };
            files.insert(name, info);
        }
        let info = BackupInfo {
            id: id.clone(),
            created,
            reason,
            files,
        };
        let json = serde_json::to_vec_pretty(&info).map_err(|e| e.to_string())?;
        store::write_atomic(&dir.join("manifest.json"), &json)?;
        Ok(info)
    })();
    match res {
        Ok(info) => {
            purge(data_dir, reason);
            Ok(info)
        }
        Err(e) => {
            let _ = fs::remove_dir_all(&dir);
            Err(e)
        }
    }
}

fn purge(data_dir: &Path, reason: Reason) {
    let Some(keep) = reason.keep() else { return };
    if let Ok(all) = list(data_dir) {
        // `list` is newest first.
        for old in all.iter().filter(|b| b.reason == reason).skip(keep) {
            if let Ok(dir) = dir_of(data_dir, &old.id) {
                let _ = fs::remove_dir_all(dir);
            }
        }
    }
}

/// Valid backups, newest first; directories without a readable manifest are ignored.
pub fn list(data_dir: &Path) -> Result<Vec<BackupInfo>, String> {
    let Ok(entries) = fs::read_dir(root(data_dir)) else {
        return Ok(Vec::new());
    };
    let mut all: Vec<BackupInfo> = entries
        .flatten()
        .filter_map(|e| manifest(data_dir, e.file_name().to_str()?).ok())
        .collect();
    all.sort_by(|a, b| (b.created, &b.id).cmp(&(a.created, &a.id)));
    Ok(all)
}

/// Creates an Automatic backup unless one younger than 24 h exists; `None` when not due.
pub fn create_automatic_if_due(data_dir: &Path) -> Result<Option<BackupInfo>, String> {
    if sources(data_dir).is_empty() {
        return Ok(None);
    }
    let newest = list(data_dir)?
        .into_iter()
        .find(|b| b.reason == Reason::Automatic);
    match newest {
        Some(b) if store::now_secs().saturating_sub(b.created) < 24 * 3600 => Ok(None),
        _ => create(data_dir, Reason::Automatic).map(Some),
    }
}

/// Checks every file listed in the manifest; returns the manifest when intact.
pub fn verify(data_dir: &Path, id: &str) -> Result<BackupInfo, String> {
    let info = manifest(data_dir, id)?;
    let dir = dir_of(data_dir, id)?;
    if let Some(name) = info.files.keys().find(|name| !known_name(name)) {
        return Err(format!(
            "Sauvegarde invalide : {name} n’est pas un fichier de Libris."
        ));
    }
    let problems: Vec<String> = info
        .files
        .iter()
        .filter_map(|(name, expected)| match fs::read(dir.join(name)) {
            Err(_) => Some(format!("{name} manquant")),
            Ok(b) if b.len() as u64 != expected.size || sha_hex(&b) != expected.sha256 => {
                Some(format!("{name} corrompu"))
            }
            Ok(_) => None,
        })
        .collect();
    if problems.is_empty() {
        Ok(info)
    } else {
        Err(format!("Sauvegarde invalide : {}.", problems.join(", ")))
    }
}

/// Copies a verified backup to `dest/<id>/` (for a backup disk) and checks every copied file
/// against the manifest. Never overwrites: a folder of the same name makes it fail.
pub fn export(data_dir: &Path, id: &str, dest: &Path) -> Result<PathBuf, String> {
    let info = verify(data_dir, id)?;
    let from = dir_of(data_dir, id)?;
    let target = dest.join(id);
    if !dest.is_dir() || target.exists() {
        return Err("Dossier de destination introuvable ou sauvegarde déjà copiée.".into());
    }
    let result = (|| {
        for (name, expected) in &info.files {
            let bytes =
                fs::read(from.join(name)).map_err(|e| format!("Lecture de {name} : {e}"))?;
            write_into(&target, name, &bytes)?;
            let copy =
                fs::read(target.join(name)).map_err(|e| format!("Relecture de {name} : {e}"))?;
            if sha_hex(&copy) != expected.sha256 {
                return Err(format!(
                    "La copie de {name} ne correspond pas à l’original."
                ));
            }
        }
        let manifest = fs::read(from.join("manifest.json")).map_err(|e| e.to_string())?;
        write_into(&target, "manifest.json", &manifest)
    })();
    match result {
        Ok(()) => Ok(target),
        Err(error) => {
            let _ = fs::remove_dir_all(&target);
            Err(error)
        }
    }
}

/// Restores a verified backup after taking a BeforeRestore backup of the current state (kept
/// forever). `only_missing` leaves every existing file alone and brings back the absent ones.
/// Nothing is deleted: files created since the backup stay where they are.
pub fn restore(data_dir: &Path, id: &str, only_missing: bool) -> Result<BackupInfo, String> {
    let info = verify(data_dir, id)?;
    let safety = create(data_dir, Reason::BeforeRestore)?;
    let dir = dir_of(data_dir, id)?;
    for name in info.files.keys() {
        let dest = data_dir.join(name);
        if only_missing && dest.exists() {
            continue;
        }
        let bytes = fs::read(dir.join(name)).map_err(|e| format!("Lecture de {name} : {e}"))?;
        let write = || {
            write_into(data_dir, name, &bytes)?;
            // The old journal must not replay over a restored database.
            if name.ends_with(".sqlite3") {
                for suffix in ["-wal", "-shm"] {
                    let mut side = dest.clone().into_os_string();
                    side.push(suffix);
                    let _ = fs::remove_file(side);
                }
            }
            Ok(())
        };
        let done = if is_locked_store(name) {
            store::locked(&dest, write)
        } else {
            write()
        };
        done.map_err(|e| {
            format!(
                "{e} (état précédent conservé dans la sauvegarde {}).",
                safety.id
            )
        })?;
    }
    Ok(safety)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> PathBuf {
        let dir = store::test_dir("backup");
        fs::write(dir.join("config.json"), r#"{"a":1}"#).unwrap();
        fs::write(dir.join("notes.json"), "[]").unwrap();
        dir
    }

    #[test]
    fn automatic_backup_only_when_due() {
        let empty = crate::store::test_dir("backup-empty");
        assert!(create_automatic_if_due(&empty).unwrap().is_none());
        let dir = setup();
        assert!(create_automatic_if_due(&dir).unwrap().is_some());
        assert!(create_automatic_if_due(&dir).unwrap().is_none());
        // Age the existing backup past 24 h.
        let id = list(&dir).unwrap()[0].id.clone();
        let path = root(&dir).join(&id).join("manifest.json");
        let mut info = manifest(&dir, &id).unwrap();
        info.created -= 25 * 3600;
        fs::write(&path, serde_json::to_vec(&info).unwrap()).unwrap();
        assert!(create_automatic_if_due(&dir).unwrap().is_some());
    }

    #[test]
    fn stamp_format() {
        assert_eq!(stamp(1_000_000_000), "20010909-014640");
    }

    #[test]
    fn corrupt_backup_fails_verify_and_restore() {
        let dir = setup();
        let b = create(&dir, Reason::Manual).unwrap();
        assert_eq!(b.files.len(), 2);
        verify(&dir, &b.id).unwrap();
        fs::write(root(&dir).join(&b.id).join("config.json"), "x").unwrap();
        assert!(verify(&dir, &b.id).unwrap_err().contains("config.json"));
        assert!(restore(&dir, &b.id, false).is_err());
        assert_eq!(list(&dir).unwrap().len(), 1, "no safety backup on failure");
    }

    #[test]
    fn restore_round_trip_makes_before_restore_backup() {
        let dir = setup();
        let b = create(&dir, Reason::Manual).unwrap();
        fs::write(dir.join("config.json"), r#"{"a":2}"#).unwrap();
        let safety = restore(&dir, &b.id, false).unwrap();
        assert_eq!(safety.reason, Reason::BeforeRestore);
        assert_eq!(
            fs::read_to_string(dir.join("config.json")).unwrap(),
            r#"{"a":1}"#
        );
        let kept = fs::read_to_string(root(&dir).join(&safety.id).join("config.json")).unwrap();
        assert_eq!(kept, r#"{"a":2}"#);
    }

    #[test]
    fn retention_and_traversal() {
        let dir = setup();
        let manual = create(&dir, Reason::Manual).unwrap();
        for _ in 0..33 {
            create(&dir, Reason::Automatic).unwrap();
        }
        for _ in 0..12 {
            create(&dir, Reason::BeforeRestore).unwrap();
        }
        let all = list(&dir).unwrap();
        let count = |r| all.iter().filter(|b| b.reason == r).count();
        assert_eq!(count(Reason::Automatic), KEEP_AUTOMATIC);
        assert_eq!(
            count(Reason::BeforeRestore),
            12,
            "safety backups are never purged"
        );
        assert!(all.iter().any(|b| b.id == manual.id));
        for bad in ["../x", "..", "a/b", "", "a\\b", "."] {
            assert!(verify(&dir, bad).is_err(), "{bad}");
            assert!(restore(&dir, bad, false).is_err(), "{bad}");
        }
    }

    #[test]
    fn covers_every_data_file_and_restores_it_without_deleting_anything() {
        let dir = setup();
        fs::create_dir_all(dir.join("lightnovels")).unwrap();
        fs::create_dir_all(dir.join("cover-overrides")).unwrap();
        fs::create_dir_all(dir.join("connectors")).unwrap();
        fs::create_dir_all(dir.join("cache")).unwrap();
        for (name, text) in [
            ("shelves.json", "{\"s\":1}"),
            ("library-overrides.json", "{}"),
            ("cover-overrides.json", "{}"),
            ("suwayomi-access.json", "{}"),
            ("lightnovels/sources.json", "{\"disabled\":[]}"),
            ("connectors/enabled.json", "{}"),
            ("connectors/mine.json", "{\"id\":\"mine\"}"),
            ("cover-overrides/a.img", "PNGDATA"),
            ("cache/catalog.json", "rebuilt"),
        ] {
            fs::write(dir.join(name), text).unwrap();
        }
        let db = rusqlite::Connection::open(dir.join("koreader-history.sqlite3")).unwrap();
        db.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE t(x); INSERT INTO t VALUES (7);")
            .unwrap();
        let b = create(&dir, Reason::Manual).unwrap();
        for name in [
            "shelves.json",
            "lightnovels/sources.json",
            "connectors/mine.json",
            "cover-overrides/a.img",
            "koreader-history.sqlite3",
        ] {
            assert!(b.files.contains_key(name), "{name}");
        }
        assert!(
            !b.files.contains_key("cache/catalog.json"),
            "caches are rebuilt, not saved"
        );
        assert!(b.files.keys().all(|n| !n.ends_with(".lock")));
        verify(&dir, &b.id).unwrap();
        // The snapshot is a readable database holding the WAL content.
        let copy =
            rusqlite::Connection::open(root(&dir).join(&b.id).join("koreader-history.sqlite3"))
                .unwrap();
        assert_eq!(
            copy.query_row("SELECT x FROM t", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            7
        );
        drop(copy);
        // Damage the live data, add a newer file, then restore.
        fs::write(dir.join("shelves.json"), "{}").unwrap();
        fs::remove_file(dir.join("cover-overrides/a.img")).unwrap();
        fs::write(dir.join("cover-overrides/new.img"), "NEW").unwrap();
        db.execute("INSERT INTO t VALUES (8)", []).unwrap();
        drop(db);
        restore(&dir, &b.id, false).unwrap();
        assert_eq!(
            fs::read_to_string(dir.join("shelves.json")).unwrap(),
            "{\"s\":1}"
        );
        assert_eq!(
            fs::read_to_string(dir.join("cover-overrides/a.img")).unwrap(),
            "PNGDATA"
        );
        assert_eq!(
            fs::read_to_string(dir.join("cover-overrides/new.img")).unwrap(),
            "NEW"
        );
        let restored = rusqlite::Connection::open(dir.join("koreader-history.sqlite3")).unwrap();
        let rows: i64 = restored
            .query_row("SELECT COUNT(*) FROM t", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 1);
    }

    #[test]
    fn export_copies_a_backup_with_its_manifest_and_never_overwrites() {
        let dir = setup();
        let b = create(&dir, Reason::Manual).unwrap();
        let disk = store::test_dir("backup-export-disk");
        let target = export(&dir, &b.id, &disk).unwrap();
        assert_eq!(
            fs::read_to_string(target.join("config.json")).unwrap(),
            r#"{"a":1}"#
        );
        assert!(target.join("manifest.json").is_file());
        assert!(export(&dir, &b.id, &disk).is_err());
        assert!(export(&dir, &b.id, &disk.join("absent")).is_err());
    }

    #[test]
    fn restoring_only_missing_files_leaves_existing_ones_alone() {
        let dir = setup();
        let b = create(&dir, Reason::Manual).unwrap();
        fs::write(dir.join("config.json"), "{\"edited\":true}").unwrap();
        fs::remove_file(dir.join("notes.json")).unwrap();
        restore(&dir, &b.id, true).unwrap();
        assert_eq!(
            fs::read_to_string(dir.join("config.json")).unwrap(),
            "{\"edited\":true}"
        );
        assert_eq!(fs::read_to_string(dir.join("notes.json")).unwrap(), "[]");
    }

    #[test]
    fn a_manifest_naming_files_outside_the_backup_set_is_refused() {
        let dir = setup();
        let b = create(&dir, Reason::Manual).unwrap();
        let path = root(&dir).join(&b.id).join("manifest.json");
        for evil in [
            "../../secret",
            "/etc/passwd",
            "cover-overrides/../x",
            "other/file.json",
            "connectors/a/b",
        ] {
            let mut info = manifest(&dir, &b.id).unwrap();
            let file = info.files["config.json"].clone();
            info.files.insert(evil.to_string(), file);
            fs::write(&path, serde_json::to_vec(&info).unwrap()).unwrap();
            assert!(verify(&dir, &b.id).is_err(), "{evil}");
            assert!(restore(&dir, &b.id, false).is_err(), "{evil}");
        }
        assert_eq!(
            list(&dir).unwrap().len(),
            1,
            "no safety backup for a refused restore"
        );
    }
}
