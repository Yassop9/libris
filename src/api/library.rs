use crate::config::AppConfig;
use crate::device::detect::discover as discover_vivlio;
use crate::library::catalog::{build as build_catalog, source_id as catalog_source_id};
use crate::library::covers::{canonical_book_path, extract as extract_cover};
use crate::library::roots::{add_external_root, remove_root};
use crate::library::scanner::scan_directory;
use crate::platform;
use serde::Deserialize;
use serde_json::json;
use tiny_http::Method;

pub(super) fn route(
    method: &Method,
    path: &str,
    request: &mut Request,
) -> Option<super::ApiResult> {
    Some(match (method, path) {
        (Method::Get, "/api/library/roots") => list_roots(),
        (Method::Get, "/api/library/catalog") => catalog(),
        (Method::Get, "/api/library/catalog/last") => last_catalog(),
        (Method::Get, "/api/library/catalog/progress") => {
            Ok(match crate::library::catalog::progress() {
                Some((source, done, total)) => {
                    json!({"building": true, "source": source, "done": done, "total": total})
                }
                None => json!({"building": false}),
            })
        }
        (Method::Get, "/api/library") => scan_roots(),
        (Method::Post, "/api/library/roots") => super::read_body(request).and_then(add_root),
        (Method::Post, "/api/library/roots/select") => select_root(),
        (Method::Delete, "/api/library/roots") => {
            super::read_body(request).and_then(remove_selected_root)
        }
        _ => return None,
    })
}
use std::path::{Path, PathBuf};
use tiny_http::{Header, Request, Response, StatusCode};

#[derive(Deserialize)]
struct RootRequest {
    path: String,
}

#[derive(Deserialize)]
struct RemoveRootRequest {
    id: String,
}

fn list_roots() -> Result<serde_json::Value, String> {
    let config = AppConfig::load().map_err(|error| error.to_string())?;
    Ok(json!({"roots": config.library_roots}))
}

fn scan_roots() -> Result<serde_json::Value, String> {
    let config = AppConfig::load().map_err(|error| error.to_string())?;
    let mut roots: Vec<_> = config
        .library_roots
        .iter()
        .map(|root| {
            if !root.path.is_dir() {
                return json!({"root":root,"available":false,"files":[],"issues":[]});
            }
            match scan_directory(&root.path) {
                Ok(scan) => json!({"root":root,"available":true,"files":scan.files,"issues":scan.issues}),
                Err(error) => json!({"root":root,"available":false,"files":[],"issues":[{"relative_path":"","message":error.to_string()}]}),
            }
        })
        .collect();
    if let Some(path) = discover_vivlio(config.vivlio_path.as_deref()) {
        match scan_directory(&path.join("Livres")) {
            Ok(scan) => roots.push(json!({
                "root":{"id":"vivlio","name":"Vivlio","path":path,"kind":"vivlio"},
                "available":true,"files":scan.files,"issues":scan.issues
            })),
            Err(error) => roots.push(json!({
                "root":{"id":"vivlio","name":"Vivlio","path":path,"kind":"vivlio"},
                "available":false,"files":[],"issues":[{"relative_path":"Livres","message":error.to_string()}]
            })),
        }
    }
    Ok(json!({"roots":roots}))
}

fn catalog() -> Result<serde_json::Value, String> {
    let config = AppConfig::load().map_err(|error| error.to_string())?;
    let vivlio = discover_vivlio(config.vivlio_path.as_deref());
    let mut catalog = json!(locked_catalog(&config, vivlio.as_deref()));
    // The library still shows what is on the Mac; the reader slot says why it is missing.
    if vivlio.is_none() && crate::device::detect::unresponsive() {
        if let Some(sources) = catalog["sources"].as_array_mut() {
            sources.push(json!({"source_id": "vivlio-unresponsive", "name": "Vivlio", "source_kind": "vivlio",
                "available": false, "issue_count": 1,
                "issues": [{"relative_path": "", "message": "La liseuse ne répond pas : éjecte-la ou débranche-la puis rebranche-la."}]}));
        }
    }
    // Only a copy shown at the next launch: failing to save it must not fail the request.
    if let (Some(path), Ok(bytes)) = (last_catalog_path(), serde_json::to_vec(&catalog)) {
        let _ = std::fs::create_dir_all(path.parent().unwrap_or(&path));
        let _ = crate::store::write_atomic(&path, &bytes);
    }
    Ok(catalog)
}

fn last_catalog_path() -> Option<PathBuf> {
    let config = crate::config::config_path().ok()?;
    Some(config.parent()?.join("cache/catalog-last.json"))
}

/// The catalog as last built, so the pages show at once while the real one is rebuilt.
fn last_catalog() -> Result<serde_json::Value, String> {
    let path = last_catalog_path().ok_or("Dossier de configuration introuvable.")?;
    let bytes = std::fs::read(&path).map_err(|_| "Aucun catalogue enregistré.".to_owned())?;
    serde_json::from_slice(&bytes).map_err(|e| format!("Catalogue enregistré illisible : {e}"))
}

