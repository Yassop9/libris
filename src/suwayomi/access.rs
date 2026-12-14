//! Who may reach the Suwayomi server Libris starts: this computer only (default), the local network or the
//! Tailnet. Anything but "local" forces Basic Auth with a generated password. The choice lives in Libris' data
//! folder (`suwayomi-access.json`); the credentials live in Suwayomi's own `server.conf`, written with
//! owner-only permissions and never put on a command line or in the journal.
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};

pub const USERNAME: &str = "libris";
pub const PORT: u16 = 4567;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    #[default]
    Local,
    /// Home/office network: the server listens on this computer's private address only.
    Lan,
    /// Tailscale: the server listens on the Tailscale address only.
    Tailnet,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub access: Access,
    /// Address the server was last set to listen on (Lan/Tailnet), also where Libris talks to it.
    pub bind_ip: Option<Ipv4Addr>,
}

fn file(dir: &Path) -> PathBuf {
    dir.join("suwayomi-access.json")
}

pub fn load(dir: &Path) -> Settings {
    crate::store::read_json(&file(dir)).unwrap_or_default()
}

pub fn save(dir: &Path, settings: &Settings) -> Result<(), String> {
    crate::store::update_json(&file(dir), |s: &mut Settings| *s = settings.clone())
}

pub fn is_private_lan(ip: Ipv4Addr) -> bool {
    ip.is_private()
}

/// Tailscale addresses: 100.64.0.0/10 (CGNAT).
pub fn is_tailnet(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    a == 100 && (64..128).contains(&b)
}

pub fn allowed_for(access: Access, ip: Ipv4Addr) -> bool {
    match access {
        Access::Local => ip.is_loopback(),
        Access::Lan => is_private_lan(ip),
        Access::Tailnet => is_tailnet(ip),
    }
}

/// This computer's address on the local network (no packet is sent: UDP `connect` only picks a route).
pub fn lan_ip() -> Option<Ipv4Addr> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:80").ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if is_private_lan(ip) => Some(ip),
        _ => None,
    }
}

/// First IPv4 of `tailscale ip -4` output.
pub fn parse_tailscale_ip(output: &str) -> Option<Ipv4Addr> {
    output
        .lines()
        .filter_map(|l| l.trim().parse::<Ipv4Addr>().ok())
        .find(|ip| is_tailnet(*ip))
}

pub fn tailnet_ip() -> Option<Ipv4Addr> {
    let candidates: [&str; 3] = [
        "tailscale",
        "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
        r"C:\Program Files\Tailscale\tailscale.exe",
    ];
    candidates.iter().find_map(|program| {
        let mut command = std::process::Command::new(program);
        command.args(["ip", "-4"]);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
        let out = command.output().ok().filter(|o| o.status.success())?;
        parse_tailscale_ip(&String::from_utf8_lossy(&out.stdout))
    })
}

/// The address the server must listen on for `access`, or a French explanation of what is missing.
pub fn resolve_bind(access: Access) -> Result<Ipv4Addr, String> {
    match access {
        Access::Local => Ok(Ipv4Addr::LOCALHOST),
        Access::Lan => lan_ip().ok_or_else(|| {
            "Aucune adresse de réseau local trouvée : connecte cet ordinateur à ton Wi-Fi ou à ton réseau.".to_string()
        }),
        Access::Tailnet => tailnet_ip().ok_or_else(|| {
            "Tailscale est introuvable ou déconnecté : installe-le et connecte-toi à ton Tailnet.".to_string()
        }),
    }
}

