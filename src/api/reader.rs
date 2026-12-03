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
        || path.starts_with(EPUB_FILE)
}

const EPUB_FILE: &str = "/api/reader/epub/file/";
const EPUB_CSP: &str =
    "default-src 'self' data:; style-src 'self' 'unsafe-inline' data:; script-src 'none'; object-src 'none'; frame-ancestors 'self'";

/// `<source_id>/<book>/<inner>` of a file URL: book and source are single percent-encoded
/// segments (so `%2F` in a book path never splits), inner is the rest, decoded per segment.
fn split_epub_url(path: &str) -> Result<(String, PathBuf, String), String> {
    let decode = super::library::decode_query_component;
    let mut parts = path
        .strip_prefix(EPUB_FILE)
        .unwrap_or_default()
        .splitn(3, '/');
    let (Some(source), Some(book), Some(inner)) = (parts.next(), parts.next(), parts.next()) else {
        return Err("Chemin EPUB invalide.".into());
    };
    let inner = inner
        .split('/')
        .map(decode)
        .collect::<Result<Vec<_>, _>>()?
        .join("/");
    Ok((decode(source)?, PathBuf::from(decode(book)?), inner))
}

fn epub_security_headers() -> [Header; 3] {
    let header = |name: &str, value: &str| Header::from_bytes(name, value).expect("en-tête valide");
    [
        header("Content-Security-Policy", EPUB_CSP),
        header("X-Content-Type-Options", "nosniff"),
        header("Cache-Control", "private, max-age=3600"),
    ]
}

fn epub_file_response(request: Request) {
    let path = request
        .url()
        .split('?')
        .next()
        .unwrap_or_default()
        .to_owned();
    let result = split_epub_url(&path).and_then(|(source_id, relative, inner)| {
        let (_, _, book) = book_for(&source_id, relative)?;
        pages::epub_file(&book, &inner)
    });
    let _ = match result {
        Ok((bytes, mime)) => {
            let mut response = Response::from_data(bytes)
                .with_header(Header::from_bytes("Content-Type", mime).expect("MIME valide"));
            for header in epub_security_headers() {
                response.add_header(header);
            }
            request.respond(response)
        }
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

pub(super) fn binary_response(request: Request) {
    if request.url().starts_with(EPUB_FILE) {
        return epub_file_response(request);
    }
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
        (Method::Get, "/api/reader/epub") => epub_info(&url),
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

fn epub_info(url: &str) -> super::ApiResult {
    let (_, relative, book) = book_from_query(url)?;
    let spine: Vec<_> = pages::epub_spine(&book)?
        .into_iter()
        .map(|href| json!({"href": href}))
        .collect();
    let title = relative
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned());
    Ok(json!({"title": title, "spine": spine}))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epub_url_parsing_and_csp() {
        let (source, book, inner) =
            split_epub_url("/api/reader/epub/file/s1/dir%2Fmy%20book.epub/OEBPS/a%20b.xhtml")
                .unwrap();
        assert_eq!(
            (source.as_str(), book, inner.as_str()),
            ("s1", PathBuf::from("dir/my book.epub"), "OEBPS/a b.xhtml")
        );
        assert!(split_epub_url("/api/reader/epub/file/s1/book.epub").is_err());
        let csp = epub_security_headers()
            .iter()
            .find(|h| h.field.equiv("Content-Security-Policy"))
            .map(|h| h.value.to_string())
            .unwrap();
        assert!(
            csp.contains("script-src 'none'")
                && !csp.contains("script-src 'unsafe")
                && csp.contains("frame-ancestors 'self'")
        );
    }
}
