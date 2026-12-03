#[cfg(test)]
mod tests {
    use super::{extract, CachedCover};
    use std::fs::{self, File};
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    static NEXT_TEMP_ID: AtomicUsize = AtomicUsize::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let nonce = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("libris-cover-{}-{nonce}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_archive(path: &Path, entries: &[(&str, &[u8])]) {
        let mut archive = ZipWriter::new(File::create(path).unwrap());
        for (name, contents) in entries {
            archive
                .start_file(*name, SimpleFileOptions::default())
                .unwrap();
            archive.write_all(contents).unwrap();
        }
        archive.finish().unwrap();
    }

    #[test]
    fn epub_uses_declared_cover() {
        let temp = TempDir::new();
        let root = temp.0.join("library");
        let cache = temp.0.join("cache");
        fs::create_dir_all(&root).unwrap();
        let cover = b"declared cover image";
        write_archive(
            &root.join("book.epub"),
            &[
                (
                    "META-INF/container.xml",
                    br#"<container><rootfiles><rootfile full-path="OPS/book.opf"/></rootfiles></container>"#,
                ),
                (
                    "OPS/book.opf",
                    br#"<package><metadata><meta name="cover" content="front"/></metadata><manifest><item id="front" href="images/front.png" media-type="image/png"/><item id="other" href="images/other.jpg" media-type="image/jpeg"/></manifest></package>"#,
                ),
                ("OPS/images/front.png", cover),
                ("OPS/images/other.jpg", b"other image"),
            ],
        );

        let result: Option<CachedCover> = extract(&root, Path::new("book.epub"), &cache).unwrap();

        let result = result.expect("the declared EPUB cover should be extracted");
        assert_eq!(result.mime_type, "image/png");
        assert_eq!(fs::read(result.path).unwrap(), cover);
    }

    #[test]
    fn cbz_uses_first_visible_image() {
        let temp = TempDir::new();
        let root = temp.0.join("library");
        let cache = temp.0.join("cache");
        fs::create_dir_all(&root).unwrap();
        write_archive(
            &root.join("book.cbz"),
            &[
                ("z-last.png", b"last image"),
                (".hidden.png", b"hidden image"),
                ("a-first.jpg", b"first visible image"),
            ],
        );

        let result = extract(&root, Path::new("book.cbz"), &cache).unwrap();

        let result = result.expect("the CBZ should contain an image");
        assert_eq!(result.mime_type, "image/jpeg");
        assert_eq!(fs::read(result.path).unwrap(), b"first visible image");
    }

    #[test]
    fn extracted_cover_is_reused_until_the_book_changes() {
        let temp = TempDir::new();
        let root = temp.0.join("library");
        let cache = temp.0.join("cache");
        fs::create_dir_all(&root).unwrap();
        let book = root.join("book.cbz");
        write_archive(&book, &[("page.jpg", b"first cover")]);
        let first = extract(&root, Path::new("book.cbz"), &cache)
            .unwrap()
            .unwrap();

        // Same size and date, unreadable content: only the index can answer.
        let modified = fs::metadata(&book).unwrap().modified().unwrap();
        let size = fs::metadata(&book).unwrap().len() as usize;
        fs::write(&book, vec![0_u8; size]).unwrap();
        File::options()
            .write(true)
            .open(&book)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        let reused = extract(&root, Path::new("book.cbz"), &cache)
            .unwrap()
            .unwrap();
        assert_eq!(reused, first);

        write_archive(&book, &[("page.png", b"second cover, longer")]);
        let changed = extract(&root, Path::new("book.cbz"), &cache)
            .unwrap()
            .unwrap();
        assert_eq!(fs::read(changed.path).unwrap(), b"second cover, longer");
    }

    #[test]
    fn malformed_archive_has_no_cover() {
        let temp = TempDir::new();
        let root = temp.0.join("library");
        let cache = temp.0.join("cache");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("broken.epub"), b"not a zip archive").unwrap();

