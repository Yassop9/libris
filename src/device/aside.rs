//! `Libris/mis-de-cote` on the reader: everything Libris replaced, removed or tidied is kept here,
//! one folder per operation, mirroring the original paths so it can be put back.
use super::transfer::fsops;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

const SHOWN: usize = 40;

#[derive(Debug, Serialize)]
pub struct Group {
    pub id: String,
    pub files: usize,
    pub size_bytes: u64,
    /// First files, relative to the reader (`/`-separated).
    pub sample: Vec<String>,
}

fn root(mount: &Path) -> PathBuf {
    mount.join("Libris/mis-de-cote")
}

/// Files of a group that can be restored (top-level folders starting with `_` are backups only).
fn files_of(group: &Path) -> Vec<(PathBuf, PathBuf)> {
    fn go(base: &Path, dir: &Path, out: &mut Vec<(PathBuf, PathBuf)>) {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = e.path();
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                if !(dir == base && e.file_name().to_string_lossy().starts_with('_')) {
                    go(base, &path, out);
                }
            } else if let Ok(rel) = path.strip_prefix(base) {
                out.push((path.clone(), rel.to_path_buf()));
            }
        }
    }
    let mut out = vec![];
    go(group, group, &mut out);
    out.sort();
    out
}

pub fn list(mount: &Path) -> Vec<Group> {
    let mut groups: Vec<Group> = fs::read_dir(root(mount))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| {
            let files = files_of(&e.path());
            Group {
                id: e.file_name().to_string_lossy().into_owned(),
                size_bytes: files
                    .iter()
                    .filter_map(|(p, _)| fs::metadata(p).ok())
                    .map(|m| m.len())
                    .sum(),
                sample: files
                    .iter()
                    .take(SHOWN)
                    .map(|(_, r)| crate::platform::slash_path(r))
                    .collect(),
                files: files.len(),
            }
        })
        .collect();
    groups.sort_by(|a, b| b.id.cmp(&a.id));
    groups
}

/// Puts every file of the group back at its original place. A file currently there is set aside
/// first (in a new group), so a restoration never destroys anything. Returns the restored paths.
pub fn restore(mount: &Path, id: &str) -> Result<Vec<String>, String> {
    if id.is_empty() || id.contains(['/', '\\']) || id.starts_with('.') {
        return Err("Identifiant refusé.".into());
    }
    let group = root(mount).join(id);
    if !group.is_dir() {
        return Err("Rien à restaurer : ce dossier n’existe plus.".into());
    }
    let stamp = format!("{}-restauration", fsops::timestamp());
    let mut restored = vec![];
    for (from, rel) in files_of(&group) {
        let to = mount.join(&rel);
        if rel
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            continue;
        }
        if to.exists() {
            fsops::set_aside(mount, &to, &stamp)?;
        }
        if let Some(dir) = to.parent() {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        fs::rename(&from, &to).map_err(|e| format!("Restauration impossible : {e}"))?;
        restored.push(crate::platform::slash_path(&rel));
    }
    prune(&group);
    Ok(restored)
}

/// Removes the group's emptied folders (never a file).
fn prune(dir: &Path) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            prune(&e.path());
        }
    }
    let _ = fs::remove_dir(dir);
}
