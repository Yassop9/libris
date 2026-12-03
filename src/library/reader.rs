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

/// The chosen cover follows its book to a new path.
pub fn relocate_override(dir: &Path, from: (&str, &Path), to: (&str, &Path)) -> Result<(), String> {
    crate::store::update_json(&index_file(dir), |m: &mut BTreeMap<String, Override>| {
        if let Some(entry) = m.remove(&key(from.0, from.1)) {
            m.insert(key(to.0, to.1), entry);
        }
    })
}

pub fn get_override(dir: &Path, source_id: &str, path: &Path) -> Option<(Vec<u8>, String)> {
    let index: BTreeMap<String, Override> = crate::store::read_json(&index_file(dir)).ok()?;
    let entry = index.get(&key(source_id, path))?;
    let bytes = std::fs::read(dir.join("cover-overrides").join(&entry.file)).ok()?;
    Some((bytes, entry.mime.clone()))
}

/// Spine of an EPUB as archive paths, in reading order (fixed-layout books included).
pub fn epub_spine(book: &Path) -> Result<Vec<String>, String> {
    match crate::epub::book::Book::open_with(book, true)? {
        crate::epub::book::Opened::Book(b) => Ok(b.spine),
        crate::epub::book::Opened::Skip(reason) => Err(reason),
    }
}

fn epub_mime(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "xhtml" | "xht" => "application/xhtml+xml; charset=utf-8",
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

/// Raw bytes and MIME type of an archive entry; `inner` must be a plain relative path.
pub fn epub_file(book: &Path, inner: &str) -> Result<(Vec<u8>, &'static str), String> {
    if inner.is_empty()
        || inner.starts_with('/')
        || inner.contains('\\')
        || inner.split('/').any(|part| part == ".." || part == ".")
    {
        return Err("Chemin interne refusé.".into());
    }
    let mut archive = open(book)?;
    let entry = archive
        .by_name(inner)
        .map_err(|_| "Fichier introuvable.".to_owned())?;
    if entry.size() > MAX_ENTRY_BYTES {
        return Err("Fichier trop volumineux.".into());
    }
    let mut bytes = Vec::new();
    entry
        .take(MAX_ENTRY_BYTES)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    Ok((bytes, epub_mime(inner)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn epub_spine_files_and_traversal() {
        let dir = crate::store::test_dir("reader-epub");
        let path = dir.join("b.epub");
        let mut w = zip::ZipWriter::new(File::create(&path).unwrap());
        let files = [
            (
                "META-INF/container.xml",
                r#"<container><rootfiles><rootfile full-path="OEBPS/c.opf"/></rootfiles></container>"#,
            ),
            (
                "OEBPS/c.opf",
                r#"<package><manifest><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/><item id="b" href="b%20b.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="b"/><itemref idref="a"/></spine></package>"#,
            ),
            ("OEBPS/a.xhtml", "<p>a</p>"),
            ("OEBPS/b b.xhtml", "<p>b</p>"),
        ];
        for (name, body) in files {
            w.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            w.write_all(body.as_bytes()).unwrap();
        }
        w.finish().unwrap();
        assert_eq!(
            epub_spine(&path).unwrap(),
            ["OEBPS/b b.xhtml", "OEBPS/a.xhtml"]
        );
        let (bytes, mime) = epub_file(&path, "OEBPS/a.xhtml").unwrap();
        assert_eq!(
            (bytes.as_slice(), mime),
            (&b"<p>a</p>"[..], "application/xhtml+xml; charset=utf-8")
        );
        for bad in [
            "../x",
            "OEBPS/../META-INF/container.xml",
            "/OEBPS/a.xhtml",
            "a\\b",
            "",
            "nope.xhtml",
        ] {
            assert!(epub_file(&path, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn epub_mime_mapping() {
        assert_eq!(epub_mime("x.CSS"), "text/css; charset=utf-8");
        assert_eq!(epub_mime("f.woff2"), "font/woff2");
        assert_eq!(epub_mime("i.svg"), "image/svg+xml");
        assert_eq!(epub_mime("i.jpeg"), "image/jpeg");
        assert_eq!(epub_mime("x.bin"), "application/octet-stream");
    }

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
