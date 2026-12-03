//! Manual optimisation of a library EPUB: preview, copy next to the original, or replacement
//! that first keeps the original in a backup folder (restorable).
use super::book::{resolve, Book, Opened};
use super::{normalize_with, Options, Outcome, Report};
use crate::device::transfer::fsops;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Backup {
    pub id: String,
    pub created: u64,
    pub source_id: String,
    pub relative_path: PathBuf,
    /// Relative to the backups folder.
    pub file: PathBuf,
    pub original_sha256: String,
    pub optimized_sha256: String,
    pub restored_at: Option<u64>,
}

#[derive(Debug, Serialize)]
pub struct Preview {
    pub outcome: &'static str,
    pub reason: Option<String>,
    pub changes: Vec<String>,
    pub checks: Vec<String>,
    pub modified: Vec<String>,
    pub size_before: u64,
    pub size_after: u64,
    /// A modified chapter before / after, as standalone HTML (stylesheets inlined).
    pub sample: Option<Sample>,
}

#[derive(Debug, Serialize)]
pub struct Sample {
    pub document: String,
    pub before: String,
    pub after: String,
}

fn index_file(dir: &Path) -> PathBuf {
    dir.join("index.json")
}

pub fn backups(dir: &Path) -> Vec<Backup> {
    let mut all: Vec<Backup> = crate::store::read_json(&index_file(dir)).unwrap_or_default();
    all.reverse();
    all
}

fn outcome_name(o: &Outcome) -> (&'static str, Option<String>) {
    match o {
        Outcome::Normalized => ("optimisable", None),
        Outcome::AlreadyNormalized => ("deja_optimise", None),
        Outcome::NothingToDo => ("rien_a_faire", None),
        Outcome::NotApplicable(why) => ("non_applicable", Some(why.clone())),
    }
}

fn read_entry(path: &Path, name: &str) -> Option<String> {
    let Ok(Opened::Book(mut b)) = Book::open_with(path, true) else {
        return None;
    };
    String::from_utf8(b.read(name)?).ok()
}

/// Chapter as a standalone page: its stylesheets are inlined so it renders without the archive.
fn standalone(epub: &Path, doc: &str) -> Option<String> {
    let html = read_entry(epub, doc)?;
    let mut css = String::new();
    let mut rest = html.as_str();
    while let Some(i) = rest.find("<link") {
        let tag_end = rest[i..].find('>').map_or(rest.len(), |e| i + e);
        let tag = &rest[i..tag_end];
        if tag.to_lowercase().contains("stylesheet") {
            if let Some(h) = tag
                .split("href=")
                .nth(1)
                .and_then(|h| h.get(1..))
                .and_then(|h| h.split(['"', '\'']).next())
            {
                css.push_str(&read_entry(epub, &resolve(doc, h)).unwrap_or_default());
            }
        }
        rest = &rest[tag_end.min(rest.len())..];
    }
    let page: String = html.chars().take(400_000).collect();
    Some(match page.find("</head>") {
        Some(i) => format!("{}<style>{css}</style>{}", &page[..i], &page[i..]),
        None => format!("<style>{css}</style>{page}"),
    })
}

/// What optimising `input` would change. Nothing is kept on disk.
pub fn preview(input: &Path, opts: &Options, tmp_dir: &Path) -> Result<Preview, String> {
    fs::create_dir_all(tmp_dir).map_err(|e| e.to_string())?;
    let out = tmp_dir.join(format!("preview-{}.epub", crate::store::new_id()));
    let size_before = fs::metadata(input).map_err(|e| e.to_string())?.len();
    let result = normalize_with(input, &out, opts);
    let size_after = fs::metadata(&out).map_or(size_before, |m| m.len());
    let sample = result.as_ref().ok().and_then(|r| {
        let spine = match Book::open(input) {
            Ok(Opened::Book(b)) => b.spine.clone(),
            _ => vec![],
        };
        let doc = spine.iter().find(|d| r.modified.contains(d))?.clone();
        Some(Sample {
            before: standalone(input, &doc)?,
            after: standalone(&out, &doc)?,
            document: doc,
        })
    });
    let _ = fs::remove_file(&out);
    let r: Report = result?;
    let (outcome, reason) = outcome_name(&r.outcome);
    Ok(Preview {
        outcome,
        reason,
        changes: r.changes,
        checks: r.checks,
        modified: r.modified,
        size_before,
        size_after,
        sample,
    })
}