        assert!(extract(&root, Path::new("broken.epub"), &cache)
            .unwrap()
            .is_none());
    }

    #[test]
    fn adjacent_local_cover_takes_priority_over_archive_contents() {
        let temp = TempDir::new();
        let root = temp.0.join("library");
        let cache = temp.0.join("cache");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("book.epub"), b"not an epub").unwrap();
        fs::write(root.join("book.jpg"), b"local cover image").unwrap();

        let cover = extract(&root, Path::new("book.epub"), &cache)
            .unwrap()
            .unwrap();

        assert_eq!(cover.mime_type, "image/jpeg");
        assert_eq!(fs::read(cover.path).unwrap(), b"local cover image");
    }

    #[test]
    fn book_named_cover_precedes_a_generic_folder_cover() {
        let temp = TempDir::new();
        let root = temp.0.join("library");
        let cache = temp.0.join("cache");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("book.epub"), b"not an epub").unwrap();
        fs::write(root.join("book.png"), b"book-specific image").unwrap();
        fs::write(root.join("cover.jpg"), b"generic folder image").unwrap();

        let cover = extract(&root, Path::new("book.epub"), &cache)
            .unwrap()
            .unwrap();

        assert_eq!(cover.mime_type, "image/png");
        assert_eq!(fs::read(cover.path).unwrap(), b"book-specific image");
    }
}
use super::fingerprint::full_hash;
use crate::platform::Canonical;
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use zip::ZipArchive;

const MAX_COVER_BYTES: u64 = 10 * 1024 * 1024;
static NEXT_CACHE_ID: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug)]
pub enum CoverError {
    UnsafePath,
    Io(io::Error),
}

