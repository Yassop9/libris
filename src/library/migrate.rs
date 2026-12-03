//! Moves a library root to another folder: verified copy of every file, never deletes the source.
use crate::device::transfer::fsops;
use crate::platform::Canonical;
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct Plan {
    pub files: u64,
    pub bytes: u64,
    /// Bytes still to write: files already present with the same size are not counted.
    pub needed_bytes: u64,
    pub free_bytes: Option<u64>,
    pub enough_space: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileResult {
    pub path: String,
    /// "copied", "skipped" (identical already there) or "failed".
    pub outcome: &'static str,
    pub message: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Progress {
    /// "idle", "running", "done" or "failed".
    pub state: String,
    pub root_id: String,
    pub destination: String,
    pub total_files: u64,
    pub done_files: u64,
    pub total_bytes: u64,
    pub done_bytes: u64,
    pub current: String,
    pub copied: u64,
    pub skipped: u64,
    pub failed: Vec<FileResult>,
    pub switched: bool,
    /// Folder that was copied from; kept until the user frees it.
    pub source: String,
    pub released: bool,
    pub error: Option<String>,
    pub updated: u64,
}

/// Regular files under `root`, as (relative path, size). Symlinks are ignored.
fn list_files(root: &Path) -> Result<Vec<(PathBuf, u64)>, String> {
    let mut found = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).map_err(|e| format!("{} : {e}", dir.display()))? {
            let entry = entry.map_err(|e| e.to_string())?;
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            if kind.is_dir() {
                stack.push(entry.path());
            } else if kind.is_file() {
                let size = entry.metadata().map_err(|e| e.to_string())?.len();
                let rel = entry
                    .path()
                    .strip_prefix(root)
                    .map_err(|e| e.to_string())?
                    .to_path_buf();
                found.push((rel, size));
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Checks the destination is an existing folder that does not overlap the source or any protected path.
pub fn validate(source: &Path, dest: &Path, protected: &[PathBuf]) -> Result<PathBuf, String> {
    let dest = dest
        .canonical()
        .map_err(|_| "Le dossier de destination est introuvable.".to_string())?;
    let source = source
        .canonical()
        .map_err(|_| "Le dossier source est introuvable (disque débranché ?).".to_string())?;
    if !dest.is_dir() || dest.parent().is_none() || dest == Path::new("/Volumes") {
        return Err("Choisis un dossier de destination précis.".into());
    }
    let overlaps = |other: &Path| dest.starts_with(other) || other.starts_with(&dest);
    if overlaps(&source) {
        return Err("La destination doit être en dehors du dossier actuel.".into());
    }
    if protected
        .iter()
        .any(|p| overlaps(&p.canonical().unwrap_or_else(|_| p.clone())))
    {
        return Err("Cette destination chevauche une autre source ou la liseuse.".into());
    }
    Ok(dest)
}

pub fn plan(source: &Path, dest: &Path) -> Result<Plan, String> {
    plan_with_space(source, dest, fs2::available_space(dest).ok())
}

fn plan_with_space(source: &Path, dest: &Path, free: Option<u64>) -> Result<Plan, String> {
    let files = list_files(source)?;
    let bytes = files.iter().map(|f| f.1).sum();
    let needed_bytes = files
        .iter()
        .filter(|(rel, size)| fs::metadata(dest.join(rel)).map_or(true, |m| m.len() != *size))
        .map(|f| f.1)
        .sum();
    Ok(Plan {
        files: files.len() as u64,
        bytes,
        needed_bytes,
        free_bytes: free,
        enough_space: free.is_some_and(|f| needed_bytes <= f),
    })
}

pub fn write_progress(path: &Path, progress: &Progress) {
    let mut progress = progress.clone();
    progress.updated = crate::store::now_secs();
    if let (Some(dir), Ok(text)) = (path.parent(), serde_json::to_vec(&progress)) {
        let _ = fs::create_dir_all(dir);
        let tmp = path.with_extension("json.tmp");
        if fs::write(&tmp, text).is_ok() {
            let _ = fs::rename(tmp, path);
        }
    }
}

/// Copies every file of `source` into `dest`; `on_progress` is called before and after each file.
pub fn run(
    source: &Path,
    dest: &Path,
    progress: &mut Progress,
    on_progress: &mut dyn FnMut(&Progress),
) {
    let free = fs2::available_space(dest).ok();
    run_with_space(source, dest, free, progress, on_progress)
}

fn fail(progress: &mut Progress, message: String, on: &mut dyn FnMut(&Progress)) {
    progress.state = "failed".into();
    progress.error = Some(message);
    on(progress);
}

fn run_with_space(
    source: &Path,
    dest: &Path,
    free: Option<u64>,
    progress: &mut Progress,
    on_progress: &mut dyn FnMut(&Progress),
) {
    let plan = match plan_with_space(source, dest, free) {
        Ok(plan) => plan,
        Err(e) => return fail(progress, e, on_progress),
    };
    if !plan.enough_space {
        let message = format!(
            "Espace insuffisant sur la destination : {} Mo nécessaires, {} Mo libres. Rien n’a été copié.",
            plan.needed_bytes.div_ceil(1_000_000),
            free.map_or(0, |f| f / 1_000_000)
        );
        return fail(progress, message, on_progress);
    }
    progress.state = "running".into();
    progress.total_files = plan.files;
    progress.total_bytes = plan.bytes;
    let files = match list_files(source) {
        Ok(files) => files,
        Err(e) => return fail(progress, e, on_progress),
    };
    for (rel, size) in files {
        progress.current = rel.to_string_lossy().into_owned();
        on_progress(progress);
        let (outcome, message) = copy_one(&source.join(&rel), &dest.join(&rel));
        match outcome {
            "copied" => progress.copied += 1,
            "skipped" => progress.skipped += 1,
            _ => progress.failed.push(FileResult {
                path: progress.current.clone(),
                outcome,
                message,
            }),
        }
        progress.done_files += 1;
        progress.done_bytes += size;
    }
    progress.current.clear();
    progress.state = if progress.failed.is_empty() {
        "done"
    } else {
        "failed"
    }
    .into();
    on_progress(progress);
}

fn copy_one(src: &Path, target: &Path) -> (&'static str, String) {
    if target.exists() {
        // Never overwrite: a different file at the same path needs a human decision.
        return if fsops::identical(src, target) {
            ("skipped", String::new())
        } else {
            (
                "failed",
                "Un fichier différent existe déjà à la destination.".into(),
            )
        };
    }
    let result = fsops::sha256(src)
        .map_err(|e| format!("Lecture impossible : {e}"))
        .and_then(|hash| fsops::copy_verified(src, target, &hash));
    match result {
        Ok(()) => ("copied", String::new()),
        Err(e) => ("failed", e),
    }
}

/// Before the old folder goes to the trash: every file in it must have a byte-identical copy
/// in the new one (macOS junk files excepted). Returns the number of bytes freed.
pub fn verify_release(source: &Path, dest: &Path) -> Result<u64, String> {
    let junk = |rel: &Path| {
        let name = rel
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        name == ".DS_Store" || name.starts_with("._") || name.ends_with(".part")
    };
    let mut missing = Vec::new();
    let mut bytes = 0;
    for (rel, size) in list_files(source)? {
        if junk(&rel) {
            continue;
        }
        bytes += size;
        if !fsops::identical(&source.join(&rel), &dest.join(&rel)) {
            missing.push(rel);
        }
    }
    match missing.first() {
        None => Ok(bytes),
        Some(first) => Err(format!(
            "{} fichier(s) n’ont pas de copie identique dans le nouveau dossier (ex. {}) : rien n’a été supprimé.",
            missing.len(),
            first.display()
        )),
    }
}

/// Points the root `id` at `new_path`; the id stays stable so notes and links keep working.
pub fn switch_root(
    roots: &mut [super::LibraryRoot],
    id: &str,
    new_path: PathBuf,
) -> Result<(), String> {
    let root = roots
        .iter_mut()
        .find(|r| r.id == id)
        .ok_or("Dossier introuvable dans les sources configurées.")?;
    root.path = new_path;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{LibraryRoot, RootKind};

    struct Tmp(PathBuf);
    impl Tmp {
        fn new() -> Self {
            static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let p = std::env::temp_dir().join(format!("libris-migrate-{}-{n}", std::process::id()));
            fs::create_dir_all(p.join("src/Serie")).unwrap();
            fs::create_dir_all(p.join("dst")).unwrap();
            fs::write(p.join("src/a.epub"), "AAAA").unwrap();
            fs::write(p.join("src/Serie/b.cbz"), "BBBBBB").unwrap();
            Self(p)
        }
        fn src(&self) -> PathBuf {
            self.0.join("src")
        }
        fn dst(&self) -> PathBuf {
            self.0.join("dst")
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn go(t: &Tmp, free: Option<u64>) -> Progress {
        let mut progress = Progress::default();
        run_with_space(&t.src(), &t.dst(), free, &mut progress, &mut |_| {});
        progress
    }

    #[test]
    fn copies_verifies_and_leaves_source_untouched() {
        let t = Tmp::new();
        let p = go(&t, Some(1 << 30));
        assert_eq!((p.state.as_str(), p.copied, p.skipped), ("done", 2, 0));
        assert_eq!(fs::read(t.dst().join("Serie/b.cbz")).unwrap(), b"BBBBBB");
        assert_eq!(fs::read(t.src().join("a.epub")).unwrap(), b"AAAA");
        assert!(!t.dst().join("a.epub.part").exists());
    }

    #[test]
    fn resume_skips_identical_and_refuses_to_overwrite_different() {
        let t = Tmp::new();
        fs::write(t.dst().join("a.epub"), "AAAA").unwrap();
        let p = go(&t, Some(1 << 30));
        assert_eq!((p.copied, p.skipped), (1, 1));
        fs::write(t.dst().join("a.epub"), "ZZZZ").unwrap();
        let p = go(&t, Some(1 << 30));
        assert_eq!(p.state, "failed");
        assert_eq!(p.failed.len(), 1);
        assert_eq!(fs::read(t.dst().join("a.epub")).unwrap(), b"ZZZZ");
    }

    #[test]
    fn release_requires_an_identical_copy_of_every_file() {
        let t = Tmp::new();
        assert!(verify_release(&t.src(), &t.dst())
            .unwrap_err()
            .contains("2 fichier(s)"));
        go(&t, Some(1 << 30));
        fs::write(t.src().join(".DS_Store"), "junk").unwrap();
        assert_eq!(verify_release(&t.src(), &t.dst()).unwrap(), 10);
        fs::write(t.dst().join("a.epub"), "AAAB").unwrap();
        assert!(verify_release(&t.src(), &t.dst())
            .unwrap_err()
            .contains("a.epub"));
    }

    #[test]
    fn insufficient_space_copies_nothing() {
        let t = Tmp::new();
        let p = go(&t, Some(5));
        assert_eq!(p.state, "failed");
        assert!(p.error.unwrap().contains("Espace insuffisant"));
        assert!(!t.dst().join("a.epub").exists());
    }

    #[test]
    fn plan_counts_and_validate_rejects_overlap() {
        let t = Tmp::new();
        let plan = plan_with_space(&t.src(), &t.dst(), Some(100)).unwrap();
        assert_eq!(
            (plan.files, plan.bytes, plan.needed_bytes, plan.enough_space),
            (2, 10, 10, true)
        );
        assert!(validate(&t.src(), &t.src().join("Serie"), &[]).is_err());
        assert!(validate(&t.src(), &t.0, &[]).is_err());
        assert!(validate(&t.src(), &t.dst(), &[]).is_ok());
        assert!(validate(&t.src(), &t.dst(), &[t.dst()]).is_err());
    }

    #[test]
    fn switch_changes_path_and_keeps_id() {
        let mut roots = vec![LibraryRoot::from_path(
            PathBuf::from("/old"),
            RootKind::External,
        )];
        switch_root(&mut roots, "/old", PathBuf::from("/new")).unwrap();
        assert_eq!(roots[0].id, "/old");
        assert_eq!(roots[0].path, Path::new("/new"));
        assert!(switch_root(&mut roots, "nope", PathBuf::from("/x")).is_err());
    }

    #[test]
    fn progress_file_is_written_and_readable() {
        let t = Tmp::new();
        let file = t.0.join("cache/migration.json");
        let progress = Progress {
            state: "running".into(),
            ..Default::default()
        };
        write_progress(&file, &progress);
        let v: serde_json::Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
        assert_eq!(v["state"], "running");
    }
}
