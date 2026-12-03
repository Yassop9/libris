//! Process-level behaviour: listening port, "closed interface" auto-quit, restart, preferences.
//! Options reach the rest of the program through environment variables (set once by `main`
//! from the command line), so a restarted copy inherits them untouched.
use crate::store;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::OnceLock;

pub const DEFAULT_PORT: u16 = 8766;
/// The demo profile listens elsewhere so it can run next to the real app.
pub const DEMO_PORT: u16 = 8767;
const DEFAULT_GRACE_SECS: u64 = 120;

fn env_is(name: &str, value: &str) -> bool {
    std::env::var(name).as_deref() == Ok(value)
}

pub fn demo() -> bool {
    env_is("LIBRIS_DEMO", "1")
}

pub fn no_browser() -> bool {
    env_is("LIBRIS_NO_BROWSER", "1")
}

/// Auto-quit forced from the command line or the environment (the setting can also enable it).
pub fn auto_quit_forced() -> bool {
    env_is("LIBRIS_AUTO_QUIT", "1")
}

/// Turns command-line flags into the environment variables read everywhere else.
/// Returns an error for unknown or malformed flags.
pub fn apply_args(args: &[String]) -> Result<(), String> {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--no-browser" | "--sans-navigateur" => std::env::set_var("LIBRIS_NO_BROWSER", "1"),
            "--auto-quit" | "--arret-auto" => std::env::set_var("LIBRIS_AUTO_QUIT", "1"),
            "--demo" => std::env::set_var("LIBRIS_DEMO", "1"),
            "--smoke-test" => std::env::set_var("LIBRIS_SMOKE_TEST", "1"),
            "--port" => {
                let value = iter.next().ok_or("--port attend un numéro de port.")?;
                std::env::set_var("LIBRIS_PORT", value);
            }
            other => return Err(format!("Option inconnue : {other}")),
        }
    }
    Ok(())
}

/// Accepts 1024–65535 (a user-level port); anything else is refused, never silently replaced.
pub fn parse_port(text: &str) -> Result<u16, String> {
    text.trim()
        .parse::<u16>()
        .ok()
        .filter(|p| *p >= 1024)
        .ok_or_else(|| {
            format!("Port invalide : « {text} » (attendu : un nombre entre 1024 et 65535).")
        })
}

/// The configured port: `LIBRIS_PORT`, else 8767 for the demo, else 8766.
pub fn configured_port() -> Result<u16, String> {
    match std::env::var("LIBRIS_PORT") {
        Ok(text) if !text.is_empty() => parse_port(&text),
        _ => Ok(if demo() { DEMO_PORT } else { DEFAULT_PORT }),
    }
}

/// Port used by the host/origin checks. An invalid setting stops the server at startup
/// (`server::run`), so falling back here never opens anything.
pub fn port() -> u16 {
    static PORT: OnceLock<u16> = OnceLock::new();
    *PORT.get_or_init(|| configured_port().unwrap_or(DEFAULT_PORT))
}

pub fn address() -> String {
    format!("127.0.0.1:{}", port())
}

/// Only the loopback names of this very server are accepted: anything else (a DNS rebinding
/// name, another port, an IP on the network) is refused.
pub fn host_allowed(host: &str, port: u16) -> bool {
    host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}")
}

pub fn origin_allowed(origin: &str, port: u16) -> bool {
    origin == format!("http://127.0.0.1:{port}") || origin == format!("http://localhost:{port}")
}

// ------------------------------------------------------------------ heartbeat and activity

static LAST_BEAT: AtomicU64 = AtomicU64::new(0);
static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

/// The open page calls this every few seconds.
pub fn beat() {
    LAST_BEAT.store(store::now_secs(), Ordering::SeqCst);
}

/// Counts a running request so quitting or restarting never cuts a transfer.
pub struct Busy;

impl Busy {
    pub fn enter() -> Busy {
        IN_FLIGHT.fetch_add(1, Ordering::SeqCst);
        Busy
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
    }
}

pub fn busy() -> bool {
    IN_FLIGHT.load(Ordering::SeqCst) > 0
}

pub fn grace_secs() -> u64 {
    std::env::var("LIBRIS_AUTO_QUIT_GRACE")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|s| *s >= 1)
        .unwrap_or(DEFAULT_GRACE_SECS)
}

/// Auto-quit decision. It stays disarmed until a page has beaten at least once, so starting
/// the server without opening a browser never stops it.
pub fn should_stop(enabled: bool, last_beat: u64, now: u64, busy: bool, grace: u64) -> bool {
    enabled && last_beat != 0 && !busy && now.saturating_sub(last_beat) > grace
}

pub fn last_beat() -> u64 {
    LAST_BEAT.load(Ordering::SeqCst)
}

