//! Runs the Node engine in an OS-level sandbox: `sandbox-exec` on macOS, an AppContainer plus a Job Object
//! on Windows (see `win_exec`). Other systems have no validated isolation, so plugins stay disabled there.

use super::LnError;
use crate::platform::Canonical;
use std::io::Read;
#[cfg(target_os = "macos")]
use std::io::Write;
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::process::{Command, Stdio};
use std::time::Duration;
#[cfg(target_os = "macos")]
use std::time::Instant;

#[cfg(target_os = "macos")]
const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";
const MAX_OUTPUT: u64 = 24 * 1024 * 1024;

/// Node.js: LIBRIS_NODE, bundled copy, then PATH, Homebrew, nvm.
pub fn find_node() -> Option<PathBuf> {
    let mut c: Vec<PathBuf> = Vec::new();
    c.extend(std::env::var_os("LIBRIS_NODE").map(PathBuf::from));
    // Node.js bundled with the app, next to the engine.
    let bundled = if cfg!(windows) {
        "node/node.exe"
    } else {
        "node/bin/node"
    };
    c.push(crate::resources::lnreader_dir().join(bundled));
    if let Some(path) = std::env::var_os("PATH") {
        let exe = if cfg!(windows) { "node.exe" } else { "node" };
        c.extend(std::env::split_paths(&path).map(|d| d.join(exe)));
    }
    c.extend(["/opt/homebrew/bin/node", "/usr/local/bin/node"].map(PathBuf::from));
    for var in ["ProgramFiles", "LOCALAPPDATA"] {
        if let Some(base) = std::env::var_os(var) {
            let sub = if var == "ProgramFiles" {
                "nodejs"
            } else {
                "Programs/nodejs"
            };
            c.push(PathBuf::from(base).join(sub).join("node.exe"));
        }
    }
    for (dir, sub) in [
        ("/opt/homebrew/opt", "bin/node"),
        (
            &format!(
                "{}/.nvm/versions/node",
                std::env::var("HOME").unwrap_or_default()
            ),
            "bin/node",
        ),
    ] {
        if let Ok(rd) = std::fs::read_dir(dir) {
            let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path().join(sub)).collect();
            v.sort();
            v.reverse();
            c.extend(v);
        }
    }
    c.into_iter()
        .find(|p| p.is_file())
        .and_then(|p| p.canonical().ok())
}

/// Everything needed before the first run, with a French error for each missing piece.
pub fn check(engine_dir: &Path) -> Result<PathBuf, LnError> {
    let node = find_node().ok_or(LnError::NodeMissing)?;
    if !engine_dir.join("node_modules/cheerio").is_dir()
        || !engine_dir.join("node_modules/undici").is_dir()
    {
        return Err(LnError::DepsMissing(engine_dir.to_path_buf()));
    }
    if !available() {
        return Err(LnError::SandboxMissing);
    }
    Ok(node)
}

/// True when this system can isolate plugins.
pub fn available() -> bool {
    #[cfg(target_os = "macos")]
    return Path::new(SANDBOX_EXEC).is_file();
    #[cfg(windows)]
    return super::win_exec::available();
    #[cfg(not(any(target_os = "macos", windows)))]
    return false;
}

#[cfg(target_os = "macos")]
fn quote(p: &Path) -> Result<String, LnError> {
    let s = p.to_string_lossy();
    if s.chars().any(char::is_control) {
        return Err(LnError::Invalid(
            "Chemin refusé (caractère de contrôle)".into(),
        ));
    }
    Ok(format!(
        "\"{}\"",
        s.replace('\\', "\\\\").replace('"', "\\\"")
    ))
}

