//! Personal search connectors: declarative JSON files (`<data dir>/connectors/<id>.json`), never code.
//! A connector names a JSON search API and where to find title/author/link fields in its answer.
pub mod anna;
pub mod download;
pub mod http;
mod opds;
mod template;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

const MAX_FILE: usize = 8 * 1024;
const MAX_RESPONSE: u64 = 2 * 1024 * 1024;
const MAX_HITS: usize = 30;
const FIELDS: [&str; 6] = ["title", "author", "detail", "url", "cover", "download"];

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Connector {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// `json` (default) or `opds` (OPDS 1.x Atom feed; `results_path` and `fields` are unused).
    #[serde(default = "json_kind")]
    pub kind: String,
    /// `https://host/path?q={query}`; the host must be literal.
    pub search_url: String,
    /// Path to the result list in the answer; empty when the answer is the list.
    #[serde(default)]
    pub results_path: String,
    /// title, author, detail, url, cover, download: each a JSON path or a `{path}` template.
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
    #[serde(skip_deserializing, default)]
    pub builtin: bool,
}

fn json_kind() -> String {
    "json".into()
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Hit {
    pub title: String,
    pub author: String,
    pub detail: String,
    pub link: String,
    pub cover: Option<String>,
    pub download: Option<String>,
}

const EXAMPLES: [&str; 2] = [
    r#"{"id":"exemple-openlibrary","name":"Open Library (exemple)","description":"Exemple de connecteur JSON : catalogue ouvert Open Library.","search_url":"https://openlibrary.org/search.json?q={query}&limit=20&fields=key,title,author_name,first_publish_year,cover_i","results_path":"docs","fields":{"title":"title","author":"author_name","detail":"first_publish_year","url":"https://openlibrary.org{key}","cover":"https://covers.openlibrary.org/b/id/{cover_i}-M.jpg"}}"#,
    r#"{"id":"exemple-googlebooks","name":"Google Books (exemple)","description":"Exemple de connecteur JSON : métadonnées et couvertures Google Books.","search_url":"https://www.googleapis.com/books/v1/volumes?q={query}&maxResults=20","results_path":"items","fields":{"title":"volumeInfo.title","author":"volumeInfo.authors","detail":"volumeInfo.publishedDate","url":"volumeInfo.infoLink","cover":"volumeInfo.imageLinks.thumbnail"}}"#,
];

pub fn valid_id(id: &str) -> bool {
    (2..=41).contains(&id.len())
        && id.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

fn validate(c: &Connector) -> Result<(), String> {
    if !valid_id(&c.id) {
        return Err("« id » : 2 à 41 caractères, minuscules, chiffres, - ou _.".into());
    }
    if c.name.trim().is_empty() || c.name.len() > 80 || c.description.len() > 300 {
        return Err("« name » est obligatoire (80 caractères au plus).".into());
    }
    let url = &c.search_url;
    let authority = url
        .strip_prefix("https://")
        .and_then(|r| r.split(['/', '?']).next())
        .unwrap_or("");
    if !url.contains("{query}") || authority.contains('{') {
        return Err(
            "« search_url » doit contenir {query} et un nom de site fixe (pas dans le domaine)."
                .into(),
        );
    }
    if !http::url_allowed(&url.replace("{query}", "x")) {
        return Err("« search_url » doit être en https:// vers un site public (ni localhost, ni adresse IP, ni réseau local).".into());
    }
    if !["json", "opds"].contains(&c.kind.as_str()) {
        return Err("« kind » : « json » ou « opds ».".into());
    }
    if c.kind == "opds" {
        return Ok(());
    }
    if let Some(bad) = c.fields.keys().find(|k| !FIELDS.contains(&k.as_str())) {
        return Err(format!(
            "champ inconnu « {bad} » (permis : {}).",
            FIELDS.join(", ")
        ));
    }
    if !c.fields.contains_key("title") || !c.fields.contains_key("url") {
        return Err("« fields » doit contenir au moins « title » et « url ».".into());
    }
    if c.fields.values().any(|v| v.is_empty() || v.len() > 300) || c.results_path.len() > 100 {
        return Err("chemins vides ou trop longs.".into());
    }
    Ok(())
}

pub fn parse(text: &str) -> Result<Connector, String> {
    if text.len() > MAX_FILE {
        return Err("Connecteur trop volumineux (8 Ko au plus).".into());
    }
    let connector: Connector =
        serde_json::from_str(text).map_err(|e| format!("JSON invalide : {e}"))?;
    validate(&connector)?;
    Ok(connector)
}

fn builtins() -> Vec<Connector> {
    EXAMPLES
        .iter()
        .map(|t| Connector {
            builtin: true,
            ..parse(t).expect("exemple valide")
        })
        .collect()
}

/// Built-in examples, then valid personal files; unreadable or invalid files are skipped.
pub fn list(dir: &Path) -> Vec<Connector> {
    let mut all = builtins();
    let mut files: Vec<_> = std::fs::read_dir(dir.join("connectors"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    files.sort();
    for path in files {
        if let Some(c) = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| parse(&t).ok())
        {
            if path.file_stem().is_some_and(|s| *s == *c.id) && !all.iter().any(|x| x.id == c.id) {
                all.push(c);
            }
        }
    }
    all
}

pub fn add(dir: &Path, text: &str) -> Result<Connector, String> {
    let connector = parse(text)?;
    if list(dir).iter().any(|c| c.id == connector.id) {
        return Err(format!("Un connecteur « {} » existe déjà.", connector.id));
    }
    let folder = dir.join("connectors");
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    // `builtin` is output-only: the file format rejects it.
    let mut value = serde_json::to_value(&connector).map_err(|e| e.to_string())?;
    value.as_object_mut().map(|o| o.remove("builtin"));
    let json = serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?;
    std::fs::write(folder.join(format!("{}.json", connector.id)), json)
        .map_err(|e| e.to_string())?;
    Ok(connector)
}

fn enabled_path(dir: &Path) -> std::path::PathBuf {
    dir.join("connectors").join("enabled.json")
}

/// Connector id (or `anna`) to on/off; absent means off. Lives in `connectors/enabled.json`.
pub fn enabled(dir: &Path) -> Result<BTreeMap<String, bool>, String> {
    crate::store::read_json(&enabled_path(dir))
}

pub fn set_enabled(dir: &Path, id: &str, on: bool) -> Result<(), String> {
    if !valid_id(id) {
        return Err("Connecteur introuvable.".into());
    }
    crate::store::update_json(&enabled_path(dir), |m: &mut BTreeMap<String, bool>| {
        m.insert(id.to_string(), on);
    })
}

pub fn remove(dir: &Path, id: &str) -> Result<(), String> {
    // The id is validated before it becomes part of a path.
    if !valid_id(id) || builtins().iter().any(|c| c.id == id) {
        return Err("Connecteur introuvable ou intégré (désactive-le plutôt).".into());
    }
    std::fs::remove_file(dir.join("connectors").join(format!("{id}.json")))
        .map_err(|_| "Connecteur introuvable.".to_string())
}

pub fn search(connector: &Connector, query: &str) -> Result<Vec<Hit>, String> {
    let query: String = query.trim().chars().take(200).collect();
    if query.is_empty() {
        return Ok(vec![]);
    }
    let url = connector
        .search_url
        .replace("{query}", &template::encode(&query).replace('/', "%2F"));
    if connector.kind == "opds" {
        let body = http::get(
            &url,
            MAX_RESPONSE,
            15,
            "application/atom+xml, application/xml",
        )?;
        return opds::parse(&body, &url);
    }
    let body = http::get(&url, MAX_RESPONSE, 15, "application/json")?;
    let data: Value = serde_json::from_slice(&body).map_err(|_| "réponse non JSON".to_string())?;
    hits(connector, &data)
}

fn hits(connector: &Connector, data: &Value) -> Result<Vec<Hit>, String> {
    let list = if connector.results_path.is_empty() {
        Some(data)
    } else {
        template::path(data, &connector.results_path)
    };
    let items = list
        .and_then(Value::as_array)
        .ok_or("liste de résultats introuvable (results_path)")?;
    let field = |item: &Value, name: &str| {
        connector
            .fields
            .get(name)
            .and_then(|spec| template::resolve(spec, item))
    };
    // Links are shown and opened by the UI: only public https URLs survive.
    let safe = |url: Option<String>| url.filter(|u| http::url_allowed(u));
    Ok(items
        .iter()
        .take(MAX_HITS)
        .filter_map(|item| {
            Some(Hit {
                title: field(item, "title")?.chars().take(300).collect(),
                author: field(item, "author").unwrap_or_default(),
                detail: field(item, "detail").unwrap_or_default(),
                link: safe(field(item, "url"))?,
                cover: safe(field(item, "cover")),
                download: safe(field(item, "download")),
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn text(url: &str) -> String {
        format!(
            r#"{{"id":"mon-api","name":"Mon API","search_url":"{url}","fields":{{"title":"t","url":"u"}}}}"#
        )
    }

    #[test]
    fn validation_refuses_unsafe_connectors() {
        assert!(parse(&text("https://api.example.com/s?q={query}")).is_ok());
        for bad in [
            "http://api.example.com/s?q={query}",
            "https://localhost/s?q={query}",
            "https://192.168.0.2/s?q={query}",
            "https://api.example.com/s",
            "https://{query}.example.com/s",
        ] {
            assert!(parse(&text(bad)).is_err(), "{bad}");
        }
        let mut huge = text("https://api.example.com/s?q={query}");
        huge.push_str(&" ".repeat(MAX_FILE));
        assert!(parse(&huge).is_err());
        assert!(parse(&text("https://a.example.com/{query}").replace("mon-api", "../x")).is_err());
        assert!(parse(
            &text("https://a.example.com/{query}").replace("\"t\"", "\"t\",\"code\":\"x\"")
        )
        .is_err());
        assert!(parse(&text("https://a.example.com/{query}").replace("\"u\"", "\"\"")).is_err());
    }

    #[test]
    fn examples_are_valid_and_extraction_filters_links() {
        let all = builtins();
        assert_eq!(all.len(), 2);
        let ol = &all[0];
        let data = json!({"docs":[
            {"key":"/works/1","title":"Dune","author_name":["Frank Herbert"],"first_publish_year":1965,"cover_i":7},
            {"key":"/works/2"},
        ]});
        let found = hits(ol, &data).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].author, "Frank Herbert");
        assert_eq!(found[0].detail, "1965");
        assert_eq!(found[0].link, "https://openlibrary.org/works/1");
        assert_eq!(
            found[0].cover.as_deref(),
            Some("https://covers.openlibrary.org/b/id/7-M.jpg")
        );
        // A javascript: or private link from the API is dropped, here making the hit unusable.
        let evil = json!({"items":[{"volumeInfo":{"title":"X","infoLink":"javascript:alert(1)"}}]});
        assert!(hits(&all[1], &evil).unwrap().is_empty());
    }

    #[test]
    fn enabled_state_round_trips_and_survives_concurrent_writers() {
        let dir = crate::store::test_dir("conn-enabled");
        assert!(enabled(&dir).unwrap().is_empty());
        set_enabled(&dir, "anna", true).unwrap();
        assert!(set_enabled(&dir, "../x", true).is_err());
        let threads: Vec<_> = (0..8)
            .map(|i| {
                let dir = dir.clone();
                std::thread::spawn(move || set_enabled(&dir, &format!("c{i}"), i % 2 == 0).unwrap())
            })
            .collect();
        threads.into_iter().for_each(|t| t.join().unwrap());
        let map = enabled(&dir).unwrap();
        assert_eq!(map.len(), 9);
        assert!(map["anna"] && !map["c1"] && map["c2"]);
        // The state file is not mistaken for a connector.
        assert!(list(&dir).iter().all(|c| c.builtin));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn opds_connector_needs_no_fields() {
        let t = r#"{"id":"mon-opds","name":"Mon OPDS","kind":"opds","search_url":"https://opds.example.com/search?q={query}"}"#;
        assert_eq!(parse(t).unwrap().kind, "opds");
        assert!(parse(&t.replace("\"opds\",", "\"python\",")).is_err());
        assert!(parse(&t.replace("https://opds.example.com", "https://127.0.0.1")).is_err());
    }

    #[test]
    fn files_round_trip_and_ids_cannot_escape() {
        let dir = std::env::temp_dir().join(format!("libris-conn-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let t = text("https://api.example.com/s?q={query}");
        add(&dir, &t).unwrap();
        assert!(add(&dir, &t).is_err());
        assert!(list(&dir).iter().any(|c| c.id == "mon-api" && !c.builtin));
        assert!(remove(&dir, "../mon-api").is_err());
        assert!(remove(&dir, "exemple-openlibrary").is_err());
        remove(&dir, "mon-api").unwrap();
        assert!(!list(&dir).iter().any(|c| c.id == "mon-api"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
