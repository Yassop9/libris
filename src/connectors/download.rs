//! Downloads a book offered by a connector, checks that the bytes really are a book, then hands it to the
//! library importer (duplicate detection, classification, metadata). The network goes through `Transport`
//! so tests can use a local server without loosening the SSRF rules used in production.
use super::http;
use crate::device::transfer::naming::sanitize;
use crate::library::import::{self, Imported};
use std::io::{Cursor, Read};
use std::path::Path;

/// Largest book accepted from a connector (held in memory while it is verified).
pub const MAX_DOWNLOAD: u64 = 200 * 1024 * 1024;

pub trait Transport {
    fn allowed(&self, url: &str) -> bool;
    fn get(&self, url: &str, max: u64) -> Result<Vec<u8>, String>;
}

/// Production transport: public HTTPS hosts only, every redirect hop re-checked (see `http`).
pub struct Public;

impl Transport for Public {
    fn allowed(&self, url: &str) -> bool {
        http::url_allowed(url)
    }
    fn get(&self, url: &str, max: u64) -> Result<Vec<u8>, String> {
        http::get(url, max, 180, "application/epub+zip, application/pdf, */*")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Epub,
    Pdf,
    Cbz,
}

impl Kind {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Epub => "epub",
            Self::Pdf => "pdf",
            Self::Cbz => "cbz",
        }
    }
}

/// Recognises EPUB, PDF and CBZ by content (never by name or header) and rejects truncated files.
pub fn detect(bytes: &[u8]) -> Result<Kind, String> {
    let head = &bytes[..bytes.len().min(512)];
    let lower = String::from_utf8_lossy(head).to_ascii_lowercase();
    if lower.trim_start().starts_with("<!doctype") || lower.trim_start().starts_with("<html") {
        return Err("Ce lien mène à une page web, pas à un fichier : ouvre la fiche.".into());
    }
    if bytes.starts_with(b"%PDF-") {
        let tail = &bytes[bytes.len().saturating_sub(2048)..];
        return if tail.windows(5).any(|w| w == b"%%EOF") {
            Ok(Kind::Pdf)
        } else {
            Err(truncated())
        };
    }
    if !bytes.starts_with(b"PK\x03\x04") {
        return Err("Le fichier reçu n’est ni un EPUB, ni un PDF, ni un CBZ (le site a peut-être renvoyé une page d’erreur).".into());
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| truncated())?;
    let mut images = 0usize;
    let mut epub = false;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|_| truncated())?;
        let name = entry.name().to_ascii_lowercase();
        if name == "mimetype" {
            let mut text = String::new();
            let _ = (&mut entry).take(64).read_to_string(&mut text);
            epub |= text.trim() == "application/epub+zip";
        } else if name == "meta-inf/container.xml" {
            epub = true;
        } else if [".jpg", ".jpeg", ".png", ".webp", ".gif"]
            .iter()
            .any(|e| name.ends_with(e))
        {
            images += 1;
        }
    }
    match (epub, images) {
        (true, _) => Ok(Kind::Epub),
        (false, n) if n > 0 => Ok(Kind::Cbz),
        _ => Err("Cette archive n’est ni un EPUB ni un CBZ.".into()),
    }
}

fn truncated() -> String {
    "Téléchargement incomplet : le fichier reçu est tronqué ou corrompu. Réessaie plus tard ou choisis une autre source.".into()
}

