//! Personal JSON search connectors and Anna's Archive metadata import (see `crate::connectors`).
use crate::config::AppConfig;
use crate::connectors;
use crate::journal::{self, Detail, Status};
use serde::Deserialize;
use serde_json::json;
use tiny_http::{Method, Request};

pub(super) fn route(
    method: &Method,
    path: &str,
    request: &mut Request,
) -> Option<super::ApiResult> {
    Some(match (method, path) {
        (Method::Get, "/api/connectors") => list(),
        (Method::Post, "/api/connectors") => body::<AddRequest>(request, 64 * 1024)
            .and_then(|r| super::data_dir().and_then(|d| connectors::add(&d, &r.text)))
            .map(|c| json!({"connector": c})),
        (Method::Delete, "/api/connectors") => body::<IdRequest>(request, 64 * 1024)
            .and_then(|r| super::data_dir().and_then(|d| connectors::remove(&d, &r.id)))
            .map(|()| json!({"ok": true})),
        (Method::Post, "/api/connectors/enabled") => body::<EnabledRequest>(request, 4096)
            .and_then(|r| {
                super::data_dir().and_then(|d| connectors::set_enabled(&d, &r.id, r.enabled))
            })
            .map(|()| json!({"ok": true})),
        (Method::Get, "/api/connectors/search") => search(request.url()),
        (Method::Post, "/api/connectors/anna/import") => body::<AnnaRequest>(request, 3_300_000)
            .and_then(|r| connectors::anna::parse(&r.html))
            .map(|records| json!({"results": records})),
        (Method::Post, "/api/connectors/download") => {
            body::<DownloadRequest>(request, 16 * 1024).and_then(download)
        }
        _ => return None,
    })
}

#[derive(Deserialize)]
struct DownloadRequest {
    url: String,
    title: String,
    #[serde(default)]
    author: String,
    root_id: String,
}

/// Fetches the book, imports it into the chosen library root and reports duplicates (`skipped`).
fn download(request: DownloadRequest) -> super::ApiResult {
    let root = AppConfig::load()
        .map_err(|e| e.to_string())?
        .library_roots
        .into_iter()
        .find(|r| r.id == request.root_id)
        .ok_or("Dossier de bibliothèque introuvable.")?;
    let result = connectors::download::download_and_import(
        &connectors::download::Public,
        &request.url,
        &request.title,
        &request.author,
        &root.path,
    );
    let (status, detail) = match &result {
        Ok(done) => (
            Status::Success,
            Detail {
                path: done.relative_path.to_string_lossy().into_owned(),
                outcome: if done.skipped { "Skipped" } else { "Imported" }.into(),
                message: if done.skipped {
                    "Déjà dans la bibliothèque."
                } else {
                    "Téléchargé et importé."
                }
                .into(),
            },
        ),
        Err(message) => (
            Status::Failure,
            Detail {
                path: request.title.clone(),
                outcome: "Failed".into(),
                message: message.clone(),
            },
        ),
    };
    if let Ok(dir) = super::data_dir() {
        let _ = journal::append(&dir, "connecteur", &request.title, status, vec![detail]);
    }
    let done = result?;
    Ok(json!({"relative_path": done.relative_path, "skipped": done.skipped, "root_id": root.id}))
}

#[derive(Deserialize)]
struct AddRequest {
    text: String,
}

#[derive(Deserialize)]
struct IdRequest {
    id: String,
}

#[derive(Deserialize)]
struct EnabledRequest {
    id: String,
    enabled: bool,
}

#[derive(Deserialize)]
struct AnnaRequest {
    html: String,
}

fn body<T: for<'de> Deserialize<'de>>(request: &mut Request, limit: u64) -> Result<T, String> {
    let bytes = super::read_bytes(request, limit)?;
    serde_json::from_slice(&bytes).map_err(|error| error.to_string())
}

fn list() -> super::ApiResult {
    let dir = super::data_dir()?;
    Ok(json!({"connectors": connectors::list(&dir), "enabled": connectors::enabled(&dir)?}))
}

fn search(url: &str) -> super::ApiResult {
    let id = super::query_param(url, "id").unwrap_or_default();
    let query = super::query_param(url, "q").unwrap_or_default();
    let connector = connectors::list(&super::data_dir()?)
        .into_iter()
        .find(|c| c.id == id)
        .ok_or("Connecteur introuvable.")?;
    let results =
        connectors::search(&connector, &query).map_err(|e| format!("{} : {e}", connector.name))?;
    Ok(json!({"results": results}))
}
