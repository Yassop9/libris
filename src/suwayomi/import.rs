//! Copy of downloaded chapters into the library. Sources are never moved, modified or deleted.

use super::naming::{chapter_file_name, natural_cmp, normalize_number, sanitize};
use super::scan::{scan_downloads, DiskChapter, IMAGE_EXTENSIONS};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub enum ImportStatus {
    Imported,
    /// Imported under a `(2)` name because a different file already had the name.
    Renamed,
    /// Identical file already in the library.
    Skipped,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportEntry {
    pub id: String,
    pub status: ImportStatus,
    pub dest: Option<PathBuf>,
    pub key: Option<ChapterKey>,
    pub message: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ImportReport {
    pub entries: Vec<ImportEntry>,
}

impl ImportReport {
    /// Chapters now present in the library (imported or already identical).
    pub fn keys(&self) -> Vec<ChapterKey> {
        self.entries
            .iter()
            .filter(|e| e.status != ImportStatus::Failed)
            .filter_map(|e| e.key.clone())
            .collect()
    }
}

/// A chapter identified by series + normalized number, comparable across file names.
#[derive(Debug, Clone, Serialize)]
pub struct ChapterKey {
    pub series: String,
    pub number: String,
}

impl ChapterKey {
    pub fn new(series: &str, number: &str) -> Option<Self> {
        Some(Self {
            series: sanitize(series),
            number: normalize_number(number)?,
        })
    }

    /// Parses `Série - Chapitre 012.cbz` (also with a ` (2)` suffix), as found on the reader.
    pub fn from_file_name(name: &str) -> Option<Self> {
        let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
        let stem = match stem.rsplit_once(" (") {
            Some((s, n))
                if n.strip_suffix(')')
                    .is_some_and(|d| d.parse::<u32>().is_ok()) =>
            {
                s
            }
            _ => stem,
        };
        let (series, number) = stem.rsplit_once(" - Chapitre ")?;
        Self::new(series, number)
    }

    fn folded(&self) -> (String, &str) {
        (self.series.to_lowercase(), &self.number)
    }
}

/// Imported chapters the reader does not have yet, in order, without duplicates.
pub fn new_chapters(imported: &[ChapterKey], already_on_device: &[ChapterKey]) -> Vec<ChapterKey> {
    let mut seen: Vec<(String, &str)> = already_on_device.iter().map(ChapterKey::folded).collect();
    let mut out = Vec::new();
    for key in imported {
        if !seen.contains(&key.folded()) {
            seen.push(key.folded());
            out.push(key.clone());
        }
    }
    out
}

pub fn import_chapters(
    downloads_dir: &Path,
    library_dir: &Path,
    selection: &[String],
) -> ImportReport {
    let chapters = match scan_downloads(downloads_dir) {
        Ok(c) => c,
        Err(message) => {
            let entries = selection
                .iter()
                .map(|id| failed(id, message.clone()))
                .collect();
            return ImportReport { entries };
        }
    };
    // Only ids found by the scan are accepted: no path from the caller is ever joined directly.
    let entries = selection
        .iter()
        .map(|id| match chapters.iter().find(|c| &c.id == id) {
            Some(chapter) => import_one(chapter, library_dir),
            None => failed(
                id,
                "Chapitre introuvable dans les téléchargements Suwayomi.".into(),
            ),
        })
        .collect();
    ImportReport { entries }
}

fn failed(id: &str, message: String) -> ImportEntry {
    ImportEntry {
        id: id.into(),
        status: ImportStatus::Failed,
        dest: None,
        key: None,
        message,
    }
}

fn import_one(chapter: &DiskChapter, library_dir: &Path) -> ImportEntry {
    match copy_verified(chapter, library_dir) {
        Ok((status, dest)) => {
            let name = dest
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let message = match status {
                ImportStatus::Skipped => format!("Déjà importé : {} / {name}", chapter.series),
                ImportStatus::Renamed => format!(
                    "Importé sous un autre nom (un fichier différent existait) : {} / {name}",
                    chapter.series
                ),
                _ => format!("Importé : {} / {name}", chapter.series),
            };
            let key = chapter
                .number
                .as_deref()
                .and_then(|n| ChapterKey::new(&chapter.series, n));
            ImportEntry {
                id: chapter.id.clone(),
                status,
                dest: Some(dest),
                key,
                message,
            }
        }
        Err(e) => failed(
            &chapter.id,
            format!("Échec de l’import de {} : {e}", chapter.chapter_name),
        ),
    }
}

fn copy_verified(
    chapter: &DiskChapter,
    library_dir: &Path,
) -> Result<(ImportStatus, PathBuf), String> {
    let dir = library_dir.join(sanitize(&chapter.series));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let name = chapter_file_name(
        &chapter.series,
        chapter.number.as_deref(),
        &chapter.chapter_name,
    );
    let part = dir.join(format!("{name}.part"));
    let result = prepare_part(chapter, &part).and_then(|hash| place(&part, &hash, &dir, &name));
    if !matches!(
        result,
        Ok((ImportStatus::Imported | ImportStatus::Renamed, _))
    ) {
        let _ = fs::remove_file(&part);
    }
    result.map_err(|e| e.to_string())
}

/// Writes the `.part` file (copy or built CBZ), checks it against the source, returns its SHA-256.
fn prepare_part(chapter: &DiskChapter, part: &Path) -> io::Result<String> {
    if chapter.is_folder {
        let pages = build_cbz(&chapter.path, part)?;
        let zip_pages = zip::ZipArchive::new(File::open(part)?)
            .map_err(io::Error::other)?
            .len();
        if zip_pages != pages {
            return Err(io::Error::other("CBZ construit incomplet"));
        }
        return sha256(part);
    }
    fs::copy(&chapter.path, part)?;
    let (src, copy) = (sha256(&chapter.path)?, sha256(part)?);
    if src != copy {
        return Err(io::Error::other("la copie ne correspond pas à l’original"));
    }
    Ok(copy)
}

/// Moves the verified part to the first free name; identical existing file means skip.
fn place(part: &Path, hash: &str, dir: &Path, name: &str) -> io::Result<(ImportStatus, PathBuf)> {
    let stem = name.trim_end_matches(".cbz");
    for n in 1u32.. {
        let candidate = if n == 1 {
            dir.join(name)
        } else {
            dir.join(format!("{stem} ({n}).cbz"))
        };
        if !candidate.exists() {
            fs::rename(part, &candidate)?;
            return Ok((
                if n == 1 {
                    ImportStatus::Imported
                } else {
                    ImportStatus::Renamed
                },
                candidate,
            ));
        }
        if sha256(&candidate)? == hash {
            return Ok((ImportStatus::Skipped, candidate));
        }
    }
    unreachable!()
}

/// Stored (uncompressed) CBZ of the folder's images in natural order; returns the page count.
fn build_cbz(folder: &Path, out: &Path) -> io::Result<usize> {
    let mut pages: Vec<String> = fs::read_dir(folder)?
        .flatten()
        .filter(|e| e.path().is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| {
            n.rsplit_once('.')
                .is_some_and(|(_, x)| IMAGE_EXTENSIONS.contains(&x.to_lowercase().as_str()))
        })
        .collect();
    if pages.is_empty() {
        return Err(io::Error::other("aucune image dans le dossier du chapitre"));
    }
    pages.sort_by(|a, b| natural_cmp(a, b));
    let mut zip = zip::ZipWriter::new(File::create(out)?);
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for page in &pages {
        zip.start_file(page, options).map_err(io::Error::other)?;
        zip.write_all(&fs::read(folder.join(page))?)?;
    }
    zip.finish().map_err(io::Error::other)?;
    Ok(pages.len())
}

fn sha256(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let (mut hasher, mut buf) = (Sha256::new(), [0u8; 64 * 1024]);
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
