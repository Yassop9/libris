//! Stopping the server Libris started: its process id is kept in `suwayomi.pid` (Libris data folder) and
//! checked against the process' command line before any signal, so a recycled id never hits another program.
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

pub const JAR: &str = "Suwayomi-Server.jar";

fn pid_file(dir: &Path) -> PathBuf {
    dir.join("suwayomi.pid")
}

pub fn record(dir: &Path, pid: u32) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    std::fs::write(pid_file(dir), pid.to_string()).map_err(|e| e.to_string())
}

fn recorded(dir: &Path) -> Option<u32> {
    std::fs::read_to_string(pid_file(dir))
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// Command line of a running process (empty when it does not exist or is a zombie).
fn command_line(pid: u32) -> String {
    let mut command;
    #[cfg(windows)]
    {
        command = Command::new("powershell");
        command.args([
            "-NoProfile",
            "-Command",
            &format!("(Get-CimInstance Win32_Process -Filter 'ProcessId={pid}').CommandLine"),
        ]);
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    }
    #[cfg(not(windows))]
    {
        command = Command::new("ps");
        command.args(["-o", "command=", "-p", &pid.to_string()]);
    }
    command
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

fn alive(pid: u32) -> bool {
    command_line(pid).contains(JAR)
}

/// True when the server Libris started is still running.
pub fn started_by_libris(dir: &Path) -> bool {
    recorded(dir).is_some_and(alive)
}

/// Asks the server to stop (SIGTERM / taskkill: the JVM closes its database), waits up to 20 s.
pub fn stop(dir: &Path) -> Result<String, String> {
    let Some(pid) = recorded(dir).filter(|p| alive(*p)) else {
        let _ = std::fs::remove_file(pid_file(dir));
        return Ok("Suwayomi n’a pas été lancé par Libris (ou déjà arrêté) : ferme-le depuis son propre menu.".into());
    };
    let signal = |force: bool| {
        #[cfg(windows)]
        {
            let mut c = Command::new("taskkill");
            c.args(["/PID", &pid.to_string(), "/T"]);
            if force {
                c.arg("/F");
            }
            std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
            let _ = c.output();
        }
        #[cfg(not(windows))]
        {
            let _ = force;
            let _ = Command::new("kill")
                .args(["-TERM", &pid.to_string()])
                .output();
        }
    };
    signal(false);
    let start = Instant::now();
    let mut forced = false;
    while start.elapsed() < Duration::from_secs(20) {
        if !alive(pid) {
            let _ = std::fs::remove_file(pid_file(dir));
            return Ok("Suwayomi est arrêté.".into());
        }
        // Windows console-less Java ignores the polite request: force after 8 s.
        if cfg!(windows) && !forced && start.elapsed() > Duration::from_secs(8) {
            forced = true;
            signal(true);
        }
        std::thread::sleep(Duration::from_millis(400));
    }
    Err("Suwayomi met du temps à s’arrêter ; réessaie dans un instant.".into())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_recycled_or_foreign_pid_is_never_signalled() {
        let dir = crate::store::test_dir("suwa-pid");
        // A real, unrelated process of ours: it must be left alone.
        record(&dir, std::process::id()).unwrap();
        assert!(!started_by_libris(&dir));
        let message = stop(&dir).unwrap();
        assert!(message.contains("pas été lancé par Libris"));
        assert!(!pid_file(&dir).exists(), "stale record is dropped");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A stand-in process whose command line names the jar really is stopped.
    #[test]
    fn a_recorded_server_is_stopped_with_sigterm() {
        let dir = crate::store::test_dir("suwa-pid-stop");
        let mut child = Command::new("sh")
            .args(["-c", "sleep 30; :", JAR])
            .spawn()
            .unwrap();
        record(&dir, child.id()).unwrap();
        assert!(started_by_libris(&dir));
        assert_eq!(stop(&dir).unwrap(), "Suwayomi est arrêté.");
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