/// Where Suwayomi keeps its data (`server.conf`, database, logs); `LIBRIS_SUWAYOMI_DATA` overrides.
pub fn server_data_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("LIBRIS_SUWAYOMI_DATA").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    let home = || {
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
    };
    let default = if cfg!(target_os = "macos") {
        home()?.join("Library/Application Support/Tachidesk")
    } else if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .or_else(|| home().map(|h| h.join("AppData/Local")))?
            .join("Tachidesk")
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| home().map(|h| h.join(".local/share")))?
            .join("Tachidesk")
    };
    // The Gestionnaire Vivlio ran Suwayomi from `<its folder>/Suwayomi/data`: `~/Mangas` by default,
    // often the same folder as a Libris library. Whichever profile was used last is the user's
    // library, so the server never restarts on a stale or empty one and downloads are found.
    let legacy = home().map(|h| h.join("Mangas/Suwayomi/data"));
    let in_libraries = crate::config::AppConfig::load()
        .map(|c| c.library_roots)
        .unwrap_or_default()
        .into_iter()
        .map(|root| Some(root.path.join("Suwayomi/data")));
    let candidates = [Some(default.clone()), legacy]
        .into_iter()
        .chain(in_libraries);
    Some(most_recent_profile(candidates).unwrap_or(default))
}

/// The profile whose database changed last.
fn most_recent_profile(candidates: impl IntoIterator<Item = Option<PathBuf>>) -> Option<PathBuf> {
    candidates
        .into_iter()
        .flatten()
        .filter_map(|dir| {
            let changed = dir
                .join("database.mv.db")
                .metadata()
                .ok()?
                .modified()
                .ok()?;
            Some((changed, dir))
        })
        .max_by_key(|(changed, _)| *changed)
        .map(|(_, dir)| dir)
}

/// Where the server of `data_dir` saves downloaded chapters (`server.downloadsPath`, or its default
/// `<data>/downloads`); `fallback` when there is no `server.conf` to read.
pub fn downloads_dir(data_dir: Option<&Path>, fallback: Option<&Path>) -> Option<PathBuf> {
    let conf =
        data_dir.and_then(|d| Some((d, std::fs::read_to_string(d.join("server.conf")).ok()?)));
    match conf {
        Some((dir, text)) => Some(
            conf_value(&text, "downloadsPath")
                .filter(|p| !p.is_empty())
                .map_or_else(|| dir.join("downloads"), PathBuf::from),
        ),
        None => fallback.map(Path::to_path_buf),
    }
}

// ---- server.conf (HOCON lines such as `server.ip = "127.0.0.1"`) ----

/// Value of `server.<key>` (quotes and trailing comment removed).
pub fn conf_value(text: &str, key: &str) -> Option<String> {
    let wanted = format!("server.{key}");
    text.lines().find_map(|line| {
        let (name, value) = line.trim().split_once('=')?;
        if name.trim() != wanted {
            return None;
        }
        let value = value.split('#').next().unwrap_or("").trim();
        Some(value.trim_matches('"').to_string())
    })
}

/// Replaces (or appends) each `server.<key> = "<value>"`, keeping every other line as it was.
pub fn conf_with(text: &str, entries: &[(&str, &str)]) -> String {
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    for (key, value) in entries {
        let wanted = format!("server.{key}");
        let new = format!("server.{key} = \"{value}\"");
        let found = lines.iter_mut().find(|l| {
            l.trim()
                .split_once('=')
                .is_some_and(|(n, _)| n.trim() == wanted)
        });
        match found {
            Some(line) => *line = new,
            None => lines.push(new),
        }
    }
    lines.join("\n") + "\n"
}

pub fn write_private(path: &Path, text: &str) -> Result<(), String> {
    let parent = path.parent().ok_or("Chemin invalide.")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let temp = path.with_extension("conf.tmp");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    {
        use std::io::Write;
        let mut f = options
            .open(&temp)
            .map_err(|e| format!("Écriture impossible : {e}"))?;
        f.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
    }
    std::fs::rename(&temp, path).map_err(|e| e.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credentials {
    pub username: String,
    pub password: String,
}

/// Basic Auth credentials from Suwayomi's `server.conf` when its `authMode` is `BASIC_AUTH`.
pub fn credentials(server_dir: &Path) -> Option<Credentials> {
    let text = std::fs::read_to_string(server_dir.join("server.conf")).ok()?;
    if conf_value(&text, "authMode")? != "BASIC_AUTH" {
        return None;
    }
    let username = conf_value(&text, "authUsername").filter(|u| !u.is_empty())?;
    Some(Credentials {
        username,
        password: conf_value(&text, "authPassword").unwrap_or_default(),
    })
}

/// Standard base64 (RFC 4648) with padding, for the Basic Auth header.
pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// 24 random letters and digits from the operating system's generator.
pub fn random_password() -> Result<String, String> {
    let mut bytes = [0u8; 24];
    fill_random(&mut bytes)?;
    const ALPHABET: &[u8] = b"abcdefghijkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    Ok(bytes
        .iter()
        .map(|b| ALPHABET[*b as usize % ALPHABET.len()] as char)
        .collect())
}

#[cfg(unix)]
fn fill_random(buf: &mut [u8]) -> Result<(), String> {
    use std::io::Read;
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(buf))
        .map_err(|e| format!("Générateur aléatoire indisponible : {e}"))
}

