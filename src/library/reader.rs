//! CBZ page reading and user-chosen covers. Archives are only read; chosen covers live in
//! Libris' own data folder, never next to the books.
use super::covers::{image_mime, is_visible_archive_image};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

/// Largest image entry served, so a crafted archive can't exhaust memory.
const MAX_ENTRY_BYTES: u64 = 40 * 1024 * 1024;
pub const MAX_UPLOAD_BYTES: u64 = 10 * 1024 * 1024;
pub const CANDIDATE_COUNT: usize = 12;

/// Compares digit runs as numbers so "p2" sorts before "p10".
fn natural_cmp(left: &str, right: &str) -> Ordering {
    fn chunks(text: &str) -> Vec<(bool, String)> {
        let mut out: Vec<(bool, String)> = Vec::new();
        for ch in text.to_lowercase().chars() {
            let digit = ch.is_ascii_digit();
            match out.last_mut() {
                Some((kind, run)) if *kind == digit => run.push(ch),
                _ => out.push((digit, ch.to_string())),
            }
        }
        out
    }
    let (a, b) = (chunks(left), chunks(right));
    for (x, y) in a.iter().zip(&b) {
        let order = if x.0 && y.0 {
            let (nx, ny) = (x.1.trim_start_matches('0'), y.1.trim_start_matches('0'));
            nx.len().cmp(&ny.len()).then_with(|| nx.cmp(ny))
        } else {
            x.1.cmp(&y.1)
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    a.len().cmp(&b.len())
}

fn open(book: &Path) -> Result<ZipArchive<File>, String> {
    ZipArchive::new(File::open(book).map_err(|e| e.to_string())?)
        .map_err(|_| "Archive illisible.".to_owned())
}

/// Image entry names in reading order.
pub fn page_names(book: &Path) -> Result<Vec<String>, String> {
    let archive = open(book)?;
    let mut names: Vec<String> = archive
        .file_names()
        .filter(|n| !n.ends_with('/') && is_visible_archive_image(n) && image_mime(n).is_some())
        .map(str::to_owned)
        .collect();
    names.sort_by(|a, b| natural_cmp(a, b));
    Ok(names)
}

/// Bytes and MIME type of the `index`-th image.
pub fn read_page(book: &Path, index: usize) -> Result<(Vec<u8>, String), String> {
    let names = page_names(book)?;
    let name = names.get(index).ok_or("Page introuvable.")?;
    let mut archive = open(book)?;
    let entry = archive.by_name(name).map_err(|e| e.to_string())?;
    if entry.size() > MAX_ENTRY_BYTES {
        return Err("Image trop volumineuse.".into());
    }
    let mut bytes = Vec::new();
    entry
        .take(MAX_ENTRY_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_ENTRY_BYTES {
        return Err("Image trop volumineuse.".into());
    }
    Ok((bytes, image_mime(name).unwrap_or_default()))
}

/// PNG, JPEG or WebP by magic bytes (the file name is not trusted).
pub fn sniff_image(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

#[derive(Serialize, Deserialize, Default)]
struct Override {
    file: String,
    mime: String,
}

fn key(source_id: &str, path: &Path) -> String {
    format!("{source_id}\n{}", path.to_string_lossy())
}

fn index_file(dir: &Path) -> std::path::PathBuf {
    dir.join("cover-overrides.json")
}

pub fn set_override(dir: &Path, source_id: &str, path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mime =
        sniff_image(bytes).ok_or("Format d’image non pris en charge (PNG, JPEG ou WebP).")?;
    let images = dir.join("cover-overrides");
    std::fs::create_dir_all(&images).map_err(|e| e.to_string())?;
    let file = format!("{}.img", crate::store::new_id());
    crate::store::write_atomic(&images.join(&file), bytes)?;
    let old = crate::store::update_json(&index_file(dir), |m: &mut BTreeMap<String, Override>| {
        m.insert(
            key(source_id, path),
            Override {
                file,
                mime: mime.into(),
            },
        )
    })?;
    if let Some(old) = old {
        let _ = std::fs::remove_file(images.join(old.file));
    }
    Ok(())
}

pub fn clear_override(dir: &Path, source_id: &str, path: &Path) -> Result<(), String> {
    let old = crate::store::update_json(&index_file(dir), |m: &mut BTreeMap<String, Override>| {
        m.remove(&key(source_id, path))
    })?;
    if let Some(old) = old {
        let _ = std::fs::remove_file(dir.join("cover-overrides").join(old.file));
    }
    Ok(())
}

pub fn get_override(dir: &Path, source_id: &str, path: &Path) -> Option<(Vec<u8>, String)> {
    let index: BTreeMap<String, Override> = crate::store::read_json(&index_file(dir)).ok()?;
    let entry = index.get(&key(source_id, path))?;
    let bytes = std::fs::read(dir.join("cover-overrides").join(&entry.file)).ok()?;
    Some((bytes, entry.mime.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zip(dir: &Path, names: &[&str]) -> std::path::PathBuf {
        let path = dir.join("b.cbz");
        let mut writer = zip::ZipWriter::new(File::create(&path).unwrap());
        for name in names {
            writer
                .start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(name.as_bytes()).unwrap();
        }
        writer.finish().unwrap();
        path
    }

    #[test]
    fn pages_are_naturally_sorted_and_filtered() {
        let dir = crate::store::test_dir("reader");
        let book = zip(
            &dir,
            &[
                "p10.jpg",
                "p2.jpg",
                "__MACOSX/p1.jpg",
                ".hidden.png",
                "notes.txt",
                "p1.PNG",
            ],
        );
        assert_eq!(page_names(&book).unwrap(), ["p1.PNG", "p2.jpg", "p10.jpg"]);
        assert_eq!(
            read_page(&book, 1).unwrap(),
            (b"p2.jpg".to_vec(), "image/jpeg".into())
        );
        assert!(read_page(&book, 3).is_err());
    }

    #[test]
    fn traversal_is_refused_by_book_path_check() {
        let dir = crate::store::test_dir("reader-path");
        assert!(super::super::covers::canonical_book_path(&dir, Path::new("../x.cbz")).is_err());
    }

    #[test]
    fn override_is_served_then_reset_and_magic_checked() {
        let dir = crate::store::test_dir("override");
        let book = Path::new("a/b.cbz");
        assert!(set_override(&dir, "s", book, b"GIF89a....").is_err());
        let png = [
            &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A][..],
            b"data",
        ]
        .concat();
        set_override(&dir, "s", book, &png).unwrap();
        assert_eq!(
            get_override(&dir, "s", book),
            Some((png.clone(), "image/png".into()))
        );
        assert!(get_override(&dir, "other", book).is_none());
        clear_override(&dir, "s", book).unwrap();
        assert!(get_override(&dir, "s", book).is_none());
    }
}
