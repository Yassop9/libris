//! Tidying of KOReader progress sidecars: finds misplaced and orphan `.sdr` folders and moves them
//! (never deletes: orphans are set aside in `Libris/mis-de-cote`, restorable).
use super::progress;
use super::sidecar::{self, Mode};
use super::transfer::fsops;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

const BOOK_EXTENSIONS: &[&str] = &[
    "epub", "cbz", "cbr", "zip", "pdf", "mobi", "azw3", "fb2", "djvu", "txt", "rtf",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Issue {
    /// Not where the chosen mode keeps it; can be moved.
    Misplaced,
    /// No book matches it any more (e.g. the book was removed): kept unless the user sets it aside.
    Orphan,
    /// Misplaced, but a sidecar already exists at the destination: left alone.
    Conflict,
}

#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    /// Relative to the reader's root, `/`-separated.
    pub path: String,
    pub location: Mode,
    pub book: Option<String>,
    pub issue: Issue,
    pub target: Option<String>,
    pub files: usize,
    pub size_bytes: u64,
    pub percent: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct Plan {
    pub current_mode: Mode,
    pub target_mode: Mode,
    pub well_placed: usize,
    pub entries: Vec<Entry>,
}

struct Found {
    dir: PathBuf,
    location: Mode,
    /// Book path without extension (doc/dir modes).
    stem: Option<PathBuf>,
    md5: Option<String>,
    extensions: Vec<String>,
}

fn slash(mount: &Path, path: &Path) -> String {
    crate::platform::slash_path(path.strip_prefix(mount).unwrap_or(path))
}

fn walk(base: &Path, dir: &Path, location: Mode, top: bool, out: &mut Vec<Found>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !entry.file_type().is_ok_and(|t| t.is_dir()) || name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if name.ends_with(".sdr") {
            let extensions = sidecar::metadata_files(&path)
                .iter()
                .filter_map(|f| {
                    let n = f.file_name()?.to_str()?;
                    Some(
                        n.strip_prefix("metadata.")?
                            .strip_suffix(".lua")?
                            .to_string(),
                    )
                })
                .collect();
            out.push(Found {
                stem: path.strip_prefix(base).ok().map(|r| r.with_extension("")),
                dir: path,
                location,
                md5: None,
                extensions,
            });
        } else if !(top && matches!(name.as_str(), "applications" | "Libris")) {
            walk(base, &path, location, false, out);
        }
    }
}

fn scan(mount: &Path) -> Vec<Found> {
    let mut found = vec![];
    walk(mount, mount, Mode::Doc, true, &mut found);
    let central = sidecar::koreader(mount).join("docsettings/mnt/ext1");
    walk(&central, &central, Mode::Dir, false, &mut found);
    let hashed = sidecar::koreader(mount).join("hashdocsettings");
    for bucket in fs::read_dir(&hashed).into_iter().flatten().flatten() {
        for entry in fs::read_dir(bucket.path()).into_iter().flatten().flatten() {
            let path = entry.path();
            let Some(md5) = path
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_suffix(".sdr"))
            else {
                continue;
            };
            found.push(Found {
                md5: Some(md5.to_string()),
                extensions: sidecar::metadata_files(&path)
                    .iter()
                    .filter_map(|f| {
                        let n = f.file_name()?.to_str()?;
                        Some(
                            n.strip_prefix("metadata.")?
                                .strip_suffix(".lua")?
                                .to_string(),
                        )
                    })
                    .collect(),
                dir: path,
                location: Mode::Hash,
                stem: None,
            });
        }
    }
    found
}

/// Fingerprint -> book path, for the hash mode (only built when needed: it reads each book's samples).
fn books_by_md5(mount: &Path) -> HashMap<String, PathBuf> {
    fn go(mount: &Path, dir: &Path, top: bool, out: &mut HashMap<String, PathBuf>) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            if kind.is_dir() {
                if !(top && matches!(name.as_str(), "applications" | "Libris")) {
                    go(mount, &path, false, out);
                }
            } else if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| BOOK_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
            {
                if let (Ok(rel), Some(md5)) =
                    (path.strip_prefix(mount), sidecar::md5_of(mount, &path))
                {
                    out.insert(md5, rel.to_path_buf());
                }
            }
        }
    }
    let mut out = HashMap::new();
    go(mount, mount, true, &mut out);
    out
}

