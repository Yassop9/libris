//! Reader -> Mac retrieval API. Copy only: nothing is ever written to or removed from the reader.
use crate::config::AppConfig;
use crate::device::detect::discover as discover_vivlio;
use crate::device::retrieve::{self, mac_index, Decision, Status as BookStatus};
use crate::library::catalog::SourceKind;
use crate::library::scanner::scan_directory;
use serde::Deserialize;
use serde_json::json;
use std::path::PathBuf;
use tiny_http::{Method, Request};

pub(super) fn route(
    method: &Method,
    path: &str,
    request: &mut Request,
) -> Option<super::ApiResult> {
    Some(match (method, path) {
        (Method::Get, "/api/device/books") => books(),
        (Method::Post, "/api/device/retrieve") => super::read_body(request).and_then(copy),
        _ => return None,
    })
}

fn reader_livres(config: &AppConfig) -> Result<PathBuf, String> {
    discover_vivlio(config.vivlio_path.as_deref())
        .map(|root| root.join("Livres"))
        .filter(|livres| livres.is_dir())
        .ok_or_else(|| "Liseuse non détectée.".into())
}

fn books() -> super::ApiResult {
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let Ok(livres) = reader_livres(&config) else {
        return Ok(json!({"connected": false, "books": []}));
    };
    let roots: Vec<_> = config
        .library_roots
        .iter()
        .map(|r| r.path.clone())
        .collect();
    let index = mac_index(&roots);
    // Libris renames books it sends (« Série - T002.cbz »): the catalog's cached content ids
    // still recognise them, without hashing the slow USB reader again.
    let catalog = super::library::locked_catalog(&config, livres.parent());
    let copies = || catalog.items.iter().flat_map(|item| &item.copies);
    let on_mac: std::collections::HashSet<&str> = copies()
        .filter(|c| c.source_kind != SourceKind::Vivlio)
        .map(|c| c.content_id.as_str())
        .collect();
    let reader_ids: std::collections::HashMap<&std::path::Path, &str> = copies()
        .filter(|c| c.source_kind == SourceKind::Vivlio)
        .map(|c| (c.relative_path.as_path(), c.content_id.as_str()))
        .collect();
    let scan = scan_directory(&livres).map_err(|e| e.to_string())?;
    let books: Vec<_> = scan
        .files
        .iter()
        .map(|file| {
            let by_content = reader_ids
                .get(file.relative_path.as_path())
                .is_some_and(|id| on_mac.contains(id));
            let status = if by_content {
                BookStatus::Present
            } else {
                retrieve::classify(&livres.join(&file.relative_path), &index, false)
                    .map_or(BookStatus::Absent, |(status, _)| status)
            };
            json!({
                "path": file.relative_path,
                "title": file.title,
                "series": file.series,
                "format": file.extension,
                "size_bytes": file.size_bytes,
                "status": status,
            })
        })
        .collect();
    Ok(json!({"connected": true, "books": books, "roots": config.library_roots}))
}

#[derive(Deserialize)]
struct Item {
    path: String,
    decision: Option<Decision>,
}

#[derive(Deserialize)]
struct CopyRequest {
    items: Vec<Item>,
    root_id: Option<String>,
}

fn copy(body: String) -> super::ApiResult {
    let req: CopyRequest =
        serde_json::from_str(&body).map_err(|e| format!("Requête invalide : {e}"))?;
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let livres = reader_livres(&config)?;
    let dest = match &req.root_id {
        Some(id) => config.library_roots.iter().find(|r| &r.id == id),
        None => config.library_roots.first(),
    }
    .filter(|r| r.path.is_dir())
    .ok_or("Dossier de bibliothèque Mac introuvable.")?;
    let roots: Vec<_> = config
        .library_roots
        .iter()
        .map(|r| r.path.clone())
        .collect();
    let data = super::data_dir()?;
    let items: Vec<_> = req
        .items
        .into_iter()
        .map(|i| (i.path, i.decision))
        .collect();
    let results = retrieve::retrieve(
        &livres,
        &dest.path,
        &roots,
        &data.join("backups").join("replaced"),
        &items,
    );
    let counts = retrieve::log(&data, &results);
    Ok(json!({"results": results, "counts": counts}))
}
