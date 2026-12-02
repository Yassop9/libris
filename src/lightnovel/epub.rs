//! EPUB 3 writer for exported light novel chapters.

use super::sanitize::xml_escape;
use super::LnError;
use sha2::{Digest, Sha256};
use std::io::{Cursor, Write};
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

pub struct Cover {
    pub data: Vec<u8>,
    pub ext: &'static str,
    pub mime: &'static str,
}

pub struct Book {
    pub title: String,
    pub author: String,
    pub series: String,
    pub series_index: u32,
    pub language: String,
    pub source_url: String,
    pub publisher: String,
    /// Already sanitized XHTML.
    pub summary: String,
    pub cover: Option<Cover>,
    /// (title, sanitized XHTML body)
    pub chapters: Vec<(String, String)>,
    /// Human readable list of chapters that could not be exported.
    pub skipped: Vec<String>,
    /// ISO 8601 UTC, `YYYY-MM-DDThh:mm:ssZ`.
    pub modified: String,
}

pub fn detect_cover(data: Vec<u8>) -> Option<Cover> {
    let (ext, mime) = if data.starts_with(&[0xff, 0xd8, 0xff]) {
        ("jpg", "image/jpeg")
    } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        ("png", "image/png")
    } else if data.len() > 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        ("webp", "image/webp")
    } else {
        return None;
    };
    Some(Cover { data, ext, mime })
}

fn page(title: &str, body: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xml:lang=\"fr\" lang=\"fr\">\
         <head><meta charset=\"utf-8\"/><title>{}</title><link rel=\"stylesheet\" href=\"style.css\"/></head><body>{body}</body></html>",
        xml_escape(title)
    )
}