#[cfg(windows)]
fn fill_random(buf: &mut [u8]) -> Result<(), String> {
    #[link(name = "advapi32")]
    extern "system" {
        /// RtlGenRandom
        fn SystemFunction036(buffer: *mut u8, length: u32) -> u8;
    }
    // SAFETY: valid writable buffer of the stated length.
    if unsafe { SystemFunction036(buf.as_mut_ptr(), buf.len() as u32) } == 0 {
        return Err("Générateur aléatoire indisponible.".into());
    }
    Ok(())
}

/// What the user types into the Suwayomi plugin of KOReader on the e-reader.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct KoreaderConfig {
    pub url: String,
    pub username: String,
    pub password: String,
    pub method: &'static str,
}

pub fn koreader_config(
    settings: &Settings,
    creds: Option<&Credentials>,
) -> Result<KoreaderConfig, String> {
    if settings.access == Access::Local {
        return Err("L’accès est limité à cet ordinateur : choisis « Réseau local » ou « Tailnet » pour que la liseuse puisse joindre le serveur.".into());
    }
    let ip = settings
        .bind_ip
        .ok_or("Adresse du serveur inconnue : démarre Suwayomi d’abord.")?;
    let creds = creds.ok_or("Identifiants absents : active l’accès réseau pour les générer.")?;
    Ok(KoreaderConfig {
        url: format!("http://{ip}:{PORT}"),
        username: creds.username.clone(),
        password: creds.password.clone(),
        method: "Basic Auth",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_profile_used_last_wins() {
        let dir = crate::store::test_dir("suwa-profiles");
        let (old, new) = (dir.join("old"), dir.join("new"));
        for d in [&old, &new] {
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join("database.mv.db"), b"x").unwrap();
        }
        let past = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        std::fs::File::options()
            .write(true)
            .open(old.join("database.mv.db"))
            .unwrap()
            .set_modified(past)
            .unwrap();
        assert_eq!(
            most_recent_profile([Some(old.clone()), Some(new.clone())]),
            Some(new.clone())
        );
        assert_eq!(most_recent_profile([Some(dir.join("none")), None]), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn downloads_follow_suwayomi_config_before_the_libris_choice() {
        let dir = crate::store::test_dir("suwa-downloads");
        let fallback = Path::new("/choisi/dans/libris");
        assert_eq!(
            downloads_dir(Some(&dir), Some(fallback)),
            Some(fallback.to_path_buf())
        );
        std::fs::write(dir.join("server.conf"), "server.downloadsPath = \"\"\n").unwrap();
        assert_eq!(
            downloads_dir(Some(&dir), Some(fallback)),
            Some(dir.join("downloads"))
        );
        std::fs::write(
            dir.join("server.conf"),
            "server.downloadsPath = \"/Volumes/D/Suwayomi\"\n",
        )
        .unwrap();
        assert_eq!(
            downloads_dir(Some(&dir), None),
            Some(PathBuf::from("/Volumes/D/Suwayomi"))
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn conf_lines_are_read_and_replaced_in_place() {
        let text = "server.port = 4567 # port\nserver.authMode = \"NONE\"\nserver.ip = \"0.0.0.0\"\n# server.x = 1\n";
        assert_eq!(conf_value(text, "authMode").as_deref(), Some("NONE"));
        assert_eq!(conf_value(text, "port").as_deref(), Some("4567"));
        assert_eq!(conf_value(text, "missing"), None);
        let out = conf_with(
            text,
            &[("authMode", "BASIC_AUTH"), ("authUsername", "libris")],
        );
        assert_eq!(conf_value(&out, "authMode").as_deref(), Some("BASIC_AUTH"));
        assert_eq!(conf_value(&out, "authUsername").as_deref(), Some("libris"));
        assert!(out.contains("server.port = 4567 # port") && out.contains("# server.x = 1"));
        assert_eq!(out.matches("server.authMode").count(), 1);
    }

    #[test]
    fn base64_matches_the_rfc_vectors() {
        for (plain, coded) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foobar", "Zm9vYmFy"),
            ("libris:s3cret", "bGlicmlzOnMzY3JldA=="),
        ] {
            assert_eq!(base64(plain.as_bytes()), coded);
        }
    }

    #[test]
    fn address_categories_are_strict() {
        let ip = |s: &str| s.parse::<Ipv4Addr>().unwrap();
        assert!(
            allowed_for(Access::Local, ip("127.0.0.1"))
                && !allowed_for(Access::Local, ip("192.168.1.2"))
        );
        assert!(
            allowed_for(Access::Lan, ip("192.168.1.2")) && allowed_for(Access::Lan, ip("10.0.0.3"))
        );
        assert!(
            !allowed_for(Access::Lan, ip("8.8.8.8")) && !allowed_for(Access::Lan, ip("100.64.0.1"))
        );
        assert!(
            allowed_for(Access::Tailnet, ip("100.100.1.1"))
                && !allowed_for(Access::Tailnet, ip("100.128.0.1"))
        );
        assert_eq!(
            parse_tailscale_ip("junk\n100.101.102.103\n"),
            Some(ip("100.101.102.103"))
        );
        assert_eq!(parse_tailscale_ip("192.168.1.2"), None);
    }

    #[test]
    fn credentials_come_from_the_private_conf_file() {
        let dir = crate::store::test_dir("suwa-creds");
        assert_eq!(credentials(&dir), None);
        let conf = conf_with(
            "",
            &[
                ("authMode", "BASIC_AUTH"),
                ("authUsername", USERNAME),
                ("authPassword", "s3cret"),
            ],
        );
        write_private(&dir.join("server.conf"), &conf).unwrap();
        assert_eq!(
            credentials(&dir),
            Some(Credentials {
                username: "libris".into(),
                password: "s3cret".into()
            })
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join("server.conf"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o077, 0, "group and others must have no access");
        }
        write_private(
            &dir.join("server.conf"),
            &conf_with(&conf, &[("authMode", "NONE")]),
        )
        .unwrap();
        assert_eq!(credentials(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn passwords_are_random_and_koreader_config_needs_network_access() {
        let (a, b) = (random_password().unwrap(), random_password().unwrap());
        assert_eq!(a.len(), 24);
        assert_ne!(a, b);
        let creds = Credentials {
            username: "libris".into(),
            password: a,
        };
        let local = Settings::default();
        assert!(koreader_config(&local, Some(&creds)).is_err());
        let lan = Settings {
            access: Access::Lan,
            bind_ip: Some("192.168.1.20".parse().unwrap()),
        };
        let config = koreader_config(&lan, Some(&creds)).unwrap();
        assert_eq!(config.url, "http://192.168.1.20:4567");
        assert_eq!(config.method, "Basic Auth");
        assert!(koreader_config(&lan, None).is_err());
    }

    #[test]
    fn settings_round_trip_and_default_to_local() {
        let dir = crate::store::test_dir("suwa-access");
        assert_eq!(load(&dir).access, Access::Local);
        save(
            &dir,
            &Settings {
                access: Access::Tailnet,
                bind_ip: Some("100.64.1.2".parse().unwrap()),
            },
        )
        .unwrap();
        assert_eq!(load(&dir).access, Access::Tailnet);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
