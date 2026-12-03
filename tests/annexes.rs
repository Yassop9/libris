//! End-to-end checks of the app-level behaviour, on the real binary and the demo profile:
//! custom port, closing with the page, restart and tidying a series into a shelf folder.
//! Every server runs in its own temporary demo profile on its own free port; the real
//! configuration, library and reader are never involved.
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Server {
    child: Child,
    port: u16,
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn http(
    port: u16,
    method: &str,
    path: &str,
    host: &str,
    body: Option<&Value>,
) -> Result<(u16, Value), String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .unwrap();
    let body = body.map(Value::to_string).unwrap_or_default();
    let head = format!("{method} {path} HTTP/1.0\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n", body.len());
    stream
        .write_all(head.as_bytes())
        .and_then(|_| stream.write_all(body.as_bytes()))
        .map_err(|e| e.to_string())?;
    let mut raw = String::new();
    stream.read_to_string(&mut raw).map_err(|e| e.to_string())?;
    let status = raw
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or("réponse illisible")?;
    let payload = raw.split_once("\r\n\r\n").map_or("", |(_, b)| b);
    Ok((status, serde_json::from_str(payload).unwrap_or(Value::Null)))
}

impl Server {
    fn start(extra_env: &[(&str, &str)]) -> Server {
        let port = free_port();
        let mut command = Command::new(env!("CARGO_BIN_EXE_libris"));
        command
            .env("LIBRIS_DEMO", "1")
            .env("LIBRIS_NO_BROWSER", "1")
            .env("LIBRIS_PORT", port.to_string())
            .env_remove("LIBRIS_DEMO_DIR")
            .env_remove("LIBRIS_AUTO_QUIT")
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for (k, v) in extra_env {
            command.env(k, v);
        }
        let server = Server {
            child: command.spawn().unwrap(),
            port,
        };
        server.wait_ready();
        server
    }