/// True when the chapter body already starts with its title (avoids a doubled heading).
fn repeats_title(title: &str, body: &str) -> bool {
    let alnum = |s: &str| {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    let key: String = alnum(title).chars().take(40).collect();
    let mut in_tag = false;
    let text: String = body
        .chars()
        .filter(|c| {
            if *c == '<' {
                in_tag = true
            } else if *c == '>' {
                in_tag = false;
                return false;
            }
            !in_tag
        })
        .take(600)
        .collect();
    !key.is_empty() && alnum(&text).contains(&key)
}

/// Stable id: same novel + same chapters give the same identifier.
fn identifier(b: &Book) -> String {
    let h = Sha256::digest(format!(
        "{}|{}|{}",
        b.source_url,
        b.series_index,
        b.chapters.len()
    ));
    let mut x: [u8; 16] = h[..16].try_into().unwrap();
    x[6] = (x[6] & 0x0f) | 0x50;
    x[8] = (x[8] & 0x3f) | 0x80;
    let hex: String = x.iter().map(|c| format!("{c:02x}")).collect();
    format!(
        "urn:uuid:{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

pub fn build(b: &Book) -> Result<Vec<u8>, LnError> {
    let io = |e: zip::result::ZipError| LnError::Io(format!("Création de l’EPUB impossible : {e}"));
    let ioe = |e: std::io::Error| LnError::Io(format!("Création de l’EPUB impossible : {e}"));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut z = ZipWriter::new(Cursor::new(Vec::new()));
    let put = |z: &mut ZipWriter<Cursor<Vec<u8>>>,
               name: &str,
               data: &[u8],
               o: SimpleFileOptions|
     -> Result<(), LnError> {
        z.start_file(name, o).map_err(io)?;
        z.write_all(data).map_err(ioe)
    };
    put(&mut z, "mimetype", b"application/epub+zip", stored)?; // must be first and stored
    put(
        &mut z,
        "META-INF/container.xml",
        b"<?xml version=\"1.0\"?><container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\">\
          <rootfiles><rootfile full-path=\"OEBPS/content.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles></container>",
        deflated,
    )?;
    let css = "body{font-family:serif;line-height:1.5;margin:0 4%}h1,h2{text-align:center;margin:1.5em 0}p{text-indent:1.2em;margin:0 0 .4em}";
    put(&mut z, "OEBPS/style.css", css.as_bytes(), deflated)?;

    let mut items = vec![
        "<item id=\"infos\" href=\"infos.xhtml\" media-type=\"application/xhtml+xml\"/>"
            .to_string(),
    ];
    let mut spine = vec!["<itemref idref=\"infos\"/>".to_string()];
    let mut toc = vec!["<li><a href=\"infos.xhtml\">À propos</a></li>".to_string()];

    let mut about = format!(
        "<h1>{}</h1><p><b>{}</b></p><p>{}</p>{}<hr/>",
        xml_escape(&b.series),
        xml_escape(&b.author),
        xml_escape(&b.title),
        b.summary
    );
    about += &format!(
        "<p><small>Source : {} ({}), exporté le {} pour lecture personnelle.</small></p>",
        xml_escape(&b.source_url),
        xml_escape(&b.publisher),
        xml_escape(b.modified.split('T').next().unwrap_or(""))
    );
    if !b.skipped.is_empty() {
        about += &format!(
            "<p><small>Chapitres non exportés : {}</small></p>",
            xml_escape(&b.skipped.join("; "))
        );
    }
    put(
        &mut z,
        "OEBPS/infos.xhtml",
        page(&b.title, &about).as_bytes(),
        deflated,
    )?;

    if let Some(c) = &b.cover {
        put(&mut z, &format!("OEBPS/cover.{}", c.ext), &c.data, deflated)?;
        items.push(format!(
            "<item id=\"cover\" href=\"cover.{}\" media-type=\"{}\" properties=\"cover-image\"/>",
            c.ext, c.mime
        ));
    }
    for (n, (title, body)) in b.chapters.iter().enumerate() {
        let file = format!("c{:04}.xhtml", n + 1);
        let t = xml_escape(title);
        let head = if repeats_title(title, body) {
            String::new()
        } else {
            format!("<h2>{t}</h2>")
        };
        put(
            &mut z,
            &format!("OEBPS/{file}"),
            page(title, &format!("{head}{body}")).as_bytes(),
            deflated,
        )?;
        items.push(format!(
            "<item id=\"c{}\" href=\"{file}\" media-type=\"application/xhtml+xml\"/>",
            n + 1
        ));
        spine.push(format!("<itemref idref=\"c{}\"/>", n + 1));
        toc.push(format!("<li><a href=\"{file}\">{t}</a></li>"));
    }
    let nav = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" xml:lang=\"fr\" lang=\"fr\">\
         <head><meta charset=\"utf-8\"/><title>Sommaire</title></head><body><nav epub:type=\"toc\"><h1>Sommaire</h1><ol>{}</ol></nav></body></html>",
        toc.concat()
    );
    put(&mut z, "OEBPS/nav.xhtml", nav.as_bytes(), deflated)?;
    items.push("<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>".into());

    let series = xml_escape(&b.series);
    let opf = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"id\" xml:lang=\"{lang}\">\
         <metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:identifier id=\"id\">{id}</dc:identifier><dc:title>{title}</dc:title>\
         <dc:creator>{author}</dc:creator><dc:language>{lang}</dc:language><dc:source>{src}</dc:source><dc:publisher>{publ}</dc:publisher>\
         <meta property=\"dcterms:modified\">{modified}</meta>\
         <meta property=\"belongs-to-collection\" id=\"series\">{series}</meta><meta refines=\"#series\" property=\"collection-type\">series</meta>\
         <meta refines=\"#series\" property=\"group-position\">{idx}</meta>\
         <meta name=\"calibre:series\" content=\"{series}\"/><meta name=\"calibre:series_index\" content=\"{idx}\"/>{cover}</metadata>\
         <manifest>{items}</manifest><spine>{spine}</spine></package>",
        lang = xml_escape(&b.language),
        id = identifier(b),
        title = xml_escape(&b.title),
        author = xml_escape(&b.author),
        src = xml_escape(&b.source_url),
        publ = xml_escape(&b.publisher),
        modified = xml_escape(&b.modified),
        idx = b.series_index,
        cover = if b.cover.is_some() { "<meta name=\"cover\" content=\"cover\"/>" } else { "" },
        items = items.concat(),
        spine = spine.concat(),
    );
    put(&mut z, "OEBPS/content.opf", opf.as_bytes(), deflated)?;
    Ok(z.finish().map_err(io)?.into_inner())
}

/// Writes through `<path>.part` then renames, so a crash never leaves a truncated EPUB under the final name.
pub fn write_atomic(path: &Path, data: &[u8]) -> Result<(), LnError> {
    let part = path.with_extension("epub.part");
    let r = std::fs::write(&part, data).and_then(|_| std::fs::rename(&part, path));
    if r.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    r.map_err(|e| LnError::Io(format!("Écriture de {} impossible : {e}", path.display())))
}

/// Current UTC time as `YYYY-MM-DDThh:mm:ssZ` (civil-from-days, no chrono dependency).
pub fn now_iso() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs()) as i64;
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn book() -> Book {
        Book {
            title: "Chapitres 1 à 2".into(),
            author: "A <B> & C".into(),
            series: "Re:Zero".into(),
            series_index: 1,
            language: "fr".into(),
            source_url: "https://exemple.fr/roman?a=1&b=2".into(),
            publisher: "Exemple".into(),
            summary: "<p>Résumé</p>".into(),
            cover: detect_cover(b"\x89PNG\r\n\x1a\nxxxx".to_vec()),
            chapters: vec![
                ("Ch <1>".into(), "<p>Un</p>".into()),
                ("Ch 2".into(), "<p>Deux</p>".into()),
            ],
            skipped: vec!["Ch 3 (vide)".into()],
            modified: "2026-12-02T10:00:00Z".into(),
        }
    }

    fn read(z: &mut zip::ZipArchive<Cursor<Vec<u8>>>, name: &str) -> String {
        let mut s = String::new();
        z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
        s
    }

    #[test]
    fn structure_is_valid_epub3() {
        let bytes = build(&book()).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let first = z.by_index(0).unwrap();
        assert_eq!(first.name(), "mimetype");
        assert_eq!(first.compression(), CompressionMethod::Stored);
        drop(first);
        assert_eq!(read(&mut z, "mimetype"), "application/epub+zip");
        let opf = read(&mut z, "OEBPS/content.opf");
        for needle in [
            "<dc:title>Chapitres 1 à 2</dc:title>",
            "<dc:creator>A &lt;B&gt; &amp; C</dc:creator>",
            "<dc:language>fr</dc:language>",
            "name=\"calibre:series\" content=\"Re:Zero\"",
            "<meta property=\"belongs-to-collection\" id=\"series\">Re:Zero</meta>",
            "property=\"group-position\">1<",
            "properties=\"nav\"",
            "properties=\"cover-image\"",
            "https://exemple.fr/roman?a=1&amp;b=2",
        ] {
            assert!(opf.contains(needle), "OPF sans {needle}");
        }
        let nav = read(&mut z, "OEBPS/nav.xhtml");
        assert!(nav.contains("epub:type=\"toc\"") && nav.contains("c0001.xhtml\">Ch &lt;1&gt;<"));
        let c1 = read(&mut z, "OEBPS/c0001.xhtml");
        assert!(c1.contains("<h2>Ch &lt;1&gt;</h2><p>Un</p>"));
        assert!(
            !repeats_title("Chapitre 1", "<p>Autre</p>")
                && repeats_title("Chapitre 1", "<h2>Chapitre 1</h2><p>x</p>")
        );
        assert!(read(&mut z, "OEBPS/infos.xhtml").contains("Chapitres non exportés : Ch 3 (vide)"));
        for n in [
            "OEBPS/content.opf",
            "OEBPS/nav.xhtml",
            "OEBPS/c0002.xhtml",
            "OEBPS/infos.xhtml",
        ] {
            let x = read(&mut z, n);
            let mut r = quick_xml::Reader::from_str(
                x.split_once("<!DOCTYPE html>").map_or(x.as_str(), |p| p.1),
            );
            while !matches!(
                r.read_event().unwrap_or_else(|e| panic!("{n}: {e}")),
                quick_xml::events::Event::Eof
            ) {}
        }
    }

    #[test]
    fn atomic_write_leaves_no_part_file() {
        let d = std::env::temp_dir().join(format!("libris-ln-epub-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("x.epub");
        write_atomic(&f, b"abc").unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"abc");
        assert!(!d.join("x.epub.part").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn iso_time_format() {
        let t = now_iso();
        assert_eq!(t.len(), 20);
        assert!(t.starts_with("20") && t.ends_with('Z'));
    }
}
