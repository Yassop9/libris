//! A watched folder of `.tmb` backups: every backup not yet imported is read, oldest first, so the
//! newest value of each day wins. Read only; importing the same folder again changes nothing.
use super::{file_checksum, import, is_imported, read_backup};
use serde::Serialize;
use std::path::{Path, PathBuf};

const MAX_BACKUP_BYTES: u64 = 300 * 1024 * 1024;
/// Backups sit at most this deep below the chosen folder (iCloud nests them).
const MAX_DEPTH: usize = 3;

#[derive(Debug, Default, Serialize, PartialEq, Eq)]
pub struct FolderReport {
    pub found: usize,
    /// Backups read this time.
    pub imported: usize,
    pub new_works: usize,
    pub changed_days: usize,
    /// Backups still being downloaded by iCloud (`.name.tmb.icloud`).
    pub in_cloud: usize,
    pub errors: Vec<String>,
}

fn collect(dir: &Path, depth: usize, files: &mut Vec<PathBuf>, in_cloud: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_lowercase();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            if depth < MAX_DEPTH {
                collect(&path, depth + 1, files, in_cloud);
            }
        } else if kind.is_file() && name.ends_with(".tmb") && !name.starts_with("._") {
            files.push(path);
        } else if name.starts_with('.') && name.ends_with(".tmb.icloud") {
            // Real name: drop the leading dot and the `.icloud` suffix.
            let real = entry.file_name().to_string_lossy().into_owned();
            in_cloud.push(path.with_file_name(&real[1..real.len() - ".icloud".len()]));
        }
    }
}

/// Imports every new backup of `folder`; `store` is the Tachimanga store file (caller holds its lock).
pub fn import_folder(store: &Path, folder: &Path) -> Result<FolderReport, String> {
    if !folder.is_dir() {
        return Err("Dossier des sauvegardes introuvable.".into());
    }
    let mut files = Vec::new();
    let mut in_cloud = Vec::new();
    collect(folder, 0, &mut files, &mut in_cloud);
    // Asks macOS to fetch the file; it is imported on a later pass.
    #[cfg(target_os = "macos")]
    for path in &in_cloud {
        let _ = std::process::Command::new("brctl")
            .arg("download")
            .arg(path)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    let mut report = FolderReport {
        found: files.len(),
        in_cloud: in_cloud.len(),
        ..Default::default()
    };
    let mut readable = Vec::new();
    for path in files {
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let size = std::fs::metadata(&path).map_or(0, |m| m.len());
        if size > MAX_BACKUP_BYTES {
            report
                .errors
                .push(format!("{name} : sauvegarde trop volumineuse."));
            continue;
        }
        let read = file_checksum(&path).and_then(|sum| {
            // Known backups are not even opened.
            if is_imported(store, &sum)? {
                return Ok(None);
            }
            read_backup(&path).map(|backup| Some((backup, sum)))
        });
        match read {
            Ok(Some(found)) => readable.push(found),
            Ok(None) => {}
            Err(error) => report.errors.push(format!("{name} : {error}")),
        }
    }
    readable.sort_by_key(|(backup, _)| backup.created_at);
    for (backup, sum) in readable {
        let done = import(store, &backup, &sum)?;
        if !done.already_imported {
            report.imported += 1;
            report.new_works += done.new_works;
            report.changed_days += done.changed_days;
        }
    }
    Ok(report)
}
