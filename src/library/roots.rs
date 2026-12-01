use super::{LibraryRoot, RootKind};
use std::io;
use std::path::{Path, PathBuf};

pub fn add_external_root(
    roots: &mut Vec<LibraryRoot>,
    path: &Path,
    protected_paths: &[PathBuf],
) -> io::Result<LibraryRoot> {
    let path = path.canonicalize()?;
    if !path.is_dir() {
        return Err(invalid("Le chemin choisi n’est pas un dossier."));
    }

    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .and_then(|path| path.canonicalize().ok());
    if path.parent().is_none()
        || path == Path::new("/Volumes")
        || home.as_ref().is_some_and(|home| path == *home)
    {
        return Err(invalid("Choisis un dossier de bibliothèque précis."));
    }

    for protected in protected_paths
        .iter()
        .chain(roots.iter().map(|root| &root.path))
    {
        let protected = protected
            .canonicalize()
            .unwrap_or_else(|_| protected.clone());
        if overlaps(&path, &protected) {
            return Err(invalid(
                "Ce dossier chevauche une source déjà configurée ou la liseuse.",
            ));
        }
    }

    let root = LibraryRoot::from_path(path, RootKind::External);
    roots.push(root.clone());
    Ok(root)
}

pub fn remove_root(roots: &mut Vec<LibraryRoot>, id: &str) -> bool {
    let before = roots.len();
    roots.retain(|root| root.id != id);
    before != roots.len()
}

fn overlaps(left: &Path, right: &Path) -> bool {
    left == right || left.starts_with(right) || right.starts_with(left)
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

#[cfg(test)]
mod tests {
    use super::{add_external_root, LibraryRoot};
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!("libris-roots-{nonce}"));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn add_external_root_accepts_a_specific_directory_and_rejects_overlap() {
        let temp = TempDir::new();
        let books = temp.0.join("books");
        let vivlio = temp.0.join("Vivlio");
        fs::create_dir_all(&books).unwrap();
        fs::create_dir_all(vivlio.join("Livres")).unwrap();

        let mut roots: Vec<LibraryRoot> = Vec::new();
        let added = add_external_root(&mut roots, &books, &[vivlio.clone()]).unwrap();
        assert_eq!(added.path, books.canonicalize().unwrap());
        assert_eq!(roots.len(), 1);
        assert!(add_external_root(&mut roots, &books, &[vivlio.clone()]).is_err());
        assert!(add_external_root(&mut roots, &vivlio.join("Livres"), &[vivlio]).is_err());
    }
}
