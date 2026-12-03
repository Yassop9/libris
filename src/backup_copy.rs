//! Copy of the library's book files to a folder chosen by the user (a backup disk). Incremental
//! (a file already there with the same size and date is skipped), verified (the copy is read back and
//! compared by SHA-256 before it replaces anything), and never destructive: a file that differs at the
//! destination is moved to `.remplaces/<date>/…`, files absent from the source are left alone.
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

const SKIPPED: [&str; 2] = [".DS_Store", "Thumbs.db"];
/// FAT/exFAT disks round dates to 2 s.
const DATE_SLACK: Duration = Duration::from_secs(2);

pub struct Source {
    pub name: String,
    pub path: PathBuf,
}

#[derive(Debug, Default, Clone, Serialize, PartialEq, Eq)]
pub struct CopyReport {
    /// Files seen in the sources.
    pub files: usize,
    pub copied: usize,
    pub unchanged: usize,
    /// Copied over a different file, the old one being kept under `.remplaces`.
    pub replaced: usize,
    pub bytes: u64,
    pub errors: Vec<String>,
}

fn hash_stream(
    mut reader: impl Read,
    mut sink: impl FnMut(&[u8]) -> std::io::Result<()>,
) -> std::io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let n = reader.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
        sink(&buffer[..n])?;
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

fn same_file(source: &fs::Metadata, target: &fs::Metadata) -> bool {
    let close = match (source.modified(), target.modified()) {
        (Ok(a), Ok(b)) => a
            .duration_since(b)
            .or_else(|_| b.duration_since(a))
            .is_ok_and(|d| d <= DATE_SLACK),
        _ => false,
    };
    source.len() == target.len() && close
}

fn contains(outer: &Path, inner: &Path) -> bool {
    inner.starts_with(outer)
}

/// Every regular file under `dir`, symbolic links ignored.
fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if kind.is_dir() {
            walk(&entry.path(), out);
        } else if kind.is_file()
            && !SKIPPED.contains(&name.as_str())
            && !name.ends_with(".libris-tmp")
        {
            out.push(entry.path());
        }
    }
}

