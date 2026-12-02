//! Lazy EPUB reader: container, package, manifest, spine, and the "do not touch" detection.
use super::dom::{self, El};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

pub struct Item {
    pub href: String,
    pub media: String,
    pub props: String,
}

pub struct Book {
    pub zip: ZipArchive<File>,
    pub items: Vec<Item>,
    pub spine: Vec<String>,
}

pub enum Opened {
    Book(Box<Book>),
    /// Reason (French) why this EPUB must not be processed.
    Skip(String),
}

// Algorithms of font obfuscation: harmless, unlike real DRM.
const FONT_ALGOS: [&str; 2] = [
    "http://www.idpf.org/2008/embedding",
    "http://ns.adobe.com/pdf/enc#RC",
];

pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%' && i + 2 < b.len())
            .then(|| {
                std::str::from_utf8(&b[i + 1..i + 3])
                    .ok()
                    .and_then(|h| u8::from_str_radix(h, 16).ok())
            })
            .flatten();
        match hex {
            Some(v) => {
                out.push(v);
                i += 3;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Archive path designated by `href` (fragment dropped) from the file `from`.
pub fn resolve(from: &str, href: &str) -> String {
    let href = percent_decode(href.split('#').next().unwrap_or(""));
    let mut parts: Vec<&str> = if href.starts_with('/') {
        vec![]
    } else {
        from.split('/').collect()
    };
    if !href.starts_with('/') {
        parts.pop();
    }
    for p in href.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

fn parse_xml(data: &[u8]) -> Result<El, String> {
    let s = std::str::from_utf8(data).map_err(|_| "encodage non UTF-8".to_string())?;
    dom::parse(s.trim_start_matches('\u{feff}')).map(|(_, r)| r)
}

impl Book {
    pub fn read(&mut self, name: &str) -> Option<Vec<u8>> {
        let mut f = self.zip.by_name(name).ok()?;
        let mut v = Vec::with_capacity(f.size() as usize);
        f.read_to_end(&mut v).ok()?;
        Some(v)
    }

    pub fn has(&self, name: &str) -> bool {
        self.zip.file_names().any(|n| n == name)
    }

    /// Err = not a readable zip. Ok(Skip) = readable but out of scope.
    pub fn open(path: &Path) -> Result<Opened, String> {
        Self::open_with(path, false)
    }

    /// `allow_fixed`: keep fixed-layout books (the reader shows their pages as-is).
    pub fn open_with(path: &Path, allow_fixed: bool) -> Result<Opened, String> {
        let file = File::open(path).map_err(|e| format!("Lecture impossible : {e}"))?;
        let zip = ZipArchive::new(file)
            .map_err(|e| format!("EPUB illisible (archive ZIP invalide) : {e}"))?;
        let mut b = Book {
            zip,
            items: vec![],
            spine: vec![],
        };
        let skip = |m: &str| Ok(Opened::Skip(m.to_string()));

        if b.has("META-INF/encryption.xml") {
            let Some(enc) = b
                .read("META-INF/encryption.xml")
                .and_then(|d| parse_xml(&d).ok())
            else {
                return skip("Non applicable : fichier de chiffrement illisible.");
            };
            let drm = enc
                .descendants()
                .iter()
                .any(|e| e.ln == "encryptionmethod" && !FONT_ALGOS.contains(&e.attr("Algorithm")));
            if drm {
                return skip("Non applicable : livre protégé (DRM).");
            }
        }
        let Some(container) = b
            .read("META-INF/container.xml")
            .and_then(|d| parse_xml(&d).ok())
        else {
            return skip("Non applicable : container.xml absent ou illisible.");
        };
        let opf_path = container
            .descendants()
            .iter()
            .find(|e| e.ln == "rootfile")
            .map(|e| e.attr("full-path").to_string());
        let Some(opf_path) = opf_path.filter(|p| !p.is_empty()) else {
            return skip("Non applicable : fichier OPF introuvable.");
        };
        let Some(opf) = b.read(&opf_path).and_then(|d| parse_xml(&d).ok()) else {
            return skip("Non applicable : fichier OPF illisible.");
        };
        let fixed = opf.descendants().iter().any(|e| {
            (e.ln == "meta"
                && e.attr("property") == "rendition:layout"
                && e.text().trim() == "pre-paginated")
                || (e.ln == "meta"
                    && e.attr("name") == "fixed-layout"
                    && e.attr("content") == "true")
                || (e.ln == "itemref"
                    && e.attr("properties")
                        .contains("rendition:layout-pre-paginated"))
        });
        if fixed && !allow_fixed {
            return skip("Non applicable : mise en page fixe (fixed-layout).");
        }
        let mut ids = vec![];
        for e in opf.descendants().into_iter().filter(|e| e.ln == "item") {
            ids.push(e.attr("id").to_string());
            b.items.push(Item {
                href: resolve(&opf_path, e.attr("href")),
                media: e.attr("media-type").to_string(),
                props: e.attr("properties").to_string(),
            });
        }
        for r in opf.descendants().into_iter().filter(|e| e.ln == "itemref") {
            if let Some(i) = ids.iter().position(|id| id == r.attr("idref")) {
                b.spine.push(b.items[i].href.clone());
            }
        }
        Ok(Opened::Book(Box::new(b)))
    }

    /// Content documents present in the archive.
    pub fn documents(&self) -> Vec<String> {
        self.items
            .iter()
            .filter(|i| {
                matches!(i.media.as_str(), "application/xhtml+xml" | "text/html")
                    && self.has(&i.href)
            })
            .map(|i| i.href.clone())
            .collect()
    }

    pub fn is_toc(i: &Item) -> bool {
        i.media == "application/x-dtbncx+xml" || i.props.split_whitespace().any(|p| p == "nav")
    }
}
