//! File operations on books: move / rename inside the library roots, trash, and keeping the
//! metadata stored by path (overrides, chosen covers, integrity verdicts) attached to the book.
//! Nothing here deletes for good: the original is only ever sent to the system trash.
use super::overrides::{self, Locator};
use crate::platform::Canonical;
use std::fs;
use std::path::{Component, Path, PathBuf};

/// Sends a path to the system trash; injected so tests never touch the real one.
pub type Trasher<'a> = &'a dyn Fn(&Path) -> Result<(), String>;

const FORBIDDEN: &[char] = &['\\', '/', ':', '*', '?', '"', '<', '>', '|', '\0'];

fn clean_name(name: &str, extension: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty()
        || name.starts_with('.')
        || name
            .chars()
            .any(|c| FORBIDDEN.contains(&c) || c.is_control())
    {
        return Err(
            "Nom de fichier invalide (pas de / \\ : * ? \" < > |, ni de point au début).".into(),
        );
    }
    // The extension never changes: the format is decided by the file, not by its name.
    let own = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    Ok(if own.eq_ignore_ascii_case(extension) {
        name.to_owned()
    } else {
        format!("{name}.{extension}")
    })
}

/// True when `real` (a canonical path) stays inside `root`, reached through `inner` (`root`/…, not
/// resolved): under the root itself, or under the target of a folder link crossed on the way, as the
/// library scan follows them (e.g. `~/Mangas/Bibliotheque` -> an SSD).
pub fn inside_root(root: &Path, inner: &Path, real: &Path) -> bool {
    let Ok(base) = root.canonical() else {
        return false;
    };
    real.starts_with(&base)
        || inner
            .ancestors()
            .take_while(|p| p.starts_with(root) && *p != root)
            .filter(|p| {
                p.symlink_metadata()
                    .is_ok_and(|m| m.file_type().is_symlink())
            })
            .filter_map(|p| p.canonical().ok())
            .any(|target| real.starts_with(target))
}

/// The folder `root`/`folder` (`/` separators, empty = the root) after the confinement checks;
/// creates nothing. A link in the existing part of the path must not lead out of the root.
pub fn plan_folder(root: &Path, folder: &str) -> Result<PathBuf, String> {
    let mut target = root.to_path_buf();
    for part in folder
        .replace('\\', "/")
        .split('/')
        .map(str::trim)
        .filter(|p| !p.is_empty() && *p != ".")
    {
        if part == ".."
            || part.starts_with('.')
            || part
                .chars()
                .any(|c| FORBIDDEN.contains(&c) || c.is_control())
        {
            return Err(format!("Dossier refusé : « {part} »."));
        }
        target.push(part);
    }
    let existing = target.ancestors().find(|p| p.exists()).unwrap_or(root);
    let real = existing.canonical().map_err(|e| e.to_string())?;
    if !inside_root(root, existing, &real) {
        return Err("Dossier hors de la bibliothèque.".into());
    }
    if target
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return Err("Dossier refusé.".into());
    }
    Ok(target)
}

/// Where `source` would land in `root`/`folder`/`name`. Checks confinement and refuses to
/// overwrite; creates nothing. `folder` uses `/`; empty means the root itself.
pub fn plan_move(root: &Path, source: &Path, folder: &str, name: &str) -> Result<PathBuf, String> {
    let extension = source.extension().and_then(|e| e.to_str()).unwrap_or("");
    let name = clean_name(name, extension)?;
    let mut target = plan_folder(root, folder)?;
    target.push(name);
    if target.exists() {
        let same =
            crate::platform::Canonical::canonical(&target).ok() == Some(source.to_path_buf());
        if !same {
            return Err(
                "Un fichier porte déjà ce nom dans ce dossier : rien n’a été déplacé.".into(),
            );
        }
    }
    Ok(target)
}

/// Moves `source` to `target` (already planned). Same volume: instant rename. Otherwise the
/// file is copied, verified byte for byte, and only then is the original sent to the trash.
pub fn move_file(source: &Path, target: &Path, trash: Trasher) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Création du dossier impossible : {e}"))?;
    }
    if fs::rename(source, target).is_ok() {
        return Ok(());
    }
    copy_then_trash(source, target, trash)
}

