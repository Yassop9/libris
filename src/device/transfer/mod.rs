//! Safe transfer of books to the reader (copy + verify) and removal from it (never without proof of a Mac copy).

pub(crate) mod fsops;
pub(crate) mod naming;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemKind {
    Manga,
    Novel,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferItem {
    pub source: PathBuf,
    pub kind: ItemKind,
    pub series: Option<String>,
    pub title: String,
    /// Volume number as text ("12", "7.5"); normalised to `T012` in the file name.
    pub volume: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConflictPolicy {
    Ignore,
    KeepBoth,
    Replace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum FileStatus {
    Copied,
    AlreadyPresent,
    Skipped,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileReport {
    pub source: PathBuf,
    /// Path relative to the device root, when one was chosen.
    pub destination: Option<String>,
    pub status: FileStatus,
    pub message: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct TransferReport {
    /// Set when the whole batch was refused (e.g. not enough space).
    pub error: Option<String>,
    pub files: Vec<FileReport>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum RemoveOutcome {
    Deleted,
    /// Moved (relative path) because no identical Mac copy was found.
    SetAside {
        destination: String,
    },
}

pub fn send(device_root: &Path, items: &[TransferItem], policy: ConflictPolicy) -> TransferReport {
    match fs2::available_space(device_root) {
        Ok(free) => send_with_space(device_root, items, policy, free),
        Err(e) => refused(format!("Espace libre illisible sur la liseuse : {e}")),
    }
}

fn refused(error: String) -> TransferReport {
    TransferReport {
        error: Some(error),
        files: vec![],
    }
}

fn send_with_space(
    root: &Path,
    items: &[TransferItem],
    policy: ConflictPolicy,
    free: u64,
) -> TransferReport {
    let needed: u64 = items
        .iter()
        .filter_map(|i| std::fs::metadata(&i.source).ok())
        .map(|m| m.len())
        .sum();
    if needed > free {
        return refused(format!(
            "Espace insuffisant sur la liseuse : {} Mo nécessaires, {} Mo libres. Rien n'a été envoyé.",
            needed.div_ceil(1_000_000),
            free / 1_000_000
        ));
    }
    let stamp = fsops::timestamp();
    let files = items
        .iter()
        .map(|item| send_one(root, item, policy, &stamp))
        .collect();
    TransferReport { error: None, files }
}

fn send_one(root: &Path, item: &TransferItem, policy: ConflictPolicy, stamp: &str) -> FileReport {
    let rel = naming::dest_relative(item);
    let report = |dest: &Path, status, message: &str| FileReport {
        source: item.source.clone(),
        destination: Some(dest.to_string_lossy().into_owned()),
        status,
        message: message.into(),
    };
    let hash = match fsops::sha256(&item.source) {
        Ok(h) => h,
        Err(e) => {
            return FileReport {
                source: item.source.clone(),
                destination: None,
                status: FileStatus::Failed,
                message: format!("Lecture impossible : {e}"),
            }
        }
    };
    let mut dest = root.join(&rel);
    if dest.exists() {
        if fsops::identical(&item.source, &dest) {
            return report(&rel, FileStatus::AlreadyPresent, "Déjà présent");
        }
        match policy {
            ConflictPolicy::Ignore => {
                return report(
                    &rel,
                    FileStatus::Skipped,
                    "Un autre fichier existe déjà : ignoré",
                )
            }
            ConflictPolicy::Replace => {
                if let Err(e) = fsops::set_aside(root, &dest, stamp) {
                    return report(&rel, FileStatus::Failed, &e);
                }
            }
            ConflictPolicy::KeepBoth => {
                let mut n = 2;
                while dest.exists() {
                    dest = fsops::numbered(&root.join(&rel), n);
                    n += 1;
                    if dest.exists() && fsops::identical(&item.source, &dest) {
                        let rel = dest.strip_prefix(root).unwrap_or(&dest);
                        return report(rel, FileStatus::AlreadyPresent, "Déjà présent");
                    }
                }
            }
        }
    }
    let rel = dest.strip_prefix(root).unwrap_or(&dest);
    match fsops::copy_verified(&item.source, &dest, &hash) {
        Ok(()) => report(rel, FileStatus::Copied, "Envoyé et vérifié"),
        Err(e) => report(rel, FileStatus::Failed, &format!("Échec de la copie : {e}")),
    }
}

/// Delete a device file only if a Mac copy has the same full SHA-256; otherwise set it aside.
pub fn remove(
    device_root: &Path,
    device_relative_path: &str,
    mac_copies: &[PathBuf],
) -> Result<RemoveOutcome, String> {
    let path = fsops::safe_join(device_root, device_relative_path)?;
    if !std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
        return Err(format!(
            "Fichier introuvable sur la liseuse : {device_relative_path}"
        ));
    }
    if mac_copies.iter().any(|copy| fsops::identical(copy, &path)) {
        std::fs::remove_file(&path).map_err(|e| format!("Suppression impossible : {e}"))?;
        return Ok(RemoveOutcome::Deleted);
    }
    let moved = fsops::set_aside(device_root, &path, &fsops::timestamp())?;
    Ok(RemoveOutcome::SetAside {
        destination: moved.to_string_lossy().into_owned(),
    })
}
