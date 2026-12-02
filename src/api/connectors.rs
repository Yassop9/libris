//! Personal JSON search connectors and Anna's Archive metadata import (see `crate::connectors`).
use crate::connectors;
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
        _ => return None,
    })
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
