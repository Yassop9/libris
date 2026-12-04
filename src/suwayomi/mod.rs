//! Suwayomi integration: server start/stop and access, extension repositories, GraphQL status, import of downloaded chapters.

pub mod access;
pub mod auto;
mod gql;
mod import;
#[cfg(test)]
mod import_tests;
mod naming;
mod process;
mod repos;
mod scan;

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub use gql::ServerStatus;
#[cfg(test)]
use import::import_chapters;
pub use import::{import_chapters_into, new_chapters, ChapterKey, ImportReport, ImportStatus};
pub use scan::{scan_downloads, DiskChapter};

pub const DEFAULT_BASE_URL: &str = "http://127.0.0.1:4567";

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

/// Address of a server Libris itself configured: a private-network or Tailscale IPv4 with a port.
/// Never used for anything typed by the user: only for the address stored by `access::save`.
pub fn validate_bound_url(url: &str, access: access::Access) -> Result<String, String> {
    let refuse = || "Adresse Suwayomi refusée.".to_string();
    let rest = url.strip_prefix("http://").ok_or_else(refuse)?;
    let (ip, port) = rest.split_once(':').ok_or_else(refuse)?;
    let ip: std::net::Ipv4Addr = ip.parse().map_err(|_| refuse())?;
    let port_ok = (1..=5).contains(&port.len()) && port.bytes().all(|b| b.is_ascii_digit());
    if !port_ok || access == access::Access::Local || !access::allowed_for(access, ip) {
        return Err(refuse());
    }
    Ok(format!("http://{ip}:{port}"))
}

/// A value inside a curl config file's double quotes.
fn curl_quote(value: &str) -> String {
    let escaped = value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r");
    format!("\"{escaped}\"")
}

/// Talks to one Suwayomi server. The request (body and Basic Auth header) goes to curl through its config on
/// stdin, so neither the password nor the query ever shows up in the process list.
pub struct Client {
    base: String,
    credentials: Option<access::Credentials>,
}

impl Client {
    /// Loopback server (the default) or the private/Tailscale address chosen in the access settings.
    /// `config_url` is the configured loopback address; credentials come from Suwayomi's `server.conf`.
    pub fn new(config_url: &str, libris_dir: &Path) -> Result<Self, String> {
        let settings = access::load(libris_dir);
        let base = match (settings.access, settings.bind_ip) {
            (access::Access::Local, _) | (_, None) => validate_base_url(config_url)?,
            (mode, Some(ip)) => validate_bound_url(&format!("http://{ip}:{}", access::PORT), mode)?,
        };
        let credentials = access::server_data_dir().and_then(|d| access::credentials(&d));
        Ok(Self { base, credentials })
    }

