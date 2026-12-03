//! EPUB normalisation for KOReader ("optimisation KOReader"), port of the Python tool.
//!
//! The input file is never written: a new EPUB is produced, validated against the original
//! (no visible text, image, link, TOC target or anchor lost) and only then moved into place.

pub mod backup;
pub(crate) mod book;
mod css;
mod dom;
mod optim;
pub mod options;
pub mod positions;
#[cfg(test)]
pub(crate) mod tests;
mod validate;

use book::{resolve, Book, Opened};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

pub use options::Options;
pub use validate::validate;

#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// A new, validated EPUB was written.
    Normalized,
    /// Every content file was read; our rules are already there and nothing is left to fix. No output.
    AlreadyNormalized,
    /// Every content file was read; nothing to fix. No output.
    NothingToDo,
    /// Fixed layout, DRM, or unparseable content: left alone. No output.
    NotApplicable(String),
}

#[derive(Debug)]
pub struct Report {
    pub outcome: Outcome,
    /// Human readable (French) list of what was changed.
    pub changes: Vec<String>,
    /// Validator checks that passed.
    pub checks: Vec<String>,
    /// Archive entries that were rewritten.
    pub modified: Vec<String>,
}

impl Report {
    fn new(outcome: Outcome) -> Report {
        Report {
            outcome,
            changes: vec![],
            checks: vec![],
            modified: vec![],
        }
    }
}

/// True when the book already carries our stylesheet block.
#[cfg(test)]
pub fn is_normalized(path: &Path) -> bool {
    let Ok(Opened::Book(mut b)) = Book::open(path) else {
        return false;
    };
    let sheets: Vec<String> = b
        .items
        .iter()
        .filter(|i| i.media == "text/css")
        .map(|i| i.href.clone())
        .collect();
    sheets.iter().any(|s| {
        b.read(s)
            .is_some_and(|d| css::has_marker(&String::from_utf8_lossy(&d)))
    })
}

fn part_path(output: &Path) -> PathBuf {
    let mut p = output.as_os_str().to_owned();
    p.push(".part");
    p.into()
}

fn write_zip(b: &mut Book, modified: &BTreeMap<String, Vec<u8>>, out: &Path) -> Result<(), String> {
    let err = |e: &dyn std::fmt::Display| format!("Écriture impossible : {e}");
    let mut w = ZipWriter::new(File::create(out).map_err(|e| err(&e))?);
    let mime = b
        .read("mimetype")
        .unwrap_or_else(|| b"application/epub+zip".to_vec());
    w.start_file(
        "mimetype",
        SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
    )
    .map_err(|e| err(&e))?;
    w.write_all(&mime).map_err(|e| err(&e))?;
    for i in 0..b.zip.len() {
        let f = b.zip.by_index_raw(i).map_err(|e| err(&e))?;
        let name = f.name().to_string();
        match modified.get(&name) {
            _ if name == "mimetype" => {}
            Some(data) => {
                let opts = SimpleFileOptions::default()
                    .compression_method(CompressionMethod::Deflated)
                    .last_modified_time(f.last_modified().unwrap_or_default());
                drop(f);
                w.start_file(&name, opts).map_err(|e| err(&e))?;
                w.write_all(data).map_err(|e| err(&e))?;
            }
            None => w.raw_copy_file(f).map_err(|e| err(&e))?, // untouched entries keep their exact bytes
        }
    }
    w.finish().map_err(|e| err(&e))?;
    Ok(())
}

/// Writes a normalised copy of `input` to `output` (never touches `input`).
/// Err = failure (unreadable archive, validation refused, I/O): no output is left behind.
#[cfg(test)]
pub fn normalize(input: &Path, output: &Path) -> Result<Report, String> {
    normalize_with(input, output, &Options::default())
}

