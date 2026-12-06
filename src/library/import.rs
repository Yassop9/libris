//! Imports one uploaded book into a library root: stream to disk, verify, classify with the
//! historical layout (`<Série>/<Série> - T007.cbz`, `Romans/…`, `Light Novels/…`, `À vérifier/`),
//! name it safely and move it in without ever overwriting an existing file.
use super::catalog::{is_comic, is_light_novel_path, parse_volume_hint};
use super::fingerprint::full_hash;
use super::metadata;
use super::scanner::BOOK_EXTENSIONS;
use crate::device::transfer::naming::{key, sanitize, volume_number};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_STEM: usize = 180;
const CATEGORIES: [&str; 2] = ["Romans", "Light Novels"];

/// Folder that holds `Romans/` and `Light Novels/`: the root, or the visible sub-folder where the
/// library already keeps them (e.g. `Livres/`), so new books join the existing layout.
pub fn books_dir(root: &Path) -> PathBuf {
    let holds = |dir: &Path| CATEGORIES.iter().any(|c| dir.join(c).is_dir());
    if holds(root) {
        return root.to_path_buf();
    }
    let mut dirs: Vec<PathBuf> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    dirs.into_iter()
        .find(|d| holds(d))
        .unwrap_or_else(|| root.to_path_buf())
}
const UNSORTED: &str = "À vérifier";

#[derive(Debug, PartialEq, Eq)]
pub struct Imported {
    /// Where the file is (or already was, when `skipped`), relative to the root.
    pub relative_path: PathBuf,
    pub skipped: bool,
}

/// A bare file name with a supported book extension; returns (stem, lowercase extension).
pub fn check_name(name: &str) -> Result<(String, String), String> {
    let bad = name.is_empty()
        || name.starts_with('.')
        || name.contains(['/', '\\', '\0'])
        || name.contains("..")
        || name.chars().any(char::is_control);
    if bad {
        return Err("Nom de fichier refusé.".into());
    }
    let path = Path::new(name);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .filter(|e| BOOK_EXTENSIONS.contains(&e.as_str()))
        .ok_or("Format non pris en charge.")?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    Ok((stem.to_owned(), ext))
}

/// How the destination file is named: `keep_name` keeps the original file name (only the folder is
/// classified); `suffix` is appended to the stem (" (Vivlio)").
#[derive(Clone, Copy, Default)]
pub struct Naming<'a> {
    pub keep_name: bool,
    pub suffix: &'a str,
}

pub fn import(
    root: &Path,
    name: &str,
    body: &mut dyn Read,
    limit: u64,
) -> Result<Imported, String> {
    import_with(root, name, body, limit, Naming::default())
}

pub fn import_with(
    root: &Path,
    name: &str,
    body: &mut dyn Read,
    limit: u64,
    naming: Naming,
) -> Result<Imported, String> {
    let (stem, ext) = check_name(name)?;
    if !root.is_dir() {
        return Err("Dossier de bibliothèque indisponible.".into());
    }
    // Staged inside the root (hidden, so scans skip it) to keep the final move on one volume.
    let staging = root.join(format!(".libris-import-{}", crate::store::new_id()));
    fs::create_dir(&staging).map_err(|e| format!("Création du dossier impossible : {e}"))?;
    let result = stage_and_place(root, &staging, (name, &stem, &ext), body, limit, naming);
    let _ = fs::remove_dir_all(&staging);
    result
}

