use crate::platform::Canonical;
use serde::Serialize;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub(crate) const BOOK_EXTENSIONS: &[&str] = &[
    "cbz", "cbr", "cb7", "zip", "pdf", "epub", "djvu", "fb2", "mobi", "azw3", "txt",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BookFile {
    pub relative_path: PathBuf,
    pub title: String,
    pub series: String,
    pub extension: String,
    pub size_bytes: u64,
    pub modified_unix: u64,
    #[serde(skip)]
    pub modified_unix_nanos: u128,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScanIssue {
    pub relative_path: PathBuf,
    pub message: String,
}

#[derive(Debug, Default, Serialize)]
pub struct ScanResult {
    pub files: Vec<BookFile>,
    pub issues: Vec<ScanIssue>,
}

pub fn scan_directory(root: &Path) -> io::Result<ScanResult> {
    let root = root.canonical()?;
    if !root.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            "La source choisie n’est pas un dossier.",
        ));
    }

    let mut result = ScanResult::default();
    visit(&root, &root, &mut result, &mut HashSet::new());
    result.files.sort_by(|left, right| {
        left.relative_path
            .to_string_lossy()
            .to_lowercase()
            .cmp(&right.relative_path.to_string_lossy().to_lowercase())
    });
    Ok(result)
}

fn visit(root: &Path, directory: &Path, result: &mut ScanResult, visited: &mut HashSet<PathBuf>) {
    let canonical = match directory.canonical() {
        Ok(path) => path,
        Err(error) => {
            result.issues.push(issue(root, directory, error));
            return;
        }
    };
    if !visited.insert(canonical) {
        return;
    }
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) => {
            result.issues.push(issue(root, directory, error));
            return;
        }
    };

    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                result.issues.push(issue(root, directory, error));
                continue;
            }
        };
        let name = entry.file_name();
        if is_hidden(&name) {
            continue;
        }

        let path = entry.path();
        let kind = match entry.file_type() {
            Ok(kind) => kind,
            Err(error) => {
                result.issues.push(issue(root, &path, error));
                continue;
            }
        };
        let is_symlink = kind.is_symlink();
        let is_directory = if is_symlink {
            match fs::metadata(&path) {
                Ok(metadata) => metadata.is_dir(),
                Err(error) => {
                    result.issues.push(issue(root, &path, error));
                    continue;
                }
            }
        } else {
            kind.is_dir()
        };
        if is_directory {
            let lower = name.to_string_lossy().to_lowercase();
            if lower.ends_with(".sdr") || lower == "node_modules" || is_suwayomi_downloads(&path) {
                continue;
            }
            visit(root, &path, result, visited);
            continue;
        }
        if is_symlink || !kind.is_file() || !is_book_file(&path) {
            continue;
        }

        match describe_file(root, &path) {
            Ok(book) => result.files.push(book),
            Err(error) => result.issues.push(issue(root, &path, error)),
        }
    }
}

fn describe_file(root: &Path, path: &Path) -> io::Result<BookFile> {
    let metadata = fs::metadata(path)?;
    let relative_path = path.strip_prefix(root).unwrap_or(path).to_path_buf();
    let title = path
        .file_stem()
        .and_then(OsStr::to_str)
        .unwrap_or_default()
        .to_owned();
    let parent = relative_path.parent().unwrap_or_else(|| Path::new(""));
    let series = parent
        .file_name()
        .and_then(OsStr::to_str)
        .filter(|name| !name.is_empty())
        .unwrap_or(&title)
        .to_owned();
    let extension = path
        .extension()
        .and_then(OsStr::to_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    let modified = metadata
        .modified()
        .ok()
        .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok());
    let modified_unix = modified.map_or(0, |duration| duration.as_secs());
    let modified_unix_nanos = modified.map_or(0, |duration| duration.as_nanos());

    Ok(BookFile {
        relative_path,
        title,
        series,
        extension,
        size_bytes: metadata.len(),
        modified_unix,
        modified_unix_nanos,
    })
}

/// Suwayomi's raw downloads (`mangas/` + `thumbnails/`) inside a library are not books of their
/// own: Libris imports them with proper names, so scanning them too would list every chapter twice.
fn is_suwayomi_downloads(dir: &Path) -> bool {
    dir.join("mangas").is_dir() && dir.join("thumbnails").is_dir()
}

fn is_hidden(name: &OsStr) -> bool {
    name.to_string_lossy().starts_with('.')
}

/// Project and server files (licences, readme, robots.txt) are not books.
const NON_BOOK_TEXT_PREFIXES: &[&str] = &[
    "license",
    "licence",
    "readme",
    "lisezmoi",
    "robots",
    "changelog",
    "notice",
    "copying",
];

fn is_book_file(path: &Path) -> bool {
    let stem = path
        .file_stem()
        .and_then(OsStr::to_str)
        .unwrap_or_default()
        .to_lowercase();
    let is_text = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("txt"));
    if is_text
        && NON_BOOK_TEXT_PREFIXES
            .iter()
            .any(|prefix| stem.starts_with(prefix))
    {
        return false;
    }
    path.extension()
        .and_then(OsStr::to_str)
        .map(str::to_ascii_lowercase)
        .is_some_and(|extension| BOOK_EXTENSIONS.contains(&extension.as_str()))
}

