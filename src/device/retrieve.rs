//! Reader -> Mac retrieval. The reader is only ever read: books are copied into a library root,
//! checked against the source, and an existing Mac file is never overwritten (replace = backup first).
use super::transfer::fsops::{copy_verified, safe_join, sha256};
use super::transfer::naming::key;
use crate::library::import::{self, Naming};
use crate::library::scanner::{scan_directory, BookFile};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Present,
    Different,
    Absent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Skip,
    KeepBoth,
    Replace,
}

#[derive(Debug, Serialize)]
pub struct Outcome {
    pub path: String,
    /// `copied`, `skipped` or `failed`.
    pub outcome: &'static str,
    pub message: String,
    pub destination: Option<String>,
}

pub struct MacFile {
    path: PathBuf,
    size: u64,
    name: String,
}

fn name_key(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = path.extension().unwrap_or_default().to_string_lossy();
    // NFD first: macOS/reader file names may be NFC or NFD; `key` then drops the combining marks.
    format!(
        "{}.{}",
        key(&stem.nfd().collect::<String>()),
        ext.to_lowercase()
    )
}

/// Every book file of the Mac library roots (metadata only; nothing is hashed here).
pub fn mac_index(roots: &[PathBuf]) -> Vec<MacFile> {
    let mut files = Vec::new();
    for root in roots {
        let Ok(scan) = scan_directory(root) else {
            continue;
        };
        for BookFile {
            relative_path,
            size_bytes,
            ..
        } in scan.files
        {
            let path = root.join(&relative_path);
            files.push(MacFile {
                name: name_key(&path),
                path,
                size: size_bytes,
            });
        }
    }
    files
}

/// `Present`: identical bytes (size, then SHA-256) somewhere on the Mac.
/// `Different`: same name but other content; returns that Mac file.
/// `full`: false = listing, metadata only (same name and size = present): no reads on the slow
/// USB reader; true = copy time, full SHA-256, authoritative.
pub fn classify(
    source: &Path,
    index: &[MacFile],
    full: bool,
) -> Result<(Status, Option<PathBuf>), String> {
    let size = fs::metadata(source).map_err(|e| e.to_string())?.len();
    let name = name_key(source);
    if !full {
        let same = index.iter().find(|f| f.size == size && f.name == name);
        if let Some(f) = same {
            return Ok((Status::Present, Some(f.path.clone())));
        }
    } else {
        let mut digest = None;
        for file in index.iter().filter(|f| f.size == size) {
            let wanted = match &digest {
                Some(d) => d,
                None => digest.insert(sha256(source).map_err(|e| e.to_string())?),
            };
            if sha256(&file.path).is_ok_and(|d| &d == wanted) {
                return Ok((Status::Present, Some(file.path.clone())));
            }
        }
    }
    Ok(match index.iter().find(|f| f.name == name) {
        Some(f) => (Status::Different, Some(f.path.clone())),
        None => (Status::Absent, None),
    })
}

/// Moves a Mac file under `<backup_root>/<stamp>/<root folder>/<relative path>`; never deletes data.
fn back_up(
    file: &Path,
    roots: &[PathBuf],
    backup_root: &Path,
    stamp: &str,
) -> Result<PathBuf, String> {
    let root = roots
        .iter()
        .find(|r| file.starts_with(r))
        .ok_or("Fichier hors des bibliothèques.")?;
    let rel = file.strip_prefix(root).map_err(|e| e.to_string())?;
    let top = root.file_name().unwrap_or_default();
    let target = backup_root.join(stamp).join(top).join(rel);
    let mut target = target;
    let mut n = 2;
    while target.exists() {
        target = super::transfer::fsops::numbered(&backup_root.join(stamp).join(top).join(rel), n);
        n += 1;
    }
    fs::create_dir_all(target.parent().ok_or("destination invalide")?)
        .map_err(|e| e.to_string())?;
    if fs::rename(file, &target).is_err() {
        // Another volume: verified copy, then the (backed-up) original may go.
        let digest = sha256(file).map_err(|e| e.to_string())?;
        copy_verified(file, &target, &digest)?;
        fs::remove_file(file).map_err(|e| e.to_string())?;
    }
    Ok(target)
}

