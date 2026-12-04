//! Read-only scan of Suwayomi's download folder.
//! Layout (from the old manager): `<downloadsPath>/mangas/<Source>/<Manga>/<Chapter>[.cbz]`, a chapter being
//! a CBZ when "download as CBZ" is on in Suwayomi, a folder of page images otherwise.

use super::naming::{normalize_number, number_from_name, volume_number};
use serde::Serialize;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const IMAGE_EXTENSIONS: [&str; 6] = ["jpg", "jpeg", "png", "webp", "gif", "avif"];

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DiskChapter {
    /// Path relative to the downloads folder, `/`-separated; the selection key for imports.
    pub id: String,
    pub source: String,
    pub series: String,
    pub chapter_name: String,
    /// Normalized ("012", "012.5"), when reliable.
    pub number: Option<String>,
    /// A whole volume (`Volume 1`), not a chapter: compared with and named like `Série - T001`.
    pub volume: bool,
    pub is_folder: bool,
    #[serde(skip)]
    pub path: PathBuf,
}

fn visible_children(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut out: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .filter(|(n, _)| !n.starts_with('.'))
        .collect();
    out.sort();
    out
}

impl DiskChapter {
    /// Series + number (+ volume or chapter), to compare with the library's files.
    pub fn key(&self) -> Option<super::ChapterKey> {
        super::ChapterKey::with_kind(&self.series, self.number.as_deref()?, self.volume)
    }
}

pub fn scan_downloads(downloads_dir: &Path) -> Result<Vec<DiskChapter>, String> {
    if !downloads_dir.is_dir() {
        return Err(format!(
            "Dossier de téléchargements introuvable : {}",
            downloads_dir.display()
        ));
    }
    // Only Suwayomi's layout (`<dossier>/mangas/<Source>/<Série>/<Chapitre>`): any other folder
    // (e.g. the computer's Downloads) would be read as mangas and its subfolders imported.
    let root = if downloads_dir.join("mangas").is_dir() {
        downloads_dir.join("mangas")
    } else if downloads_dir
        .file_name()
        .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("mangas"))
    {
        downloads_dir.to_path_buf()
    } else {
        return Err(format!(
            "{} n’est pas un dossier de téléchargements Suwayomi : il doit contenir un dossier « mangas ».",
            downloads_dir.display()
        ));
    };
    let mut out = Vec::new();
    for (source, source_path) in visible_children(&root)
        .into_iter()
        .filter(|(_, p)| p.is_dir())
    {
        for (manga, manga_path) in visible_children(&source_path)
            .into_iter()
            .filter(|(_, p)| p.is_dir())
        {
            for (file, path) in visible_children(&manga_path) {
                let is_folder = path.is_dir();
                let is_cbz = file.to_lowercase().ends_with(".cbz") && path.is_file();
                if !is_folder && !is_cbz {
                    continue;
                }
                let chapter_name = file
                    .trim_end_matches(".cbz")
                    .trim_end_matches(".CBZ")
                    .to_string();
                let info = if is_cbz {
                    comic_info(&path)
                } else {
                    ComicInfo::default()
                };
                // Suwayomi also sets <Number> on volumes: "Volume 7" stays a volume.
                let volume = volume_number(&chapter_name);
                let number = volume.clone().or_else(|| {
                    info.number
                        .as_deref()
                        .and_then(normalize_number)
                        .or_else(|| number_from_name(&chapter_name))
                });
                out.push(DiskChapter {
                    id: format!("{source}/{manga}/{file}"),
                    series: info
                        .series
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| manga.clone()),
                    source: source.clone(),
                    chapter_name,
                    number,
                    volume: volume.is_some(),
                    is_folder,
                    path,
                });
            }
        }
    }
    Ok(out)
}

#[derive(Default)]
struct ComicInfo {
    series: Option<String>,
    number: Option<String>,
}

fn tag(xml: &str, name: &str) -> Option<String> {
    let start = xml.find(&format!("<{name}>"))? + name.len() + 2;
    let end = start + xml[start..].find(&format!("</{name}>"))?;
    Some(xml[start..end].trim().to_string())
}

/// ComicInfo.xml written by Suwayomi; naive tag lookup is enough for Series and Number.
fn comic_info(cbz: &Path) -> ComicInfo {
    let read = || -> Option<String> {
        let mut zip = zip::ZipArchive::new(fs::File::open(cbz).ok()?).ok()?;
        let name = zip
            .file_names()
            .find(|n| n.to_lowercase().ends_with("comicinfo.xml"))?
            .to_string();
        let mut xml = String::new();
        zip.by_name(&name)
            .ok()?
            .take(1 << 20)
            .read_to_string(&mut xml)
            .ok()?;
        Some(xml)
    };
    read().map_or_else(ComicInfo::default, |xml| ComicInfo {
        series: tag(&xml, "Series"),
        number: tag(&xml, "Number"),
    })
}