impl fmt::Display for CoverError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsafePath => formatter.write_str("Le chemin du livre sort de sa source."),
            Self::Io(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for CoverError {}

impl From<io::Error> for CoverError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedCover {
    pub path: PathBuf,
    pub mime_type: String,
}

/// Extracts a local EPUB or comic image into Libris' cache, without unpacking
/// archive members onto the source folder.
pub fn extract(
    root: &Path,
    relative_path: &Path,
    cache: &Path,
) -> Result<Option<CachedCover>, CoverError> {
    let book_path = canonical_book_path(root, relative_path)?;
    let extension = book_path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();

    if let Some(cover) = adjacent_cover(&book_path, cache)? {
        return Ok(Some(cover));
    }
    if !matches!(extension.as_str(), "pdf" | "epub" | "cbz" | "zip") {
        return Ok(None);
    }

    // Extraction hashes the whole book (often 100 MB): remember its result per file version.
    let index = index_path(&book_path, cache)?;
    if let Some(cached) = read_index(&index, cache) {
        return Ok(cached);
    }
    // Named after the file version, not its full hash: hashing would read the whole book.
    let key = index
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_owned();
    let cover = if extension == "pdf" {
        pdf_cover(&book_path, cache, &key)?
    } else {
        match archive_cover(&book_path, &extension)? {
            Some((bytes, mime_type)) => Some(store_cover(cache, &key, &mime_type, &bytes)?),
            None => None,
        }
    };
    write_index(&index, cover.as_ref());
    Ok(cover)
}

/// Index entry named after the book's path, size and modification time, so any change
/// to the book (or a different book at that path) misses the index.
fn index_path(book: &Path, cache: &Path) -> io::Result<PathBuf> {
    use sha2::{Digest, Sha256};
    let metadata = fs::metadata(book)?;
    let modified = metadata
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let mut hasher = Sha256::new();
    hasher.update(book.to_string_lossy().as_bytes());
    hasher.update(metadata.len().to_le_bytes());
    hasher.update(modified.to_le_bytes());
    let digest = hasher.finalize();
    let name: String = digest[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok(cache.join("index").join(name))
}

/// `Some(None)` is a remembered "no cover"; `None` means the index has no usable entry.
fn read_index(index: &Path, cache: &Path) -> Option<Option<CachedCover>> {
    let contents = fs::read_to_string(index).ok()?;
    let (file, mime_type) = contents.split_once('\n')?;
    if file.is_empty() {
        return Some(None);
    }
    // Only a bare file name inside the cache is trusted.
    if file.contains(['/', '\\']) || file.starts_with('.') {
        return None;
    }
    let path = cache.join(file);
    path.is_file().then(|| {
        Some(CachedCover {
            path,
            mime_type: mime_type.trim().to_owned(),
        })
    })
}

fn write_index(index: &Path, cover: Option<&CachedCover>) {
    let line = match cover {
        Some(cover) => match cover.path.file_name().and_then(|name| name.to_str()) {
            Some(name) => format!("{name}\n{}", cover.mime_type),
            None => return,
        },
        None => "\n".to_owned(),
    };
    // The index is only an accelerator: failing to write it must not fail the request.
    if let Some(parent) = index.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let nonce = NEXT_CACHE_ID.fetch_add(1, Ordering::Relaxed);
    let temporary = index.with_extension(format!("{}-{nonce}.tmp", std::process::id()));
    if fs::write(&temporary, line).is_ok() && fs::rename(&temporary, index).is_err() {
        let _ = fs::remove_file(&temporary);
    }
}

fn adjacent_cover(book: &Path, cache: &Path) -> Result<Option<CachedCover>, CoverError> {
    const IMAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "webp", "gif", "avif"];
    let parent = book.parent().unwrap_or_else(|| Path::new(""));
    let candidates = IMAGE_EXTENSIONS
        .iter()
        .map(|extension| book.with_extension(extension))
        .chain(IMAGE_EXTENSIONS.iter().flat_map(|extension| {
            [
                parent.join(format!("cover.{extension}")),
                parent.join(format!("Cover.{extension}")),
            ]
        }));
    for candidate in candidates {
        if !candidate.is_file() {
            continue;
        }
        let metadata = fs::metadata(&candidate)?;
        if metadata.len() > MAX_COVER_BYTES {
            continue;
        }
        let bytes = fs::read(&candidate)?;
        let Some(mime_type) = image_mime(&candidate.to_string_lossy()) else {
            continue;
        };
        let content_id = full_hash(&candidate)?;
        return store_cover(cache, &content_id, &mime_type, &bytes).map(Some);
    }
    Ok(None)
}

pub(crate) fn canonical_book_path(
    root: &Path,
    relative_path: &Path,
) -> Result<PathBuf, CoverError> {
    if relative_path.as_os_str().is_empty()
        || relative_path.is_absolute()
        || relative_path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(CoverError::UnsafePath);
    }
    let root = root.canonical()?;
    let mut candidate = root.clone();
    let components: Vec<_> = relative_path.components().collect();
    for (index, component) in components.iter().enumerate() {
        candidate.push(component.as_os_str());
        let link_metadata = fs::symlink_metadata(&candidate)?;
        if link_metadata.file_type().is_symlink() {
            let target = fs::metadata(&candidate)?;
            if index + 1 == components.len() || !target.is_dir() {
                return Err(CoverError::UnsafePath);
            }
        } else if index + 1 < components.len() && !link_metadata.is_dir() {
            return Err(CoverError::UnsafePath);
        }
    }
    let book = candidate.canonical()?;
    if !book.is_file() {
        return Err(CoverError::UnsafePath);
    }
    Ok(book)
}

fn archive_cover(path: &Path, extension: &str) -> Result<Option<(Vec<u8>, String)>, CoverError> {
    let file = File::open(path)?;
    let Ok(mut archive) = ZipArchive::new(file) else {
        return Ok(None);
    };
    let candidates = if extension == "epub" {
        epub_cover_candidates(&mut archive)
    } else {
        comic_cover_candidates(&archive)
    };

    for (name, mime_type) in candidates {
        let Ok(entry) = archive.by_name(&name) else {
            continue;
        };
        if entry.is_dir() || entry.size() > MAX_COVER_BYTES {
            continue;
        }
        let mut bytes = Vec::with_capacity(entry.size() as usize);
        if entry
            .take(MAX_COVER_BYTES + 1)
            .read_to_end(&mut bytes)
            .is_err()
            || bytes.len() as u64 > MAX_COVER_BYTES
        {
            continue;
        }
        return Ok(Some((bytes, mime_type)));
    }
    Ok(None)
}

