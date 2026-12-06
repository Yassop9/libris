//! Safe transfer of books to the reader (copy + verify) and removal from it (never without proof of a Mac copy).

pub(crate) mod fsops;
pub(crate) mod naming;
pub(crate) mod replace;
pub(crate) mod sent;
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
    /// Stopped on request; nothing partial is left on the reader.
    Cancelled,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileReport {
    pub source: PathBuf,
    /// Path relative to the device root, when one was chosen.
    pub destination: Option<String>,
    pub status: FileStatus,
    pub message: String,
}

#[cfg(test)]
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
    /// No identical Mac copy and the caller did not accept keeping it aside: nothing was touched.
    NeedsConfirmation,
}

/// Watches a running transfer: progress in, cancellation out.
pub trait Observer {
    fn cancelled(&self) -> bool {
        false
    }
    fn bytes(&self, _done: u64) {}
}

#[cfg(test)]
pub struct Silent;
#[cfg(test)]
impl Observer for Silent {}

#[cfg(test)]
pub fn send(device_root: &Path, items: &[TransferItem], policy: ConflictPolicy) -> TransferReport {
    if let Err(error) = check_space(device_root, items) {
        return refused(error);
    }
    let stamp = fsops::timestamp();
    let files = items
        .iter()
        .map(|item| send_item(device_root, item, policy, &stamp, &Silent))
        .collect();
    TransferReport { error: None, files }
}

#[cfg(test)]
fn refused(error: String) -> TransferReport {
    TransferReport {
        error: Some(error),
        files: vec![],
    }
}

/// Refuses the whole batch when it cannot fit; nothing is written.
pub fn check_space(root: &Path, items: &[TransferItem]) -> Result<(), String> {
    let free = fs2::available_space(root)
        .map_err(|e| format!("Espace libre illisible sur la liseuse : {e}"))?;
    check_fits(items, free)
}

fn check_fits(items: &[TransferItem], free: u64) -> Result<(), String> {
    let needed: u64 = items
        .iter()
        .filter_map(|i| std::fs::metadata(&i.source).ok())
        .map(|m| m.len())
        .sum();
    if needed > free {
        return Err(format!(
            "Espace insuffisant sur la liseuse : {} Mo nécessaires, {} Mo libres. Rien n'a été envoyé.",
            needed.div_ceil(1_000_000),
            free / 1_000_000
        ));
    }
    Ok(())
}

pub fn send_item(
    root: &Path,
    item: &TransferItem,
    policy: ConflictPolicy,
    stamp: &str,
    obs: &dyn Observer,
) -> FileReport {
    let rel = naming::dest_relative(item);
    let report = |dest: &Path, status, message: &str| FileReport {
        source: item.source.clone(),
        destination: Some(crate::platform::slash_path(dest)),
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
    let mut tick = |done| {
        obs.bytes(done);
        !obs.cancelled()
    };
    match fsops::copy_tracked(&item.source, &dest, &hash, &mut tick) {
        Ok(()) => report(rel, FileStatus::Copied, "Envoyé et vérifié"),
        Err(e) if e == fsops::CANCELLED => {
            report(rel, FileStatus::Cancelled, "Annulé : aucun fichier partiel")
        }
        Err(e) => report(rel, FileStatus::Failed, &format!("Échec de la copie : {e}")),
    }
}

fn locate_file(device_root: &Path, device_relative_path: &str) -> Result<PathBuf, String> {
    let path = fsops::safe_join(device_root, device_relative_path)?;
    if std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
        Ok(path)
    } else {
        Err(format!(
            "Fichier introuvable sur la liseuse : {device_relative_path}"
        ))
    }
}

/// Deletes a device file whose content is already proven safe elsewhere (see `remove`).
pub fn remove_proven(
    device_root: &Path,
    device_relative_path: &str,
) -> Result<RemoveOutcome, String> {
    let path = locate_file(device_root, device_relative_path)?;
    std::fs::remove_file(&path).map_err(|e| format!("Suppression impossible : {e}"))?;
    Ok(RemoveOutcome::Deleted)
}

/// Delete a device file only if a Mac copy has the same full SHA-256; otherwise set it aside,
/// but only when `allow_aside` (the explicit "it exists only on the reader" confirmation).
/// The sidecar (reading progress) is never touched.
pub fn remove(
    device_root: &Path,
    device_relative_path: &str,
    mac_copies: &[PathBuf],
    allow_aside: bool,
) -> Result<RemoveOutcome, String> {
    let path = locate_file(device_root, device_relative_path)?;
    if mac_copies.iter().any(|copy| fsops::identical(copy, &path)) {
        return remove_proven(device_root, device_relative_path);
    }
    if !allow_aside {
        return Ok(RemoveOutcome::NeedsConfirmation);
    }
    let moved = fsops::set_aside(device_root, &path, &fsops::timestamp())?;
    Ok(RemoveOutcome::SetAside {
        destination: moved.to_string_lossy().into_owned(),
    })
}
