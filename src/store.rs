//! Atomic, locked JSON persistence shared by journal, notes and backups.
use fs2::FileExt;
use serde::{de::DeserializeOwned, Serialize};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

type Registry = Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>;

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Unique id: nanosecond clock plus a process counter (two calls never collide).
pub fn new_id() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("{nanos:x}-{:x}", COUNTER.fetch_add(1, Ordering::Relaxed))
}

/// Runs `f` holding the in-process lock and an exclusive file lock for `path`.
/// The file lock lives on a sibling `.lock` file because rename replaces the data file's inode.
pub fn locked<R>(path: &Path, f: impl FnOnce() -> Result<R, String>) -> Result<R, String> {
    static LOCKS: OnceLock<Registry> = OnceLock::new();
    let busy = || "Verrou interne indisponible.".to_string();
    let mutex = LOCKS
        .get_or_init(Default::default)
        .lock()
        .map_err(|_| busy())?
        .entry(path.to_path_buf())
        .or_default()
        .clone();
    let _guard = mutex.lock().map_err(|_| busy())?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Création du dossier impossible : {e}"))?;
    }
    let mut lock_name = path.as_os_str().to_owned();
    lock_name.push(".lock");
    let lock: File = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_name)
        .map_err(|e| format!("Verrou de fichier impossible : {e}"))?;
    lock.lock_exclusive()
        .map_err(|e| format!("Verrou de fichier impossible : {e}"))?;
    let result = f();
    let _ = FileExt::unlock(&lock);
    result
}

/// Writes through a temp file, fsync, then rename; callers needing exclusion use `locked`.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut tmp_name = path.as_os_str().to_owned();
    tmp_name.push(format!(".{}.tmp", new_id()));
    let tmp = PathBuf::from(tmp_name);
    let res = (|| -> std::io::Result<()> {
        let mut file = File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&tmp, path)?;
        if let Some(dir) = path.parent().and_then(|p| File::open(p).ok()) {
            let _ = dir.sync_all();
        }
        Ok(())
    })();
    res.map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Écriture de {} impossible : {e}", path.display())
    })
}

/// Windows editors (Notepad, PowerShell `Out-File -Encoding utf8`) may start a JSON file with a BOM.
pub fn without_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)
}

fn read_unlocked<T: DeserializeOwned + Default>(path: &Path) -> Result<T, String> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(without_bom(&bytes))
            .map_err(|e| format!("{} est corrompu : {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(format!("Lecture de {} impossible : {e}", path.display())),
    }
}

pub fn read_json<T: DeserializeOwned + Default>(path: &Path) -> Result<T, String> {
    locked(path, || read_unlocked(path))
}

/// Read-modify-write under lock. A corrupt file aborts the update and is left untouched.
pub fn update_json<T, R>(path: &Path, f: impl FnOnce(&mut T) -> R) -> Result<R, String>
where
    T: DeserializeOwned + Serialize + Default,
{
    locked(path, || {
        let mut value: T = read_unlocked(path)?;
        let out = f(&mut value);
        let bytes = serde_json::to_vec_pretty(&value).map_err(|e| e.to_string())?;
        write_atomic(path, &bytes)?;
        Ok(out)
    })
}

#[cfg(test)]
pub fn test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("libris-test-{name}-{}", new_id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_written_with_a_bom_still_reads() {
        let dir = test_dir("bom");
        let path = dir.join("config.json");
        std::fs::write(&path, b"\xEF\xBB\xBF{\"a\": 1}").unwrap();
        let value: std::collections::BTreeMap<String, u32> = read_json(&path).unwrap();
        assert_eq!(value["a"], 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn concurrent_updates_lose_nothing() {
        let dir = test_dir("store");
        let path = dir.join("n.json");
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let p = path.clone();
                std::thread::spawn(move || {
                    for _ in 0..10 {
                        update_json(&p, |v: &mut Vec<u32>| v.push(1)).unwrap();
                    }
                })
            })
            .collect();
        handles.into_iter().for_each(|h| h.join().unwrap());
        assert_eq!(read_json::<Vec<u32>>(&path).unwrap().len(), 80);
    }

    #[test]
    fn missing_is_default_and_corrupt_errors_untouched() {
        let dir = test_dir("store2");
        let path = dir.join("x.json");
        assert!(read_json::<Vec<u32>>(&path).unwrap().is_empty());
        fs::write(&path, "{pas du json").unwrap();
        assert!(read_json::<Vec<u32>>(&path).is_err());
        assert!(update_json(&path, |v: &mut Vec<u32>| v.push(1)).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{pas du json");
    }
}
