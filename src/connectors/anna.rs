//! Anna's Archive, metadata only. The site blocks bots, so Libris never queries it: the user opens the
//! search in their own browser and imports the saved/copied results page, which is parsed here as inert
//! text (no script runs, no network, nothing downloaded). Only `/md5/<hash>` record cards are read.
use serde::Serialize;

const MAX_HTML: usize = 3 * 1024 * 1024;
const MAX_CARDS: usize = 40;
const ORIGINS: [&str; 3] = [
    "https://annas-archive.gd",
    "https://annas-archive.gl",
    "https://annas-archive.pk",
];
const FORMATS: [&str; 9] = [
    "epub", "pdf", "cbz", "cbr", "mobi", "azw3", "fb2", "djvu", "txt",
];

#[derive(Serialize, Debug, Default)]
pub struct Record {
    pub title: String,
    pub author: String,
    pub publisher: String,
    pub year: Option<u32>,
    pub languages: Vec<String>,
    pub formats: Vec<String>,
    pub isbn: Option<String>,
    pub md5: String,
    pub link: String,
    pub cover: Option<String>,
    pub detail: String,
}

enum Tok {
    Open(String, Vec<(String, String)>),
    Close(String),
    Text(String),
}

fn unescape(s: &str) -> String {
    s.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

fn tokenize(html: &str) -> Vec<Tok> {
    let mut toks = Vec::new();
    let mut rest = html;
    while !rest.is_empty() {
        let Some(lt) = rest.find('<') else {
            toks.push(Tok::Text(unescape(rest)));
            break;
        };
        if lt > 0 {
            toks.push(Tok::Text(unescape(&rest[..lt])));
        }
        rest = &rest[lt..];
        if let Some(r) = rest.strip_prefix("<!--") {
            rest = r.split_once("-->").map_or("", |(_, t)| t);
            continue;
        }
        let Some(gt) = rest.find('>') else { break };
        let inner = &rest[1..gt];
        rest = &rest[gt + 1..];
        if let Some(name) = inner.strip_prefix('/') {
            toks.push(Tok::Close(name.trim().to_ascii_lowercase()));
        } else if inner.starts_with(['!', '?']) {
        } else {
            let (name, attrs) = parse_tag(inner);
            if name == "script" || name == "style" {
                let end = format!("</{name}");
                let lower = rest.to_ascii_lowercase();
                rest = lower.find(&end).map_or("", |i| &rest[i..]);
                continue;
            }
            toks.push(Tok::Open(name, attrs));
        }
    }
    toks
}

fn parse_tag(inner: &str) -> (String, Vec<(String, String)>) {
    let inner = inner.trim_end_matches('/');
    let name_end = inner.find(char::is_whitespace).unwrap_or(inner.len());
    let name = inner[..name_end].to_ascii_lowercase();
    let mut attrs = Vec::new();
    let mut rest = inner[name_end..].trim_start();
    while !rest.is_empty() {
        let key_end = rest.find(['=', ' ', '\t', '\n']).unwrap_or(rest.len());
        let key = rest[..key_end].to_ascii_lowercase();
        rest = rest[key_end..].trim_start();
        let mut value = String::new();
        if let Some(r) = rest.strip_prefix('=') {
            let r = r.trim_start();
            let (v, tail) = match r.chars().next() {
                Some(q @ ('"' | '\'')) => r[1..].split_once(q).unwrap_or((&r[1..], "")),
                _ => r.split_once(char::is_whitespace).unwrap_or((r, "")),
            };
            value = unescape(v);
            rest = tail.trim_start();
        }
        if !key.is_empty() {
            attrs.push((key, value));
        }
    }
    (name, attrs)
}

fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> &'a str {
    attrs.iter().find(|(k, _)| k == name).map_or("", |(_, v)| v)
}

/// (origin, md5) of a record link, absolute on an official domain or relative.
fn record_link(href: &str) -> Option<(String, String)> {
    let (origin, path) = match href.strip_prefix("https://") {
        Some(_) => {
            let o = ORIGINS.iter().find(|o| href.starts_with(*o))?;
            (*o, &href[o.len()..])
        }
        None => (ORIGINS[0], href),
    };
    let md5 = path.strip_prefix("/md5/")?;
    (md5.len() == 32 && md5.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| (origin.to_string(), md5.to_ascii_lowercase()))
}

fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn parse(html: &str) -> Result<Vec<Record>, String> {
    if html.len() > MAX_HTML {
        return Err("Page trop volumineuse (3 Mo au plus).".into());
    }
    let mut records: Vec<Record> = Vec::new();
    let mut texts: Vec<Vec<String>> = Vec::new();
    // Text of each card's first record link: the title when the page lost its classes (copied, not saved).
    let mut first_links: Vec<String> = Vec::new();
    // Current anchor: (is title link, is record link, icon class seen, collected text).
    let mut anchor: Option<(bool, bool, String, String)> = None;
    for tok in tokenize(html) {
        match tok {
            Tok::Open(tag, attrs) if tag == "a" => {
                let md5 = record_link(attr(&attrs, "href"));
                if let Some((origin, md5)) = &md5 {
                    if records.last().is_none_or(|r| r.md5 != *md5) {
                        if records.len() == MAX_CARDS {
                            break;
                        }
                        records.push(Record {
                            md5: md5.clone(),
                            link: format!("{origin}/md5/{md5}"),
                            ..Default::default()
                        });
                        texts.push(vec![]);
                        first_links.push(String::new());
                    }
                }
                let title = md5.is_some() && attr(&attrs, "class").contains("js-vim-focus");
                anchor = Some((title, md5.is_some(), String::new(), String::new()));
            }
            Tok::Open(tag, attrs) if tag == "img" => {
                if let Some(r) = records.last_mut().filter(|r| r.cover.is_none()) {
                    r.cover = [attr(&attrs, "src"), attr(&attrs, "data-src")]
                        .into_iter()
                        .find(|u| super::http::url_allowed(u))
                        .map(str::to_string);
                }
            }
            Tok::Open(_, attrs) => {
                if let Some((_, _, icons, _)) = anchor.as_mut() {
                    icons.push_str(attr(&attrs, "class"));
                }
            }
            Tok::Close(tag) if tag == "a" => {
                if let (Some((title, record_link, icons, text)), Some(r)) =
                    (anchor.take(), records.last_mut())
                {
                    let text = clean(&text);
                    if let Some(first) = first_links
                        .last_mut()
                        .filter(|f| record_link && f.is_empty())
                    {
                        *first = text.chars().take(300).collect();
                    }
                    if title && r.title.is_empty() {
                        r.title = text.chars().take(300).collect();
                    } else if icons.contains("mdi--user-edit") && r.author.is_empty() {
                        r.author = text.chars().take(200).collect();
                    } else if icons.contains("mdi--domain") || icons.contains("mdi--publisher") {
                        r.publisher = text.chars().take(200).collect();
                    }
                }
            }
            Tok::Close(_) => {}
            Tok::Text(t) => {
                if let Some((_, _, _, text)) = anchor.as_mut() {
                    text.push_str(&t);
                }
                if let Some(list) = texts.last_mut() {
                    list.push(clean(&t));
                }
            }
        }
    }
    records.iter_mut().zip(&texts).for_each(|(r, t)| fill(r, t));
    for (r, first) in records.iter_mut().zip(first_links) {
        if r.title.is_empty() {
            r.title = first;
        }
    }
    records.retain(|r| !r.title.is_empty());
    if records.is_empty() {
        let lower = html.to_ascii_lowercase();
        return if [
            "ddos-guard",
            "verify you are human",
            "just a moment",
            "captcha",
            "checking your browser",
        ]
        .iter()
        .any(|m| lower.contains(m))
        {
            Err("Page de vérification anti-robot : termine la vérification dans ton navigateur puis enregistre la page de résultats. Libris ne la contourne pas.".into())
        } else if ["no files found", "nothing found", "aucun résultat"]
            .iter()
            .any(|m| lower.contains(m))
        {
            Ok(vec![])
        } else {
            Err("Structure de page inconnue : aucune fiche /md5/ trouvée. Importe la page de résultats d’une recherche (pas la page d’un livre), enregistrée en HTML ou copiée puis collée ici.".into())
        };
    }
    Ok(records)
}

