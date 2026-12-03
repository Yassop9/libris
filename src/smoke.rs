//! `libris --smoke-test`: starts the server on a free port with the demo profile (made-up
//! library and reader, temporary folder) and checks the main routes over real HTTP. Exit code 0
//! only if every check passes. It never reads the real configuration, library or reader and
//! never uses the network.
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

/// (status, body) of one request to the local server.
fn request(
    port: u16,
    method: &str,
    path: &str,
    host: &str,
    body: Option<&str>,
) -> Result<(u16, String), String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .map_err(|e| e.to_string())?;
    let body = body.unwrap_or("");
    let head = format!("{method} {path} HTTP/1.0\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n", body.len());
    stream
        .write_all(head.as_bytes())
        .and_then(|_| stream.write_all(body.as_bytes()))
        .map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&raw).into_owned();
    let status = text
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or("réponse illisible")?;
    Ok((
        status,
        text.split_once("\r\n\r\n")
            .map(|(_, b)| b.to_owned())
            .unwrap_or_default(),
    ))
}

fn free_port() -> Result<u16, String> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    listener
        .local_addr()
        .map(|a| a.port())
        .map_err(|e| e.to_string())
}

/// Runs every check against `port`; returns the number of failures.
pub fn check_server(port: u16) -> usize {
    let host = format!("127.0.0.1:{port}");
    let get = |path: &str| request(port, "GET", path, &host, None);
    let json = |path: &str| {
        get(path).and_then(|(s, b)| {
            if s == 200 {
                serde_json::from_str::<serde_json::Value>(&b).map_err(|e| e.to_string())
            } else {
                Err(format!("statut {s}"))
            }
        })
    };
    let mut failures = 0;
    let mut check = |name: &str, result: Result<(), String>| match result {
        Ok(()) => println!("  OK     {name}"),
        Err(why) => {
            failures += 1;
            println!("  ÉCHEC  {name} — {why}");
        }
    };
    let expect = |ok: bool, why: &str| if ok { Ok(()) } else { Err(why.to_owned()) };
    check(
        "l’application répond et se déclare en démonstration",
        json("/api/app").and_then(|v| {
            expect(
                v["app"] == "libris" && v["demo"] == true,
                "signature inattendue",
            )
        }),
    );
    check(
        "l’interface est servie",
        get("/")
            .and_then(|(s, b)| expect(s == 200 && b.contains("Libris"), "page d’accueil absente")),
    );
    check(
        "le catalogue de la bibliothèque fictive se charge",
        json("/api/library/catalog").and_then(|v| {
            expect(
                v["items"].as_array().is_some_and(|i| i.len() >= 8),
                "catalogue vide",
            )
        }),
    );
    check(
        "la liseuse fictive est détectée",
        json("/api/device").and_then(|v| expect(v["connected"] == true, "liseuse non détectée")),
    );
    check(
        "les étagères répondent",
        json("/api/shelves").and_then(|v| expect(v["shelves"].is_array(), "réponse inattendue")),
    );
    check(
        "le centre d’aide liste la documentation",
        json("/api/docs").and_then(|v| {
            expect(
                v["docs"].as_array().is_some_and(|d| !d.is_empty()),
                "aucune page d’aide",
            )
        }),
    );
    check(
        "un hôte étranger est refusé",
        request(port, "GET", "/api/app", "evil.example", None)
            .and_then(|(s, _)| expect(s == 403, "hôte accepté")),
    );
    check(
        "un autre port dans l’hôte est refusé",
        request(port, "GET", "/api/app", "127.0.0.1:1", None)
            .and_then(|(s, _)| expect(s == 403, "hôte accepté")),
    );
    check(
        "une page d’aide s’affiche sans HTML brut",
        json("/api/docs/page?name=GUIDE.md").and_then(|v| {
            expect(
                v["html"]
                    .as_str()
                    .is_some_and(|h| h.contains("<h1>") && !h.contains("<script")),
                "rendu inattendu",
            )
        }),
    );
    check(
        "un chemin d’aide hors dossier est refusé",
        get("/api/docs/page?name=..%2FCargo.toml")
            .and_then(|(s, _)| expect(s == 400, "chemin accepté")),
    );
    check("le rangement est prévisualisé sans rien déplacer", {
        let items = json("/api/library/catalog").map(|v| v["items"][0]["copies"][0].clone());
        items.and_then(|c| {
            let body = serde_json::json!({"items":[{"source_id":c["source_id"],"relative_path":c["relative_path"]}],"dest_source_id":c["source_id"],"shelf":"","confirm":false}).to_string();
            request(port, "POST", "/api/shelves/tidy", &host, Some(&body)).and_then(|(s, b)| expect(s == 200 && b.contains("\"preview\":true"), &format!("statut {s}")))
        })
    });
    failures
}

pub fn run() -> i32 {
    std::env::set_var("LIBRIS_DEMO", "1");
    std::env::set_var("LIBRIS_NO_BROWSER", "1");
    let port = match free_port() {
        Ok(port) => port,
        Err(error) => return fail(&error),
    };
    std::env::set_var("LIBRIS_PORT", port.to_string());
    let profile = match crate::demo::setup() {
        Ok(profile) => profile,
        Err(error) => return fail(&error),
    };
    println!(
        "Test de fumée de Libris {} (démonstration, port {port}).",
        env!("CARGO_PKG_VERSION")
    );
    std::thread::spawn(|| {
        if let Err(error) = crate::server::run() {
            crate::server::report(&format!("Serveur : {error}"));
        }
    });
    let start = Instant::now();
    while request(port, "GET", "/api/app", &format!("127.0.0.1:{port}"), None).is_err() {
        if start.elapsed() > Duration::from_secs(20) {
            crate::demo::remove_profile(&profile);
            return fail("le serveur ne répond pas.");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let failures = check_server(port);
    crate::demo::remove_profile(&profile);
    if failures == 0 {
        println!("Tout est en ordre.");
        0
    } else {
        println!("{failures} vérification(s) en échec.");
        1
    }
}

fn fail(message: &str) -> i32 {
    crate::server::report(&format!("Test de fumée impossible : {message}"));
    1
}