fn stage_and_place(
    root: &Path,
    staging: &Path,
    (name, stem, ext): (&str, &str, &str),
    body: &mut dyn Read,
    limit: u64,
    naming: Naming,
) -> Result<Imported, String> {
    let staged = staging.join(name);
    let io_err = |e: io::Error| format!("Écriture impossible : {e}");
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&staged)
        .map_err(io_err)?;
    let mut hasher = Sha256::new();
    let mut written = 0u64;
    let mut buffer = vec![0u8; 256 * 1024];
    let mut limited = body.take(limit + 1);
    loop {
        let count = limited.read(&mut buffer).map_err(io_err)?;
        if count == 0 {
            break;
        }
        written += count as u64;
        if written > limit {
            return Err("Fichier trop volumineux (2 Go maximum).".into());
        }
        hasher.update(&buffer[..count]);
        file.write_all(&buffer[..count]).map_err(io_err)?;
    }
    file.sync_all().map_err(io_err)?;
    drop(file);
    if written == 0 {
        return Err("Fichier vide.".into());
    }
    let digest = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    if full_hash(&staged).map_err(io_err)? != digest {
        return Err(
            "Vérification d’intégrité échouée : le fichier écrit diffère des données reçues."
                .into(),
        );
    }

    let mut wanted = classify(&staged, stem, ext, name);
    if CATEGORIES.iter().any(|c| wanted.starts_with(c)) {
        if let Ok(base) = books_dir(root).strip_prefix(root) {
            wanted = base.join(wanted);
        }
    }
    if naming.keep_name {
        wanted = wanted.with_file_name(name);
    }
    if !naming.suffix.is_empty() {
        let kept = wanted.file_stem().unwrap_or_default().to_string_lossy();
        wanted = wanted.with_file_name(format!("{kept}{}.{ext}", naming.suffix));
    }
    // One import places at a time so two uploads can't pick the same free name.
    static PLACE: Mutex<()> = Mutex::new(());
    let _guard = PLACE.lock().unwrap_or_else(|p| p.into_inner());
    for attempt in 1..100 {
        let relative = with_suffix(&wanted, attempt);
        let target = root.join(&relative);
        if target.exists() {
            if full_hash(&target).map_err(io_err)? == digest {
                return Ok(Imported {
                    relative_path: relative,
                    skipped: true,
                });
            }
            continue;
        }
        let parent = target.parent().unwrap_or(root);
        fs::create_dir_all(parent).map_err(|e| format!("Création du dossier impossible : {e}"))?;
        if fs::rename(&staged, &target).is_err() {
            // Linked folders can live on another volume: copy through a .part in the target dir.
            copy_synced(&staged, &target, &digest).map_err(io_err)?;
        }
        if let Ok(dir) = File::open(parent) {
            let _ = dir.sync_all();
        }
        return Ok(Imported {
            relative_path: relative,
            skipped: false,
        });
    }
    Err("Trop de fichiers portant déjà ce nom.".into())
}

fn copy_synced(from: &Path, to: &Path, digest: &str) -> io::Result<()> {
    let mut part = to.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let copy = || -> io::Result<()> {
        let mut src = File::open(from)?;
        let mut dst = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&part)?;
        io::copy(&mut src, &mut dst)?;
        dst.sync_all()?;
        if full_hash(&part)? != digest {
            return Err(io::Error::other("copie corrompue"));
        }
        fs::rename(&part, to)
    };
    copy().inspect_err(|_| {
        let _ = fs::remove_file(&part);
    })
}

/// `Titre.epub` -> `Titre (2).epub` for attempt 2; attempt 1 keeps the name.
fn with_suffix(path: &Path, attempt: u32) -> PathBuf {
    if attempt == 1 {
        return path.to_path_buf();
    }
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()));
    path.with_file_name(format!("{stem} ({attempt}){}", ext.unwrap_or_default()))
}

fn clip(text: String) -> String {
    sanitize(&text.chars().take(MAX_STEM).collect::<String>())
}

fn number_text(value: f64) -> String {
    value.to_string()
}