/// Metadata line looks like `English [en], .epub, 1.2MB, 📕 Book (fiction)` or `fr · epub · 2011`.
fn fill(r: &mut Record, texts: &[String]) {
    let all = texts.join(" ");
    let meta = texts
        .iter()
        .find(|t| t.contains('·'))
        .map_or("", String::as_str);
    for seg in meta
        .split('·')
        .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
    {
        if FORMATS.contains(&seg.as_str()) && !r.formats.contains(&seg.to_uppercase()) {
            r.formats.push(seg.to_uppercase());
        }
        if r.year.is_none() && seg.len() == 4 {
            r.year = seg.parse().ok().filter(|y| (1000..2100).contains(y));
        }
    }
    let mut rest = meta;
    while let Some((_, tail)) = rest.split_once('[') {
        let Some((code, after)) = tail.split_once(']') else {
            break;
        };
        if (2..=3).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_lowercase()) {
            r.languages.push(code.to_string());
        }
        rest = after;
    }
    r.languages.truncate(6);
    let upper = all.to_ascii_uppercase();
    r.isbn = upper.match_indices("ISBN").find_map(|(i, _)| {
        let tail = &upper[i + 4..];
        let tail = tail
            .strip_prefix("-13")
            .or(tail.strip_prefix("-10"))
            .unwrap_or(tail);
        let digits: String = tail
            .chars()
            .skip_while(|c| !c.is_ascii_digit())
            .take_while(|c| c.is_ascii_digit() || matches!(c, 'X' | '-' | ' '))
            .filter(|c| *c != '-' && *c != ' ')
            .collect();
        matches!(digits.len(), 10 | 13).then_some(digits)
    });
    let mut detail = vec![];
    detail.extend(r.year.map(|y| y.to_string()));
    detail.extend(r.languages.first().map(|l| l.to_uppercase()));
    detail.extend(r.formats.first().cloned());
    detail.extend(r.isbn.as_ref().map(|i| format!("ISBN {i}")));
    r.detail = detail.join(" · ");
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<html><body><script>fetch('/md5/00000000000000000000000000000000')</script>
    <div class="flex pt-3"><a href="/md5/0123456789abcdef0123456789abcdef"><img src="https://covers.example.org/c.jpg"></a>
    <div><a href="https://annas-archive.gd/md5/0123456789ABCDEF0123456789abcdef" class="js-vim-focus font-semibold">Vingt mille lieues &amp; plus</a>
    <a href="/search?q=verne"><span class="icon-[mdi--user-edit]"></span> Jules Verne</a>
    <a href="/search?q=hetzel"><span class="icon-[mdi--domain]"></span> Hetzel</a>
    <div class="font-semibold text-sm">French [fr] · EPUB · 1.2MB · 1871</div>
    <div>ISBN-13: 978-2-07-041311-9</div></div></div>
    <div class="flex pt-3"><a href="https://evil.example/md5/ffffffffffffffffffffffffffffffff" class="js-vim-focus">Faux</a></div>
    <div class="flex pt-3"><a href="/md5/fedcba9876543210fedcba9876543210" class="js-vim-focus">Autre livre</a><div>English [en] · pdf</div></div>
    </body></html>"#;

    /// Copied from the browser (clipboard HTML): absolute links, classes and icons stripped.
    #[test]
    fn copied_results_without_classes_keep_their_titles() {
        let html = r#"<meta charset="utf-8"><div><a href="https://annas-archive.gd/md5/0123456789abcdef0123456789abcdef"><img src="https://covers.example.org/c.jpg"></a>
        <a href="https://annas-archive.gd/md5/0123456789abcdef0123456789abcdef">Harry Potter à l’école des sorciers</a>
        <a href="https://annas-archive.gd/search?q=rowling">J.K. Rowling</a>
        <div>French [fr] · EPUB · 2.1MB · 1998</div></div>"#;
        let records = parse(html).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].title, "Harry Potter à l’école des sorciers");
        assert_eq!(records[0].formats, ["EPUB"]);
        assert_eq!(records[0].year, Some(1998));
    }

    /// A record page's visible text (no link) is refused with a message saying what to import.
    #[test]
    fn plain_text_is_refused_with_guidance() {
        let error = parse("SLUM [unaffiliated] ↗\nShadowlibs [unaffiliated] ↗").unwrap_err();
        assert!(error.contains("page de résultats"), "{error}");
    }

    #[test]
    fn parses_cards_from_synthetic_export() {
        let found = parse(SAMPLE).unwrap();
        assert_eq!(found.len(), 2);
        let a = &found[0];
        assert_eq!(a.title, "Vingt mille lieues & plus");
        assert_eq!(a.author, "Jules Verne");
        assert_eq!(a.publisher, "Hetzel");
        assert_eq!(a.year, Some(1871));
        assert_eq!(a.languages, ["fr"]);
        assert_eq!(a.formats, ["EPUB"]);
        assert_eq!(a.isbn.as_deref(), Some("9782070413119"));
        assert_eq!(a.md5, "0123456789abcdef0123456789abcdef");
        assert_eq!(
            a.link,
            "https://annas-archive.gd/md5/0123456789abcdef0123456789abcdef"
        );
        assert_eq!(a.cover.as_deref(), Some("https://covers.example.org/c.jpg"));
        assert_eq!(found[1].formats, ["PDF"]);
    }

    #[test]
    fn protection_empty_and_unknown_pages_are_reported() {
        assert!(parse("<title>Just a moment...</title>")
            .unwrap_err()
            .contains("anti-robot"));
        assert!(parse("<p>Nothing found</p>").unwrap().is_empty());
        assert!(parse("<p>hello</p>").unwrap_err().contains("inconnue"));
        assert!(parse(&"x".repeat(MAX_HTML + 1)).is_err());
    }
}