/// The cross-volume way: verified copy, then the original goes to the trash. If the trash
/// refuses, the copy is removed and the original stays.
fn copy_then_trash(source: &Path, target: &Path, trash: Trasher) -> Result<(), String> {
    let mut partial = target.as_os_str().to_owned();
    partial.push(".libris-part");
    let partial = PathBuf::from(partial);
    let copied = fs::copy(source, &partial)
        .map_err(|e| e.to_string())
        .and_then(|_| {
            crate::device::transfer::fsops::identical(source, &partial)
                .then_some(())
                .ok_or_else(|| "copie différente de l’original".to_owned())
        });
    if let Err(error) = copied {
        let _ = fs::remove_file(&partial);
        return Err(format!(
            "Déplacement impossible, l’original est intact : {error}"
        ));
    }
    fs::rename(&partial, target).map_err(|e| {
        let _ = fs::remove_file(&partial);
        format!("Déplacement impossible, l’original est intact : {e}")
    })?;
    if let Err(error) = trash(source) {
        let _ = fs::remove_file(target);
        return Err(format!(
            "Déplacement annulé, l’original est intact : {error}"
        ));
    }
    Ok(())
}

/// Removes now-empty parent folders of a moved or trashed book, never the root itself.
pub fn prune_empty_parents(root: &Path, from: &Path) {
    let mut dir = from.parent().map(Path::to_path_buf);
    while let Some(current) = dir.filter(|d| d.starts_with(root) && d != root) {
        let _ = fs::remove_file(current.join(".DS_Store"));
        if fs::remove_dir(&current).is_err() {
            break;
        }
        dir = current.parent().map(Path::to_path_buf);
    }
}

/// macOS leaves `._name` companion files on non-Apple volumes; they follow the book to the trash.
pub fn companion(book: &Path) -> Option<PathBuf> {
    let companion = book.with_file_name(format!("._{}", book.file_name()?.to_string_lossy()));
    companion.is_file().then_some(companion)
}

/// The caller must send back the exact path shown in the preview.
pub fn confirm_matches(book: &Path, given: &str) -> Result<(), String> {
    if Path::new(given) == book {
        Ok(())
    } else {
        Err("Confirmation invalide : le chemin ne correspond pas au fichier sélectionné.".into())
    }
}

/// Trashes the book (and its companion file). If the book cannot be trashed nothing else is touched.
/// The reading-progress sidecar (`.sdr`) is deliberately left alone.
pub fn trash_book(book: &Path, trash: Trasher) -> Result<Vec<PathBuf>, String> {
    trash(book)?;
    let mut gone = vec![book.to_path_buf()];
    if let Some(companion) = companion(book) {
        if trash(&companion).is_ok() {
            gone.push(companion);
        }
    }
    Ok(gone)
}

/// Everything stored by (source, relative path) follows the book to its new place.
pub fn relocate_metadata(data_dir: &Path, from: &Locator, to: &Locator) -> Result<(), String> {
    overrides::relocate(&data_dir.join("library-overrides.json"), from, to)?;
    super::reader::relocate_override(
        data_dir,
        (&from.source_id, &from.relative_path),
        (&to.source_id, &to.relative_path),
    )?;
    super::integrity::relocate(
        data_dir,
        (&from.source_id, &from.relative_path),
        (&to.source_id, &to.relative_path),
    )
}

