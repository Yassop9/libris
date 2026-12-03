//! Replaces a book already on the reader (by its optimised or a newer version) without losing
//! the reading progress: the old file is set aside (restorable), the `.sdr` sidecars follow the
//! book in the three KOReader modes, and everything is checked afterwards.
use super::{fsops, Observer};
use crate::device::sidecar;
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Default, Serialize)]
pub struct ReplaceReport {
    /// New place of the book, relative to the reader.
    pub book: String,
    /// Where the previous file went (restorable), relative to the reader.
    pub aside: String,
    pub sidecars: Vec<String>,
    pub positions_moved: usize,
    pub statistics_updated: bool,
    pub notes: Vec<String>,
    pub verified: bool,
}

fn relative(rel: &str) -> Result<PathBuf, String> {
    let p = Path::new(rel);
    let ok = !rel.is_empty()
        && p.components().all(|c| matches!(c, Component::Normal(_)))
        && p.starts_with("Livres");
    ok.then(|| p.to_path_buf())
        .ok_or_else(|| format!("Chemin refusé (hors de Livres) : {rel}"))
}

fn same_extension(a: &Path, b: &Path) -> bool {
    let ext = |p: &Path| p.extension().map(|e| e.to_ascii_lowercase());
    ext(a) == ext(b)
}