/// Destination relative to the library root.
fn classify(staged: &Path, stem: &str, ext: &str, name: &str) -> PathBuf {
    let file = |title: &str| format!("{}.{ext}", clip(title.to_owned()));
    if is_comic(ext) {
        let meta = metadata::read(staged);
        let hint = parse_volume_hint(stem);
        let series = meta
            .series
            .clone()
            .filter(|_| meta.series_is_explicit)
            .or_else(|| hint.as_ref().and_then(|(series, _)| series.clone()))
            .unwrap_or_else(|| stem.to_owned());
        let volume = meta
            .volume_number
            .clone()
            .or(meta.number.clone())
            .filter(|_| meta.series_is_explicit)
            .or_else(|| hint.map(|(_, n)| number_text(n)));
        let series = sanitize(&series);
        return match volume {
            Some(v) => {
                PathBuf::from(&series).join(file(&format!("{series} - T{}", volume_number(&v))))
            }
            None => PathBuf::from(&series).join(file(stem)),
        };
    }
    if ext == "epub" {
        let meta = metadata::read(staged);
        let category = if is_light_novel_path(Path::new(name)) {
            "Light Novels"
        } else {
            "Romans"
        };
        let title = meta.title.trim().to_owned();
        let series = meta
            .series
            .clone()
            .filter(|s| meta.series_is_explicit && !s.trim().is_empty())
            .map(|s| sanitize(&s));
        if let (Some(series), Some(volume)) = (&series, &meta.volume_number) {
            let suffix = if title.is_empty() || key(&title) == key(series) {
                String::new()
            } else {
                format!(" - {title}")
            };
            return Path::new(category).join(series).join(file(&format!(
                "{series} - T{}{suffix}",
                volume_number(volume)
            )));
        }
        let author = meta
            .author
            .as_deref()
            .map(str::trim)
            .filter(|a| !a.is_empty());
        if let (false, Some(author)) = (title.is_empty(), author) {
            let author = sanitize(author);
            return Path::new(category)
                .join(&author)
                .join(file(&format!("{} - {author}", sanitize(&title))));
        }
        return if category == "Light Novels" {
            Path::new(category).join(file(stem))
        } else {
            Path::new(UNSORTED).join(file(stem))
        };
    }
    Path::new(UNSORTED).join(file(stem))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::test_dir;
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    fn zip(entries: &[(&str, &str)]) -> Vec<u8> {
        let mut archive = ZipWriter::new(io::Cursor::new(Vec::new()));
        for (name, text) in entries {
            archive
                .start_file(*name, SimpleFileOptions::default())
                .unwrap();
            archive.write_all(text.as_bytes()).unwrap();
        }
        archive.finish().unwrap().into_inner()
    }

    fn epub(opf_metadata: &str) -> Vec<u8> {
        zip(&[
            (
                "META-INF/container.xml",
                r#"<container><rootfiles><rootfile full-path="c.opf"/></rootfiles></container>"#,
            ),
            (
                "c.opf",
                &format!(
                    r#"<package xmlns:dc="http://purl.org/dc/elements/1.1/"><metadata>{opf_metadata}</metadata></package>"#
                ),
            ),
        ])
    }

    fn put(root: &Path, name: &str, data: &[u8]) -> Result<Imported, String> {
        import(root, name, &mut &data[..], MAX_BYTES)
    }

    #[test]
    fn classifies_with_the_library_layout() {
        let root = test_dir("import-classify");
        let mut cases: Vec<(&str, Vec<u8>, &str)> = vec![
            (
                "Berserk - T7.cbz",
                zip(&[("1.jpg", "x")]),
                "Berserk/Berserk - T007.cbz",
            ),
            (
                "x.cbz",
                zip(&[(
                    "ComicInfo.xml",
                    "<ComicInfo><Series>Dr: Stone</Series><Volume>12</Volume></ComicInfo>",
                )]),
                "Dr Stone/Dr Stone - T012.cbz",
            ),
            (
                "tour2.epub",
                epub(
                    r#"<dc:title>La Tour</dc:title><dc:creator>Camille</dc:creator><meta property="belongs-to-collection">Les Tours</meta><meta property="group-position">2</meta>"#,
                ),
                "Romans/Les Tours/Les Tours - T002 - La Tour.epub",
            ),
            (
                "[Yarashii] Foo.epub",
                epub(
                    r#"<dc:title>Foo</dc:title><dc:creator>Bar</dc:creator><meta property="belongs-to-collection">Foo</meta><meta property="group-position">1</meta>"#,
                ),
                "Light Novels/Foo/Foo - T001.epub",
            ),
            (
                "solo.epub",
                epub(r#"<dc:title>Seul</dc:title><dc:creator>Une Autrice</dc:creator>"#),
                "Romans/Une Autrice/Seul - Une Autrice.epub",
            ),
            ("mystery.epub", epub(""), "À vérifier/mystery.epub"),
            ("notes.pdf", b"%PDF-1.4".to_vec(), "À vérifier/notes.pdf"),
        ];
        for (name, data, expected) in cases.drain(..) {
            let done = put(&root, name, &data).unwrap();
            assert_eq!(done.relative_path, PathBuf::from(expected), "{name}");
            assert!(!done.skipped);
            assert!(root.join(expected).is_file());
        }
        // Nothing left behind in the staging area.
        assert!(!fs::read_dir(&root).unwrap().any(|e| e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".libris-import")));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn books_join_the_folder_that_already_holds_them() {
        let root = test_dir("import-books-dir");
        fs::create_dir_all(root.join("Livres/Romans")).unwrap();
        fs::create_dir_all(root.join(".cache/Romans")).unwrap(); // hidden folders never count
        assert_eq!(books_dir(&root), root.join("Livres"));
        let solo = epub(r#"<dc:title>Seul</dc:title><dc:creator>Une Autrice</dc:creator>"#);
        assert_eq!(
            put(&root, "solo.epub", &solo).unwrap().relative_path,
            PathBuf::from("Livres/Romans/Une Autrice/Seul - Une Autrice.epub")
        );
        let ln = epub(
            r#"<dc:title>Foo</dc:title><dc:creator>Bar</dc:creator><meta property="belongs-to-collection">Foo</meta><meta property="group-position">1</meta>"#,
        );
        assert_eq!(
            put(&root, "[Yarashii] Foo.epub", &ln)
                .unwrap()
                .relative_path,
            PathBuf::from("Livres/Light Novels/Foo/Foo - T001.epub")
        );
        // Comics and unsorted files keep their place at the root.
        assert_eq!(
            put(&root, "Berserk - T7.cbz", &zip(&[("1.jpg", "x")]))
                .unwrap()
                .relative_path,
            PathBuf::from("Berserk/Berserk - T007.cbz")
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn never_overwrites_and_skips_identical() {
        let root = test_dir("import-conflict");
        let first = zip(&[("1.jpg", "one")]);
        let other = zip(&[("1.jpg", "two")]);
        assert_eq!(
            put(&root, "Naruto - T1.cbz", &first).unwrap().relative_path,
            PathBuf::from("Naruto/Naruto - T001.cbz")
        );
        let again = put(&root, "Naruto - T1.cbz", &first).unwrap();
        assert!(again.skipped);
        assert_eq!(
            again.relative_path,
            PathBuf::from("Naruto/Naruto - T001.cbz")
        );
        let renamed = put(&root, "Naruto - T1.cbz", &other).unwrap();
        assert_eq!(
            renamed.relative_path,
            PathBuf::from("Naruto/Naruto - T001 (2).cbz")
        );
        assert!(!renamed.skipped);
        assert_eq!(
            fs::read(root.join("Naruto/Naruto - T001.cbz")).unwrap(),
            first
        );
        assert_eq!(
            fs::read(root.join("Naruto/Naruto - T001 (2).cbz")).unwrap(),
            other
        );
        // The same content again is found behind the suffix too.
        assert!(put(&root, "Naruto - T1.cbz", &other).unwrap().skipped);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn refuses_oversized_bad_names_and_formats() {
        let root = test_dir("import-refuse");
        let err = import(&root, "a.cbz", &mut &[1u8; 100][..], 99).unwrap_err();
        assert!(err.contains("volumineux"));
        for name in [
            "../evil.cbz",
            "a/b.cbz",
            "a\\b.cbz",
            "..cbz",
            ".hidden.cbz",
            "",
            "x\0.cbz",
            "a.exe",
            "noext",
        ] {
            assert!(put(&root, name, b"data").is_err(), "{name:?}");
        }
        assert!(put(&root, "empty.cbz", b"").is_err());
        let leftovers: Vec<_> = fs::read_dir(&root).unwrap().collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
        fs::remove_dir_all(root).unwrap();
    }
}
