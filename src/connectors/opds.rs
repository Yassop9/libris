//! OPDS 1.x (Atom) catalog feeds. The user gives the search template directly; OpenSearch
//! description documents are not followed.
use super::{http, Hit, MAX_HITS};
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;

const ACQUISITION: &str = "http://opds-spec.org/acquisition";
const IMAGE: &str = "http://opds-spec.org/image";

#[derive(Default)]
struct Entry {
    title: String,
    authors: Vec<String>,
    page: Option<String>,
    download: Option<(String, String)>,
    cover: Option<String>,
}

fn attr(e: &BytesStart, name: &str) -> String {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == name.as_bytes())
        .and_then(|a| a.unescape_value().ok().map(|v| v.into_owned()))
        .unwrap_or_default()
}

/// `base` is the feed URL; `/path` links resolve against its origin, other relative ones are dropped.
fn absolute(base: &str, href: &str) -> String {
    match href.strip_prefix('/').filter(|_| !href.starts_with("//")) {
        Some(path) => {
            let origin = base.split('/').take(3).collect::<Vec<_>>().join("/");
            format!("{origin}/{path}")
        }
        None => href.to_string(),
    }
}

fn link(entry: &mut Entry, e: &BytesStart, base: &str) {
    let (rel, mime) = (attr(e, "rel"), attr(e, "type"));
    let href = absolute(base, attr(e, "href").trim());
    if !http::url_allowed(&href) {
        return;
    }
    if rel.starts_with(ACQUISITION) {
        entry.download.get_or_insert((href, mime));
    } else if rel.starts_with(IMAGE) {
        entry.cover.get_or_insert(href);
    } else if (rel == "alternate" || rel.is_empty()) && mime.contains("html") {
        entry.page.get_or_insert(href);
    }
}

fn format_of(mime: &str) -> String {
    match mime.split(';').next().unwrap_or("") {
        "application/epub+zip" => "EPUB".into(),
        "application/pdf" => "PDF".into(),
        other => other.rsplit('/').next().unwrap_or("").to_string(),
    }
}

fn finish(en: Entry, hits: &mut Vec<Hit>) {
    let (download, mime) = en.download.unzip();
    // Without an HTML page the file itself is the best link to show.
    let Some(link) = en.page.or_else(|| download.clone()) else {
        return;
    };
    if en.title.is_empty() || hits.len() >= MAX_HITS {
        return;
    }
    hits.push(Hit {
        title: en.title.chars().take(300).collect(),
        author: en.authors.join(", "),
        detail: mime.as_deref().map(format_of).unwrap_or_default(),
        link,
        cover: en.cover,
        download,
    });
}

pub fn parse(xml: &[u8], base: &str) -> Result<Vec<Hit>, String> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(true);
    let (mut path, mut hits): (Vec<String>, Vec<Hit>) = (Vec::new(), Vec::new());
    let mut entry: Option<Entry> = None;
    loop {
        match reader
            .read_event()
            .map_err(|_| "flux OPDS invalide".to_string())?
        {
            Event::Start(e) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                if name == "entry" {
                    entry = Some(Entry::default());
                } else if let (Some(en), "link") = (entry.as_mut(), name.as_str()) {
                    link(en, &e, base);
                }
                path.push(name);
            }
            Event::Empty(e) => {
                if let (Some(en), b"link") = (entry.as_mut(), e.local_name().as_ref()) {
                    link(en, &e, base);
                }
            }
            Event::Text(t) => {
                if let (Some(en), Ok(text)) = (entry.as_mut(), t.unescape()) {
                    let n = path.len();
                    let last = path.last().map(String::as_str);
                    if last == Some("title") && n >= 2 && path[n - 2] == "entry" {
                        en.title.push_str(&text);
                    } else if last == Some("name") && n >= 2 && path[n - 2] == "author" {
                        en.authors.push(text.into_owned());
                    }
                }
            }
            Event::End(e) => {
                path.pop();
                if e.local_name().as_ref() == b"entry" {
                    if let Some(en) = entry.take() {
                        finish(en, &mut hits);
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_entries_and_keeps_only_public_https_links() {
        let feed = r#"<?xml version="1.0"?>
<feed xmlns="http://www.w3.org/2005/Atom"><title>Catalogue</title>
 <author><name>Ignoré</name></author>
 <entry><title>Dune &amp; co</title>
  <author><name>Frank Herbert</name></author><author><name>Autre</name></author>
  <link rel="http://opds-spec.org/acquisition/open-access" type="application/epub+zip" href="https://books.example.org/dune.epub"/>
  <link rel="http://opds-spec.org/image" href="/covers/dune.jpg"/>
  <link rel="alternate" type="text/html" href="https://books.example.org/dune"/>
 </entry>
 <entry><title>Piégé</title>
  <link rel="http://opds-spec.org/acquisition" type="application/pdf" href="http://books.example.org/a.pdf"/>
  <link rel="http://opds-spec.org/image" href="https://192.168.0.1/c.jpg"/>
  <link rel="alternate" type="text/html" href="javascript:alert(1)"/>
 </entry>
 <entry><title>Fichier seul</title>
  <link rel="http://opds-spec.org/acquisition" type="application/pdf" href="https://books.example.org/b.pdf"/>
 </entry>
</feed>"#;
        let hits = parse(feed.as_bytes(), "https://books.example.org/opds/search?q=x").unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].title, "Dune & co");
        assert_eq!(hits[0].author, "Frank Herbert, Autre");
        assert_eq!(hits[0].link, "https://books.example.org/dune");
        assert_eq!(hits[0].detail, "EPUB");
        assert_eq!(
            hits[0].download.as_deref(),
            Some("https://books.example.org/dune.epub")
        );
        assert_eq!(
            hits[0].cover.as_deref(),
            Some("https://books.example.org/covers/dune.jpg")
        );
        assert_eq!(hits[1].title, "Fichier seul");
        assert_eq!(hits[1].link, "https://books.example.org/b.pdf");
        assert!(parse(b"<feed><entry></feed>", "https://a.example.com/").is_err());
    }
}