fn measure(dir: &Path) -> (usize, u64, Option<f64>) {
    let (mut files, mut size) = (0, 0);
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        files += 1;
        size += e.metadata().map_or(0, |m| m.len());
    }
    let percent = sidecar::metadata_files(dir)
        .first()
        .and_then(|f| fs::read_to_string(f).ok())
        .and_then(|t| progress::parse_progress(&t).percent);
    (files, size, percent)
}

/// What would have to move for KOReader to keep sidecars in `target` mode. Changes nothing.
pub fn plan(mount: &Path, target: Mode) -> Plan {
    let found = scan(mount);
    let by_md5 = if target == Mode::Hash || found.iter().any(|f| f.location == Mode::Hash) {
        books_by_md5(mount)
    } else {
        HashMap::new()
    };
    let (mut entries, mut well_placed) = (vec![], 0);
    for f in found {
        let book: Option<PathBuf> = match (&f.stem, &f.md5) {
            (Some(stem), _) => f.extensions.iter().find_map(|ext| {
                let name = format!("{}.{ext}", stem.file_name()?.to_string_lossy());
                let rel = stem.with_file_name(name);
                mount.join(&rel).is_file().then_some(rel)
            }),
            (None, Some(md5)) => by_md5.get(md5).cloned(),
            _ => None,
        };
        let (files, size_bytes, percent) = measure(&f.dir);
        let make = |issue, target: Option<&Path>| Entry {
            path: slash(mount, &f.dir),
            location: f.location,
            book: book.as_ref().map(|b| crate::platform::slash_path(b)),
            issue,
            target: target.map(|t| slash(mount, t)),
            files,
            size_bytes,
            percent,
        };
        let Some(book) = &book else {
            entries.push(make(Issue::Orphan, None));
            continue;
        };
        let md5 = (target == Mode::Hash)
            .then(|| f.md5.clone().or_else(|| sidecar::md5_of(mount, book)))
            .flatten();
        match sidecar::sdr_path(mount, target, book, md5.as_deref()) {
            Some(want) if want == f.dir => well_placed += 1,
            Some(want) if want.exists() => entries.push(make(Issue::Conflict, Some(&want))),
            Some(want) => entries.push(make(Issue::Misplaced, Some(&want))),
            None => entries.push(make(Issue::Conflict, None)),
        }
    }
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    Plan {
        current_mode: sidecar::current_mode(mount),
        target_mode: target,
        well_placed,
        entries,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Move,
    Aside,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Op {
    pub path: String,
    pub action: Action,
}

#[derive(Debug, Serialize)]
pub struct OpResult {
    pub path: String,
    pub ok: bool,
    pub message: String,
}

/// Applies the chosen operations; each path must belong to a fresh plan (the client is never trusted).
pub fn apply(mount: &Path, target: Mode, ops: &[Op], stamp: &str) -> Vec<OpResult> {
    let plan = plan(mount, target);
    ops.iter()
        .map(|op| {
            let result = (|| -> Result<String, String> {
                let entry = plan
                    .entries
                    .iter()
                    .find(|e| e.path == op.path)
                    .ok_or("Dossier de progression inconnu ou déjà rangé.")?;
                let from = mount.join(&entry.path);
                match (op.action, entry.issue, &entry.target) {
                    (Action::Move, Issue::Misplaced, Some(to)) => {
                        sidecar::move_sdr(&from, &mount.join(to))?;
                        if let Some(parent) = from.parent() {
                            sidecar::prune_empty(mount, parent);
                        }
                        Ok("Déplacé".into())
                    }
                    (Action::Move, _, _) => Err("Rien à déplacer (conflit ou orphelin).".into()),
                    (Action::Aside, _, _) => {
                        let moved = fsops::set_aside(mount, &from, stamp)?;
                        if let Some(parent) = from.parent() {
                            sidecar::prune_empty(mount, parent);
                        }
                        Ok(format!("Mis de côté : {}", moved.display()))
                    }
                }
            })();
            match result {
                Ok(message) => OpResult {
                    path: op.path.clone(),
                    ok: true,
                    message,
                },
                Err(message) => OpResult {
                    path: op.path.clone(),
                    ok: false,
                    message,
                },
            }
        })
        .collect()
}
