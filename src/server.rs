use crate::api;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use tiny_http::{Header, Method, Response, Server};

const ADDRESS: &str = "127.0.0.1:8766";

pub fn run() -> Result<(), Box<dyn Error + Send + Sync>> {
    let server = Server::http(ADDRESS)?;
    let ui_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui");

    println!("Libris est disponible sur http://{ADDRESS}");
    println!("Arrête le serveur avec Ctrl+C.");

    for request in server.incoming_requests() {
        if request.url().starts_with("/api/") {
            api::handle(request);
            continue;
        }
        if request.method() != &Method::Get {
            let _ = request
                .respond(Response::from_string("Méthode non autorisée").with_status_code(405));
            continue;
        }

        let response = match resolve_file(&ui_root, request.url()) {
            Some(path) => match fs::read(&path) {
                Ok(contents) => {
                    let mime = content_type(&path);
                    let header =
                        Header::from_bytes("Content-Type", mime).expect("header MIME valide");
                    Response::from_data(contents).with_header(header)
                }
                Err(_) => Response::from_string("Fichier introuvable").with_status_code(404),
            },
            None => Response::from_string("Fichier introuvable").with_status_code(404),
        };

        let _ = request.respond(response);
    }

    Ok(())
}

fn resolve_file(root: &Path, request_url: &str) -> Option<PathBuf> {
    let path = request_url.split('?').next()?.trim_start_matches('/');
    if path.contains('\\')
        || path.contains(':')
        || path.split('/').any(|part| part == ".." || part == ".")
    {
        return None;
    }

    let root = root.canonicalize().ok()?;
    let relative_path = if path.is_empty() { "index.html" } else { path };
    let file = root.join(relative_path).canonicalize().ok()?;

    (file.starts_with(&root) && file.is_file()).then_some(file)
}

fn content_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
    {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        _ => "application/octet-stream",
    }
}
