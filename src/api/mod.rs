mod app;
mod connectors;
mod data;
mod device;
mod docs;
mod duplicates;
mod epub_optim;
mod files;
mod library;
mod lightnovels;
mod migration;
mod news;
mod plugins;
mod reader;
mod retrieve;
mod shelves;
mod sidecars;
mod stats;
mod suwayomi;
mod tachimanga;
mod tidy;
mod transfer;

use serde_json::json;
use tiny_http::{Header, Method, Request, Response, StatusCode};

type ApiResult = Result<serde_json::Value, String>;

/// Requests run on their own threads: config changes (load, edit, save) must not interleave.
fn config_lock() -> std::sync::MutexGuard<'static, ()> {
    static CONFIG: std::sync::Mutex<()> = std::sync::Mutex::new(());
    CONFIG
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Folder holding the app's own data (config, journal, notes, backups, caches).
fn data_dir() -> Result<std::path::PathBuf, String> {
    let config = crate::config::config_path().map_err(|error| error.to_string())?;
    config
        .parent()
        .map(std::path::Path::to_path_buf)
        .ok_or_else(|| "Dossier de configuration introuvable.".into())
}

/// Returns the decoded value of `name` in the request's query string.
fn query_param(url: &str, name: &str) -> Option<String> {
    let query = url.split_once('?')?.1;
    query.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        (key == name)
            .then(|| library::decode_query_component(value).ok())
            .flatten()
    })
}

/// Background automatic import of new Suwayomi chapters (no-op while the option is off).
pub fn suwayomi_auto_import() -> Result<(), String> {
    suwayomi::auto_import_tick()
}

pub fn handle(mut request: Request) {
    if !local_host(&request) || !same_origin(&request) {
        respond(
            request,
            StatusCode(403),
            json!({"error":"Origine refusée."}),
        );
        return;
    }

    let path = request
        .url()
        .split('?')
        .next()
        .unwrap_or_default()
        .to_owned();
    if request.method() == &Method::Get && path == "/api/library/cover" {
        library::cover_response(request);
        return;
    }
    if request.method() == &Method::Get && suwayomi::is_cover(&path) {
        suwayomi::cover_response(request);
        return;
    }
    if request.method() == &Method::Get && tachimanga::is_cover(&path) {
        tachimanga::cover_response(request);
        return;
    }
    if request.method() == &Method::Get && reader::is_binary(&path) {
        reader::binary_response(request);
        return;
    }
    if app::is_app_route(&path) {
        app::handle(request);
        return;
    }
    if request.method() == &Method::Get && docs::is_file_route(&path) {
        docs::file_response(request);
        return;
    }
    // From here on, a running request keeps "quit / restart / close with the page" waiting.
    let _busy = crate::app::Busy::enter();
    let method = request.method().clone();
    let result = library::route(&method, &path, &mut request)
        .or_else(|| device::route(&method, &path, &mut request))
        .or_else(|| stats::route(&method, &path, &mut request))
        .or_else(|| data::route(&method, &path, &mut request))
        .or_else(|| transfer::route(&method, &path, &mut request))
        .or_else(|| sidecars::route(&method, &path, &mut request))
        .or_else(|| epub_optim::route(&method, &path, &mut request))
        .or_else(|| retrieve::route(&method, &path, &mut request))
        .or_else(|| tachimanga::route(&method, &path, &mut request))
        .or_else(|| migration::route(&method, &path, &mut request))
        .or_else(|| plugins::route(&method, &path, &mut request))
        .or_else(|| suwayomi::route(&method, &path, &mut request))
        .or_else(|| duplicates::route(&method, &path, &mut request))
        .or_else(|| news::route(&method, &path, &mut request))
        .or_else(|| lightnovels::route(&method, &path, &mut request))
        .or_else(|| reader::route(&method, &path, &mut request))
        .or_else(|| files::route(&method, &path, &mut request))
        .or_else(|| shelves::route(&method, &path, &mut request))
        .or_else(|| connectors::route(&method, &path, &mut request))
        .or_else(|| docs::route(&method, &path, &mut request))
        .or_else(|| tidy::route(&method, &path, &mut request));
    let Some(result) = result else {
        respond(
            request,
            StatusCode(404),
            json!({"error":"Route introuvable."}),
        );
        return;
    };

    match result {
        Ok(value) => respond(request, StatusCode(200), value),
        Err(message) => respond(request, StatusCode(400), json!({"error":message})),
    }
}
/// KOReader identifies books by the fingerprint stored in their `.sdr` sidecar; the sidecar
/// gives the book's path on the reader, matched to a library copy by path, then file name.
fn read_body(request: &mut Request) -> Result<String, String> {
    String::from_utf8(read_bytes(request, 64 * 1024)?)
        .map_err(|_| "La requête n’est pas du texte valide.".into())
}

/// Reads at most `limit` bytes so an oversized upload can't exhaust memory.
fn read_bytes(request: &mut Request, limit: u64) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut body = Vec::new();
    request
        .as_reader()
        .take(limit + 1)
        .read_to_end(&mut body)
        .map_err(|error| error.to_string())?;
    if body.len() as u64 > limit {
        return Err("La requête est trop volumineuse.".into());
    }
    Ok(body)
}
fn local_host(request: &Request) -> bool {
    request
        .headers()
        .iter()
        .find(|header| header.field.equiv("Host"))
        .map(|header| crate::app::host_allowed(header.value.as_str(), crate::app::port()))
        .unwrap_or(false)
}
fn same_origin(request: &Request) -> bool {
    request
        .headers()
        .iter()
        .find(|header| header.field.equiv("Origin"))
        .map(|header| crate::app::origin_allowed(header.value.as_str(), crate::app::port()))
        .unwrap_or(true)
}
fn respond(request: Request, status: StatusCode, body: serde_json::Value) {
    let header = Header::from_bytes("Content-Type", "application/json; charset=utf-8")
        .expect("header JSON valide");
    let response = Response::from_string(body.to_string())
        .with_status_code(status)
        .with_header(header);
    let _ = request.respond(response);
}