/// Fetches `url`, verifies it and imports it into `root`. `Imported::skipped` means an identical file was already there.
pub fn download_and_import(
    transport: &dyn Transport,
    url: &str,
    title: &str,
    author: &str,
    root: &Path,
) -> Result<Imported, String> {
    if !transport.allowed(url) {
        return Err(
            "Adresse de téléchargement refusée (HTTPS vers un site public uniquement).".into(),
        );
    }
    let bytes = transport.get(url, MAX_DOWNLOAD).map_err(|e| {
        if e.contains("trop volumineux") || e.contains("filesize") || e.contains("maximum") {
            "Fichier trop volumineux (200 Mo au plus).".to_string()
        } else {
            format!("Téléchargement impossible : {e}")
        }
    })?;
    if bytes.is_empty() {
        return Err("Le site a renvoyé un fichier vide.".into());
    }
    let kind = detect(&bytes)?;
    let base = match (title.trim(), author.trim()) {
        ("", _) => "Sans titre".to_string(),
        (t, "") => t.to_string(),
        (t, a) => format!("{t} - {a}"),
    };
    let stem: String = sanitize(&base).chars().take(150).collect();
    let name = format!("{}.{}", stem.trim_end_matches(['.', ' ']), kind.extension());
    import::import(root, &name, &mut Cursor::new(bytes), MAX_DOWNLOAD)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    /// Local HTTP server answering every request with `body`; the URL it reports is `http://127.0.0.1:port/…`.
    fn serve(body: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf);
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        format!("http://127.0.0.1:{port}/livre")
    }

    /// Test transport: plain HTTP to the local server, with the same size cap as production.
    struct Local;
    impl Transport for Local {
        fn allowed(&self, url: &str) -> bool {
            url.starts_with("http://127.0.0.1:")
        }
        fn get(&self, url: &str, max: u64) -> Result<Vec<u8>, String> {
            let addr = url
                .strip_prefix("http://")
                .and_then(|r| r.split('/').next())
                .unwrap();
            let mut s = std::net::TcpStream::connect(addr).map_err(|e| e.to_string())?;
            s.write_all(b"GET /livre HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
                .unwrap();
            let mut raw = Vec::new();
            s.take(max + 1024).read_to_end(&mut raw).unwrap();
            let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
            let body = raw[split..].to_vec();
            if body.len() as u64 > max {
                return Err("trop volumineux".into());
            }
            Ok(body)
        }
    }

    fn zip_with(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        let mut z = zip::ZipWriter::new(&mut out);
        let opts = zip::write::SimpleFileOptions::default();
        for (name, data) in files {
            z.start_file(*name, opts).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
        out.into_inner()
    }

    fn epub() -> Vec<u8> {
        zip_with(&[
            ("mimetype", b"application/epub+zip"),
            ("META-INF/container.xml", b"<container/>"),
        ])
    }

    #[test]
    fn detects_formats_by_content_and_rejects_the_rest() {
        assert_eq!(detect(&epub()), Ok(Kind::Epub));
        assert_eq!(detect(&zip_with(&[("01.jpg", b"x")])), Ok(Kind::Cbz));
        assert_eq!(detect(b"%PDF-1.4\nxx\n%%EOF\n"), Ok(Kind::Pdf));
        assert!(detect(b"%PDF-1.4 cut short")
            .unwrap_err()
            .contains("incomplet"));
        assert!(detect(b"<!DOCTYPE html><html>")
            .unwrap_err()
            .contains("page web"));
        assert!(detect(b"hello").is_err());
        assert!(detect(&zip_with(&[("notes.txt", b"x")])).is_err());
        let cut = epub();
        assert!(detect(&cut[..cut.len() - 30])
            .unwrap_err()
            .contains("incomplet"));
    }

    #[test]
    fn downloads_imports_and_flags_duplicates() {
        let root = crate::store::test_dir("conn-dl");
        let url = serve(epub());
        let first = download_and_import(&Local, &url, "Dune", "Frank Herbert", &root).unwrap();
        assert!(!first.skipped);
        assert!(root.join(&first.relative_path).is_file());
        assert!(first.relative_path.to_string_lossy().ends_with(".epub"));
        let again = download_and_import(&Local, &url, "Dune", "Frank Herbert", &root).unwrap();
        assert!(again.skipped, "same bytes must be reported as a duplicate");
        assert_eq!(again.relative_path, first.relative_path);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn refuses_bad_downloads_without_importing() {
        let root = crate::store::test_dir("conn-dl-bad");
        let html = serve(b"<html>Cloudflare</html>".to_vec());
        assert!(download_and_import(&Local, &html, "X", "", &root).is_err());
        // The production transport never talks to loopback, whatever the caller passes.
        assert!(download_and_import(&Public, &html, "X", "", &root)
            .unwrap_err()
            .contains("refusée"));
        assert!(!Public.allowed("http://example.com/a.epub"));
        let big = serve(vec![0u8; 3000]);
        struct Tiny;
        impl Transport for Tiny {
            fn allowed(&self, u: &str) -> bool {
                Local.allowed(u)
            }
            fn get(&self, u: &str, _: u64) -> Result<Vec<u8>, String> {
                Local.get(u, 1000)
            }
        }
        assert!(download_and_import(&Tiny, &big, "X", "", &root)
            .unwrap_err()
            .contains("volumineux"));
        let leftovers = std::fs::read_dir(&root).unwrap().flatten().count();
        assert_eq!(leftovers, 0, "nothing may be left in the library");
        let _ = std::fs::remove_dir_all(&root);
    }
}