fn free_copy_name(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let mut candidate = path.with_file_name(format!("{stem} (optimisé).epub"));
    let mut n = 2;
    while candidate.exists() {
        candidate = path.with_file_name(format!("{stem} (optimisé {n}).epub"));
        n += 1;
    }
    candidate
}

/// Writes `<name> (optimisé).epub` beside the original (never overwrites anything).
pub fn save_copy(input: &Path, opts: &Options) -> Result<(Report, Option<PathBuf>), String> {
    let out = free_copy_name(input);
    let report = normalize_with(input, &out, opts)?;
    let made = (report.outcome == Outcome::Normalized).then_some(out);
    Ok((report, made))
}

/// Replaces `path` by its optimised version after keeping the original in `dir` (see [`restore`]).
pub fn replace_with_backup(
    path: &Path,
    dir: &Path,
    opts: &Options,
    source_id: &str,
    relative_path: &Path,
) -> Result<(Report, Option<Backup>), String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let id = crate::store::new_id();
    let tmp = dir.join(format!("tmp-{id}.epub"));
    let report = normalize_with(path, &tmp, opts)?;
    if report.outcome != Outcome::Normalized {
        return Ok((report, None));
    }
    let result = (|| {
        let original = fsops::sha256(path).map_err(|e| e.to_string())?;
        let optimized = fsops::sha256(&tmp).map_err(|e| e.to_string())?;
        let file = PathBuf::from(&id).join(path.file_name().ok_or("nom invalide")?);
        fsops::copy_verified(path, &dir.join(&file), &original)
            .map_err(|e| format!("Sauvegarde de l’original impossible : {e}"))?;
        fsops::copy_verified(&tmp, path, &optimized)
            .map_err(|e| format!("Remplacement impossible (l’original est intact) : {e}"))?;
        Ok::<_, String>(Backup {
            id: id.clone(),
            created: crate::store::now_secs(),
            source_id: source_id.into(),
            relative_path: relative_path.into(),
            file,
            original_sha256: original,
            optimized_sha256: optimized,
            restored_at: None,
        })
    })();
    let _ = fs::remove_file(&tmp);
    let backup = result?;
    let saved = backup.clone();
    crate::store::update_json(&index_file(dir), move |v: &mut Vec<Backup>| v.push(saved))?;
    Ok((report, Some(backup)))
}

/// Puts the saved original back. Refuses when the file changed since the optimisation, unless `force`.
pub fn restore(path: &Path, dir: &Path, id: &str, force: bool) -> Result<Backup, String> {
    let backup = backups(dir)
        .into_iter()
        .find(|b| b.id == id)
        .ok_or("Sauvegarde introuvable.")?;
    let saved = dir.join(&backup.file);
    if fsops::sha256(&saved).map_or(true, |h| h != backup.original_sha256) {
        return Err("La sauvegarde est altérée : restauration refusée.".into());
    }
    let current = fsops::sha256(path).map_err(|e| e.to_string())?;
    if current != backup.optimized_sha256 && !force {
        return Err(
            "Le fichier a été modifié depuis l’optimisation : confirme pour l’écraser.".into(),
        );
    }
    if current != backup.optimized_sha256 {
        // A newer file would be lost: keep it beside the backup.
        let keep = dir.join(&backup.id).join("avant-restauration.epub");
        fsops::copy_verified(path, &keep, &current)?;
    }
    fsops::copy_verified(&saved, path, &backup.original_sha256)?;
    let when = crate::store::now_secs();
    let id = id.to_string();
    crate::store::update_json(&index_file(dir), move |v: &mut Vec<Backup>| {
        if let Some(b) = v.iter_mut().find(|b| b.id == id) {
            b.restored_at = Some(when);
        }
    })?;
    Ok(backup)
}