fn epub_cover_candidates(archive: &mut ZipArchive<File>) -> Vec<(String, String)> {
    let Some(container) = read_archive_text(archive, "META-INF/container.xml") else {
        return Vec::new();
    };
    let Some(opf_path) = opf_path(&container) else {
        return Vec::new();
    };
    let Some(opf) = read_archive_text(archive, &opf_path) else {
        return Vec::new();
    };
    let (cover_id, manifest) = parse_manifest(&opf);
    let mut ordered: Vec<_> = Vec::new();

    if let Some(id) = cover_id.as_deref() {
        ordered.extend(manifest.iter().filter(|item| item.id == id));
    }
    ordered.extend(manifest.iter().filter(|item| item.is_cover_property));
    ordered.extend(manifest.iter().filter(|item| {
        item.href
            .rsplit('/')
            .next()
            .is_some_and(|name| name.to_ascii_lowercase().starts_with("cover"))
    }));
    ordered.extend(manifest.iter());

    let base = Path::new(&opf_path)
        .parent()
        .unwrap_or_else(|| Path::new(""));
    let mut candidates = Vec::new();
    for item in ordered {
        if !is_image(&item.media_type, &item.href) {
            continue;
        }
        let Some(name) = archive_href(base, &item.href) else {
            continue;
        };
        let Some(mime_type) = image_mime(&name) else {
            continue;
        };
        if !candidates.iter().any(|(candidate, _)| candidate == &name) {
            candidates.push((name, mime_type));
        }
    }
    candidates
}

struct ManifestItem {
    id: String,
    href: String,
    media_type: String,
    is_cover_property: bool,
}

