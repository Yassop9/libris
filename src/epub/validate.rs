//! Loss validator: the result must be the original book, only tidier.
use super::book::{resolve, Book, Opened};
use super::dom::{self, norm, unescape, El};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use zip::CompressionMethod;

#[derive(PartialEq)]
struct Sig {
    text: String,
    bold: Vec<String>,
    italic: Vec<String>,
    images: Vec<String>,
    links: Vec<String>,
    titles: Vec<String>,
}

fn load(p: &Path) -> Result<Book, String> {
    match Book::open(p)? {
        Opened::Book(b) => Ok(*b),
        Opened::Skip(why) => Err(why),
    }
}

fn parse_doc(data: &[u8]) -> Result<El, String> {
    let s = std::str::from_utf8(data).map_err(|_| "encodage non UTF-8")?;
    dom::parse(s).map(|(_, r)| r)
}

fn signature(root: &El) -> (Sig, BTreeSet<String>) {
    let body = root.find("body").unwrap_or(root);
    let all = body.descendants();
    let list = |tags: &[&str]| -> Vec<String> {
        all.iter()
            .filter(|e| tags.contains(&e.ln.as_str()))
            .map(|e| norm(&e.text()))
            .filter(|t| !t.is_empty())
            .collect()
    };
    let sig = Sig {
        text: norm(&body.text_read()),
        bold: list(&["b", "strong"]),
        italic: list(&["i", "em"]),
        images: all
            .iter()
            .filter_map(|e| match e.ln.as_str() {
                "img" => Some(e.attr("src")),
                "image" => Some(if e.attr("xlink:href").is_empty() {
                    e.attr("href")
                } else {
                    e.attr("xlink:href")
                }),
                _ => None,
            })
            .map(String::from)
            .collect(),
        links: all
            .iter()
            .filter(|e| e.ln == "a" && !e.attr("href").is_empty())
            .map(|e| e.attr("href").to_string())
            .collect(),
        titles: list(&["h1", "h2", "h3", "h4", "h5", "h6"]),
    };
    let ids = std::iter::once(root)
        .chain(root.descendants())
        .map(|e| e.attr("id"))
        .filter(|i| !i.is_empty())
        .map(String::from)
        .collect();
    (sig, ids)
}

type Ids = HashMap<String, BTreeSet<String>>;

/// Every reference of the table of contents (NCX or nav) and whether it still resolves.
fn toc_refs(b: &mut Book, ids: &Ids) -> Vec<(String, bool)> {
    let tocs: Vec<String> = b
        .items
        .iter()
        .filter(|i| Book::is_toc(i))
        .map(|i| i.href.clone())
        .collect();
    let mut out = vec![];
    for t in tocs {
        let Some(root) = b.read(&t).and_then(|d| parse_doc(&d).ok()) else {
            continue;
        };
        for e in root
            .descendants()
            .into_iter()
            .filter(|e| matches!(e.ln.as_str(), "content" | "a"))
        {
            let r = if e.ln == "content" {
                e.attr("src")
            } else {
                e.attr("href")
            };
            if r.is_empty() || r.contains("://") || r.starts_with("mailto:") {
                continue;
            }
            let file = resolve(&t, r);
            let frag = unescape(r.split_once('#').map_or("", |x| x.1));
            let ok = b.has(&file)
                && (frag.is_empty() || ids.get(&file).is_none_or(|s| s.contains(&frag)));
            out.push((r.to_string(), ok));
        }
    }
    out
}

fn fingerprints(b: &mut Book) -> BTreeMap<String, (u32, u64)> {
    (0..b.zip.len())
        .filter_map(|i| {
            b.zip
                .by_index_raw(i)
                .ok()
                .map(|f| (f.name().to_string(), (f.crc32(), f.size())))
        })
        .collect()
}

