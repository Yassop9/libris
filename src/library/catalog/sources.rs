use super::text::to_hex;
use super::SourceKind;
use crate::device::progress::{self, ReadingProgress};
use crate::library::scanner::BookFile;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub(super) struct BookSource {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) kind: SourceKind,
    pub(super) scan_root: PathBuf,
}

pub(super) fn source_progress(source: &BookSource, file: &BookFile) -> Option<ReadingProgress> {
    if source.kind != SourceKind::Vivlio {
        return None;
    }
    let mount = source.scan_root.parent()?;
    let koreader_root = mount.join("applications/koreader");
    let relative_path = Path::new("Livres").join(&file.relative_path);
    progress::read(&koreader_root, &relative_path)
        .ok()
        .flatten()
}

pub(crate) fn source_id(path: &Path) -> String {
    let digest = Sha256::digest(path.to_string_lossy().as_bytes());
    format!("source-{}", to_hex(&digest[..12]))
}