// ------------------------------------------------------------------ preferences

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Prefs {
    pub welcome_seen: bool,
    pub auto_quit: bool,
}

fn prefs_file(data_dir: &Path) -> PathBuf {
    data_dir.join("app-prefs.json")
}

/// Plain read, no lock: it runs every second from the auto-quit watcher.
pub fn read_prefs(data_dir: &Path) -> Prefs {
    std::fs::read(prefs_file(data_dir))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn update_prefs(
    data_dir: &Path,
    welcome_seen: Option<bool>,
    auto_quit: Option<bool>,
) -> Result<Prefs, String> {
    store::update_json(&prefs_file(data_dir), |p: &mut Prefs| {
        if let Some(v) = welcome_seen {
            p.welcome_seen = v;
        }
        if let Some(v) = auto_quit {
            p.auto_quit = v;
        }
        p.clone()
    })
}

pub fn auto_quit_enabled(data_dir: &Path) -> bool {
    auto_quit_forced() || read_prefs(data_dir).auto_quit
}

// ------------------------------------------------------------------ exit and restart

/// Removes the temporary demo profile, if this is a demo run.
fn clean_demo_profile() {
    if demo() {
        if let Some(dir) = std::env::var_os("LIBRIS_DEMO_DIR").map(PathBuf::from) {
            crate::demo::remove_profile(&dir);
        }
    }
}

pub fn quit() -> ! {
    clean_demo_profile();
    std::process::exit(0)
}

/// Starts a new copy of this program (same arguments and environment, no second browser tab)
/// and leaves. The new copy waits for the port to be released.
pub fn restart() -> ! {
    let spawned = std::env::current_exe().and_then(|exe| {
        std::process::Command::new(exe)
            .args(std::env::args().skip(1))
            .env("LIBRIS_RESTARTED", "1")
            .env("LIBRIS_NO_BROWSER", "1")
            .stdin(std::process::Stdio::null())
            .spawn()
    });
    if let Err(error) = spawned {
        crate::server::report(&format!("Redémarrage impossible : {error}"));
        std::process::exit(1);
    }
    std::process::exit(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_must_be_a_user_port() {
        assert_eq!(parse_port("8790"), Ok(8790));
        assert_eq!(parse_port(" 65535 "), Ok(65535));
        for bad in ["80", "1023", "65536", "-1", "abc", ""] {
            assert!(parse_port(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn host_and_origin_checks_follow_the_port_without_weakening() {
        assert!(host_allowed("127.0.0.1:8790", 8790));
        assert!(host_allowed("localhost:8790", 8790));
        assert!(!host_allowed("127.0.0.1:8766", 8790));
        assert!(!host_allowed("127.0.0.1", 8790));
        assert!(!host_allowed("evil.example:8790", 8790));
        assert!(!host_allowed("127.0.0.1:8790.evil.example", 8790));
        assert!(origin_allowed("http://localhost:8790", 8790));
        assert!(!origin_allowed("https://localhost:8790", 8790));
        assert!(!origin_allowed("http://127.0.0.1:8766", 8790));
        assert!(!origin_allowed("http://evil.example", 8790));
    }

    #[test]
    fn flags_become_environment_and_unknown_flags_fail() {
        assert!(apply_args(&["--bogus".into()]).is_err());
        assert!(apply_args(&["--port".into()]).is_err());
    }

    #[test]
    fn auto_quit_waits_for_a_first_beat_and_for_idle_requests() {
        // disabled, never beaten, busy, or still within the grace period: keep running
        assert!(!should_stop(false, 100, 1000, false, 60));
        assert!(!should_stop(true, 0, 1000, false, 60));
        assert!(!should_stop(true, 100, 1000, true, 60));
        assert!(!should_stop(true, 990, 1000, false, 60));
        assert!(!should_stop(true, 940, 1000, false, 60));
        assert!(should_stop(true, 939, 1000, false, 60));
    }

    #[test]
    fn preferences_round_trip_and_default_to_off() {
        let dir = store::test_dir("prefs");
        assert_eq!(read_prefs(&dir), Prefs::default());
        assert!(!read_prefs(&dir).auto_quit);
        update_prefs(&dir, Some(true), None).unwrap();
        let after = update_prefs(&dir, None, Some(true)).unwrap();
        assert!(after.welcome_seen && after.auto_quit);
        assert_eq!(read_prefs(&dir), after);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn busy_guard_counts_in_flight_requests() {
        let before = IN_FLIGHT.load(Ordering::SeqCst);
        let guard = Busy::enter();
        assert!(busy());
        drop(guard);
        assert_eq!(IN_FLIGHT.load(Ordering::SeqCst), before);
    }
}