/// Ok(list of passed checks) or Err(problems).
pub fn validate(original: &Path, result: &Path) -> Result<Vec<String>, String> {
    let mut a = load(original)?;
    let mut b = load(result).map_err(|e| format!("résultat invalide : {e}"))?;
    let mut problems: Vec<String> = vec![];
    let mut ok: Vec<String> = vec![];
    macro_rules! check {
        ($pass:expr, $good:expr, $bad:expr) => {
            if $pass {
                ok.push($good.to_string());
            } else {
                problems.push($bad);
            }
        };
    }

    let mime = b.zip.by_index(0).ok().map(|mut f| {
        let mut s = String::new();
        std::io::Read::read_to_string(&mut f, &mut s).ok();
        (
            f.name() == "mimetype"
                && f.compression() == CompressionMethod::Stored
                && s.trim() == "application/epub+zip",
            (),
        )
    });
    check!(
        mime.is_some_and(|m| m.0),
        "mimetype en premier, non compressé",
        "mimetype absent, compressé ou pas en premier".into()
    );
    check!(
        a.spine == b.spine,
        "mêmes éléments de lecture (spine) dans le même ordre",
        "ordre de lecture différent".into()
    );

    let (fa, fb) = (fingerprints(&mut a), fingerprints(&mut b));
    check!(
        fa.keys().eq(fb.keys()),
        "mêmes fichiers dans l'archive",
        "des fichiers ont été ajoutés ou ont disparu".into()
    );
    let changed: Vec<&String> = fa
        .iter()
        .filter(|(n, v)| {
            let l = n.to_lowercase();
            let text = [".xhtml", ".html", ".htm", ".css"]
                .iter()
                .any(|x| l.ends_with(x));
            !text && fb.get(*n).is_none_or(|w| w != *v)
        })
        .map(|(n, _)| n)
        .collect();
    check!(
        changed.is_empty(),
        "images, polices, métadonnées et autres fichiers identiques",
        format!("fichier(s) modifié(s) : {changed:?}")
    );

    let (mut ids_a, mut ids_b) = (Ids::new(), Ids::new());
    for doc in a.documents() {
        let (da, db) = (a.read(&doc), b.read(&doc));
        let sa = da.as_deref().map(parse_doc);
        let (Some(Ok(ra)), Some(rb)) = (sa, db.as_deref().map(parse_doc)) else {
            problems.push(format!("{doc} : illisible"));
            continue;
        };
        let Ok(rb) = rb else {
            problems.push(format!("{doc} : illisible après normalisation"));
            continue;
        };
        let ((sa, ia), (sb, ib)) = (signature(&ra), signature(&rb));
        let fields = [
            ("texte", sa.text == sb.text),
            ("texte en gras", sa.bold == sb.bold),
            ("texte en italique", sa.italic == sb.italic),
            ("images", sa.images == sb.images),
            ("liens", sa.links == sb.links),
            ("titres", sa.titles == sb.titles),
        ];
        for (name, same) in fields {
            if !same {
                problems.push(format!("{doc} : {name} différent(s)"));
            }
        }
        let lost: Vec<_> = ia.difference(&ib).take(3).collect();
        if !lost.is_empty() {
            problems.push(format!("{doc} : ancres perdues {lost:?}"));
        }
        ids_a.insert(doc.clone(), ia);
        ids_b.insert(doc, ib);
    }
    let n_docs = ids_a.len();
    // Reported once per book rather than once per file.
    if problems.iter().all(|p| !p.contains(" : ")) && n_docs == a.documents().len() {
        ok.push(format!("{n_docs} fichier(s) de contenu : même texte visible, mêmes images, liens, titres et ancres"));
    }
    let (ta, tb) = (toc_refs(&mut a, &ids_a), toc_refs(&mut b, &ids_b));
    let same = ta.iter().map(|t| &t.0).eq(tb.iter().map(|t| &t.0));
    let broken: Vec<_> = tb
        .iter()
        .zip(&ta)
        .filter(|(n, o)| !n.1 && o.1)
        .map(|(n, _)| n.0.clone())
        .collect();
    check!(
        same && broken.is_empty(),
        "sommaire : mêmes cibles, toutes résolues comme avant",
        format!("sommaire modifié ou cassé : {broken:?}")
    );

    if problems.is_empty() {
        Ok(ok)
    } else {
        Err(problems.join(" ; "))
    }
}