/// sandbox-exec profile (last matching rule wins).
///
/// Writes: only `work_dir` and /dev. Reads: home directory denied except the engine, the work dir and Node's
/// install prefix. Network: only outbound TCP 443 and the DNS resolver socket; loopback is denied explicitly.
///
/// Known limit: SBPL network filters accept only `*` or `localhost` as host, so private LAN ranges
/// (10/8, 172.16/12, 192.168/16, link-local) cannot be denied here. They are refused inside the engine at
/// connect time (see `lookupSure` in engine.js), which also defeats DNS rebinding to 127.0.0.1;
/// a compromised plugin able to bypass the JS layer could still reach a LAN host on port 443.
#[cfg(target_os = "macos")]
pub fn profile(
    home: &Path,
    engine_dir: &Path,
    node_prefix: &Path,
    work_dir: &Path,
) -> Result<String, LnError> {
    let (h, e, n, w) = (
        quote(home)?,
        quote(engine_dir)?,
        quote(node_prefix)?,
        quote(work_dir)?,
    );
    Ok(format!(
        "(version 1)\n(allow default)\n\
         (deny file-write*)\n(allow file-write* (subpath \"/dev\") (subpath {w}))\n\
         (deny file-read* (subpath {h}))\n(allow file-read-metadata (subpath {h}))\n\
         (allow file-read* (subpath {e}) (subpath {n}) (subpath {w}))\n\
         (deny process-fork)\n\
         (deny network*)\n\
         (allow network-outbound (remote tcp \"*:443\"))\n\
         (allow network-outbound (literal \"/private/var/run/mDNSResponder\"))\n\
         (deny network-outbound (remote ip \"localhost:*\"))\n"
    ))
}

/// Runs `node engine.js <args…>` in the sandbox, feeding `stdin`, and returns stdout.
pub fn run(
    node: &Path,
    engine_dir: &Path,
    work_dir: &Path,
    args: &[&str],
    stdin: &str,
    timeout: Duration,
) -> Result<String, LnError> {
    std::fs::create_dir_all(work_dir)
        .map_err(|e| LnError::Io(format!("Dossier de travail inaccessible : {e}")))?;
    let job = Job {
        node,
        engine_dir,
        work_dir,
        args,
        stdin,
        timeout,
    };
    let (stdout, stderr) = job.spawn_isolated()?;
    if stdout.trim().is_empty() {
        return Err(LnError::Source(format!(
            "le moteur n’a rien renvoyé : {}",
            stderr.trim().chars().take(200).collect::<String>()
        )));
    }
    Ok(stdout)
}

pub(super) struct Job<'a> {
    pub node: &'a Path,
    pub engine_dir: &'a Path,
    pub work_dir: &'a Path,
    pub args: &'a [&'a str],
    pub stdin: &'a str,
    pub timeout: Duration,
}

pub(super) fn timed_out_error(timeout: Duration) -> LnError {
    LnError::Source(format!("délai dépassé ({} s)", timeout.as_secs()))
}

impl Job<'_> {
    #[cfg(not(any(target_os = "macos", windows)))]
    fn spawn_isolated(&self) -> Result<(String, String), LnError> {
        Err(LnError::SandboxMissing)
    }

    #[cfg(windows)]
    fn spawn_isolated(&self) -> Result<(String, String), LnError> {
        super::win_exec::run(self)
    }

    #[cfg(target_os = "macos")]
    fn spawn_isolated(&self) -> Result<(String, String), LnError> {
        let Job {
            node,
            engine_dir,
            work_dir,
            args,
            stdin,
            timeout,
        } = *self;
        let canon = |p: &Path| p.canonical().unwrap_or_else(|_| p.to_path_buf());
        let home = PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/var/empty".into()));
        let prefix = node.parent().and_then(Path::parent).unwrap_or(node);
        let prof = profile(
            &canon(&home),
            &canon(engine_dir),
            &canon(prefix),
            &canon(work_dir),
        )?;
        let mut child = Command::new(SANDBOX_EXEC)
            .arg("-p")
            .arg(prof)
            .arg(node)
            .arg("engine.js")
            .args(args)
            .current_dir(engine_dir)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", "/var/empty")
            .env("NODE_OPTIONS", "--max-old-space-size=512")
            .env(
                "NODE_EXTRA_CA_CERTS",
                engine_dir.join("certs/intermediaires.pem"),
            ) // public intermediates some sites forget to send; TLS stays verified
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| LnError::Io(format!("Lancement de Node impossible : {e}")))?;
        let mut sin = child.stdin.take().expect("piped");
        let input = stdin.to_string();
        std::thread::spawn(move || {
            let _ = sin.write_all(input.as_bytes());
        });
        let (out_t, err_t) = pump(child.stdout.take(), child.stderr.take());
        let start = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if start.elapsed() > timeout => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(timed_out_error(timeout));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(25)),
                Err(e) => return Err(LnError::Io(e.to_string())),
            }
        }
        Ok((
            out_t.join().unwrap_or_default(),
            err_t.join().unwrap_or_default(),
        ))
    }
}

