//! CBZ reader pages and cover choice. Book paths go through the same source/path
//! validation as `/api/library/cover`.
use super::library::{cover_source_root, parse_cover_query, resolve_cover_path};
use crate::config::AppConfig;
use crate::device::detect::discover as discover_vivlio;
use crate::library::reader as pages;
use serde::Deserialize;
use serde_json::json;
use std::path::PathBuf;
use tiny_http::{Header, Method, Request, Response, StatusCode};

#[derive(Deserialize)]
struct Choice {
    source_id: String,
    path: String,
    #[serde(default)]
    index: usize,
}

/// Validated (source id, relative path, absolute book path) for `?source_id=&path=`.
fn book_from_query(url: &str) -> Result<(String, PathBuf, PathBuf), String> {
    let (source_id, relative) = parse_cover_query(url)?;
    book_for(&source_id, relative)
}

fn book_for(source_id: &str, relative: PathBuf) -> Result<(String, PathBuf, PathBuf), String> {
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let vivlio = discover_vivlio(config.vivlio_path.as_deref());
    let root =
        cover_source_root(&config, vivlio.as_deref(), source_id).ok_or("Source introuvable.")?;
    let book = resolve_cover_path(&root, &relative)?;
    Ok((source_id.to_owned(), relative, book))
}

fn index_param(url: &str) -> Result<usize, String> {
    super::query_param(url, "index")
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| "Index de page invalide.".to_owned())
}

/// Routes answering with image bytes instead of JSON.
pub(super) fn is_binary(path: &str) -> bool {
    matches!(path, "/api/reader/page" | "/api/library/cover/candidate")
}

pub(super) fn binary_response(request: Request) {
    let url = request.url().to_owned();
    let candidate = url.starts_with("/api/library/cover/candidate");
    let result = book_from_query(&url).and_then(|(_, _, book)| {
        let index = index_param(&url)?;
        if candidate && index >= pages::CANDIDATE_COUNT {
            return Err("Page introuvable.".to_owned());
        }
        pages::read_page(&book, index)
    });
    let _ = match result {
        Ok((bytes, mime)) => request.respond(
            Response::from_data(bytes)
                .with_header(Header::from_bytes("Content-Type", mime).expect("MIME valide"))
                .with_header(
                    Header::from_bytes("Cache-Control", "private, max-age=3600")
                        .expect("en-tête valide"),
                ),
        ),
        Err(message) => request.respond(
            Response::from_string(message)
                .with_status_code(StatusCode(404))
                .with_header(
                    Header::from_bytes("Content-Type", "text/plain; charset=utf-8")
                        .expect("en-tête valide"),
                ),
        ),
    };
}

fn page_count(url: &str, limit: usize) -> super::ApiResult {
    let (_, _, book) = book_from_query(url)?;
    Ok(json!({"count": pages::page_names(&book)?.len().min(limit)}))
}

pub(super) fn route(
    method: &Method,
    path: &str,
    request: &mut Request,
) -> Option<super::ApiResult> {
    let url = request.url().to_owned();
    Some(match (method, path) {
        (Method::Get, "/api/reader/pages") => page_count(&url, usize::MAX),
        (Method::Get, "/api/library/cover/candidates") => page_count(&url, pages::CANDIDATE_COUNT),
        (Method::Post, "/api/library/cover/choose") => {
            super::read_body(request).and_then(|body| choose(&body))
        }
        (Method::Delete, "/api/library/cover/choose") => {
            super::read_body(request).and_then(|body| reset(&body))
        }
        (Method::Post, "/api/library/cover/upload") => {
            super::read_bytes(request, pages::MAX_UPLOAD_BYTES)
                .and_then(|bytes| upload(&url, &bytes))
        }
        _ => return None,
    })
}

fn choose(body: &str) -> super::ApiResult {
    let input: Choice = serde_json::from_str(body).map_err(|e| e.to_string())?;
    if input.index >= pages::CANDIDATE_COUNT {
        return Err("Page introuvable.".into());
    }
    let (source_id, relative, book) = book_for(&input.source_id, PathBuf::from(input.path))?;
    let (bytes, _) = pages::read_page(&book, input.index)?;
    pages::set_override(&super::data_dir()?, &source_id, &relative, &bytes)?;
    Ok(json!({"ok":true}))
}

fn reset(body: &str) -> super::ApiResult {
    let input: Choice = serde_json::from_str(body).map_err(|e| e.to_string())?;
    let (source_id, relative, _) = book_for(&input.source_id, PathBuf::from(input.path))?;
    pages::clear_override(&super::data_dir()?, &source_id, &relative)?;
    Ok(json!({"ok":true}))
}

fn upload(url: &str, bytes: &[u8]) -> super::ApiResult {
    let (source_id, relative, _) = book_from_query(url)?;
    pages::set_override(&super::data_dir()?, &source_id, &relative, bytes)?;
    Ok(json!({"ok":true}))
}