/// Copies `items` (paths relative to the reader's `Livres` folder) into `dest`.
pub fn retrieve(
    livres: &Path,
    dest: &Path,
    mac_roots: &[PathBuf],
    backup_root: &Path,
    items: &[(String, Option<Decision>)],
) -> Vec<Outcome> {
    let index = mac_index(mac_roots);
    let stamp = super::transfer::fsops::timestamp();
    items
        .iter()
        .map(|(rel, decision)| {
            let done = |outcome, message: &str, destination| Outcome {
                path: rel.clone(),
                outcome,
                message: message.into(),
                destination,
            };
            match one(
                livres,
                dest,
                mac_roots,
                backup_root,
                &stamp,
                &index,
                rel,
                *decision,
            ) {
                Ok((outcome, message, destination)) => done(outcome, &message, destination),
                Err(message) => done("failed", &message, None),
            }
        })
        .collect()
}

type Done = (&'static str, String, Option<String>);

#[allow(clippy::too_many_arguments)]
fn one(
    livres: &Path,
    dest: &Path,
    mac_roots: &[PathBuf],
    backup_root: &Path,
    stamp: &str,
    index: &[MacFile],
    rel: &str,
    decision: Option<Decision>,
) -> Result<Done, String> {
    let source = safe_join(livres, rel)?;
    let name = source
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("Nom de fichier refusé.")?;
    if !source.is_file() {
        return Err("Fichier introuvable sur la liseuse.".into());
    }
    let (status, existing) = classify(&source, index, true)?;
    let mut note = String::new();
    let mut naming = Naming {
        keep_name: true,
        suffix: "",
    };
    match (status, decision) {
        (Status::Present, _) => return Ok(("skipped", "Déjà sur le Mac.".into(), None)),
        (Status::Different, None) => {
            return Err("Décision requise : un fichier différent existe.".into())
        }
        (Status::Different, Some(Decision::Skip)) => {
            return Ok((
                "skipped",
                "Ignoré (fichier différent sur le Mac).".into(),
                None,
            ))
        }
        (Status::Different, Some(Decision::KeepBoth)) => naming.suffix = " (Vivlio)",
        (Status::Different, Some(Decision::Replace)) => {
            let old = existing.ok_or("Fichier Mac introuvable.")?;
            let saved = back_up(&old, mac_roots, backup_root, stamp)?;
            note = format!(" Ancienne version sauvegardée : {}.", saved.display());
        }
        (Status::Absent, _) => {}
    }
    let expected = sha256(&source).map_err(|e| e.to_string())?;
    let mut input = File::open(&source).map_err(|e| e.to_string())?;
    let imported = import::import_with(dest, name, &mut input, import::MAX_BYTES, naming)?;
    let target = dest.join(&imported.relative_path);
    if sha256(&target).map_err(|e| e.to_string())? != expected {
        return Err("Vérification échouée : la copie diffère de l’original.".into());
    }
    let shown = imported.relative_path.to_string_lossy().into_owned();
    let message = if imported.skipped {
        "Déjà sur le Mac.".to_owned()
    } else {
        format!("Copié.{note}")
    };
    Ok((
        if imported.skipped {
            "skipped"
        } else {
            "copied"
        },
        message,
        Some(shown),
    ))
}

/// Records the batch in the journal; returns the per-outcome counts for the response.
pub fn log(data_dir: &Path, results: &[Outcome]) -> serde_json::Value {
    use crate::journal::{append, Detail, Status};
    let count = |kind| results.iter().filter(|r| r.outcome == kind).count();
    let (copied, failed) = (count("copied"), count("failed"));
    let status = match (copied, failed) {
        (_, 0) => Status::Success,
        (0, _) => Status::Failure,
        _ => Status::Partial,
    };
    let details = results
        .iter()
        .map(|r| Detail {
            path: r.path.clone(),
            outcome: r.outcome.into(),
            message: r.message.clone(),
        })
        .collect();
    let title = format!("Copie Vivlio vers Mac : {copied} livre(s) copié(s)");
    let _ = append(data_dir, "récupération", &title, status, details);
    serde_json::json!({"copied": copied, "failed": failed, "skipped": count("skipped")})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::test_dir;
    use std::time::SystemTime;

    fn put(dir: &Path, rel: &str, data: &[u8]) -> PathBuf {
        let path = dir.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, data).unwrap();
        path
    }

    struct Setup {
        livres: PathBuf,
        mac: PathBuf,
        backups: PathBuf,
    }

    fn setup(name: &str) -> Setup {
        let base = test_dir(name);
        let (livres, mac, backups) = (base.join("Livres"), base.join("Mac"), base.join("bk"));
        fs::create_dir_all(&livres).unwrap();
        fs::create_dir_all(&mac).unwrap();
        Setup {
            livres,
            mac,
            backups,
        }
    }

    fn run(s: &Setup, items: &[(&str, Option<Decision>)]) -> Vec<Outcome> {
        let items: Vec<_> = items.iter().map(|(p, d)| (p.to_string(), *d)).collect();
        retrieve(
            &s.livres,
            &s.mac,
            std::slice::from_ref(&s.mac),
            &s.backups,
            &items,
        )
    }

    #[test]
    fn classifies_present_different_absent() {
        let s = setup("retrieve-status");
        put(&s.mac, "Romans/Same.epub", b"same");
        put(&s.mac, "Romans/Diff.epub", b"mac version");
        let same = put(&s.livres, "Same.epub", b"same");
        let diff = put(&s.livres, "x/Diff.epub", b"reader version");
        let new = put(&s.livres, "New.epub", b"new");
        let index = mac_index(std::slice::from_ref(&s.mac));
        assert_eq!(classify(&same, &index, true).unwrap().0, Status::Present);
        let (status, existing) = classify(&diff, &index, true).unwrap();
        assert_eq!(status, Status::Different);
        assert!(existing.unwrap().ends_with("Romans/Diff.epub"));
        assert_eq!(classify(&new, &index, true).unwrap().0, Status::Absent);
    }

    #[test]
    fn copies_intact_keeps_name_and_never_touches_source() {
        let s = setup("retrieve-copy");
        let src = put(&s.livres, "Sous dossier/Mon Livre 7.PDF", b"%PDF-1.4 data");
        let before = (
            fs::read(&src).unwrap(),
            fs::metadata(&src).unwrap().modified().unwrap(),
        );
        let out = run(&s, &[("Sous dossier/Mon Livre 7.PDF", None)]);
        assert_eq!(out[0].outcome, "copied", "{}", out[0].message);
        let dest = out[0].destination.clone().unwrap();
        assert!(dest.ends_with("Mon Livre 7.PDF"), "{dest}");
        assert_eq!(fs::read(s.mac.join(&dest)).unwrap(), before.0);
        let after = (
            fs::read(&src).unwrap(),
            fs::metadata(&src).unwrap().modified().unwrap(),
        );
        assert_eq!(before, after);
        let _: SystemTime = after.1;
        // Second run: now present, nothing copied.
        assert_eq!(
            run(&s, &[("Sous dossier/Mon Livre 7.PDF", None)])[0].outcome,
            "skipped"
        );
    }

    #[test]
    fn conflict_decisions() {
        let s = setup("retrieve-conflict");
        let mac_file = put(&s.mac, "Livre.epub", b"mac");
        put(&s.livres, "Livre.epub", b"reader");
        // No decision: refused, nothing changes.
        assert_eq!(run(&s, &[("Livre.epub", None)])[0].outcome, "failed");
        assert_eq!(
            run(&s, &[("Livre.epub", Some(Decision::Skip))])[0].outcome,
            "skipped"
        );
        assert_eq!(fs::read(&mac_file).unwrap(), b"mac");
        let both = run(&s, &[("Livre.epub", Some(Decision::KeepBoth))]);
        assert_eq!(both[0].outcome, "copied");
        assert!(both[0]
            .destination
            .as_deref()
            .unwrap()
            .ends_with("Livre (Vivlio).epub"));
        assert_eq!(fs::read(&mac_file).unwrap(), b"mac");
        // Replace: the old Mac file ends up in the backups; the new one carries reader bytes.
        fs::remove_file(s.mac.join("À vérifier/Livre (Vivlio).epub")).ok();
        let rep = run(&s, &[("Livre.epub", Some(Decision::Replace))]);
        assert_eq!(rep[0].outcome, "copied", "{}", rep[0].message);
        let saved: Vec<_> = walk(&s.backups);
        assert_eq!(saved.len(), 1, "{saved:?}");
        assert_eq!(fs::read(&saved[0]).unwrap(), b"mac");
        assert_eq!(
            fs::read(s.mac.join(rep[0].destination.clone().unwrap())).unwrap(),
            b"reader"
        );
    }

    fn walk(dir: &Path) -> Vec<PathBuf> {
        let mut out = vec![];
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk(&p))
            } else {
                out.push(p)
            }
        }
        out
    }

    #[test]
    fn refuses_paths_outside_the_reader() {
        let s = setup("retrieve-traversal");
        put(s.livres.parent().unwrap(), "secret.epub", b"secret");
        for bad in ["../secret.epub", "/etc/hosts", "a/../../secret.epub", ""] {
            let out = run(&s, &[(bad, None)]);
            assert_eq!(out[0].outcome, "failed", "{bad}");
        }
        assert!(walk(&s.mac).is_empty());
    }

    #[test]
    fn writes_a_journal_entry() {
        let s = setup("retrieve-journal");
        put(&s.livres, "A.epub", b"a");
        let out = run(&s, &[("A.epub", None), ("../x.epub", None)]);
        let data = test_dir("retrieve-journal-data");
        let counts = log(&data, &out);
        assert_eq!(counts["copied"], 1);
        let entries = crate::journal::list(&data, 5).unwrap();
        assert_eq!(entries[0].kind, "récupération");
        assert_eq!(entries[0].details.len(), 2);
        assert_eq!(entries[0].status, crate::journal::Status::Partial);
    }

    #[test]
    fn quick_listing_matches_unicode_names_and_sizes() {
        let s = setup("retrieve-quick");
        put(&s.mac, "Pr\u{e9}f\u{e8}re.epub", b"same bytes");
        put(&s.mac, "Other.epub", b"mac");
        let same = put(&s.livres, "Pre\u{301}fe\u{300}re.EPUB", b"same bytes");
        let diff = put(&s.livres, "other.epub", b"reader longer");
        let new = put(&s.livres, "New.epub", b"new");
        let index = mac_index(std::slice::from_ref(&s.mac));
        assert_eq!(classify(&same, &index, false).unwrap().0, Status::Present);
        assert_eq!(classify(&diff, &index, false).unwrap().0, Status::Different);
        assert_eq!(classify(&new, &index, false).unwrap().0, Status::Absent);
        // Other size, NFD name: matched by name, as different.
        let other = put(
            &s.livres,
            "x/Pre\u{301}fe\u{300}re.epub",
            b"diff bytes longer",
        );
        assert_eq!(
            classify(&other, &index, false).unwrap().0,
            Status::Different
        );
    }

    /// Read-only timing on the real reader: `LIBRIS_ROOTS=/a:/b cargo test real_reader -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_reader_listing_time() {
        let livres = Path::new("/Volumes/Vivlio/Livres");
        let Some(roots) = std::env::var_os("LIBRIS_ROOTS") else {
            return;
        };
        let t = std::time::Instant::now();
        let roots: Vec<PathBuf> = std::env::split_paths(&roots).collect();
        let index = mac_index(&roots);
        println!("mac index {:?}", t.elapsed());
        let scan = scan_directory(livres).unwrap();
        println!("reader scan {:?}", t.elapsed());
        let mut n = [0; 3];
        for f in &scan.files {
            match classify(&livres.join(&f.relative_path), &index, false)
                .unwrap()
                .0
            {
                Status::Present => n[0] += 1,
                Status::Different => n[1] += 1,
                Status::Absent => n[2] += 1,
            }
        }
        println!(
            "{} files, present/different/absent {n:?} in {:?}",
            scan.files.len(),
            t.elapsed()
        );
    }
}
