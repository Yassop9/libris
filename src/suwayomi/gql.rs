//! GraphQL queries and response parsing.
//! Schema modelled on Suwayomi-Server v2.x (`/api/graphql`): `aboutServer`, `mangas(condition:)`,
//! `chapters(condition:)`, as used by the old manager. The manga/chapter listings are only
//! exercised by tests (not used by the app yet), hence `cfg(test)`. Fixture-tested only, never against a live server.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const STATUS_QUERY: &str = "{ aboutServer { version } mangas(condition:{inLibrary:true}){ totalCount } extensions(condition:{isInstalled:true}){ totalCount nodes { name lang } } settings { extensionRepos } }";
pub const LIBRARY_TITLES_QUERY: &str =
    "{ mangas(condition:{inLibrary:true}){ nodes { id title } } }";
pub const REPOS_QUERY: &str = "{ settings { extensionRepos } }";
pub const SET_REPOS_MUTATION: &str = "mutation($r:[String!]!){ setSettings(input:{settings:{extensionRepos:$r}}){ settings { extensionRepos } } }";
pub const FETCH_EXTENSIONS_MUTATION: &str =
    "mutation { fetchExtensions(input:{}) { clientMutationId } }";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Extension {
    pub name: String,
    pub lang: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ServerStatus {
    pub version: String,
    pub library_size: u64,
    pub extensions: Vec<Extension>,
    pub repos: Vec<String>,
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|s| s.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

/// `(id, title)` of the mangas in Suwayomi's library: their id names the cached thumbnail.
pub fn parse_titles(body: &str) -> Result<Vec<(i64, String)>, String> {
    let d = data(body)?;
    Ok(d["mangas"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|n| Some((n["id"].as_i64()?, n["title"].as_str()?.to_string())))
        .collect())
}

/// The `extensionRepos` setting out of a `{ settings { extensionRepos } }` answer.
pub fn parse_repos(body: &str) -> Result<Vec<String>, String> {
    let d = data(body)?;
    let settings = if d["setSettings"].is_null() {
        &d["settings"]
    } else {
        &d["setSettings"]["settings"]
    };
    Ok(strings(&settings["extensionRepos"]))
}

#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Manga {
    pub id: i64,
    pub title: String,
    pub source: String,
    pub downloaded: u64,
    pub unread: u64,
}

#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ApiChapter {
    pub id: i64,
    pub name: String,
    pub number: Option<f64>,
    pub manga_id: i64,
    pub manga_title: String,
    pub source: String,
}

#[derive(Deserialize)]
struct Envelope {
    data: Option<Value>,
    errors: Option<Vec<Value>>,
}

fn data(body: &str) -> Result<Value, String> {
    let env: Envelope =
        serde_json::from_str(body).map_err(|_| "Réponse Suwayomi illisible.".to_string())?;
    if let Some(msg) = env.errors.as_ref().and_then(|e| e.first()) {
        let text = msg
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("erreur GraphQL");
        return Err(format!("Suwayomi a refusé la requête : {text}"));
    }
    env.data.ok_or_else(|| "Réponse Suwayomi vide.".to_string())
}

#[cfg(test)]
fn nodes<'a>(data: &'a Value, key: &str) -> Vec<&'a Value> {
    data[key]["nodes"]
        .as_array()
        .map(|a| a.iter().collect())
        .unwrap_or_default()
}

fn nodes_of(v: &Value) -> impl Iterator<Item = &Value> {
    v["nodes"].as_array().into_iter().flatten()
}

fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_string()
}

pub fn parse_status(body: &str) -> Result<ServerStatus, String> {
    let d = data(body)?;
    Ok(ServerStatus {
        version: text(&d["aboutServer"], "version"),
        library_size: d["mangas"]["totalCount"].as_u64().unwrap_or(0),
        extensions: nodes_of(&d["extensions"])
            .map(|e| Extension {
                name: text(e, "name"),
                lang: text(e, "lang"),
            })
            .collect(),
        repos: strings(&d["settings"]["extensionRepos"]),
    })
}

#[cfg(test)]
pub fn parse_mangas(body: &str) -> Result<Vec<Manga>, String> {
    let d = data(body)?;
    Ok(nodes(&d, "mangas")
        .into_iter()
        .map(|m| Manga {
            id: m["id"].as_i64().unwrap_or(0),
            title: text(m, "title"),
            source: text(&m["source"], "displayName"),
            downloaded: m["downloadCount"].as_u64().unwrap_or(0),
            unread: m["unreadCount"].as_u64().unwrap_or(0),
        })
        .collect())
}

#[cfg(test)]
pub fn parse_downloaded(body: &str) -> Result<Vec<ApiChapter>, String> {
    let d = data(body)?;
    Ok(nodes(&d, "chapters")
        .into_iter()
        .map(|c| ApiChapter {
            id: c["id"].as_i64().unwrap_or(0),
            name: text(c, "name"),
            // Suwayomi uses -1 for "unknown number".
            number: c["chapterNumber"].as_f64().filter(|n| *n >= 0.0),
            manga_id: c["manga"]["id"].as_i64().unwrap_or(0),
            manga_title: text(&c["manga"], "title"),
            source: text(&c["manga"]["source"], "displayName"),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_titles_give_the_thumbnail_ids() {
        let body = r#"{"data":{"mangas":{"nodes":[{"id":1005,"title":"One Piece"},{"id":"x","title":"Bad"}]}}}"#;
        assert_eq!(
            parse_titles(body).unwrap(),
            [(1005, "One Piece".to_string())]
        );
    }

    #[test]
    fn parses_status_mangas_and_chapters() {
        let s = parse_status(
            r#"{"data":{"aboutServer":{"version":"v2.0.1"},"mangas":{"totalCount":3}}}"#,
        )
        .unwrap();
        assert_eq!((s.version.as_str(), s.library_size), ("v2.0.1", 3));

        let m = parse_mangas(
            r#"{"data":{"mangas":{"nodes":[{"id":7,"title":"Kingdom","downloadCount":12,"unreadCount":4,"source":{"displayName":"MangaDex (FR)"}}]}}}"#,
        )
        .unwrap();
        assert_eq!(
            m,
            [Manga {
                id: 7,
                title: "Kingdom".into(),
                source: "MangaDex (FR)".into(),
                downloaded: 12,
                unread: 4
            }]
        );

        let c = parse_downloaded(
            r#"{"data":{"chapters":{"nodes":[
              {"id":1,"name":"Chapter 12.5","chapterNumber":12.5,"manga":{"id":7,"title":"Kingdom","source":{"displayName":"X"}}},
              {"id":2,"name":"Bonus","chapterNumber":-1,"manga":{"id":7,"title":"Kingdom","source":{"displayName":"X"}}}]}}}"#,
        )
        .unwrap();
        assert_eq!(c[0].number, Some(12.5));
        assert_eq!(c[1].number, None);
        assert_eq!(c[1].manga_title, "Kingdom");
    }

    #[test]
    fn graphql_errors_and_garbage_are_reported() {
        let e = parse_mangas(r#"{"errors":[{"message":"Unauthorized"}],"data":null}"#).unwrap_err();
        assert!(e.contains("Unauthorized"));
        assert!(parse_status("<html>").is_err());
    }
}
