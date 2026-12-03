//! Yarashii (https://www.yarashii.fr/), a French fan translation team. It does not publish chapter by chapter:
//! each project offers whole EPUB volumes on ddl.yarashii.fr, so the "chapters" of a Yarashii novel are its
//! volumes, downloaded as they are. Two hosts only, HTTPS, personal use (the site forbids redistribution).

use super::curl;
use super::download::{DownloadOutcome, Progress};
use super::html::{clean, Dom};
use super::naming::{safe_name, SERIES_FOLDER};
use super::{Chapter, LnError, Novel, Result, SearchHit, Source, SourceKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub const ID: &str = "yarashii";
const SITE: &str = "https://www.yarashii.fr/";
const CATEGORY: &str = "https://www.yarashii.fr/light-novel";
const HOSTS: [&str; 2] = ["www.yarashii.fr", "ddl.yarashii.fr"];
const MAX_PAGE: u64 = 5 << 20;
const MAX_FILE: u64 = 300 << 20;

type Pages<'a> = &'a dyn Fn(&str) -> Result<String>;

pub fn source() -> Source {
    Source {
        id: ID.into(),
        name: "Yarashii".into(),
        site: SITE.into(),
        kind: SourceKind::Volumes,
        installed: true,
        enabled: true,
        check: None,
    }
}

/// Availability probe: the first page of the category must still list novels (one request).
pub fn check() -> Result<usize> {
    let dom = Dom::parse(&page(CATEGORY)?);
    match dom.all(Some("div"), Some("td_module_wrap")).len() {
        0 => Err(LnError::Source(
            "Plugin cassé : la page du site n’a plus la forme attendue.".into(),
        )),
        n => Ok(n),
    }
}

fn page(url: &str) -> Result<String> {
    Ok(String::from_utf8_lossy(&curl::get(url, &HOSTS, MAX_PAGE, 30, None)?).into_owned())
}

pub fn search(query: &str) -> Result<Vec<SearchHit>> {
    search_in(&page, query)
}

pub fn novel(path: &str) -> Result<Novel> {
    novel_in(&page, path)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%')
            .then(|| b.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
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

/// Every project of the "Light Novel" category, following the pagination.
fn catalog(get: Pages) -> Result<Vec<SearchHit>> {
    let (mut out, mut url): (Vec<SearchHit>, String) = (Vec::new(), CATEGORY.into());
    for _ in 0..10 {
        let dom = Dom::parse(&get(&url)?);
        for module in dom.all(Some("div"), Some("td_module_wrap")) {
            let in_category = dom
                .find(module, Some("a"), Some("td-post-category"))
                .first()
                .is_some_and(|&a| clean(&dom.text(a)).to_lowercase().contains("light novel"));
            let link = dom
                .find(module, Some("h3"), Some("entry-title"))
                .first()
                .and_then(|&h| dom.find(h, Some("a"), None).first().copied());
            let (Some(link), true) = (link, in_category) else {
                continue;
            };
            let href = dom.attr(link, "href").unwrap_or("");
            if !href.starts_with(SITE) || out.iter().any(|h| h.path == href) {
                continue;
            }
            let cover = dom
                .find(module, Some("img"), None)
                .first()
                .and_then(|&i| dom.attr(i, "src"))
                .map(str::to_string);
            out.push(SearchHit {
                source: ID.into(),
                name: clean(&dom.text(link)),
                path: href.into(),
                cover,
            });
        }
        let next = dom
            .all(Some("a"), None)
            .into_iter()
            .find(|&a| dom.has_class(a, "next") || dom.attr(a, "rel") == Some("next"))
            .and_then(|a| dom.attr(a, "href"));
        match next {
            Some(n)
                if n != url && curl::https_host(n).is_some_and(|h| HOSTS.contains(&h.as_str())) =>
            {
                url = n.into()
            }
            _ => break,
        }
    }
    if out.is_empty() {
        return Err(LnError::Source("plugin à mettre à jour : aucun light novel trouvé sur la page de catégorie (structure du site changée ?).".into()));
    }
    Ok(out)
}

fn search_in(get: Pages, query: &str) -> Result<Vec<SearchHit>> {
    let words: Vec<String> = query
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect();
    if words.is_empty() {
        return Err(LnError::Invalid("Saisis un titre à rechercher.".into()));
    }
    Ok(catalog(get)?
        .into_iter()
        .filter(|h| words.iter().all(|w| h.name.to_lowercase().contains(w)))
        .collect())
}

/// "INFOS GÉNÉRALES" block: a right-aligned bold label column followed by a value column.
fn infos(dom: &Dom) -> Vec<(String, String)> {
    let ps = dom.all(Some("p"), None);
    for (i, &p) in ps.iter().enumerate() {
        if !dom.attr(p, "style").is_some_and(|s| s.contains("right")) || !dom.has_child_tag(p, "b")
        {
            continue;
        }
        let lines = |id: usize| {
            dom.text(id)
                .split('\n')
                .map(clean)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
        };
        let Some(&value) = ps[i + 1..]
            .iter()
            .find(|&&q| dom.attr(q, "style").is_some_and(|s| s.contains("left")))
        else {
            continue;
        };
        let (labels, values) = (lines(p), lines(value));
        // columns must line up, otherwise no association is invented
        return if labels.len() == values.len() {
            labels
                .into_iter()
                .map(|l| l.trim_end_matches([' ', ':']).to_string())
                .zip(values)
                .collect()
        } else {
            vec![]
        };
    }
    vec![]
}

/// `Vol 03`, `Volume.12` ... in a decoded file path.
fn volume_number(path: &str) -> Option<u32> {
    let l = path.to_lowercase();
    l.match_indices("vol").find_map(|(i, _)| {
        let rest = l[i + 3..]
            .trim_start_matches("ume")
            .trim_start_matches('.')
            .trim_start();
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    })
}

/// Link text without the arrow decoration, the download counter and the list numbering.
fn volume_name(text: &str, file: &str) -> String {
    let t = clean(&text.replace("-->", ""));
    let t = t.trim_matches([' ', '>', '-']);
    let t = match t.rsplit_once(' ') {
        Some((head, last)) if last.chars().all(|c| c.is_ascii_digit()) => head,
        _ => t,
    };
    let t = t
        .split_once(". ")
        .filter(|(n, _)| n.chars().all(|c| c.is_ascii_digit()))
        .map_or(t, |(_, rest)| rest);
    if t.is_empty() {
        file.to_string()
    } else {
        t.to_string()
    }
}

fn novel_in(get: Pages, path: &str) -> Result<Novel> {
    if !path.starts_with(SITE) {
        return Err(LnError::Invalid(
            "Adresse refusée (hors de Yarashii).".into(),
        ));
    }
    let dom = Dom::parse(&get(path)?);
    let title = dom
        .all(Some("h1"), Some("entry-title"))
        .first()
        .map(|&h| clean(&dom.text(h)))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| "Sans titre".into());
    let info = infos(&dom);
    let field = |keys: &[&str]| {
        info.iter()
            .find(|(k, _)| keys.contains(&k.as_str()))
            .map(|(_, v)| v.clone())
    };
    let author = field(&["Auteurs", "Auteur"])
        .and_then(|a| {
            a.split(',')
                .next()
                .map(|a| a.replace("(Histoire)", "").trim().to_string())
        })
        .unwrap_or_default();
    let (mut summary, mut inside) = (Vec::new(), false);
    for id in dom.all(None, None) {
        match dom.tag(id) {
            "h4" => inside = clean(&dom.text(id)).to_uppercase() == "SYNOPSIS",
            "p" if inside => {
                let t = clean(&dom.text(id));
                if !t.is_empty() && !t.to_lowercase().starts_with("source") {
                    summary.push(t);
                }
            }
            _ => {}
        }
    }
    let og = dom
        .all(Some("meta"), None)
        .into_iter()
        .find(|&m| dom.attr(m, "property") == Some("og:image"))
        .and_then(|m| dom.attr(m, "content"))
        .map(str::to_string);
    // The page may only carry the site logo: fall back to the thumbnail of the category listing.
    let cover = og.or_else(|| {
        catalog(get)
            .ok()?
            .into_iter()
            .find(|h| h.path == path)?
            .cover
    });
    let mut chapters: Vec<Chapter> = Vec::new();
    for a in dom.all(Some("a"), None) {
        let href = dom.attr(a, "href").unwrap_or("");
        let Some(rest) = href.strip_prefix("https://ddl.yarashii.fr/") else {
            continue;
        };
        let file = rest.split(['?', '#']).next().unwrap_or("");
        if !rest.contains("/EPUB/")
            || !file.to_lowercase().ends_with(".epub")
            || chapters.iter().any(|c| c.path == href)
        {
            continue;
        }
        let decoded = percent_decode(file);
        let base = decoded.rsplit('/').next().unwrap_or("").to_string();
        chapters.push(Chapter {
            name: volume_name(&dom.text(a), &base),
            path: href.into(),
            number: volume_number(&decoded).map(f64::from),
        });
    }
    chapters.sort_by(|a, b| {
        a.number.is_none().cmp(&b.number.is_none()).then(
            a.number
                .partial_cmp(&b.number)
                .unwrap_or(std::cmp::Ordering::Equal),
        )
    });
    Ok(Novel {
        source: ID.into(),
        kind: SourceKind::Volumes,
        site: SITE.into(),
        path: path.into(),
        title,
        author,
        summary: summary.join("\n\n"),
        cover,
        status: None,
        genres: field(&["Genres"]),
        chapters,
    })
}

/// True when the file starts like an EPUB (zip whose first entry is the stored `mimetype`).
pub fn looks_like_epub(head: &[u8]) -> bool {
    head.starts_with(b"PK")
        && head
            .windows(28)
            .take(40)
            .any(|w| w == b"mimetypeapplication/epub+zip")
}

fn download_one(url: &str, dest: &Path) -> Result<()> {
    if !url.starts_with("https://ddl.yarashii.fr/")
        || !url
            .split(['?', '#'])
            .next()
            .unwrap_or("")
            .to_lowercase()
            .ends_with(".epub")
    {
        return Err(LnError::Invalid(
            "Seuls les EPUB du serveur de téléchargement de Yarashii sont acceptés.".into(),
        ));
    }
    curl::get(url, &HOSTS, MAX_FILE, 900, Some(dest))?;
    let mut head = [0u8; 80];
    let n = std::fs::File::open(dest)
        .and_then(|mut f| std::io::Read::read(&mut f, &mut head))
        .unwrap_or(0);
    if !looks_like_epub(&head[..n]) {
        let _ = std::fs::remove_file(dest);
        return Err(LnError::Source(
            "le fichier reçu n’est pas un EPUB (page d’erreur ou vérification anti-robot ?)".into(),
        ));
    }
    Ok(())
}

/// Downloads volumes `first..=last` into `<root>/Light Novels/<Série>/`, keeping the site's file names.
/// A volume already on disk is kept and not downloaded again.
pub fn download_volumes(
    novel: &Novel,
    first: usize,
    last: usize,
    root: &Path,
    pause: Duration,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Progress),
) -> Result<DownloadOutcome> {
    if first < 1 || last < first || last > novel.chapters.len() {
        return Err(LnError::Invalid("Sélection de volumes invalide.".into()));
    }
    let dir = root.join(SERIES_FOLDER).join(safe_name(&novel.title));
    std::fs::create_dir_all(&dir)
        .map_err(|e| LnError::Io(format!("Dossier de destination inaccessible : {e}")))?;
    let (mut files, mut failed, mut reused) = (Vec::new(), Vec::new(), 0);
    let total = last - first + 1;
    for i in first..=last {
        let v = &novel.chapters[i - 1];
        if cancel.load(Ordering::Relaxed) {
            return Err(LnError::Cancelled { kept: files.len() });
        }
        let name = safe_name(
            percent_decode(v.path.split(['?', '#']).next().unwrap_or(""))
                .rsplit('/')
                .next()
                .unwrap_or("volume.epub"),
        );
        let dest: PathBuf = dir.join(name);
        let existed = dest.is_file();
        if existed {
            reused += 1;
        } else if let Err(e) = download_one(&v.path, &dest) {
            if matches!(e, LnError::Protected(_)) {
                return Err(LnError::Interrupted {
                    kept: files.len(),
                    reason: e.to_string(),
                });
            }
            failed.push(format!("{} ({e})", v.name));
        }
        if dest.is_file() {
            files.push(dest);
        }
        progress(Progress {
            done: i - first + 1,
            total,
            current: v.name.clone(),
            reused: existed,
        });
        if !existed && !pause.is_zero() {
            std::thread::sleep(pause);
        }
    }
    if files.is_empty() {
        return Err(LnError::Invalid(format!(
            "Aucun volume téléchargé : {}",
            failed
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join("; ")
        )));
    }
    Ok(DownloadOutcome {
        exported: files.len(),
        files,
        reused,
        failed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTING: &str = include_str!("testdata/light-novel.html");
    // Synthetic pages shaped like the site's markup: no content copied from Yarashii.
    const NOVEL: &str = include_str!("testdata/la-boite-exemple.html");
    const URL: &str = "https://www.yarashii.fr/la-boite-exemple/";

    fn fake(url: &str) -> Result<String> {
        match url {
            CATEGORY => Ok(LISTING.into()),
            URL => Ok(NOVEL.into()),
            _ => Err(LnError::Source(format!("page non enregistrée : {url}"))),
        }
    }

    #[test]
    fn catalog_and_search_on_recorded_pages() {
        let all = catalog(&fake).unwrap();
        // Mega menu, other category, duplicate and non-HTTPS entries are left out; entities are decoded.
        assert_eq!(
            all.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(),
            [
                "Premier Exemple",
                "La Fille du Roi Fictif \u{2013} L\u{2019}Exemple",
                "La Boite Exemple"
            ]
        );
        assert!(all.iter().all(|h| h.path.starts_with(SITE)));
        assert_eq!(
            all[2].cover.as_deref(),
            Some("https://www.yarashii.fr/wp-content/uploads/boite-exemple-324x160.jpg")
        );
        let hit = search_in(&fake, "boite").unwrap();
        assert_eq!(
            hit.iter().map(|h| h.path.as_str()).collect::<Vec<_>>(),
            [URL]
        );
        assert_eq!(search_in(&fake, "La Boite Exemple").unwrap(), hit);
        assert_eq!(search_in(&fake, "exemple").unwrap().len(), 3);
        assert!(search_in(&fake, "titre introuvable xyz")
            .unwrap()
            .is_empty());
    }

    #[test]
    fn novel_page_gives_volumes() {
        let n = novel_in(&fake, URL).unwrap();
        assert_eq!(
            (n.title.as_str(), n.author.as_str(), n.kind),
            ("La Boite Exemple", "Auteur Fictif", SourceKind::Volumes)
        );
        assert_eq!(n.genres.as_deref(), Some("Mystère, Exemple"));
        assert!(n.summary.contains("Personnage Exemple"));
        assert!(n.summary.contains("Second paragraphe"));
        assert!(!n.summary.to_lowercase().contains("source"));
        // EPUB only (no PDF/MOBI), duplicates dropped, sorted by volume number.
        let numbers: Vec<_> = n.chapters.iter().map(|c| c.number).collect();
        assert_eq!(
            numbers,
            (1..=7).map(|i| Some(f64::from(i))).collect::<Vec<_>>()
        );
        assert_eq!(n.chapters[0].name, "Volume 01"); // no download counter
        assert!(n
            .chapters
            .iter()
            .all(|c| c.path.starts_with("https://ddl.yarashii.fr/") && c.path.contains("/EPUB/")));
        // No og:image on the page: the cover comes from the category listing.
        assert_eq!(
            n.cover.as_deref(),
            Some("https://www.yarashii.fr/wp-content/uploads/boite-exemple-324x160.jpg")
        );
    }

    #[test]
    fn changed_structure_is_reported_not_faked() {
        let e = catalog(&|_: &str| Ok("<html><body>Rien</body></html>".to_string())).unwrap_err();
        assert!(e.to_string().contains("mettre à jour"), "{e}");
        assert!(novel_in(&fake, "https://evil.example/x").is_err());
    }

    #[test]
    fn helpers() {
        assert_eq!(
            volume_number("Light Novel/X/EPUB/[Yarashii] X Vol 03.epub"),
            Some(3)
        );
        assert_eq!(volume_number("x/Volume.12.epub"), Some(12));
        assert_eq!(volume_number("x/tome.epub"), None);
        assert_eq!(volume_name("1. Volume 02 --> 154", "f.epub"), "Volume 02");
        assert_eq!(percent_decode("a%20b%C3%A9%zz"), "a bé%zz");
        assert!(looks_like_epub(
            b"PK\x03\x04\x14\0\0\0\0\0xxxxxxxxxxxxxxxxxxxxxxxxxxmimetypeapplication/epub+zip"
        ));
        assert!(!looks_like_epub(b"<html>erreur</html>"));
    }

    #[test]
    fn download_refuses_foreign_urls_and_leaves_nothing() {
        let d = std::env::temp_dir().join(format!("libris-ln-yara-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for bad in [
            "https://www.yarashii.fr/page.epub",
            "https://evil.example/EPUB/x.epub",
            "https://ddl.yarashii.fr/EPUB/x.pdf",
        ] {
            assert!(download_one(bad, &d.join("x.epub")).is_err(), "{bad}");
        }
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
