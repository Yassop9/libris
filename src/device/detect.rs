use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct DeviceStatus {
    pub connected: bool,
    pub name: Option<String>,
    pub path: Option<PathBuf>,
    pub total_bytes: Option<u64>,
    pub free_bytes: Option<u64>,
    pub book_count: usize,
}

pub fn is_vivlio_root(path: &Path) -> bool {
    path.join("Livres").is_dir() && path.join("applications/koreader").is_dir()
}

pub fn discover(configured: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = configured {
        if is_vivlio_root(path) {
            return path.canonicalize().ok();
        }
    }

    #[cfg(target_os = "macos")]
    {
        let volumes = fs::read_dir("/Volumes").ok()?;
        let mut candidates: Vec<_> = volumes
            .filter_map(Result::ok)
            .filter_map(|entry| {
                entry
                    .file_type()
                    .ok()
                    .filter(|kind| kind.is_dir())
                    .map(|_| entry.path())
            })
            .filter(|path| is_vivlio_root(path))
            .collect();
        candidates.sort();
        return candidates
            .into_iter()
            .next()
            .and_then(|path| path.canonicalize().ok());
    }

    #[cfg(target_os = "windows")]
    return {
        for letter in b'D'..=b'Z' {
            let path = PathBuf::from(format!("{}:\\", letter as char));
            if is_vivlio_root(&path) {
                return path.canonicalize().ok().or(Some(path));
            }
        }
        None
    };

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    None
}

pub fn status(configured: Option<&Path>) -> DeviceStatus {
    let Some(path) = discover(configured) else {
        return DeviceStatus {
            connected: false,
            name: None,
            path: configured.map(Path::to_path_buf),
            total_bytes: None,
            free_bytes: None,
            book_count: 0,
        };
    };

    let total_bytes = fs2::total_space(&path).ok();
    let free_bytes = fs2::available_space(&path).ok();
    let book_count = crate::library::scanner::scan_directory(&path.join("Livres"))
        .map(|scan| scan.files.len())
        .unwrap_or_default();
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::to_owned);

    DeviceStatus {
        connected: true,
        name,
        path: Some(path),
        total_bytes,
        free_bytes,
        book_count,
    }
}

#[cfg(test)]
mod tests {
    use super::is_vivlio_root;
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
            let path = std::env::temp_dir().join(format!("libris-device-{nonce}"));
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
    fn vivlio_requires_both_library_and_koreader_directories() {
        let temp = TempDir::new();
        fs::create_dir_all(temp.0.join("Livres")).unwrap();
        assert!(!is_vivlio_root(&temp.0));
        fs::create_dir_all(temp.0.join("applications/koreader")).unwrap();
        assert!(is_vivlio_root(&temp.0));
    }
}