    /// Same credentials, loopback address: a server started with the default (local) access answers here
    /// even after the access setting was changed but before the restart.
    pub fn loopback(&self, config_url: &str) -> Result<Self, String> {
        Ok(Self {
            base: validate_base_url(config_url)?,
            credentials: self.credentials.clone(),
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base
    }

    /// The curl config that carries one request.
    fn curl_config(&self, query: &str, variables: &serde_json::Value) -> String {
        let body = serde_json::json!({ "query": query, "variables": variables }).to_string();
        let mut config = format!(
            "url = {}\nheader = \"Content-Type: application/json\"\ndata-raw = {}\n",
            curl_quote(&format!("{}/api/graphql", self.base)),
            curl_quote(&body)
        );
        if let Some(c) = &self.credentials {
            let token = access::base64(format!("{}:{}", c.username, c.password).as_bytes());
            config.push_str(&format!(
                "header = {}\n",
                curl_quote(&format!("Authorization: Basic {token}"))
            ));
        }
        config
    }

    pub fn graphql(&self, query: &str, variables: &serde_json::Value) -> Result<String, String> {
        let mut child = Command::new(crate::platform::curl())
            .args(["-q", "-sS", "--max-time", "8", "--noproxy", "*", "-K", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "curl est introuvable sur cet ordinateur.".to_string())?;
        child
            .stdin
            .take()
            .ok_or("curl indisponible.")?
            .write_all(self.curl_config(query, variables).as_bytes())
            .map_err(|e| e.to_string())?;
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err("Suwayomi ne répond pas. Est-il démarré ?".into());
        }
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        if !text.trim_start().starts_with('{') && text.to_lowercase().contains("unauthorized") {
            return Err("Suwayomi a refusé les identifiants (Basic Auth).".into());
        }
        Ok(text)
    }

    pub fn library_titles(&self) -> Result<Vec<(i64, String)>, String> {
        gql::parse_titles(&self.graphql(gql::LIBRARY_TITLES_QUERY, &serde_json::json!({}))?)
    }

    pub fn status(&self) -> Result<ServerStatus, String> {
        gql::parse_status(&self.graphql(gql::STATUS_QUERY, &serde_json::json!({}))?)
    }

    /// Adds or removes an extension repository, then asks Suwayomi to refresh its extension list.
    /// `verify` receives the new address and may fetch/inspect it first (only called when adding).
    pub fn change_repo(
        &self,
        add: bool,
        url: &str,
        verify: &dyn Fn(&str) -> Result<(), String>,
    ) -> Result<Vec<String>, String> {
        let url = repos::validate_url(url)?;
        if add {
            verify(&url)?;
        }
        let current = gql::parse_repos(&self.graphql(gql::REPOS_QUERY, &serde_json::json!({}))?)?;
        let next = repos::with_change(&current, add, &url);
        let saved = gql::parse_repos(
            &self.graphql(gql::SET_REPOS_MUTATION, &serde_json::json!({ "r": next }))?,
        )?;
        if add {
            self.graphql(gql::FETCH_EXTENSIONS_MUTATION, &serde_json::json!({}))?;
        }
        Ok(saved)
    }
}

/// Fetches a repository index through the SSRF-safe public HTTPS client and checks it is a Tachiyomi index.
pub fn verify_repo_online(url: &str) -> Result<(), String> {
    let body = crate::connectors::http::get(url, 20_000_000, 20, "application/json")
        .map_err(|e| format!("Adresse injoignable ({e}). Vérifie le lien et ta connexion."))?;
    repos::verify_index(url, &body)
}

/// Newest `Suwayomi-Server*` folder: `~/Applications` (macOS), `%LOCALAPPDATA%\Programs` (Windows).
pub fn default_app_dir() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Programs")
    } else {
        PathBuf::from(std::env::var_os("HOME")?).join("Applications")
    };
    let mut found: Vec<PathBuf> = std::fs::read_dir(base)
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

/// Launches the already-installed bundled JRE + jar (nothing is downloaded). The listening address and Basic
/// Auth are decided by `settings` and enforced on the command line, whatever `server.conf` says.
pub fn start(
    app_dir: &Path,
    data_dir: &Path,
    libris_dir: &Path,
    base_url: &str,
) -> Result<String, String> {
    let mut settings = access::load(libris_dir);
    if Client::new(base_url, libris_dir)?.status().is_ok() {
        return Ok("Suwayomi est déjà démarré.".into());
    }
    let java = app_dir.join(if cfg!(windows) {
        "jre/bin/java.exe"
    } else {
        "jre/bin/java"
    });
    let jar = app_dir.join("bin").join(process::JAR);
    if !java.is_file() || !jar.is_file() {
        return Err(format!(
            "Suwayomi est introuvable dans {}.",
            app_dir.display()
        ));
    }
    // Never listen beyond what the user chose, and never without a password once the network is involved.
    let bind = access::resolve_bind(settings.access)?;
    if settings.access != access::Access::Local {
        if access::credentials(data_dir).is_none_or(|c| c.password.is_empty()) {
            return Err("L’accès réseau exige une authentification : régénère les identifiants dans les réglages d’accès.".into());
        }
        settings.bind_ip = Some(bind);
        access::save(libris_dir, &settings)?;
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
    let prop = |k: &str, v: &str| format!("-Dsuwayomi.tachidesk.config.server.{k}={v}");
    let mut cmd = Command::new(java);
    cmd.arg(prop("rootDir", &data_dir.display().to_string()))
        .arg(prop("initialOpenInBrowserEnabled", "false"))
        .arg(prop("ip", &bind.to_string()));
    if settings.access != access::Access::Local {
        cmd.arg(prop("authMode", "BASIC_AUTH"));
    }
    cmd.arg("-jar")
        .arg(jar)
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(err_log);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0); // survive our exit
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0200); // no console window, own group
    let child = cmd
        .spawn()
        .map_err(|e| format!("Lancement de Suwayomi impossible : {e}"))?;
    process::record(libris_dir, child.id())?;
    Ok("Démarrage de Suwayomi en cours (environ 15 secondes)…".into())
}