fn copy_one(
    source: &Path,
    target: &Path,
    replaced_dir: &Path,
    rel: &Path,
    report: &mut CopyReport,
) -> Result<(), String> {
    let meta = fs::metadata(source).map_err(|e| e.to_string())?;
    let existing = fs::metadata(target).ok();
    if existing.as_ref().is_some_and(|t| same_file(&meta, t)) {
        report.unchanged += 1;
        return Ok(());
    }
    let parent = target.parent().ok_or("Chemin de destination invalide.")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let tmp = target.with_file_name(format!(
        ".{}.libris-tmp",
        target
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
    ));
    let result = (|| -> Result<(), String> {
        let io = |e: std::io::Error| e.to_string();
        let mut out = File::create(&tmp).map_err(io)?;
        let wanted = hash_stream(File::open(source).map_err(io)?, |chunk| {
            out.write_all(chunk)
        })
        .map_err(io)?;
        out.sync_all().map_err(io)?;
        drop(out);
        // Read the copy back: a full disk or a flaky USB cable shows up here, not later.
        let written = hash_stream(File::open(&tmp).map_err(io)?, |_| Ok(())).map_err(io)?;
        if written != wanted {
            return Err("la copie ne correspond pas à l’original".into());
        }
        if let Ok(modified) = meta.modified() {
            let _ = File::options()
                .write(true)
                .open(&tmp)
                .and_then(|f| f.set_modified(modified));
        }
        if existing.is_some() {
            let kept = replaced_dir.join(rel);
            fs::create_dir_all(kept.parent().ok_or("Chemin invalide.")?).map_err(io)?;
            fs::rename(target, &kept).map_err(io)?;
            report.replaced += 1;
        }
        fs::rename(&tmp, target).map_err(io)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    } else {
        report.copied += 1;
        report.bytes += meta.len();
    }
    result
}

/// Copies every source folder into `dest/<name>/…`. `progress` is called after each file.
pub fn copy_library(
    sources: &[Source],
    dest: &Path,
    stamp: &str,
    progress: &dyn Fn(&CopyReport),
) -> Result<CopyReport, String> {
    if !dest.is_dir() {
        return Err("Dossier de destination introuvable.".into());
    }
    let dest = dest.canonicalize().map_err(|e| e.to_string())?;
    let mut report = CopyReport::default();
    let mut used: Vec<String> = Vec::new();
    for source in sources {
        let Ok(root) = source.path.canonicalize() else {
            report
                .errors
                .push(format!("{} : dossier introuvable.", source.name));
            continue;
        };
        let mut name = crate::device::transfer::naming::sanitize(&source.name);
        if name.is_empty() || used.contains(&name) {
            let hash =
                hash_stream(root.to_string_lossy().as_bytes(), |_| Ok(())).unwrap_or_default();
            name = format!("{name}-{}", &hash[..6]);
        }
        used.push(name.clone());
        let target_root = dest.join(&name);
        // Never copy a folder into itself, nor onto the library.
        if contains(&root, &target_root) || contains(&target_root, &root) || contains(&root, &dest)
        {
            return Err(format!(
                "La destination est dans le dossier « {} » : choisis un autre dossier.",
                source.name
            ));
        }
        let mut files = Vec::new();
        walk(&root, &mut files);
        let replaced_dir = dest.join(".remplaces").join(stamp).join(&name);
        for file in files {
            report.files += 1;
            let rel = file.strip_prefix(&root).unwrap_or(&file).to_path_buf();
            if let Err(error) = copy_one(
                &file,
                &target_root.join(&rel),
                &replaced_dir,
                &rel,
                &mut report,
            ) {
                report.errors.push(format!("{} : {error}", rel.display()));
            }
            progress(&report);
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn copies_incrementally_verifies_and_never_deletes() {
        let base = crate::store::test_dir("copy-lib");
        let (src, dest) = (base.join("Livres"), base.join("disque"));
        fs::create_dir_all(&dest).unwrap();
        write(&src.join("a.epub"), "AAAA");
        write(&src.join("Saga/t1.cbz"), "BBBB");
        write(&src.join(".DS_Store"), "junk");
        let sources = [Source {
            name: "Livres".into(),
            path: src.clone(),
        }];
        let first = copy_library(&sources, &dest, "s1", &|_| {}).unwrap();
        assert_eq!((first.files, first.copied, first.unchanged), (2, 2, 0));
        assert_eq!(
            fs::read_to_string(dest.join("Livres/Saga/t1.cbz")).unwrap(),
            "BBBB"
        );
        assert!(!dest.join("Livres/.DS_Store").exists());
        let again = copy_library(&sources, &dest, "s2", &|_| {}).unwrap();
        assert_eq!((again.copied, again.unchanged), (0, 2), "incremental");
        // A changed source replaces the copy but the old copy is kept; deleted sources stay on the disk.
        write(&src.join("a.epub"), "AAAA-v2");
        fs::remove_file(src.join("Saga/t1.cbz")).unwrap();
        let third = copy_library(&sources, &dest, "s3", &|_| {}).unwrap();
        assert_eq!((third.copied, third.replaced), (1, 1));
        assert_eq!(
            fs::read_to_string(dest.join("Livres/a.epub")).unwrap(),
            "AAAA-v2"
        );
        assert_eq!(
            fs::read_to_string(dest.join(".remplaces/s3/Livres/a.epub")).unwrap(),
            "AAAA"
        );
        assert!(
            dest.join("Livres/Saga/t1.cbz").is_file(),
            "nothing is removed at the destination"
        );
        assert!(third.errors.is_empty());
    }

    #[test]
    fn refuses_a_destination_inside_the_library_and_leaves_no_temp_file() {
        let base = crate::store::test_dir("copy-lib-bad");
        let src = base.join("Livres");
        write(&src.join("a.epub"), "AAAA");
        let inside = src.join("Sauvegarde");
        fs::create_dir_all(&inside).unwrap();
        let sources = [Source {
            name: "Livres".into(),
            path: src.clone(),
        }];
        assert!(copy_library(&sources, &inside, "s", &|_| {}).is_err());
        assert!(copy_library(&sources, &base.join("absent"), "s", &|_| {}).is_err());
        let leftovers = fs::read_dir(&inside).unwrap().count();
        assert_eq!(leftovers, 0);
        // Two roots with the same name get distinct folders.
        let other = base.join("ailleurs/Livres");
        write(&other.join("b.epub"), "BB");
        let disk = base.join("disque");
        fs::create_dir_all(&disk).unwrap();
        let both = [
            Source {
                name: "Livres".into(),
                path: src,
            },
            Source {
                name: "Livres".into(),
                path: other,
            },
        ];
        let report = copy_library(&both, &disk, "s", &|_| {}).unwrap();
        assert_eq!(report.copied, 2);
        assert_eq!(fs::read_dir(&disk).unwrap().count(), 2);
    }
}