fn issue(root: &Path, path: &Path, error: io::Error) -> ScanIssue {
    ScanIssue {
        relative_path: path.strip_prefix(root).unwrap_or(path).to_path_buf(),
        message: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::scan_directory;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_TEMP_ID: AtomicUsize = AtomicUsize::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let nonce = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("libris-scan-{}-{nonce}", std::process::id()));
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
    fn scan_directory_keeps_supported_files_and_skips_hidden_and_koreader_data() {
        let temp = TempDir::new();
        fs::write(temp.0.join("Livre.EPUB"), b"demo").unwrap();
        fs::create_dir_all(temp.0.join("Serie")).unwrap();
        fs::write(temp.0.join("Serie/Chapitre.cbz"), b"demo").unwrap();
        fs::create_dir_all(temp.0.join(".cache")).unwrap();
        fs::write(temp.0.join(".cache/cache.epub"), b"demo").unwrap();
        fs::create_dir_all(temp.0.join("Livre.sdr")).unwrap();
        fs::write(
            temp.0.join("Livre.sdr/metadata.epub.lua"),
            b"private metadata",
        )
        .unwrap();
        fs::write(temp.0.join("notes.md"), b"not a book").unwrap();
        fs::write(temp.0.join("Roman.txt"), b"book").unwrap();
        fs::write(temp.0.join("LICENSE.txt"), b"not a book").unwrap();
        fs::write(temp.0.join("robots.txt"), b"not a book").unwrap();
        fs::create_dir_all(temp.0.join("app/node_modules/pkg")).unwrap();
        fs::write(temp.0.join("app/node_modules/pkg/guide.epub"), b"demo").unwrap();

        let files = scan_directory(&temp.0).unwrap();
        let paths: Vec<_> = files
            .files
            .iter()
            .map(|file| file.relative_path.to_string_lossy().replace('\\', "/"))
            .collect();

        assert_eq!(paths, ["Livre.EPUB", "Roman.txt", "Serie/Chapitre.cbz"]);
        assert_eq!(files.files[2].series, "Serie");
        assert!(files.issues.is_empty());
    }

    #[test]
    fn scan_directory_skips_a_suwayomi_downloads_folder_inside_the_library() {
        let temp = TempDir::new();
        let raw = temp.0.join("Suwayomi/mangas/Source (FR)/One Piece");
        fs::create_dir_all(&raw).unwrap();
        fs::create_dir_all(temp.0.join("Suwayomi/thumbnails")).unwrap();
        fs::write(raw.join("Chapitre 1.cbz"), b"x").unwrap();
        fs::create_dir_all(temp.0.join("Mangas/One Piece")).unwrap();
        fs::write(
            temp.0.join("Mangas/One Piece/One Piece - Chapitre 001.cbz"),
            b"x",
        )
        .unwrap();
        let paths: Vec<_> = scan_directory(&temp.0)
            .unwrap()
            .files
            .into_iter()
            .map(|f| f.relative_path)
            .collect();
        assert_eq!(
            paths,
            [PathBuf::from(
                "Mangas/One Piece/One Piece - Chapitre 001.cbz"
            )]
        );
        // The downloads folder chosen as the library itself is still read.
        assert_eq!(
            scan_directory(&temp.0.join("Suwayomi"))
                .unwrap()
                .files
                .len(),
            1
        );
    }

    #[test]
    fn scan_directory_rejects_a_file_as_a_root() {
        let temp = TempDir::new();
        let file = temp.0.join("book.epub");
        fs::write(&file, b"demo").unwrap();

        assert_eq!(
            scan_directory(&file).unwrap_err().kind(),
            std::io::ErrorKind::NotADirectory
        );
    }

    #[cfg(unix)]
    #[test]
    fn scan_directory_follows_library_directory_links_without_cycles() {
        use std::os::unix::fs::symlink;

        let temp = TempDir::new();
        let root = temp.0.join("Mangas");
        let volume = temp.0.join("volume");
        fs::create_dir_all(root.join("Direct")).unwrap();
        fs::create_dir_all(volume.join("Romans/Chair de poule")).unwrap();
        fs::write(volume.join("Romans/Chair de poule/Tome 2.epub"), b"book").unwrap();
        fs::write(volume.join("linked-book.epub"), b"book link").unwrap();
        symlink(&volume, root.join("Livres")).unwrap();
        symlink(
            volume.join("linked-book.epub"),
            root.join("linked-book.epub"),
        )
        .unwrap();
        symlink(&root, volume.join("Romans/Chair de poule/retour")).unwrap();

        let scan = scan_directory(&root).unwrap();
        let paths: Vec<_> = scan
            .files
            .iter()
            .map(|file| file.relative_path.clone())
            .collect();

        assert_eq!(
            paths,
            [
                PathBuf::from("Livres/linked-book.epub"),
                PathBuf::from("Livres/Romans/Chair de poule/Tome 2.epub")
            ]
        );
    }
}
