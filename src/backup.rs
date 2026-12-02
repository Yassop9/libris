//! Backups of Libris data files under `<data_dir>/backups/<stamp>-<reason>/` with a SHA-256 manifest.
use crate::store;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const DATA_FILES: [&str; 4] = [
    "config.json",
    "journal.json",
    "notes.json",
    "tachimanga.json",
];
const KEEP_AUTOMATIC: usize = 30;
const KEEP_BEFORE_RESTORE: usize = 10;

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
            Reason::BeforeRestore => Some(KEEP_BEFORE_RESTORE),
            Reason::Manual => None,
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
fn stamp(secs: u64) -> String {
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

fn manifest(data_dir: &Path, id: &str) -> Result<BackupInfo, String> {
    let bytes = fs::read(dir_of(data_dir, id)?.join("manifest.json"))
        .map_err(|_| "Sauvegarde introuvable ou sans manifeste.".to_string())?;
    serde_json::from_slice(&bytes).map_err(|_| "Manifeste de sauvegarde illisible.".to_string())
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
        for name in DATA_FILES {
            let src = data_dir.join(name);
            if !src.exists() {
                continue;
            }
            let bytes = store::locked(&src, || {
                fs::read(&src).map_err(|e| format!("Lecture de {name} impossible : {e}"))
            })?;
            store::write_atomic(&dir.join(name), &bytes)?;
            let info = FileInfo {
                size: bytes.len() as u64,
                sha256: sha_hex(&bytes),
            };
            files.insert(name.to_string(), info);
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
    if !DATA_FILES.iter().any(|name| data_dir.join(name).is_file()) {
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

/// Restores a verified backup after taking a BeforeRestore backup of the current state.
pub fn restore(data_dir: &Path, id: &str) -> Result<BackupInfo, String> {
    let info = verify(data_dir, id)?;
    let safety = create(data_dir, Reason::BeforeRestore)?;
    let dir = dir_of(data_dir, id)?;
    for name in info.files.keys() {
        let dest = data_dir.join(name);
        let bytes = fs::read(dir.join(name)).map_err(|e| format!("Lecture de {name} : {e}"))?;
        store::locked(&dest, || store::write_atomic(&dest, &bytes)).map_err(|e| {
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
        assert!(restore(&dir, &b.id).is_err());
        assert_eq!(list(&dir).unwrap().len(), 1, "no safety backup on failure");
    }

    #[test]
    fn restore_round_trip_makes_before_restore_backup() {
        let dir = setup();
        let b = create(&dir, Reason::Manual).unwrap();
        fs::write(dir.join("config.json"), r#"{"a":2}"#).unwrap();
        let safety = restore(&dir, &b.id).unwrap();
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
        assert_eq!(count(Reason::BeforeRestore), KEEP_BEFORE_RESTORE);
        assert!(all.iter().any(|b| b.id == manual.id));
        for bad in ["../x", "..", "a/b", "", "a\\b", "."] {
            assert!(verify(&dir, bad).is_err(), "{bad}");
            assert!(restore(&dir, bad).is_err(), "{bad}");
        }
    }
}
