//! Low-level, safe file operations on the device: hashing, verified copy, set-aside, path guard.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};

pub fn sha256(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// Same size and same full SHA-256.
pub fn identical(a: &Path, b: &Path) -> bool {
    let (Ok(ma), Ok(mb)) = (fs::metadata(a), fs::metadata(b)) else {
        return false;
    };
    ma.len() == mb.len() && matches!((sha256(a), sha256(b)), (Ok(x), Ok(y)) if x == y)
}

/// Error text of a copy stopped on request (the `.part` is gone).
pub const CANCELLED: &str = "annulé";

/// Receives the bytes written so far; returning false stops the copy.
pub type Tick<'a> = &'a mut dyn FnMut(u64) -> bool;

pub fn part_path(dest: &Path) -> PathBuf {
    let mut part = dest.as_os_str().to_owned();
    part.push(".part");
    PathBuf::from(part)
}

/// Copy to `<dest>.part`, fsync, verify the written bytes, then rename. The `.part` is removed on any error.
pub fn copy_verified(src: &Path, dest: &Path, expected: &str) -> Result<(), String> {
    copy_tracked(src, dest, expected, &mut |_| true)
}

pub fn copy_tracked(src: &Path, dest: &Path, expected: &str, tick: Tick) -> Result<(), String> {
    let part = part_path(dest);
    stage(src, &part, expected, tick)?;
    let result = fs::rename(&part, dest).map_err(|e| e.to_string());
    if result.is_err() {
        let _ = fs::remove_file(&part);
    } else if let (Some(dir), Some(name)) = (dest.parent(), dest.file_name()) {
        // macOS leaves "._name" attribute files on FAT32; useless on the reader.
        let _ = fs::remove_file(dir.join(format!("._{}", name.to_string_lossy())));
    }
    result
}

/// Writes and verifies `part`; it is removed on any error (including a cancellation).
pub fn stage(src: &Path, part: &Path, expected: &str, tick: Tick) -> Result<(), String> {
    let result = write_and_check(src, part, expected, tick);
    if result.is_err() {
        let _ = fs::remove_file(part);
    }
    result
}

fn write_and_check(src: &Path, part: &Path, expected: &str, tick: Tick) -> Result<(), String> {
    let err = |e: io::Error| e.to_string();
    if let Some(dir) = part.parent() {
        fs::create_dir_all(dir).map_err(err)?;
    }
    let mut input = File::open(src).map_err(err)?;
    let mut out = File::create(part).map_err(err)?;
    let mut buf = vec![0u8; 1 << 20];
    let mut done = 0u64;
    loop {
        let n = input.read(&mut buf).map_err(err)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n]).map_err(err)?;
        done += n as u64;
        if !tick(done) {
            return Err(CANCELLED.into());
        }
    }
    out.flush().map_err(err)?;
    out.sync_all().map_err(err)?;
    drop(out);
    if sha256(part).map_err(err)? != expected {
        return Err("la copie ne correspond pas à l'original (empreinte différente)".into());
    }
    Ok(())
}

/// `Nom.ext` -> `Nom (n).ext`.
pub fn numbered(path: &Path, n: u32) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    path.with_file_name(format!("{stem} ({n}){ext}"))
}

/// Move a device file to `Libris/mis-de-cote/<stamp>/<relative path>`; never deletes. Returns the new relative path.
pub fn set_aside(root: &Path, path: &Path, stamp: &str) -> Result<PathBuf, String> {
    let rel = path.strip_prefix(root).map_err(|e| e.to_string())?;
    let base = root
        .join("Libris")
        .join("mis-de-cote")
        .join(stamp)
        .join(rel);
    let mut target = base.clone();
    let mut n = 2;
    while target.exists() {
        target = numbered(&base, n);
        n += 1;
    }
    let dir = target.parent().ok_or("destination invalide")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    fs::rename(path, &target).map_err(|e| format!("Mise de côté impossible : {e}"))?;
    Ok(target
        .strip_prefix(root)
        .map(Path::to_path_buf)
        .unwrap_or(target))
}

/// Resolve a device-relative path, refusing `..`, absolute paths and symlinks.
pub fn safe_join(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let refuse = || format!("Chemin refusé (hors de la liseuse) : {rel}");
    let mut current = root.to_path_buf();
    for component in Path::new(rel).components() {
        match component {
            Component::Normal(part) => current.push(part),
            Component::CurDir => {}
            _ => return Err(refuse()),
        }
        if fs::symlink_metadata(&current).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(refuse());
        }
    }
    if current == root {
        Err(refuse())
    } else {
        Ok(current)
    }
}

/// UTC `YYYYMMDD-HHMMSS` (no date crate available).
pub fn timestamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}