fn parse_manifest(opf: &str) -> (Option<String>, Vec<ManifestItem>) {
    let mut reader = Reader::from_str(opf);
    reader.config_mut().trim_text(true);
    let mut cover_id = None;
    let mut items = Vec::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(event)) | Ok(Event::Empty(event)) => {
                match event.local_name().as_ref() {
                    b"meta" => {
                        if attribute(&event, "name", reader.decoder()).as_deref() == Some("cover") {
                            cover_id = attribute(&event, "content", reader.decoder());
                        }
                    }
                    b"item" => {
                        if let (Some(id), Some(href)) = (
                            attribute(&event, "id", reader.decoder()),
                            attribute(&event, "href", reader.decoder()),
                        ) {
                            let media_type = attribute(&event, "media-type", reader.decoder())
                                .unwrap_or_default();
                            let is_cover_property =
                                attribute(&event, "properties", reader.decoder()).is_some_and(
                                    |value| {
                                        value
                                            .split_ascii_whitespace()
                                            .any(|part| part == "cover-image")
                                    },
                                );
                            items.push(ManifestItem {
                                id,
                                href,
                                media_type,
                                is_cover_property,
                            });
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    (cover_id, items)
}

fn comic_cover_candidates(archive: &ZipArchive<File>) -> Vec<(String, String)> {
    let mut images: Vec<_> = archive
        .file_names()
        .filter(|name| is_visible_archive_image(name))
        .filter_map(|name| image_mime(name).map(|mime| (name.to_owned(), mime)))
        .collect();
    images.sort_by(|left, right| left.0.to_lowercase().cmp(&right.0.to_lowercase()));
    images
}

pub(super) fn is_visible_archive_image(name: &str) -> bool {
    !name
        .split('/')
        .any(|part| part.starts_with('.') || part == "__MACOSX")
}

fn is_image(media_type: &str, path: &str) -> bool {
    media_type.starts_with("image/") || image_mime(path).is_some()
}

pub(super) fn image_mime(path: &str) -> Option<String> {
    let extension = Path::new(path).extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "jpg" | "jpeg" => Some("image/jpeg".to_owned()),
        "png" => Some("image/png".to_owned()),
        "gif" => Some("image/gif".to_owned()),
        "webp" => Some("image/webp".to_owned()),
        "avif" => Some("image/avif".to_owned()),
        _ => None,
    }
}

fn opf_path(container: &str) -> Option<String> {
    let mut reader = Reader::from_str(container);
    loop {
        match reader.read_event().ok()? {
            Event::Start(event) | Event::Empty(event)
                if event.local_name().as_ref() == b"rootfile" =>
            {
                return attribute(&event, "full-path", reader.decoder());
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

fn read_archive_text(archive: &mut ZipArchive<File>, name: &str) -> Option<String> {
    let entry = archive.by_name(name).ok()?;
    if entry.size() > 2 * 1024 * 1024 {
        return None;
    }
    let mut bytes = Vec::with_capacity(entry.size() as usize);
    entry
        .take(2 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > 2 * 1024 * 1024 {
        return None;
    }
    String::from_utf8(bytes).ok()
}

fn attribute(
    event: &BytesStart<'_>,
    name: &str,
    decoder: quick_xml::encoding::Decoder,
) -> Option<String> {
    event
        .attributes()
        .with_checks(false)
        .filter_map(Result::ok)
        .find(|attribute| attribute.key.local_name().as_ref() == name.as_bytes())
        .and_then(|attribute| attribute.decode_and_unescape_value(decoder).ok())
        .map(|value| value.into_owned())
}

fn archive_href(base: &Path, href: &str) -> Option<String> {
    let href = href.split(['#', '?']).next()?;
    let href = percent_decode(href)?;
    if href.starts_with('/') || href.contains("://") || href.contains('\\') {
        return None;
    }
    let mut parts: Vec<String> = base
        .components()
        .filter_map(|component| match component {
            Component::Normal(value) => value.to_str().map(str::to_owned),
            _ => None,
        })
        .collect();
    for part in href.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other.to_owned()),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn percent_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = hex_value(*bytes.get(index + 1)?)?;
            let low = hex_value(*bytes.get(index + 2)?)?;
            decoded.push((high << 4) | low);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

fn hex_value(value: u8) -> Option<u8> {
    match value {
        b'0'..=b'9' => Some(value - b'0'),
        b'a'..=b'f' => Some(value - b'a' + 10),
        b'A'..=b'F' => Some(value - b'A' + 10),
        _ => None,
    }
}

fn store_cover(
    cache: &Path,
    content_id: &str,
    mime_type: &str,
    bytes: &[u8],
) -> Result<CachedCover, CoverError> {
    let extension = match mime_type {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/avif" => "avif",
        _ => {
            return Ok(CachedCover {
                path: PathBuf::new(),
                mime_type: mime_type.to_owned(),
            })
        }
    };
    fs::create_dir_all(cache)?;
    let target = cache.join(format!("{content_id}.{extension}"));
    if target.is_file() {
        return Ok(CachedCover {
            path: target,
            mime_type: mime_type.to_owned(),
        });
    }
    let nonce = NEXT_CACHE_ID.fetch_add(1, Ordering::Relaxed);
    let temporary = cache.join(format!(".{content_id}-{}-{nonce}.tmp", std::process::id()));
    fs::write(&temporary, bytes)?;
    if let Err(error) = fs::rename(&temporary, &target) {
        let _ = fs::remove_file(&temporary);
        if !target.is_file() {
            return Err(CoverError::Io(error));
        }
    }
    Ok(CachedCover {
        path: target,
        mime_type: mime_type.to_owned(),
    })
}

#[cfg(target_os = "macos")]
fn pdf_cover(
    path: &Path,
    cache: &Path,
    content_id: &str,
) -> Result<Option<CachedCover>, CoverError> {
    let target = cache.join(format!("{content_id}.png"));
    if target.is_file() {
        return Ok(Some(CachedCover {
            path: target,
            mime_type: "image/png".to_owned(),
        }));
    }
    fs::create_dir_all(cache)?;
    let nonce = NEXT_CACHE_ID.fetch_add(1, Ordering::Relaxed);
    let temporary_dir = cache.join(format!("pdf-{}-{nonce}", std::process::id()));
    fs::create_dir_all(&temporary_dir)?;
    let thumbnail = crate::platform::pdf_thumbnail(path, &temporary_dir);
    let bytes = match thumbnail {
        Ok(Some(thumbnail)) => fs::read(thumbnail).map(Some),
        Ok(None) => Ok(None),
        Err(error) => Err(error),
    };
    let _ = fs::remove_dir_all(&temporary_dir);
    let Some(bytes) = bytes? else {
        return Ok(None);
    };
    if bytes.len() as u64 > MAX_COVER_BYTES {
        return Ok(None);
    }
    store_cover(cache, content_id, "image/png", &bytes).map(Some)
}

#[cfg(not(target_os = "macos"))]
fn pdf_cover(_: &Path, _: &Path, _: &str) -> Result<Option<CachedCover>, CoverError> {
    Ok(None)
}
