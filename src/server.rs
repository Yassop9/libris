use crate::api;
use crate::platform::Canonical;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use tiny_http::{Header, Method, Response, Server};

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
    let address = crate::app::address();
    let Ok(mut stream) = std::net::TcpStream::connect_timeout(
        &address.parse().expect("adresse valide"),
        std::time::Duration::from_secs(2),
    ) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
    let request = format!("GET /api/app HTTP/1.0\r\nHost: {address}\r\n\r\n");
    let mut body = String::new();
    stream.write_all(request.as_bytes()).is_ok()
        && stream.read_to_string(&mut body).is_ok()
        && body.contains("\"app\":\"libris\"")
}

/// Opens the default browser on Libris (best effort).
pub fn open_browser() {
    let url = format!("http://{}", crate::app::address());
    let mut command = if cfg!(target_os = "macos") {
        std::process::Command::new("open")
    } else if cfg!(windows) {
        std::process::Command::new("explorer")
    } else {
        std::process::Command::new("xdg-open")
    };
    // Reaped on a thread so each reopen leaves no zombie behind.
    if let Ok(mut child) = command.arg(url).spawn() {
        std::thread::spawn(move || child.wait());
    }
}

/// Binds the port. A copy started by "Redémarrer" waits for its predecessor to release it.
fn bind(address: &str) -> Result<Server, Box<dyn Error + Send + Sync>> {
    let patient = std::env::var("LIBRIS_RESTARTED").as_deref() == Ok("1");
    let attempts = if patient { 75 } else { 1 };
    let mut last = None;
    for attempt in 0..attempts {
        match Server::http(address) {
            Ok(server) => return Ok(server),
            Err(error) => last = Some(error),
        }
        if attempt + 1 < attempts {
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }
    Err(last.expect("au moins une tentative"))
}

/// Stops Libris once the page has been closed (see `app::should_stop`), when the setting or
/// `--auto-quit` asks for it.
fn watch_interface() {
    std::thread::spawn(|| loop {
        std::thread::sleep(std::time::Duration::from_secs(1));
        let enabled = crate::config::config_path()
            .ok()
            .and_then(|c| c.parent().map(crate::app::auto_quit_enabled))
            .unwrap_or_else(crate::app::auto_quit_forced);
        if crate::app::should_stop(
            enabled,
            crate::app::last_beat(),
            crate::store::now_secs(),
            crate::app::busy(),
            crate::app::grace_secs(),
        ) {
            crate::app::quit();
        }
    });
}

/// Imports newly downloaded Suwayomi chapters once a minute when the option is on.
fn watch_suwayomi() {
    std::thread::spawn(|| loop {
        std::thread::sleep(std::time::Duration::from_secs(60));
        if let Err(error) = api::suwayomi_auto_import() {
            eprintln!("Import automatique Suwayomi : {error}");
        }
    });
}

/// True for the executable of a macOS app bundle (`….app/Contents/MacOS/…`).
#[cfg(any(target_os = "macos", test))]
pub fn in_app_bundle(exe: &Path) -> bool {
    exe.parent()
        .filter(|dir| dir.ends_with("Contents/MacOS"))
        .and_then(|dir| dir.parent()?.parent())
        .and_then(|bundle| bundle.extension())
        .is_some_and(|ext| ext == "app")
}

pub fn run() -> Result<(), Box<dyn Error + Send + Sync>> {
    let open = !crate::app::no_browser();
    let port = crate::app::configured_port()?;
    let address = crate::app::address();
    debug_assert_eq!(port, crate::app::port());
    let server = match bind(&address) {
        Ok(server) => server,
        Err(error) => {
            if libris_already_running() {
                if open {
                    open_browser();
                }
                std::process::exit(0);
            }
            report(&format!(
                "Le port {port} est déjà utilisé par un autre programme ({error}). Ferme-le puis relance Libris."
            ));
            std::process::exit(1);
        }
    };
    watch_interface();
    watch_suwayomi();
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

    println!("Libris est disponible sur http://{address}");
    println!("Arrête le serveur avec Ctrl+C.");
    if crate::app::demo() {
        println!(
            "MODE DÉMONSTRATION : bibliothèque et liseuse fictives, dans un dossier temporaire."
        );
    }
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

#[cfg(test)]
mod tests {
    use super::in_app_bundle;
    use std::path::Path;

    #[test]
    fn only_a_bundle_executable_detaches() {
        assert!(in_app_bundle(Path::new(
            "/Applications/Libris.app/Contents/MacOS/libris"
        )));
        assert!(!in_app_bundle(Path::new(
            "/Users/me/Libris/target/release/libris"
        )));
        assert!(!in_app_bundle(Path::new("/opt/Contents/MacOS/libris")));
    }
}
