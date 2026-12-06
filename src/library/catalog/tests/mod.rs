mod duplicates;
mod grouping;
mod optimized;
mod progress;

use super::{build, is_light_novel_path};
use crate::config::AppConfig;
use crate::library::{LibraryRoot, RootKind};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

static NEXT_TEMP_ID: AtomicUsize = AtomicUsize::new(0);

#[test]
pub(super) fn light_novels_come_from_their_folder_or_tool_not_from_having_a_series() {
    assert!(is_light_novel_path(Path::new(
        "Light Novels/Overlord/Tome 1.epub"
    )));
    assert!(is_light_novel_path(Path::new(
        "[Yarashii] La Boite Exemple, Vol. 1.epub"
    )));
    assert!(!is_light_novel_path(Path::new(
        "Romans/Chair de poule/Tome 2.epub"
    )));
    assert!(!is_light_novel_path(Path::new("Yarashii.epub")));
}

pub(super) struct TempDir(pub(super) PathBuf);

impl TempDir {
    pub(super) fn new() -> Self {
        let nonce = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("libris-catalog-{}-{nonce}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn root(path: PathBuf) -> LibraryRoot {
    LibraryRoot {
        id: path.to_string_lossy().into_owned(),
        name: path.file_name().unwrap().to_string_lossy().into_owned(),
        path,
        kind: RootKind::External,
    }
}

pub(super) fn write_epub(path: &PathBuf, title: &str) {
    let mut archive = ZipWriter::new(fs::File::create(path).unwrap());
    archive
        .start_file("META-INF/container.xml", SimpleFileOptions::default())
        .unwrap();
    archive
        .write_all(br#"<container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#)
        .unwrap();
    archive
        .start_file("OEBPS/content.opf", SimpleFileOptions::default())
        .unwrap();
    write!(
        archive,
        "<package xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><metadata><dc:title>{title}</dc:title></metadata></package>"
    )
    .unwrap();
    archive.finish().unwrap();
}

pub(super) fn write_epub_series(path: &PathBuf, title: &str, series: &str, volume: &str) {
    let mut archive = ZipWriter::new(fs::File::create(path).unwrap());
    archive
        .start_file("META-INF/container.xml", SimpleFileOptions::default())
        .unwrap();
    archive
        .write_all(br#"<container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#)
        .unwrap();
    archive
        .start_file("OEBPS/content.opf", SimpleFileOptions::default())
        .unwrap();
    write!(
        archive,
        "<package xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><metadata><dc:title>{title}</dc:title><meta name=\"calibre:series\" content=\"{series}\"/><meta name=\"calibre:series_index\" content=\"{volume}\"/></metadata></package>"
    )
    .unwrap();
    archive.finish().unwrap();
}

pub(super) fn write_epub_series_author(
    path: &PathBuf,
    title: &str,
    series: &str,
    volume: &str,
    author: &str,
) {
    let mut archive = ZipWriter::new(fs::File::create(path).unwrap());
    archive
        .start_file("META-INF/container.xml", SimpleFileOptions::default())
        .unwrap();
    archive
        .write_all(br#"<container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#)
        .unwrap();
    archive
        .start_file("OEBPS/content.opf", SimpleFileOptions::default())
        .unwrap();
    write!(
        archive,
        "<package xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><metadata><dc:title>{title}</dc:title><dc:creator>{author}</dc:creator><meta name=\"calibre:series\" content=\"{series}\"/><meta name=\"calibre:series_index\" content=\"{volume}\"/></metadata></package>"
    )
    .unwrap();
    archive.finish().unwrap();
}
