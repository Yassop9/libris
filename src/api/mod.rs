mod device;
mod library;
mod stats;

use serde_json::json;
use tiny_http::{Header, Method, Request, Response, StatusCode};

pub fn handle(mut request: Request) {
    if !local_host(&request) || !same_origin(&request) {
        respond(
            request,
            StatusCode(403),
            json!({"error":"Origine refusée."}),
        );
        return;
    }

    let path = request.url().split('?').next().unwrap_or_default();
    if request.method() == &Method::Get && path == "/api/library/cover" {
        library::cover_response(request);
        return;
    }
    // Requests run on their own threads: config changes (load, edit, save) must not interleave.
    static WRITES: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _write_guard = (request.method() != &Method::Get).then(|| {
        WRITES
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    });
    let result = match (request.method(), path) {
        (&Method::Get, "/api/library/roots") => library::list_roots(),
        (&Method::Get, "/api/library/catalog") => library::catalog(),
        (&Method::Get, "/api/library") => library::scan_roots(),
        (&Method::Get, "/api/device") => device::device(),
        (&Method::Get, "/api/device/plugins") => device::device_plugins(),
        (&Method::Get, "/api/stats") => stats::statistics(),
        (&Method::Post, "/api/library/roots") => {
            let body = read_body(&mut request);
            body.and_then(library::add_root)
        }
        (&Method::Post, "/api/library/roots/select") => library::select_root(),
        (&Method::Post, "/api/device/select") => device::select_device(),
        (&Method::Delete, "/api/library/roots") => {
            let body = read_body(&mut request);
            body.and_then(library::remove_selected_root)
        }
        _ => {
            respond(
                request,
                StatusCode(404),
                json!({"error":"Route introuvable."}),
            );
            return;
        }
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
        .map(|header| matches!(header.value.as_str(), "127.0.0.1:8766" | "localhost:8766"))
        .unwrap_or(false)
}
fn same_origin(request: &Request) -> bool {
    request
        .headers()
        .iter()
        .find(|header| header.field.equiv("Origin"))
        .map(|header| {
            matches!(
                header.value.as_str(),
                "http://127.0.0.1:8766" | "http://localhost:8766"
            )
        })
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
