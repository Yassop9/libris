use crate::platform::Canonical;
use serde::Serialize;
#[cfg(target_os = "macos")]
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

/// A mounted volume that stopped answering (reader unplugged without eject, USB glitch) blocks every
/// file call on it, in the kernel, for minutes. Discovery runs aside and gives up after this delay.
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
/// True while a probe that timed out is still stuck: no new probe is started until it returns.
static STUCK: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Serialize)]
pub struct DeviceStatus {
    pub connected: bool,
    pub name: Option<String>,
    pub path: Option<PathBuf>,
    pub total_bytes: Option<u64>,
    pub free_bytes: Option<u64>,
    pub book_count: usize,
    /// A volume did not answer in time (the reader, or another disk being probed).
    pub unresponsive: bool,
}

/// True while the last discovery is still blocked on a volume that does not answer.
pub fn unresponsive() -> bool {
    STUCK.load(Ordering::SeqCst)
}

pub fn is_vivlio_root(path: &Path) -> bool {
    path.join("Livres").is_dir() && path.join("applications/koreader").is_dir()
}

/// Finds the reader, or `None` when there is none or a volume does not answer within `PROBE_TIMEOUT`.
pub fn discover(configured: Option<&Path>) -> Option<PathBuf> {
    discover_within(configured, PROBE_TIMEOUT, discover_now, &STUCK)
}

fn discover_within(
    configured: Option<&Path>,
    timeout: Duration,
    probe: fn(Option<&Path>) -> Option<PathBuf>,
    stuck: &'static AtomicBool,
) -> Option<PathBuf> {
    if stuck.load(Ordering::SeqCst) {
        return None;
    }
    let (tx, rx) = mpsc::channel();
    let done = Arc::new(AtomicBool::new(false));
    let finished = Arc::clone(&done);
    let configured = configured.map(Path::to_path_buf);
    // The thread may stay blocked in the kernel; it is never joined, and clears STUCK when it returns.
    std::thread::spawn(move || {
        let found = probe(configured.as_deref());
        finished.store(true, Ordering::SeqCst);
        stuck.store(false, Ordering::SeqCst);
        let _ = tx.send(found);
    });
    match rx.recv_timeout(timeout) {
        Ok(found) => found,
        Err(_) => {
            stuck.store(true, Ordering::SeqCst);
            // The probe may have ended between the timeout and the line above.
            if done.load(Ordering::SeqCst) {
                stuck.store(false, Ordering::SeqCst);
            }
            None
        }
    }
}

fn discover_now(configured: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = configured {
        if is_vivlio_root(path) {
            return path.canonical().ok();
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
        candidates
            .into_iter()
            .next()
            .and_then(|path| path.canonical().ok())
    }

    #[cfg(target_os = "windows")]
    return {
        for letter in b'D'..=b'Z' {
            let path = PathBuf::from(format!("{}:\\", letter as char));
            if is_vivlio_root(&path) {
                return path.canonical().ok().or(Some(path));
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
            unresponsive: unresponsive(),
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
        unresponsive: false,
    }
}

#[cfg(test)]
mod tests {
    use super::{discover_within, is_vivlio_root};
    use std::fs;
    use std::path::Path;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let nonce = crate::store::new_id();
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

    fn hanging(_: Option<&Path>) -> Option<PathBuf> {
        std::thread::sleep(Duration::from_millis(400));
        Some(PathBuf::from("/late"))
    }

    fn quick(_: Option<&Path>) -> Option<PathBuf> {
        Some(PathBuf::from("/Volumes/Vivlio"))
    }

    #[test]
    fn a_volume_that_does_not_answer_is_reported_instead_of_blocking() {
        static STUCK: AtomicBool = AtomicBool::new(false);
        let start = std::time::Instant::now();
        assert_eq!(
            discover_within(None, Duration::from_millis(50), hanging, &STUCK),
            None
        );
        assert!(start.elapsed() < Duration::from_millis(300));
        assert!(STUCK.load(Ordering::SeqCst));
        // While the stuck probe has not returned, no new probe piles up behind it.
        assert_eq!(
            discover_within(None, Duration::from_secs(1), quick, &STUCK),
            None
        );
        std::thread::sleep(Duration::from_millis(500));
        assert!(!STUCK.load(Ordering::SeqCst));
        assert_eq!(
            discover_within(None, Duration::from_secs(1), quick, &STUCK),
            Some(PathBuf::from("/Volumes/Vivlio"))
        );
    }
}