/// The book is gone: its overrides, chosen cover and integrity verdict go with it.
pub fn forget_metadata(data_dir: &Path, gone: &Locator) -> Result<(), String> {
    overrides::forget(&data_dir.join("library-overrides.json"), gone)?;
    super::reader::clear_override(data_dir, &gone.source_id, &gone.relative_path)?;
    super::integrity::forget(data_dir, &gone.source_id, &gone.relative_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store;

    fn fake_trash(dir: PathBuf) -> impl Fn(&Path) -> Result<(), String> {
        move |p| {
            fs::create_dir_all(&dir).unwrap();
            fs::rename(p, dir.join(p.file_name().unwrap())).map_err(|e| e.to_string())
        }
    }

    fn setup() -> (PathBuf, PathBuf, PathBuf) {
        let dir = store::test_dir("files").canonical().unwrap();
        let root = dir.join("root");
        fs::create_dir_all(root.join("Saga")).unwrap();
        let book = root.join("Saga/T1.cbz");
        fs::write(&book, b"data").unwrap();
        (dir, root, book)
    }

    #[test]
    fn plan_move_confines_and_refuses_overwrite() {
        let (_dir, root, book) = setup();
        fs::write(root.join("Saga/T2.cbz"), b"other").unwrap();
        let target = plan_move(&root, &book, "Autre/Sous", "Tome 1").unwrap();
        assert_eq!(target, root.join("Autre/Sous/Tome 1.cbz"));
        assert_eq!(
            plan_move(&root, &book, "", "T1.CBZ").unwrap(),
            root.join("T1.CBZ")
        );
        for bad in ["../x", "a/../../x", ".caché", "a:b"] {
            assert!(plan_move(&root, &book, bad, "n").is_err(), "{bad}");
        }
        for bad in ["", "../n", "a/b", ".n", "n?"] {
            assert!(plan_move(&root, &book, "Saga", bad).is_err(), "{bad}");
        }
        assert!(plan_move(&root, &book, "Saga", "T2")
            .unwrap_err()
            .contains("porte déjà"));
        // Same place (case-only rename included) is not an overwrite.
        assert!(plan_move(&root, &book, "Saga", "T1").is_ok());
        #[cfg(unix)]
        {
            let outside = _dir.join("outside");
            fs::create_dir_all(&outside).unwrap();
            std::os::unix::fs::symlink(&outside, root.join("lien")).unwrap();
            // A folder link inside the library (e.g. `Bibliotheque` -> an SSD) is part of it, as in the scan.
            assert_eq!(
                plan_move(&root, &book, "lien", "n").unwrap(),
                root.join("lien/n.cbz")
            );
            assert!(plan_move(&root, &book, "lien/..", "n").is_err());
            assert!(plan_move(&root, &book, "lien/../../x", "n").is_err());
        }
    }

    #[test]
    fn move_renames_and_prunes_the_empty_folder() {
        let (_dir, root, book) = setup();
        let target = plan_move(&root, &book, "Neuf", "T1").unwrap();
        let trash = |_: &Path| -> Result<(), String> { panic!("same volume: nothing is trashed") };
        move_file(&book, &target, &trash).unwrap();
        assert!(!book.exists() && target.is_file());
        prune_empty_parents(&root, &book);
        assert!(!root.join("Saga").exists() && root.exists());
    }

    #[test]
    fn metadata_follows_a_move_and_is_dropped_on_delete() {
        let data = store::test_dir("files-meta");
        let (a, b) = (
            Locator {
                source_id: "s".into(),
                relative_path: "A/1.cbz".into(),
            },
            Locator {
                source_id: "s".into(),
                relative_path: "B/1.cbz".into(),
            },
        );
        let file = data.join("library-overrides.json");
        overrides::update(
            &file,
            overrides::Action::Hide {
                source_id: "s".into(),
                relative_path: a.relative_path.clone(),
            },
        )
        .unwrap();
        super::super::reader::set_override(&data, "s", &a.relative_path, b"\x89PNG\r\n\x1a\nxxxx")
            .unwrap();
        relocate_metadata(&data, &a, &b).unwrap();
        let moved: overrides::Overrides = store::read_json(&file).unwrap();
        assert_eq!(moved.hidden, vec![b.clone()]);
        assert!(super::super::reader::get_override(&data, "s", &a.relative_path).is_none());
        assert!(super::super::reader::get_override(&data, "s", &b.relative_path).is_some());
        forget_metadata(&data, &b).unwrap();
        let gone: overrides::Overrides = store::read_json(&file).unwrap();
        assert!(gone.hidden.is_empty());
        assert!(super::super::reader::get_override(&data, "s", &b.relative_path).is_none());
    }

    #[test]
    fn trash_takes_companion_and_keeps_the_progress_sidecar() {
        let (dir, root, book) = setup();
        fs::write(root.join("Saga/._T1.cbz"), b"x").unwrap();
        fs::create_dir_all(root.join("Saga/T1.sdr")).unwrap();
        assert!(confirm_matches(&book, "/autre").is_err());
        confirm_matches(&book, book.to_str().unwrap()).unwrap();
        let trash = fake_trash(dir.join("corbeille"));
        assert_eq!(trash_book(&book, &trash).unwrap().len(), 2);
        assert!(!book.exists() && root.join("Saga/T1.sdr").is_dir());
        let refuse = |_: &Path| -> Result<(), String> { Err("non".into()) };
        let (_d, _r, other) = setup();
        assert!(trash_book(&other, &refuse).is_err() && other.exists());
    }

    #[test]
    fn cross_volume_move_is_verified_and_undone_when_the_trash_refuses() {
        let (dir, _root, book) = setup();
        let target = dir.join("ailleurs/T1.cbz");
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        let refuse = |_: &Path| -> Result<(), String> { Err("pas de corbeille".into()) };
        let error = copy_then_trash(&book, &target, &refuse).unwrap_err();
        assert!(error.contains("original est intact"), "{error}");
        assert!(book.exists() && !target.exists());
        assert!(!target.with_file_name("T1.cbz.libris-part").exists());

        let trash = fake_trash(dir.join("corbeille"));
        copy_then_trash(&book, &target, &trash).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"data");
        assert!(!book.exists() && dir.join("corbeille/T1.cbz").is_file());
    }
}