/// `new_rel`: where the new file goes (default: where the old one was).
pub fn replace_book(
    mount: &Path,
    old_rel: &str,
    new_source: &Path,
    new_rel: Option<&str>,
    stamp: &str,
    obs: &dyn Observer,
) -> Result<ReplaceReport, String> {
    let old_book = relative(old_rel)?;
    let new_book = new_rel
        .map(relative)
        .transpose()?
        .unwrap_or(old_book.clone());
    let old = fsops::safe_join(mount, old_rel)?;
    if !fs::symlink_metadata(&old).is_ok_and(|m| m.is_file()) {
        return Err(format!("Fichier introuvable sur la liseuse : {old_rel}"));
    }
    if !same_extension(&old_book, &new_book) || !same_extension(&old_book, new_source) {
        return Err("Le nouveau fichier doit avoir le même format que l’ancien.".into());
    }
    let dest = mount.join(&new_book);
    if dest != old && dest.exists() {
        return Err("Un autre fichier occupe déjà la destination : rien n’est remplacé.".into());
    }
    let expected = fsops::sha256(new_source).map_err(|e| format!("Lecture impossible : {e}"))?;
    if fsops::sha256(&old).is_ok_and(|h| h == expected) && dest == old {
        return Err("Le fichier de la liseuse est déjà identique : rien à remplacer.".into());
    }
    let size = fs::metadata(new_source).map_err(|e| e.to_string())?.len();
    if fs2::available_space(mount).is_ok_and(|free| free < size) {
        return Err(
            "Espace insuffisant sur la liseuse (l’ancien fichier est conservé à côté).".into(),
        );
    }

    let old_md5 = sidecar::md5_of(mount, &old_book);
    let new_md5 = crate::library::fingerprint::koreader_partial_md5(new_source).ok();
    let sdrs = sidecar::existing(mount, &old_book, old_md5.as_deref());
    let is_epub = old_book
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("epub"));

    // Reading positions follow the content; if one cannot be found again, nothing is touched.
    let mut map: HashMap<String, String> = HashMap::new();
    if is_epub {
        let positions: Vec<String> = sdrs
            .iter()
            .flat_map(|(_, p)| sidecar::xpointers(p))
            .collect();
        if !positions.is_empty() {
            for (from, to) in crate::epub::positions::transpose(&old, new_source, &positions) {
                match to {
                    Some(to) => {
                        map.insert(from, to);
                    }
                    None => {
                        return Err(format!(
                            "Non remplacé : une position de lecture ({from}) est introuvable dans la nouvelle version. Ta lecture est gardée telle quelle."
                        ))
                    }
                }
            }
        }
    }
    map.retain(|a, b| a != b);
    let positions_moved = map.len();
    if let (Some(o), Some(n)) = (&old_md5, &new_md5) {
        if o != n {
            map.insert(o.clone(), n.clone());
        }
    }

    let part = fsops::part_path(&dest);
    let mut tick = |done| {
        obs.bytes(done);
        !obs.cancelled()
    };
    fsops::stage(new_source, &part, &expected, &mut tick)?;

    // Safety copies first: the progress folders and the statistics database.
    let stats = sidecar::koreader(mount).join("settings/statistics.sqlite3");
    let backups = (|| -> Result<(), String> {
        for (_, p) in &sdrs {
            sidecar::backup_into_aside(mount, p, stamp)?;
        }
        if map.keys().any(|k| k.len() == 32) && stats.is_file() {
            let dir = sidecar::aside_dir(mount, stamp).join("_statistiques");
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            fs::copy(&stats, dir.join("statistics.sqlite3")).map_err(|e| e.to_string())?;
        }
        Ok(())
    })();
    if let Err(e) = backups {
        let _ = fs::remove_file(&part);
        return Err(format!("Sauvegarde de la progression impossible : {e}"));
    }

    let aside = match fsops::set_aside(mount, &old, stamp) {
        Ok(a) => a,
        Err(e) => {
            let _ = fs::remove_file(&part);
            return Err(e);
        }
    };
    if let Err(e) = fs::rename(&part, &dest) {
        let _ = fs::remove_file(&part);
        return Err(match fs::rename(mount.join(&aside), &old) {
            Ok(()) => format!("Remplacement impossible, ancien fichier remis en place : {e}"),
            Err(_) => format!(
                "Remplacement impossible : {e}. L’ancien fichier est resté dans {} (Remettre en place).",
                crate::platform::slash_path(&aside)
            ),
        });
    }
    if let Some(dir) = dest.parent() {
        let name = dest
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let _ = fs::remove_file(dir.join(format!("._{name}")));
    }

    let mut report = ReplaceReport {
        book: crate::platform::slash_path(&new_book),
        aside: crate::platform::slash_path(&aside),
        positions_moved,
        ..Default::default()
    };
    let mut finals: Vec<PathBuf> = vec![];
    for (mode, from) in &sdrs {
        let want = sidecar::sdr_path(mount, *mode, &new_book, new_md5.as_deref());
        let target = match want {
            Some(w) if &w != from => match sidecar::move_sdr(from, &w) {
                Ok(()) => {
                    if let Some(parent) = from.parent() {
                        sidecar::prune_empty(mount, parent);
                    }
                    w
                }
                Err(e) => {
                    report.notes.push(format!(
                        "Progression laissée en place ({}) : {e}. Une sauvegarde est dans mis-de-cote.",
                        from.display()
                    ));
                    from.clone()
                }
            },
            _ => from.clone(),
        };
        if let Err(e) = sidecar::rewrite(&target, &map) {
            report
                .notes
                .push(format!("Progression non mise à jour : {e}"));
        }
        report.sidecars.push(crate::platform::slash_path(
            target.strip_prefix(mount).unwrap_or(&target),
        ));
        finals.push(target);
    }
    if let (Some(o), Some(n)) = (&old_md5, &new_md5) {
        if o != n && stats.is_file() {
            report.statistics_updated = rusqlite::Connection::open(&stats)
                .and_then(|db| db.execute("UPDATE book SET md5 = ?1 WHERE md5 = ?2", [n, o]))
                .map_err(|e| {
                    report
                        .notes
                        .push(format!("Statistiques non mises à jour : {e}"))
                })
                .is_ok();
        }
    }

    // Verified afterwards: content, sidecars present, no stale fingerprint left.
    let mut problems = vec![];
    if fsops::sha256(&dest).map_or(true, |h| h != expected) {
        problems.push("le fichier écrit ne correspond pas à la source".to_string());
    }
    for dir in &finals {
        if !dir.is_dir() {
            problems.push(format!("progression absente : {}", dir.display()));
        }
        if let Some(old) = old_md5.as_ref().filter(|o| Some(*o) != new_md5.as_ref()) {
            let stale = sidecar::metadata_files(dir)
                .iter()
                .any(|f| fs::read_to_string(f).is_ok_and(|t| t.contains(&format!("\"{old}\""))));
            if stale {
                problems.push("l’ancienne empreinte est restée dans la progression".into());
            }
        }
    }
    report.verified = problems.is_empty();
    report.notes.extend(problems);
    Ok(report)
}
