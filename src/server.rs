use crate::api;
use crate::platform::Canonical;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use tiny_http::{Header, Method, Response, Server};

const ADDRESS: &str = "127.0.0.1:8766";

/// Prints a message; in a release Windows build (no console) it goes to `libris.log` in the data folder.
pub fn report(message: &str) {
    #[cfg(all(windows, not(debug_assertions)))]
    if let Ok(config) = crate::config::config_path() {
        use std::io::Write;
        if let Some(dir) = config.parent() {
            let _ = fs::create_dir_all(dir);
            if let Ok(mut log) = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join("libris.log"))
            {
                let _ = writeln!(log, "{message}");
            }
        }
        return;
    }
    eprintln!("{message}");
}

/// True when something answers on the port with Libris' own `/api/app` signature.
fn libris_already_running() -> bool {
    use std::io::{Read, Write};
    let Ok(mut stream) = std::net::TcpStream::connect_timeout(
        &ADDRESS.parse().expect("adresse valide"),
        std::time::Duration::from_secs(2),
    ) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
    let request = "GET /api/app HTTP/1.0\r\nHost: 127.0.0.1:8766\r\n\r\n";
    let mut body = String::new();
    stream.write_all(request.as_bytes()).is_ok()
        && stream.read_to_string(&mut body).is_ok()
        && body.contains("\"app\":\"libris\"")
}

/// Opens the default browser on Libris (best effort).
fn open_browser() {
    let url = format!("http://{ADDRESS}");
    let mut command = if cfg!(target_os = "macos") {
        std::process::Command::new("open")
    } else if cfg!(windows) {
        std::process::Command::new("explorer")
    } else {
        std::process::Command::new("xdg-open")
    };
    let _ = command.arg(url).spawn();
}

pub fn run() -> Result<(), Box<dyn Error + Send + Sync>> {
    let open = !std::env::args().any(|a| a == "--no-browser")
        && std::env::var("LIBRIS_NO_BROWSER").as_deref() != Ok("1");
    let server = match Server::http(ADDRESS) {
        Ok(server) => server,
        Err(error) => {
            if libris_already_running() {
                if open {
                    open_browser();
                }
                std::process::exit(0);
            }
            report(&format!(
                "Le port 8766 est déjà utilisé par un autre programme ({error}). Ferme-le puis relance Libris."
            ));
            std::process::exit(1);
        }
    };
    let ui_root = crate::resources::ui_dir()?;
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
        report(&format!("Sauvegarde automatique impossible : {error}"));
    }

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
    if open {
        open_browser();
    }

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

    let root = root.canonical().ok()?;
    let relative_path = if path.is_empty() { "index.html" } else { path };
    let file = root.join(relative_path).canonical().ok()?;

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