    fn wait_ready(&self) {
        let start = Instant::now();
        while self.get("/api/app").is_err() {
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "le serveur ne démarre pas"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn get(&self, path: &str) -> Result<Value, String> {
        self.call("GET", path, None)
    }

    fn post(&self, path: &str, body: Value) -> Result<Value, String> {
        self.call("POST", path, Some(&body))
    }

    fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        match http(
            self.port,
            method,
            path,
            &format!("127.0.0.1:{}", self.port),
            body,
        )? {
            (200, value) => Ok(value),
            (status, value) => Err(format!(
                "{status} {}",
                value["error"].as_str().unwrap_or("")
            )),
        }
    }

    fn exited(&mut self) -> bool {
        self.child.try_wait().unwrap().is_some()
    }

    fn wait_exit(&mut self, seconds: u64) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(seconds) {
            if self.exited() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.post("/api/app/quit", json!({})); // also removes the demo profile
        std::thread::sleep(Duration::from_millis(400));
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn custom_port_keeps_host_and_origin_checks_strict() {
    let server = Server::start(&[]);
    let port = server.port;
    let app = server.get("/api/app").unwrap();
    assert_eq!(app["port"], port);
    assert_eq!(app["demo"], true);
    for host in [
        "127.0.0.1:8766",
        "localhost:8766",
        "evil.example",
        &format!("127.0.0.1:{}", port + 1),
        &format!("evil.example:{port}"),
    ] {
        assert_eq!(
            http(port, "GET", "/api/app", host, None).unwrap().0,
            403,
            "{host}"
        );
    }
    assert_eq!(
        http(port, "GET", "/api/app", &format!("localhost:{port}"), None)
            .unwrap()
            .0,
        200
    );
}

#[test]
fn invalid_port_stops_with_a_clear_error() {
    for bad in ["80", "abc", "70000"] {
        let output = Command::new(env!("CARGO_BIN_EXE_libris"))
            .env("LIBRIS_PORT", bad)
            .env("LIBRIS_NO_BROWSER", "1")
            .env("LIBRIS_DEMO", "1")
            .output()
            .unwrap();
        assert!(!output.status.success(), "{bad}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("Port invalide"),
            "{bad}"
        );
    }
}

#[test]
fn closing_the_page_stops_libris_only_when_asked_and_after_a_first_heartbeat() {
    // Off by default: heartbeats then silence never stop it.
    let mut off = Server::start(&[("LIBRIS_AUTO_QUIT_GRACE", "2")]);
    off.post("/api/app/heartbeat", json!({})).unwrap();
    assert!(
        !off.wait_exit(5),
        "arrêt automatique actif sans avoir été demandé"
    );

    // Enabled from the settings (stored in the profile): same server, no restart needed.
    off.post("/api/app/prefs", json!({"auto_quit": true}))
        .unwrap();
    assert!(
        off.wait_exit(8),
        "ne s’arrête pas après la fermeture de la page"
    );

    // Environment variable: never stops before the first heartbeat, stops after the silence.
    let mut forced = Server::start(&[("LIBRIS_AUTO_QUIT", "1"), ("LIBRIS_AUTO_QUIT_GRACE", "2")]);
    assert!(!forced.wait_exit(4), "arrêt avant tout battement de cœur");
    assert_eq!(forced.get("/api/app").unwrap()["auto_quit_forced"], true);
    forced.post("/api/app/heartbeat", json!({})).unwrap();
    assert!(forced.wait_exit(8));
}

#[test]
fn a_beating_page_keeps_libris_alive() {
    let mut server = Server::start(&[("LIBRIS_AUTO_QUIT", "1"), ("LIBRIS_AUTO_QUIT_GRACE", "3")]);
    for _ in 0..8 {
        server.post("/api/app/heartbeat", json!({})).unwrap();
        std::thread::sleep(Duration::from_secs(1));
    }
    assert!(!server.exited());
}

#[test]
fn restart_brings_libris_back_on_the_same_port_and_profile() {
    let mut server = Server::start(&[]);
    server
        .post("/api/app/prefs", json!({"welcome_seen": false}))
        .unwrap();
    let before = server.get("/api/library/catalog").unwrap()["items"]
        .as_array()
        .unwrap()
        .len();
    server.post("/api/app/restart", json!({})).unwrap();
    assert!(server.wait_exit(10), "l’ancienne copie ne s’arrête pas");
    let start = Instant::now();
    loop {
        if let Ok(app) = server.get("/api/app") {
            assert_eq!(app["demo"], true);
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "la nouvelle copie ne répond pas"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    let after = server.get("/api/library/catalog").unwrap()["items"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(
        before, after,
        "même profil de démonstration après redémarrage"
    );
}

#[test]
fn welcome_is_shown_once() {
    let server = Server::start(&[]);
    // The demo skips it; a real profile starts with it pending and the choice is remembered.
    assert_eq!(server.get("/api/app").unwrap()["welcome_seen"], true);
    server
        .post("/api/app/prefs", json!({"welcome_seen": false}))
        .unwrap();
    assert_eq!(server.get("/api/app").unwrap()["welcome_seen"], false);
    server
        .post("/api/app/prefs", json!({"welcome_seen": true}))
        .unwrap();
    assert_eq!(server.get("/api/app").unwrap()["welcome_seen"], true);
}

fn series_copies(server: &Server, title: &str) -> (String, Vec<Value>) {
    let catalog = server.get("/api/library/catalog").unwrap();
    let item = catalog["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["title"] == title || i["series"] == title)
        .unwrap_or_else(|| panic!("{title} absent"))
        .clone();
    (
        item["id"].as_str().unwrap().to_owned(),
        item["copies"].as_array().unwrap().clone(),
    )
}

fn refs(copies: &[Value]) -> Vec<Value> {
    copies
        .iter()
        .filter(|c| c["source_kind"] != "vivlio")
        .map(|c| json!({"source_id": c["source_id"], "relative_path": c["relative_path"]}))
        .collect()
}

#[test]
fn tidying_a_series_moves_its_files_into_a_shelf_folder_safely() {
    let server = Server::start(&[]);
    let (work, copies) = series_copies(&server, "Les Gardiens du Phare");
    let local = copies
        .iter()
        .find(|c| c["source_kind"] != "vivlio")
        .unwrap()
        .clone();
    let source = local["source_id"].as_str().unwrap().to_owned();
    let roots = server.get("/api/library/roots").unwrap();
    let root = std::path::PathBuf::from(roots["roots"][0]["path"].as_str().unwrap());
    let items = refs(&copies);
    assert!(items.len() >= 6);
    let vivlio_before = copies
        .iter()
        .filter(|c| c["source_kind"] == "vivlio")
        .count();
    assert!(
        vivlio_before >= 3,
        "la démo doit avoir des exemplaires sur la liseuse"
    );

    // A virtual shelf holding the work must survive the move.
    let shelf = server
        .post("/api/shelves", json!({"name": "Favoris"}))
        .unwrap()["shelf"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    server
        .post(
            "/api/shelves/items",
            json!({"shelf_id": shelf, "work_id": work, "add": true}),
        )
        .unwrap();

    // The destination shelf must exist: nothing is created by a typo.
    let request = |confirm: bool, shelf: &str| json!({"items": items, "dest_source_id": source, "shelf": shelf, "confirm": confirm});
    assert!(server
        .post("/api/shelves/tidy", request(false, "Archives"))
        .unwrap_err()
        .contains("n’existe pas"));
    assert!(server
        .post(
            "/api/shelves/folder",
            json!({"dest_source_id": source, "name": "../x"})
        )
        .is_err());
    assert!(server
        .post(
            "/api/shelves/folder",
            json!({"dest_source_id": source, "name": "a/b"})
        )
        .is_err());
    assert!(server
        .post(
            "/api/shelves/folder",
            json!({"dest_source_id": source, "name": "Mangas"})
        )
        .unwrap_err()
        .contains("existe déjà"));
    server
        .post(
            "/api/shelves/folder",
            json!({"dest_source_id": source, "name": "Archives"}),
        )
        .unwrap();
    assert!(root.join("Archives").is_dir());

    // A file already named like a moved one is never overwritten.
    let first = items[0]["relative_path"].as_str().unwrap();
    let file_name = first.rsplit(['/', '\\']).next().unwrap(); // native separators on Windows
    std::fs::create_dir_all(root.join("Archives/Les Gardiens du Phare")).unwrap();
    std::fs::write(
        root.join("Archives/Les Gardiens du Phare").join(file_name),
        b"existant",
    )
    .unwrap();

    // Preview: nothing moves.
    let preview = server
        .post("/api/shelves/tidy", request(false, "Archives"))
        .unwrap();
    assert_eq!(preview["preview"], true);
    let status = |v: &Value, s: &str| {
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["status"] == s)
            .count()
    };
    assert_eq!(status(&preview, "blocked"), 1);
    assert_eq!(status(&preview, "move"), items.len() - 1);
    assert!(root.join(first).is_file(), "l’aperçu ne déplace rien");

    // Confirm.
    let done = server
        .post("/api/shelves/tidy", request(true, "Archives"))
        .unwrap();
    assert_eq!(done["moved"], items.len() - 1);
    assert_eq!(status(&done, "failed"), 0);
    assert!(
        root.join(first).is_file(),
        "le fichier en conflit reste en place"
    );
    assert_eq!(
        std::fs::read(root.join("Archives/Les Gardiens du Phare").join(file_name)).unwrap(),
        b"existant"
    );
    let moved = items[1]["relative_path"].as_str().unwrap();
    assert!(!root.join(moved).exists());
    assert!(root
        .join("Archives/Les Gardiens du Phare")
        .join(moved.rsplit(['/', '\\']).next().unwrap())
        .is_file());

    // The reader copies did not move, and the virtual shelf still holds the series.
    let (new_work, after) = series_copies(&server, "Les Gardiens du Phare");
    assert_eq!(
        after
            .iter()
            .filter(|c| c["source_kind"] == "vivlio")
            .count(),
        vivlio_before
    );
    let shelves = server.get("/api/shelves").unwrap();
    let held = shelves["shelves"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == shelf.as_str())
        .unwrap()["work_ids"]
        .as_array()
        .unwrap()
        .clone();
    assert!(
        held.iter().any(|w| w == new_work.as_str()),
        "l’étagère virtuelle suit la série (id {work} -> {new_work})"
    );

    // Reader files are reported, never moved.
    let reader: Vec<Value> = copies
        .iter()
        .filter(|c| c["source_kind"] == "vivlio")
        .map(|c| json!({"source_id": c["source_id"], "relative_path": c["relative_path"]}))
        .collect();
    let refused = server.post("/api/shelves/tidy", json!({"items": reader, "dest_source_id": source, "shelf": "Archives", "confirm": true})).unwrap();
    assert_eq!(refused["moved"], 0);
    assert_eq!(status(&refused, "reader"), reader.len());
}
