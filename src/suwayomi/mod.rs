//! Suwayomi integration: local server status/start, GraphQL listing, import of downloaded chapters.
//! Not wired into the app yet, hence the dead_code allowance.
#![allow(dead_code, unused_imports)]

mod gql;
mod import;
#[cfg(test)]
mod import_tests;
mod naming;
mod scan;

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub use gql::{ApiChapter, Manga, ServerStatus};
pub use import::{
    import_chapters, new_chapters, ChapterKey, ImportEntry, ImportReport, ImportStatus,
};
pub use naming::{chapter_file_name, normalize_number, sanitize};
pub use scan::{scan_downloads, DiskChapter};

pub const DEFAULT_BASE_URL: &str = "http://127.0.0.1:4567";
const CURL: &str = "/usr/bin/curl";

/// Accepts only `http://127.0.0.1|localhost|[::1][:port]` and returns it without trailing slash.
pub fn validate_base_url(url: &str) -> Result<String, String> {
    let refuse = || {
        "Adresse Suwayomi refusée : seule une adresse locale (127.0.0.1, localhost ou [::1]) est autorisée.".to_string()
    };
    let rest = url.trim().strip_prefix("http://").ok_or_else(refuse)?;
    let host_port = rest.strip_suffix('/').unwrap_or(rest);
    let (host, port) = match host_port.strip_prefix("[::1]") {
        Some(p) => ("[::1]", p),
        None => host_port.split_at(host_port.find(':').unwrap_or(host_port.len())),
    };
    let port_ok = port.is_empty()
        || port
            .strip_prefix(':')
            .is_some_and(|p| (1..=5).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()));
    if !["127.0.0.1", "localhost", "[::1]"].contains(&host) || !port_ok {
        return Err(refuse());
    }
    Ok(format!("http://{host}{port}"))
}

/// POST a GraphQL query through curl; the body goes through stdin, never the command line.
fn graphql(base_url: &str, query: &str) -> Result<String, String> {
    let base = validate_base_url(base_url)?;
    let body = serde_json::json!({ "query": query, "variables": {} }).to_string();
    let mut child = Command::new(CURL)
        .args([
            "-sS",
            "--max-time",
            "8",
            "--noproxy",
            "*",
            "-H",
            "Content-Type: application/json",
        ])
        .args(["--data-binary", "@-"])
        .arg(format!("{base}/api/graphql"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "curl est introuvable sur ce Mac.".to_string())?;
    child
        .stdin
        .take()
        .ok_or("curl indisponible.")?
        .write_all(body.as_bytes())
        .map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err("Suwayomi ne répond pas. Est-il démarré ?".into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn status(base_url: &str) -> Result<ServerStatus, String> {
    gql::parse_status(&graphql(base_url, gql::STATUS_QUERY)?)
}

pub fn mangas(base_url: &str) -> Result<Vec<Manga>, String> {
    gql::parse_mangas(&graphql(base_url, gql::MANGAS_QUERY)?)
}

/// Chapters Suwayomi reports as downloaded (metadata only; files come from `scan_downloads`).
pub fn downloaded_chapters(base_url: &str) -> Result<Vec<ApiChapter>, String> {
    gql::parse_downloaded(&graphql(base_url, gql::DOWNLOADED_QUERY)?)
}

/// Newest `~/Applications/Suwayomi-Server*` folder, like the old manager.
pub fn default_app_dir() -> Option<PathBuf> {
    let apps = PathBuf::from(std::env::var_os("HOME")?).join("Applications");
    let mut found: Vec<PathBuf> = std::fs::read_dir(apps)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("Suwayomi-Server"))
        })
        .collect();
    found.sort();
    found.pop()
}

/// Launches the already-installed bundled JRE + jar (nothing is downloaded). Returns a French message.
pub fn start(app_dir: &Path, data_dir: &Path, base_url: &str) -> Result<String, String> {
    if status(base_url).is_ok() {
        return Ok("Suwayomi est déjà démarré.".into());
    }
    let java = app_dir.join("jre/bin/java");
    let jar = app_dir.join("bin/Suwayomi-Server.jar");
    if !java.is_file() || !jar.is_file() {
        return Err(format!(
            "Suwayomi est introuvable dans {}.",
            app_dir.display()
        ));
    }
    let logs = data_dir.join("logs");
    std::fs::create_dir_all(&logs)
        .map_err(|e| format!("Dossier de journaux inaccessible : {e}"))?;
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(logs.join("libris-lancement.log"))
        .map_err(|e| format!("Journal inaccessible : {e}"))?;
    let err_log = log.try_clone().map_err(|e| e.to_string())?;
    let mut cmd = Command::new(java);
    cmd.arg(format!(
        "-Dsuwayomi.tachidesk.config.server.rootDir={}",
        data_dir.display()
    ))
    .arg("-Dsuwayomi.tachidesk.config.server.initialOpenInBrowserEnabled=false")
    .arg("-jar")
    .arg(jar)
    .stdin(Stdio::null())
    .stdout(log)
    .stderr(err_log);
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0); // survive our exit
    cmd.spawn()
        .map_err(|e| format!("Lancement de Suwayomi impossible : {e}"))?;
    Ok("Démarrage de Suwayomi en cours (environ 15 secondes)…".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_url_accepts_loopback_only() {
        for ok in [
            "http://127.0.0.1:4567",
            "http://localhost:4567/",
            "http://[::1]:4567",
            "http://localhost",
        ] {
            assert!(validate_base_url(ok).is_ok(), "{ok}");
        }
        assert_eq!(
            validate_base_url("http://localhost:4567/").unwrap(),
            "http://localhost:4567"
        );
        for bad in [
            "https://127.0.0.1:4567",
            "http://192.168.1.5:4567",
            "http://example.com",
            "http://localhost.evil.com:4567",
            "http://127.0.0.1@evil.com",
            "http://127.0.0.1:45x7",
            "http://127.0.0.1:4567/api",
            "http://127.0.0.1:",
            "file:///etc/passwd",
        ] {
            assert!(validate_base_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn network_calls_refuse_remote_hosts_before_spawning_curl() {
        assert!(status("http://10.0.0.2:4567").is_err());
    }
}
