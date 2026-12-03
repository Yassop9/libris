//! Integrity check of ZIP-based books (EPUB, CBZ, ZIP): unreadable archive, corrupt entries
//! (CRC), EPUB without mimetype / container / OPF. Slow (reads every byte), so it only runs on
//! demand and its verdict is cached by size + modification time beside the other caches.
use crate::store;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use zip::ZipArchive;

pub fn is_checkable(path: &Path) -> bool {
    matches!(extension(path).as_str(), "epub" | "cbz" | "zip")
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// `None` = healthy, `Some(reason)` = damaged. Other formats are never judged.
pub fn check(path: &Path) -> Option<String> {
    if !is_checkable(path) {
        return None;
    }
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) => return Some(format!("Lecture impossible : {error}")),
    };
    let mut archive = match ZipArchive::new(file) {
        Ok(archive) => archive,
        Err(_) => return Some("Archive ZIP illisible ou incomplète.".into()),
    };
    if archive.is_empty() {
        return Some("Archive vide.".into());
    }
    for index in 0..archive.len() {
        let mut entry = match archive.by_index(index) {
            Ok(entry) => entry,
            Err(_) => return Some(format!("Entrée n°{} illisible.", index + 1)),
        };
        let name = entry.name().to_owned();
        // Reading to the end makes the zip crate verify the CRC-32.
        if io::copy(&mut entry, &mut io::sink()).is_err() {
            return Some(format!("Entrée corrompue : {name}"));
        }
    }
    if extension(path) == "epub" {
        return check_epub(&mut archive);
    }
    None
}