/// Reads stdout (24 MB at most) and stderr (8 KB) on their own threads so the child never blocks on a full pipe.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) fn pump<O: Read + Send + 'static, E: Read + Send + 'static>(
    out: Option<O>,
    err: Option<E>,
) -> (
    std::thread::JoinHandle<String>,
    std::thread::JoinHandle<String>,
) {
    fn grab<R: Read + Send + 'static>(r: Option<R>, max: u64) -> std::thread::JoinHandle<String> {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(r) = r {
                let _ = r.take(max).read_to_end(&mut bytes);
            }
            String::from_utf8_lossy(&bytes).into_owned()
        })
    }
    (grab(out, MAX_OUTPUT), grab(err, 8192))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn profile_confines_writes_and_network() {
        let p = profile(
            Path::new("/Users/u"),
            Path::new("/app/tools/lnreader"),
            Path::new("/opt/homebrew/Cellar/node/24"),
            Path::new("/Users/u/Library/ln"),
        )
        .unwrap();
        assert!(p.contains("(deny file-write*)"));
        assert!(
            p.contains("(allow file-write* (subpath \"/dev\") (subpath \"/Users/u/Library/ln\"))")
        );
        assert!(p.contains("(deny file-read* (subpath \"/Users/u\"))"));
        assert!(p.contains("(deny network*)"));
        assert!(p.contains("(allow network-outbound (remote tcp \"*:443\"))"));
        assert!(!p.contains("tcp \"*:80\""));
        // loopback denial must come after the allow: the last matching rule wins
        assert!(
            p.rfind("(deny network-outbound (remote ip \"localhost:*\"))")
                > p.find("(allow network-outbound (remote tcp")
        );
        assert!(p.contains("(deny process-fork)"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn profile_escapes_paths_and_rejects_control_chars() {
        let p = profile(
            Path::new("/h"),
            Path::new("/e\"x"),
            Path::new("/n"),
            Path::new("/w"),
        )
        .unwrap();
        assert!(p.contains("\"/e\\\"x\""));
        assert!(profile(
            Path::new("/h"),
            Path::new("/e\n(allow default)"),
            Path::new("/n"),
            Path::new("/w")
        )
        .is_err());
    }

    /// The profile really denies what it says: runs `touch` / `cat` (exec only, no fork) under sandbox-exec.
    #[cfg(target_os = "macos")]
    #[test]
    fn profile_is_enforced_by_the_kernel() {
        if !Path::new(SANDBOX_EXEC).is_file() {
            return;
        }
        let base = std::env::temp_dir()
            .canonical()
            .unwrap()
            .join(format!("libris-ln-sbx-{}", std::process::id()));
        let (home, work, elsewhere) = (
            base.join("home"),
            base.join("home/work"),
            base.join("elsewhere"),
        );
        for d in [&work, &elsewhere] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(home.join("secret.txt"), "secret").unwrap();
        let prof = profile(&home, &base.join("engine"), Path::new("/usr"), &work).unwrap();
        let run = |bin: &str, target: &Path| {
            Command::new(SANDBOX_EXEC)
                .args(["-p", &prof, bin])
                .arg(target)
                .output()
                .unwrap()
                .status
                .success()
        };
        assert!(
            run("/usr/bin/touch", &work.join("ok")),
            "writing in the work dir must work"
        );
        assert!(
            !run("/usr/bin/touch", &elsewhere.join("nope")),
            "writing elsewhere must be denied"
        );
        assert!(
            !run("/usr/bin/touch", &home.join("nope")),
            "writing in the home must be denied"
        );
        assert!(
            !run("/bin/cat", &home.join("secret.txt")),
            "reading the home must be denied"
        );
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn missing_deps_is_a_french_error() {
        let d = std::env::temp_dir().join(format!("libris-ln-nodeps-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        if let Err(e) = check(&d) {
            let m = e.to_string();
            assert!(m.contains("npm ci") || m.contains("Node.js"), "{m}");
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}
