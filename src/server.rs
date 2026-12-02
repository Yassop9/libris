use crate::api;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use tiny_http::{Header, Method, Response, Server};

const ADDRESS: &str = "127.0.0.1:8766";

pub fn run() -> Result<(), Box<dyn Error + Send + Sync>> {
    let server = Server::http(ADDRESS)?;
    // Daily safety copy of Libris data; a failure must never stop the server.
    let backup = crate::config::config_path()
        .map_err(|e| e.to_string())
        .and_then(|config| {
            let dir = config
                .parent()
                .ok_or("Dossier de configuration introuvable.")?;
            crate::backup::create_automatic_if_due(dir)
        });
    if let Err(error) = backup {
        eprintln!("Sauvegarde automatique impossible : {error}");
    }
    let ui_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui");

    // Cover extraction reads whole archives from slow disks: a small pool keeps it from
    // starving catalog and device requests when a page asks for dozens of covers at once.
    let (cover_sender, cover_receiver) = std::sync::mpsc::channel::<tiny_http::Request>();
    let cover_receiver = std::sync::Arc::new(std::sync::Mutex::new(cover_receiver));
    for _ in 0..3 {
        let receiver = std::sync::Arc::clone(&cover_receiver);
        std::thread::spawn(move || loop {
            let next = receiver
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .recv();
            match next {
                Ok(request) => api::handle(request),
                Err(_) => break,
            }
        });
    }

    println!("Libris est disponible sur http://{ADDRESS}");
    println!("Arrête le serveur avec Ctrl+C.");

    for request in server.incoming_requests() {
        if request.url().starts_with("/api/library/cover") {
            let _ = cover_sender.send(request);
            continue;
        }
        if request.url().starts_with("/api/") {
            // A library scan can take minutes; it must not block device status or covers.
            std::thread::spawn(move || api::handle(request));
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
                    // Local UI files change during development; always revalidate them.
                    let no_cache = Header::from_bytes("Cache-Control", "no-cache")
                        .expect("header Cache-Control valide");
                    Response::from_data(contents)
                        .with_header(header)
                        .with_header(no_cache)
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