pub(super) fn locked_catalog(
    config: &AppConfig,
    vivlio: Option<&std::path::Path>,
) -> crate::library::catalog::LibraryCatalog {
    // One build at a time: parallel builds would repeat the same hashing and race on the cache file.
    static BUILD: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = BUILD
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    build_catalog(config, vivlio)
}

pub(super) fn cover_response(request: Request) {
    let (source_id, relative_path) = match parse_cover_query(request.url()) {
        Ok(query) => query,
        Err(message) => {
            respond_cover(
                request,
                StatusCode(400),
                "text/plain; charset=utf-8",
                &message,
            );
            return;
        }
    };
    let config = match AppConfig::load() {
        Ok(config) => config,
        Err(_) => {
            respond_cover(
                request,
                StatusCode(500),
                "text/plain; charset=utf-8",
                "Configuration Libris indisponible.",
            );
            return;
        }
    };
    let vivlio = discover_vivlio(config.vivlio_path.as_deref());
    let Some(root) = cover_source_root(&config, vivlio.as_deref(), &source_id) else {
        respond_cover(
            request,
            StatusCode(404),
            "text/plain; charset=utf-8",
            "Source de couverture introuvable.",
        );
        return;
    };
    if resolve_cover_path(&root, &relative_path).is_err() {
        respond_cover(
            request,
            StatusCode(404),
            "text/plain; charset=utf-8",
            "Couverture introuvable.",
        );
        return;
    }
    if let Some((bytes, mime)) = super::data_dir()
        .ok()
        .and_then(|dir| crate::library::reader::get_override(&dir, &source_id, &relative_path))
    {
        let header = Header::from_bytes("Content-Type", mime).expect("MIME de couverture valide");
        let fresh = Header::from_bytes("Cache-Control", "no-cache").expect("en-tête valide");
        let _ = request.respond(
            Response::from_data(bytes)
                .with_header(header)
                .with_header(fresh),
        );
        return;
    }
    let cache = match crate::config::config_path() {
        Ok(path) => path
            .parent()
            .map(|parent| parent.join("cache/covers"))
            .unwrap_or_else(|| PathBuf::from("cache/covers")),
        Err(_) => {
            respond_cover(
                request,
                StatusCode(500),
                "text/plain; charset=utf-8",
                "Cache Libris indisponible.",
            );
            return;
        }
    };
    match extract_cover(&root, &relative_path, &cache) {
        Ok(Some(cover)) => match std::fs::read(&cover.path) {
            Ok(bytes) => {
                let header = Header::from_bytes("Content-Type", cover.mime_type)
                    .expect("MIME de couverture valide");
                let response = Response::from_data(bytes)
                    .with_status_code(StatusCode(200))
                    .with_header(header);
                let _ = request.respond(response);
            }
            Err(_) => respond_cover(
                request,
                StatusCode(404),
                "text/plain; charset=utf-8",
                "Couverture introuvable.",
            ),
        },
        Ok(None) => respond_cover(
            request,
            StatusCode(404),
            "text/plain; charset=utf-8",
            "Ce livre ne contient pas de couverture exploitable.",
        ),
        Err(_) => respond_cover(
            request,
            StatusCode(404),
            "text/plain; charset=utf-8",
            "Couverture introuvable.",
        ),
    }
}

pub(super) fn cover_source_root(
    config: &AppConfig,
    vivlio: Option<&Path>,
    wanted_id: &str,
) -> Option<PathBuf> {
    if let Some(root) = config
        .library_roots
        .iter()
        .find(|root| catalog_source_id(&root.path) == wanted_id)
    {
        return Some(root.path.clone());
    }
    vivlio
        .filter(|path| catalog_source_id(path) == wanted_id)
        .map(|path| path.join("Livres"))
}

pub(super) fn parse_cover_query(url: &str) -> Result<(String, PathBuf), String> {
    let query = url
        .split_once('?')
        .map(|(_, query)| query)
        .ok_or_else(|| "Paramètres de couverture manquants.".to_owned())?;
    let mut source_id = None;
    let mut path = None;
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let (slot, repeated) = match decode_query_component(key)?.as_str() {
            "source_id" => (&mut source_id, "Identifiant de source répété."),
            "path" => (&mut path, "Chemin répété."),
            _ => continue,
        };
        if slot.replace(decode_query_component(value)?).is_some() {
            return Err(repeated.to_owned());
        }
    }
    let source_id = source_id.filter(|value| !value.is_empty());
    let path = path.filter(|value| !value.is_empty());
    match (source_id, path) {
        (Some(source_id), Some(path)) => Ok((source_id, PathBuf::from(path))),
        _ => Err("Identifiant de source ou chemin manquant.".to_owned()),
    }
}

pub(super) fn decode_query_component(value: &str) -> Result<String, String> {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = bytes
                .get(index + 1)
                .and_then(|byte| query_hex(*byte))
                .ok_or_else(|| "Encodage de chemin invalide.".to_owned())?;
            let low = bytes
                .get(index + 2)
                .and_then(|byte| query_hex(*byte))
                .ok_or_else(|| "Encodage de chemin invalide.".to_owned())?;
            decoded.push((high << 4) | low);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).map_err(|_| "Le chemin doit être encodé en UTF-8.".to_owned())
}