pub fn normalize_with(input: &Path, output: &Path, opts: &Options) -> Result<Report, String> {
    if let (Ok(a), Ok(b)) = (fs::canonicalize(input), fs::canonicalize(output)) {
        if a == b {
            return Err("Le fichier de sortie ne doit pas être l'original.".into());
        }
    }
    let mut b = match Book::open(input)? {
        Opened::Skip(why) => return Ok(Report::new(Outcome::NotApplicable(why))),
        Opened::Book(b) => b,
    };
    let sheets: Vec<String> = b
        .items
        .iter()
        .filter(|i| i.media == "text/css")
        .map(|i| i.href.clone())
        .collect();
    let mut rules = css::Rules::new();
    let mut marked = false;
    for s in &sheets {
        let text = b
            .read(s)
            .map(|d| String::from_utf8_lossy(&d).into_owned())
            .unwrap_or_default();
        marked |= css::has_marker(&text);
        rules.extend(css::rules(&text));
    }
    let images: Vec<String> = b
        .items
        .iter()
        .filter(|i| i.media.starts_with("image/"))
        .map(|i| i.href.clone())
        .collect();
    let dims: HashMap<String, (u32, u32)> = images
        .into_iter()
        .filter_map(|h| css::image_size(&b.read(&h)?).map(|d| (h, d)))
        .collect();

    let mut modified: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut to_style: BTreeSet<String> = BTreeSet::new();
    let mut j = optim::Journal::default();
    let docs = b.documents();
    for doc in &docs {
        let unreadable = |why: &str| {
            Ok(Report::new(Outcome::NotApplicable(format!(
                "Non applicable : {doc} est illisible ({why})."
            ))))
        };
        let data = b.read(doc).unwrap_or_default();
        let Ok(text) = std::str::from_utf8(&data) else {
            return unreadable("encodage non UTF-8");
        };
        let (prologue, mut root) = match dom::parse(text) {
            Ok(r) => r,
            Err(e) => return unreadable(&e),
        };
        let linked: Vec<String> = root
            .descendants()
            .iter()
            .filter(|l| l.ln == "link" && l.attr("rel").to_lowercase().contains("stylesheet"))
            .map(|l| resolve(doc, &dom::unescape(l.attr("href"))))
            .collect();
        let mut doc_rules = rules.clone();
        for s in &linked {
            if let Some(d) = b.read(s) {
                doc_rules.extend(css::rules(&String::from_utf8_lossy(&d)));
            }
        }
        let ctx = optim::Ctx {
            doc,
            css: &doc_rules,
            dims: &dims,
            has_sheet: !linked.is_empty(),
            opts,
        };
        if optim::optimize(&mut root, &ctx, &mut j) > 0 {
            let mut out = prologue;
            root.write(&mut out);
            modified.insert(doc.clone(), out.into_bytes());
            to_style.extend(linked.last().cloned()); // last sheet: our rules must come last
        }
    }
    for s in to_style {
        if let Some(d) = b.read(&s) {
            let before = String::from_utf8_lossy(&d).into_owned();
            let after = css::with_block(&before, opts);
            if after != before {
                modified.insert(s, after.into_bytes());
            }
        }
    }
    let read = format!("{} fichier(s) de contenu lus", docs.len());
    if modified.is_empty() {
        let mut r = Report::new(if marked {
            Outcome::AlreadyNormalized
        } else {
            Outcome::NothingToDo
        });
        r.checks.push(read);
        return Ok(r);
    }

    if let Some(dir) = output.parent().filter(|d| !d.as_os_str().is_empty()) {
        fs::create_dir_all(dir).map_err(|e| format!("Dossier de sortie impossible : {e}"))?;
    }
    let part = part_path(output);
    let result = write_zip(&mut b, &modified, &part).and_then(|_| validate(input, &part));
    match result {
        Ok(mut checks) => {
            fs::rename(&part, output).map_err(|e| {
                let _ = fs::remove_file(&part);
                format!("Renommage impossible : {e}")
            })?;
            checks.insert(0, read);
            let counts = [
                (j.empty_blocks, "paragraphe(s) vide(s) retiré(s)"),
                (j.anchors_kept, "ancre(s) de lien conservée(s)"),
                (j.trailing_br, "saut(s) de ligne final(aux) retiré(s)"),
                (j.images, "illustration(s) adaptée(s) à l'écran"),
                (j.margins, "marge(s) de corps corrigée(s)"),
            ];
            let mut changes: Vec<String> = counts
                .iter()
                .filter(|c| c.0 > 0)
                .map(|c| format!("{} {}", c.0, c.1))
                .collect();
            changes.push(format!("{} fichier(s) modifié(s)", modified.len()));
            Ok(Report {
                outcome: Outcome::Normalized,
                changes,
                checks,
                modified: modified.keys().cloned().collect(),
            })
        }
        Err(e) => {
            let _ = fs::remove_file(&part);
            Err(format!("Validation refusée, aucun fichier produit : {e}"))
        }
    }
}
