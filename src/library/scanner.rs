use serde::Serialize;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const BOOK_EXTENSIONS: &[&str] = &[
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
    let root = root.canonicalize()?;
    if !root.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            "La source choisie n’est pas un dossier.",
        ));
    }

    let mut result = ScanResult::default();
    visit(&root, &root, &mut result);
    result.files.sort_by(|left, right| {
        left.relative_path
            .to_string_lossy()
            .to_lowercase()
            .cmp(&right.relative_path.to_string_lossy().to_lowercase())
    });
    Ok(result)
}

fn visit(root: &Path, directory: &Path, result: &mut ScanResult) {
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
        if kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            if name.to_string_lossy().to_lowercase().ends_with(".sdr") {
                continue;
            }
            visit(root, &path, result);
            continue;
        }
        if !kind.is_file() || !is_book_file(&path) {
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
    let modified_unix = metadata
        .modified()
        .ok()
        .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |duration| duration.as_secs());

    Ok(BookFile {
        relative_path,
        title,
        series,
        extension,
        size_bytes: metadata.len(),
        modified_unix,
    })
}

fn is_hidden(name: &OsStr) -> bool {
    name.to_string_lossy().starts_with('.')
}

fn is_book_file(path: &Path) -> bool {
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

        let files = scan_directory(&temp.0).unwrap();
        let paths: Vec<_> = files
            .files
            .iter()
            .map(|file| file.relative_path.to_string_lossy().replace('\\', "/"))
            .collect();

        assert_eq!(paths, ["Livre.EPUB", "Serie/Chapitre.cbz"]);
        assert_eq!(files.files[1].series, "Serie");
        assert!(files.issues.is_empty());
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
}