pub(super) fn query_hex(value: u8) -> Option<u8> {
    match value {
        b'0'..=b'9' => Some(value - b'0'),
        b'a'..=b'f' => Some(value - b'a' + 10),
        b'A'..=b'F' => Some(value - b'A' + 10),
        _ => None,
    }
}

pub(super) fn resolve_cover_path(root: &Path, relative_path: &Path) -> Result<PathBuf, String> {
    canonical_book_path(root, relative_path).map_err(|error| error.to_string())
}

pub(super) fn respond_cover(request: Request, status: StatusCode, mime_type: &str, body: &str) {
    let header = Header::from_bytes("Content-Type", mime_type).expect("MIME de réponse valide");
    let response = Response::from_string(body.to_owned())
        .with_status_code(status)
        .with_header(header);
    let _ = request.respond(response);
}

fn add_root(body: String) -> Result<serde_json::Value, String> {
    let _config = super::config_lock();
    let input: RootRequest = serde_json::from_str(&body).map_err(|error| error.to_string())?;
    let mut config = AppConfig::load().map_err(|error| error.to_string())?;
    let protected = config
        .vivlio_path
        .iter()
        .cloned()
        .chain(discover_vivlio(config.vivlio_path.as_deref()))
        .collect::<Vec<_>>();
    add_external_root(
        &mut config.library_roots,
        &PathBuf::from(input.path),
        &protected,
    )
    .map_err(|error| error.to_string())?;
    config.save().map_err(|error| error.to_string())?;
    Ok(json!({"roots":config.library_roots}))
}

fn select_root() -> Result<serde_json::Value, String> {
    // No config lock here: `add_root` takes it, and the lock is not reentrant (it froze Libris).
    let Some(path) = platform::choose_folder().map_err(|error| error.to_string())? else {
        return Ok(json!({"cancelled":true}));
    };
    let body = json!({"path":path}).to_string();
    add_root(body)
}

fn remove_selected_root(body: String) -> Result<serde_json::Value, String> {
    let _config = super::config_lock();
    let input: RemoveRootRequest =
        serde_json::from_str(&body).map_err(|error| error.to_string())?;
    let mut config = AppConfig::load().map_err(|error| error.to_string())?;
    if !remove_root(&mut config.library_roots, &input.id) {
        return Err("Dossier introuvable dans les sources configurées.".into());
    }
    config.save().map_err(|error| error.to_string())?;
    Ok(json!({"roots":config.library_roots}))
}

#[cfg(test)]
mod cover_route_tests {
    use super::{parse_cover_query, resolve_cover_path};
    use std::fs;
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_TEMP_ID: AtomicUsize = AtomicUsize::new(0);

    fn temp_dir() -> std::path::PathBuf {
        let nonce = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("libris-cover-route-{}-{nonce}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn cover_route_rejects_paths_outside_roots() {
        let temp = temp_dir();
        let root = temp.join("library");
        fs::create_dir_all(&root).unwrap();
        fs::write(temp.join("private.png"), b"private").unwrap();

        assert!(resolve_cover_path(&root, Path::new("../private.png")).is_err());
        assert!(resolve_cover_path(&root, &temp.join("private.png")).is_err());
        let (_, encoded_parent) =
            parse_cover_query("/api/library/cover?source_id=source-1&path=%2E%2E%2Fprivate.png")
                .unwrap();
        assert!(resolve_cover_path(&root, &encoded_parent).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(temp.join("private.png"), root.join("linked.png")).unwrap();
            assert!(resolve_cover_path(&root, Path::new("linked.png")).is_err());
        }
        fs::remove_dir_all(temp).unwrap();
    }

    #[test]
    fn cover_route_accepts_unicode_relative_path() {
        let temp = temp_dir();
        let root = temp.join("library");
        fs::create_dir_all(&root).unwrap();
        let cover = root.join("été écran.png");
        fs::write(&cover, b"image").unwrap();

        let (_, relative) = parse_cover_query(
            "/api/library/cover?source_id=source-1&path=%C3%A9t%C3%A9%20%C3%A9cran.png",
        )
        .unwrap();

        assert_eq!(
            resolve_cover_path(&root, &relative).unwrap(),
            crate::platform::Canonical::canonical(&cover).unwrap()
        );
        fs::remove_dir_all(temp).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn cover_route_accepts_books_inside_a_linked_library_directory() {
        let temp = temp_dir();
        let root = temp.join("library");
        let volume = temp.join("volume");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&volume).unwrap();
        fs::write(volume.join("book.epub"), b"book").unwrap();
        std::os::unix::fs::symlink(&volume, root.join("Livres")).unwrap();

        assert!(resolve_cover_path(&root, Path::new("Livres/book.epub")).is_ok());

        fs::remove_dir_all(temp).unwrap();
    }
}