pub use process::{started_by_libris, stop};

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
        let dir = crate::store::test_dir("suwa-refuse");
        assert!(Client::new("http://10.0.0.2:4567", &dir).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    use std::io::Read;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    /// Fake Suwayomi: remembers every request (headers + body) and answers GraphQL from a repo list.
    fn fake_server(require_auth: Option<&'static str>) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let repos = Arc::new(Mutex::new(vec![
            "https://a.example/index.min.json".to_string()
        ]));
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    let n = stream.read(&mut buf).unwrap_or(0);
                    raw.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&raw).into_owned();
                    let Some(split) = text.find("\r\n\r\n") else {
                        if n == 0 {
                            break;
                        } else {
                            continue;
                        }
                    };
                    let length = text
                        .lines()
                        .find_map(|l| {
                            l.to_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    if raw.len() >= split + 4 + length {
                        break;
                    }
                }
                let request = String::from_utf8_lossy(&raw).into_owned();
                log.lock().unwrap().push(request.clone());
                let authorized =
                    require_auth.is_none_or(|token| request.contains(&format!("Basic {token}")));
                let body = if !authorized {
                    "Unauthorized".to_string()
                } else if request.contains("setSettings") {
                    let wanted = request.split("\"r\":").nth(1).unwrap_or("[]");
                    let list: serde_json::Value =
                        serde_json::from_str(wanted.trim_end_matches("}}").trim_end_matches('}'))
                            .unwrap_or_default();
                    *repos.lock().unwrap() = list
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|v| v.as_str().map(String::from))
                                .collect()
                        })
                        .unwrap_or_default();
                    serde_json::json!({"data": {"setSettings": {"settings": {"extensionRepos": *repos.lock().unwrap()}}}}).to_string()
                } else if request.contains("fetchExtensions") {
                    r#"{"data":{"fetchExtensions":{"clientMutationId":null}}}"#.into()
                } else if request.contains("aboutServer") {
                    serde_json::json!({"data": {"aboutServer": {"version": "v2.1"}, "mangas": {"totalCount": 4},
                        "extensions": {"totalCount": 1, "nodes": [{"name": "MangaDex", "lang": "fr"}]},
                        "settings": {"extensionRepos": *repos.lock().unwrap()}}}).to_string()
                } else {
                    serde_json::json!({"data": {"settings": {"extensionRepos": *repos.lock().unwrap()}}}).to_string()
                };
                let status = if authorized {
                    "200 OK"
                } else {
                    "401 Unauthorized"
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        (base, seen)
    }

    fn client(base: String, password: &str) -> Client {
        Client {
            base,
            credentials: Some(access::Credentials {
                username: "libris".into(),
                password: password.into(),
            }),
        }
    }

    #[test]
    fn status_sends_basic_auth_and_reads_the_full_state() {
        let token = access::base64(b"libris:s3cret");
        let (base, seen) = fake_server(Some(Box::leak(token.clone().into_boxed_str())));
        let status = client(base.clone(), "s3cret").status().unwrap();
        assert_eq!((status.version.as_str(), status.library_size), ("v2.1", 4));
        assert_eq!(status.extensions[0].name, "MangaDex");
        assert_eq!(status.repos, ["https://a.example/index.min.json"]);
        let request = seen.lock().unwrap()[0].clone();
        assert!(request.contains(&format!("Authorization: Basic {token}")));
        assert!(request.starts_with("POST /api/graphql"));
        // Wrong password: a clear error, no crash.
        let refused = client(base, "wrong").status().unwrap_err();
        assert!(refused.contains("identifiants"), "{refused}");
    }

    #[test]
    fn repositories_are_added_verified_and_removed() {
        let (base, seen) = fake_server(None);
        let c = client(base, "x");
        let ok = |_: &str| Ok(());
        let url = "https://b.example/index.min.json";
        let after = c.change_repo(true, url, &ok).unwrap();
        assert_eq!(after, ["https://a.example/index.min.json", url]);
        assert!(
            seen.lock()
                .unwrap()
                .iter()
                .any(|r| r.contains("fetchExtensions")),
            "extensions are refreshed after adding"
        );
        // A repository the verifier refuses is never sent to Suwayomi.
        let before = seen.lock().unwrap().len();
        let refuse = |_: &str| Err("pas un dépôt".to_string());
        assert!(c
            .change_repo(true, "https://c.example/i.json", &refuse)
            .is_err());
        assert!(c.change_repo(true, "http://insecure/i.json", &ok).is_err());
        assert_eq!(seen.lock().unwrap().len(), before);
        let after = c.change_repo(false, url, &ok).unwrap();
        assert_eq!(after, ["https://a.example/index.min.json"]);
    }

    #[test]
    fn secrets_stay_out_of_the_command_line_and_quotes_are_escaped() {
        let c = client("http://127.0.0.1:4567".into(), "pa\"ss");
        let config = c.curl_config("{ a }", &serde_json::json!({"r": ["x\"y"]}));
        assert!(config.contains("data-raw = \"{\\\"query\\\""), "{config}");
        assert!(config.contains("url = \"http://127.0.0.1:4567/api/graphql\""));
        assert!(
            !config.contains("pa\"ss"),
            "the password only appears base64-encoded"
        );
    }

    #[test]
    fn bound_urls_accept_only_private_or_tailnet_addresses_of_the_matching_mode() {
        use access::Access::{Lan, Local, Tailnet};
        assert!(validate_bound_url("http://192.168.1.20:4567", Lan).is_ok());
        assert!(validate_bound_url("http://100.101.1.1:4567", Tailnet).is_ok());
        assert!(validate_bound_url("http://192.168.1.20:4567", Tailnet).is_err());
        assert!(validate_bound_url("http://8.8.8.8:4567", Lan).is_err());
        assert!(validate_bound_url("http://192.168.1.20:4567", Local).is_err());
        assert!(validate_bound_url("http://example.com:4567", Lan).is_err());
    }
}
