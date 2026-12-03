//! Demonstration mode (`libris --demo`, `LIBRIS_DEMO=1`): an isolated, temporary profile with a
//! made-up library and a made-up reader. It points `LIBRIS_DATA_DIR` at the temporary folder,
//! so the real configuration, library and reader are never read or written.
use crate::config::{save_to, AppConfig};
use crate::library::{LibraryRoot, RootKind};
use crate::platform::Canonical;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

const PREFIX: &str = "libris-demo-";

/// (series, volumes, volume label)
const MANGAS: [(&str, u32, &str); 5] = [
    ("Les Gardiens du Phare", 6, "Chapitre"),
    ("Brume sur Kyoto", 4, "Tome"),
    ("Le Dernier Alchimiste", 8, "Chapitre"),
    ("Ciel de Verre", 3, "Tome"),
    ("Atelier des Lunes", 5, "Chapitre"),
];
/// (title, author)
const ROMANS: [(&str, &str); 4] = [
    ("Le Jardin des Horloges", "Claire Montaigne"),
    ("Sept Nuits à Lisbonne", "Hugo Ferrand"),
    ("La Cartographe", "Inès Delorme"),
    ("Le Silence des Pierres", "Hugo Ferrand"),
];

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for byte in bytes {
        a = (a + u32::from(*byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend(kind);
    out.extend(data);
    let crc = crc32(&out[start..]);
    out.extend(crc.to_be_bytes());
}

/// A small abstract cover (gradient and stripes) as an uncompressed PNG; colours come from `seed`.
pub fn png(width: u32, height: u32, seed: &str) -> Vec<u8> {
    let hash = {
        use sha2::{Digest, Sha256};
        Sha256::digest(seed.as_bytes())
    };
    let (c1, c2) = ([hash[0], hash[1], hash[2]], [hash[3], hash[4], hash[5]]);
    let mut raw = Vec::with_capacity(((width * 3 + 1) * height) as usize);
    for y in 0..height {
        raw.push(0);
        for x in 0..width {
            let stripe = (x + y / 2) % 30 < 3 || y.abs_diff(height * 72 / 100) < 8;
            for i in 0..3 {
                let t = y as f32 / height as f32;
                let base = f32::from(c1[i]) + (f32::from(c2[i]) - f32::from(c1[i])) * t;
                raw.push(if stripe { 236 } else { base as u8 });
            }
        }
    }
    // zlib stream made of "stored" blocks: no compressor needed.
    let mut z = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65535).peekable();
    while let Some(block) = blocks.next() {
        z.push(u8::from(blocks.peek().is_none()));
        z.extend((block.len() as u16).to_le_bytes());
        z.extend((!(block.len() as u16)).to_le_bytes());
        z.extend(block);
    }
    z.extend(adler32(&raw).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::new();
    header.extend(width.to_be_bytes());
    header.extend(height.to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

fn zip_file(path: &Path, entries: &[(&str, Vec<u8>)]) -> Result<(), String> {
    use zip::write::SimpleFileOptions;
    fs::create_dir_all(path.parent().ok_or("Chemin invalide.")?).map_err(|e| e.to_string())?;
    let file = fs::File::create(path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipWriter::new(file);
    for (name, data) in entries {
        // `mimetype` must come first and uncompressed in an EPUB.
        let method = if *name == "mimetype" {
            zip::CompressionMethod::Stored
        } else {
            zip::CompressionMethod::Deflated
        };
        zip.start_file(
            *name,
            SimpleFileOptions::default().compression_method(method),
        )
        .map_err(|e| e.to_string())?;
        zip.write_all(data).map_err(|e| e.to_string())?;
    }
    zip.finish().map_err(|e| e.to_string())?;
    Ok(())
}

fn cbz(path: &Path, series: &str, number: u32) -> Result<(), String> {
    let mut entries: Vec<(String, Vec<u8>)> = (1..=4)
        .map(|page| {
            (
                format!("{page:03}.png"),
                png(200, 300, &format!("{series}{number}{page}")),
            )
        })
        .collect();
    entries.push((
        "ComicInfo.xml".into(),
        format!("<ComicInfo><Series>{series}</Series><Number>{number}</Number></ComicInfo>")
            .into_bytes(),
    ));
    let borrowed: Vec<(&str, Vec<u8>)> = entries
        .iter()
        .map(|(n, d)| (n.as_str(), d.clone()))
        .collect();
    zip_file(path, &borrowed)
}

fn epub(path: &Path, title: &str, author: &str) -> Result<(), String> {
    let text: String = (1..=3)
        .map(|i| {
            format!(
                "<p>Chapitre de démonstration {i} de « {title} ». {}</p>",
                "Texte fictif. ".repeat(30)
            )
        })
        .collect();
    let id = crate::library::md5::md5_hex(title.as_bytes());
    let opf = format!(
        "<?xml version=\"1.0\"?><package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"i\"><metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:identifier id=\"i\">demo-{id}</dc:identifier><dc:title>{title}</dc:title><dc:creator>{author}</dc:creator><dc:language>fr</dc:language></metadata><manifest><item id=\"couv\" href=\"couv.png\" media-type=\"image/png\" properties=\"cover-image\"/><item id=\"t\" href=\"t.xhtml\" media-type=\"application/xhtml+xml\"/></manifest><spine><itemref idref=\"t\"/></spine></package>"
    );
    let page = format!("<?xml version=\"1.0\" encoding=\"utf-8\"?><html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>{title}</title></head><body><h1>{title}</h1>{text}</body></html>");
    zip_file(
        path,
        &[
            ("mimetype", b"application/epub+zip".to_vec()),
            ("META-INF/container.xml", b"<?xml version=\"1.0\"?><container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\"><rootfiles><rootfile full-path=\"OEBPS/c.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles></container>".to_vec()),
            ("OEBPS/c.opf", opf.into_bytes()),
            ("OEBPS/couv.png", png(240, 360, title)),
            ("OEBPS/t.xhtml", page.into_bytes()),
        ],
    )
}

fn progress(book: &Path, percent: f64, status: &str) -> Result<(), String> {
    let extension = book.extension().and_then(|e| e.to_str()).unwrap_or("epub");
    let sdr = book.with_extension("sdr");
    fs::create_dir_all(&sdr).map_err(|e| e.to_string())?;
    fs::write(
        sdr.join(format!("metadata.{extension}.lua")),
        format!("return {{\n    [\"percent_finished\"] = {percent},\n    [\"summary\"] = {{\n        [\"status\"] = \"{status}\",\n        [\"modified\"] = \"2026-11-20\",\n    }},\n}}\n"),
    )
    .map_err(|e| e.to_string())
}

/// Builds the library (`<root>/Bibliotheque`, with the shelves Mangas and Romans) and the
/// made-up reader (`<root>/Vivlio`). Refuses a folder that already has content.
pub fn build_content(root: &Path) -> Result<(PathBuf, PathBuf), String> {
    if root.is_dir()
        && fs::read_dir(root)
            .map_err(|e| e.to_string())?
            .next()
            .is_some()
    {
        return Err(format!("{} existe déjà et n’est pas vide.", root.display()));
    }
    let (library, reader) = (root.join("Bibliotheque"), root.join("Vivlio"));
    for (i, (series, count, label)) in MANGAS.iter().enumerate() {
        for n in 1..=*count {
            let name = format!("{label} {n:03}.cbz");
            let on_mac = library.join("Mangas").join(series).join(&name);
            let on_reader = reader.join("Livres/Mangas").join(series).join(&name);
            let only_reader = i == 3 && n == 1; // « Ciel de Verre » tome 1 : liseuse seulement
            let sent = (matches!(i, 0 | 3) && n <= 3) || (i == 2 && n <= 5);
            cbz(if only_reader { &on_reader } else { &on_mac }, series, n)?;
            if !only_reader && sent {
                fs::create_dir_all(on_reader.parent().expect("parent"))
                    .map_err(|e| e.to_string())?;
                fs::copy(&on_mac, &on_reader).map_err(|e| e.to_string())?;
            }
        }
    }
    for (j, (title, author)) in ROMANS.iter().enumerate() {
        let file = format!("{title} - {author}.epub");
        let on_mac = library.join("Romans").join(author).join(&file);
        let on_reader = reader.join("Livres/Romans").join(author).join(&file);
        epub(if j % 2 == 1 { &on_mac } else { &on_reader }, title, author)?;
        if j == 2 {
            // also on the computer: identical copy, as after a real transfer
            fs::create_dir_all(on_mac.parent().expect("parent")).map_err(|e| e.to_string())?;
            fs::copy(&on_reader, &on_mac).map_err(|e| e.to_string())?;
        }
    }
    let koreader = reader.join("applications/koreader");
    fs::create_dir_all(&koreader).map_err(|e| e.to_string())?;
    fs::write(
        koreader.join("settings.reader.lua"),
        "return {\n    [\"document_metadata_folder\"] = \"doc\",\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let manga = |series: &str, name: &str| reader.join("Livres/Mangas").join(series).join(name);
    progress(
        &manga("Le Dernier Alchimiste", "Chapitre 001.cbz"),
        1.0,
        "complete",
    )?;
    progress(
        &manga("Le Dernier Alchimiste", "Chapitre 002.cbz"),
        0.45,
        "reading",
    )?;
    progress(
        &reader
            .join("Livres/Romans/Claire Montaigne/Le Jardin des Horloges - Claire Montaigne.epub"),
        0.62,
        "reading",
    )?;
    Ok((library, reader))
}

/// Creates the profile and points the process at it (`LIBRIS_DATA_DIR`, `LIBRIS_DEMO_DIR`).
/// A restarted copy finds `LIBRIS_DEMO_DIR` and reuses the same profile.
pub fn setup() -> Result<PathBuf, String> {
    if let Some(existing) = std::env::var_os("LIBRIS_DEMO_DIR").map(PathBuf::from) {
        if is_profile(&existing) && existing.join("data/config.json").is_file() {
            std::env::set_var("LIBRIS_DATA_DIR", existing.join("data"));
            return Ok(existing);
        }
    }
    let root = std::env::temp_dir().join(format!("{PREFIX}{}", crate::store::new_id()));
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let root = root.canonical().map_err(|e| e.to_string())?;
    let content = root.join("contenu");
    let (library, reader) = build_content(&content)?;
    let data = root.join("data");
    let config = AppConfig {
        library_roots: vec![LibraryRoot::from_path(library, RootKind::Local)],
        vivlio_path: Some(reader),
        ..AppConfig::default()
    };
    save_to(&data.join("config.json"), &config).map_err(|e| e.to_string())?;
    // The demo has nothing to introduce: skip the first-launch welcome.
    crate::app::update_prefs(&data, Some(true), None)?;
    std::env::set_var("LIBRIS_DATA_DIR", &data);
    std::env::set_var("LIBRIS_DEMO_DIR", &root);
    Ok(root)
}

/// Only a folder this module created (right name, directly in the temp folder) is ever removed.
fn is_profile(dir: &Path) -> bool {
    dir.parent()
        == Some(
            &std::env::temp_dir()
                .canonical()
                .unwrap_or_else(|_| std::env::temp_dir()),
        )
        && dir
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with(PREFIX))
}

/// Removes this run's profile (called when startup fails).
pub fn cleanup() {
    if let Some(dir) = std::env::var_os("LIBRIS_DEMO_DIR") {
        remove_profile(Path::new(&dir));
    }
}

pub fn remove_profile(dir: &Path) {
    if is_profile(dir) {
        let _ = fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_is_a_valid_image_with_the_requested_size() {
        let bytes = png(20, 30, "x");
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(u32::from_be_bytes(bytes[16..20].try_into().unwrap()), 20);
        assert_eq!(u32::from_be_bytes(bytes[20..24].try_into().unwrap()), 30);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }

    #[test]
    fn demo_content_is_built_in_an_empty_folder_and_never_over_content() {
        let dir = crate::store::test_dir("demo");
        let content = dir.join("contenu");
        let (library, reader) = build_content(&content).unwrap();
        let cbz_count = |root: &Path| {
            crate::library::scanner::scan_directory(root)
                .unwrap()
                .files
                .len()
        };
        assert!(cbz_count(&library) > 20);
        assert!(cbz_count(&reader.join("Livres")) > 5);
        assert!(reader
            .join("applications/koreader/settings.reader.lua")
            .is_file());
        assert!(crate::device::detect::is_vivlio_root(&reader));
        assert!(
            build_content(&content).is_err(),
            "must refuse a non-empty folder"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn only_demo_profiles_in_the_temp_folder_are_removable() {
        let temp = std::env::temp_dir();
        assert!(!is_profile(&temp.join("Documents")));
        assert!(!is_profile(&temp.join("a").join(format!("{PREFIX}x"))));
        assert!(is_profile(
            &temp.canonical().unwrap().join(format!("{PREFIX}x"))
        ));
        assert!(!is_profile(Path::new("/")));
    }
}