fn check_epub(archive: &mut ZipArchive<File>) -> Option<String> {
    let mut read = |name: &str| -> Option<String> {
        let mut text = String::new();
        archive.by_name(name).ok()?.read_to_string(&mut text).ok()?;
        Some(text)
    };
    if read("mimetype").is_none_or(|m| m.trim() != "application/epub+zip") {
        return Some("EPUB sans fichier « mimetype » valide.".into());
    }
    let Some(container) = read("META-INF/container.xml") else {
        return Some("EPUB sans META-INF/container.xml.".into());
    };
    let Some(opf) = container
        .split("full-path=")
        .nth(1)
        .and_then(|rest| {
            let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            rest[1..].split(quote).next().map(str::to_owned)
        })
        .filter(|p| !p.is_empty())
    else {
        return Some("EPUB sans fichier OPF déclaré.".into());
    };
    if archive.by_name(&opf).is_err() {
        return Some(format!("Fichier OPF introuvable : {opf}"));
    }
    None
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Verdict {
    pub size: u64,
    pub modified: u64,
    pub damaged: Option<String>,
}

fn cache_file(data_dir: &Path) -> PathBuf {
    data_dir.join("cache/integrity.json")
}

fn key(source_id: &str, relative: &Path) -> String {
    format!("{source_id}\n{}", crate::platform::slash_path(relative))
}

pub fn stamp(path: &Path) -> io::Result<(u64, u64)> {
    let meta = std::fs::metadata(path)?;
    let modified = meta
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    Ok((meta.len(), modified))
}

/// Checks `path` unless a verdict for the same size + mtime is cached (or `force`).
pub fn verify(
    data_dir: &Path,
    source_id: &str,
    relative: &Path,
    path: &Path,
    force: bool,
) -> Result<Verdict, String> {
    let (size, modified) = stamp(path).map_err(|e| e.to_string())?;
    let name = key(source_id, relative);
    if !force {
        let cache: BTreeMap<String, Verdict> = store::read_json(&cache_file(data_dir))?;
        if let Some(v) = cache
            .get(&name)
            .filter(|v| v.size == size && v.modified == modified)
        {
            return Ok(v.clone());
        }
    }
    let verdict = Verdict {
        size,
        modified,
        damaged: check(path),
    };
    let saved = verdict.clone();
    store::update_json(
        &cache_file(data_dir),
        move |m: &mut BTreeMap<String, Verdict>| {
            m.insert(name, saved);
        },
    )?;
    Ok(verdict)
}

/// Cached damaged verdicts as (source id, relative path, verdict); nothing is read from the books.
pub fn damaged(data_dir: &Path) -> Result<Vec<(String, PathBuf, Verdict)>, String> {
    let cache: BTreeMap<String, Verdict> = store::read_json(&cache_file(data_dir))?;
    Ok(cache
        .into_iter()
        .filter(|(_, v)| v.damaged.is_some())
        .filter_map(|(k, v)| {
            let (source, path) = k.split_once('\n')?;
            Some((source.to_owned(), PathBuf::from(path), v))
        })
        .collect())
}

/// Moves a verdict with its book; unknown entries are left alone.
pub fn relocate(data_dir: &Path, from: (&str, &Path), to: (&str, &Path)) -> Result<(), String> {
    let (old, new) = (key(from.0, from.1), key(to.0, to.1));
    store::update_json(
        &cache_file(data_dir),
        |m: &mut BTreeMap<String, Verdict>| {
            if let Some(v) = m.remove(&old) {
                m.insert(new, v);
            }
        },
    )
}

pub fn forget(data_dir: &Path, source_id: &str, relative: &Path) -> Result<(), String> {
    let name = key(source_id, relative);
    store::update_json(
        &cache_file(data_dir),
        |m: &mut BTreeMap<String, Verdict>| {
            m.remove(&name);
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::CompressionMethod;

    fn make(path: &Path, files: &[(&str, &str)]) {
        let mut zip = zip::ZipWriter::new(File::create(path).unwrap());
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        for (name, body) in files {
            zip.start_file(*name, options).unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    const CONTAINER: &str = r#"<container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#;

    #[test]
    fn detects_each_kind_of_damage() {
        let dir = store::test_dir("integrity");
        let good = dir.join("good.epub");
        make(
            &good,
            &[
                ("mimetype", "application/epub+zip"),
                ("META-INF/container.xml", CONTAINER),
                ("OEBPS/content.opf", "<package/>"),
            ],
        );
        assert_eq!(check(&good), None);

        let no_mime = dir.join("nomime.epub");
        make(
            &no_mime,
            &[
                ("META-INF/container.xml", CONTAINER),
                ("OEBPS/content.opf", "<package/>"),
            ],
        );
        assert!(check(&no_mime).unwrap().contains("mimetype"));

        let no_opf = dir.join("noopf.epub");
        make(
            &no_opf,
            &[
                ("mimetype", "application/epub+zip"),
                ("META-INF/container.xml", CONTAINER),
            ],
        );
        assert!(check(&no_opf).unwrap().contains("OPF"));

        let cut = dir.join("cut.cbz");
        make(&cut, &[("1.png", &"x".repeat(5000))]);
        let bytes = std::fs::read(&cut).unwrap();
        std::fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();
        assert!(check(&cut).unwrap().contains("ZIP"));

        // Flip one data byte: the central directory stays valid, only the CRC fails.
        let flipped = dir.join("flipped.cbz");
        make(&flipped, &[("1.png", &"abcdefgh".repeat(100))]);
        let mut bytes = std::fs::read(&flipped).unwrap();
        let at = bytes.windows(8).position(|w| w == b"abcdefgh").unwrap();
        bytes[at] = b'Z';
        std::fs::write(&flipped, bytes).unwrap();
        assert!(check(&flipped).unwrap().contains("corrompue"));

        let ok = dir.join("ok.cbz");
        make(&ok, &[("1.png", "img")]);
        assert_eq!(check(&ok), None);
        std::fs::write(dir.join("a.pdf"), b"not a zip").unwrap();
        assert_eq!(
            check(&dir.join("a.pdf")),
            None,
            "other formats are never judged"
        );
    }

    #[test]
    fn cache_is_reused_until_the_file_changes() {
        let dir = store::test_dir("integrity-cache");
        let book = dir.join("b.cbz");
        make(&book, &[("1.png", "img")]);
        let rel = Path::new("b.cbz");
        assert_eq!(verify(&dir, "s", rel, &book, false).unwrap().damaged, None);
        // Same size and mtime: the cached verdict wins even though the file is now junk.
        let (size, _) = stamp(&book).unwrap();
        let meta = std::fs::metadata(&book).unwrap();
        std::fs::write(&book, vec![0u8; size as usize]).unwrap();
        File::options()
            .write(true)
            .open(&book)
            .unwrap()
            .set_modified(meta.modified().unwrap())
            .unwrap();
        assert_eq!(verify(&dir, "s", rel, &book, false).unwrap().damaged, None);
        assert!(verify(&dir, "s", rel, &book, true)
            .unwrap()
            .damaged
            .is_some());
        assert_eq!(damaged(&dir).unwrap().len(), 1);
        relocate(&dir, ("s", rel), ("s", Path::new("x/c.cbz"))).unwrap();
        assert_eq!(damaged(&dir).unwrap()[0].1, PathBuf::from("x/c.cbz"));
        forget(&dir, "s", Path::new("x/c.cbz")).unwrap();
        assert!(damaged(&dir).unwrap().is_empty());
    }
}
