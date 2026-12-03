//! HTTPS-only downloads through the system curl (`platform::curl`), restricted to a list of allowed hosts.
//! Redirects are followed by hand so that every hop is checked against the list.

use super::{LnError, Result};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const AGENT: &str = "Libris/0.1 (lecteur personnel ; une requête à la fois)";

/// Host of an `https://` URL, lowercased; `None` for any other scheme or a URL with credentials.
pub fn https_host(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() || authority.contains('@') || authority.contains('\\') {
        return None;
    }
    let host = match authority.rsplit_once(':') {
        Some((h, port)) if port.chars().all(|c| c.is_ascii_digit()) => h,
        _ => authority,
    };
    Some(host.to_ascii_lowercase())
}

fn check(url: &str, hosts: &[&str]) -> Result<()> {
    match https_host(url) {
        Some(h)
            if hosts.contains(&h.as_str()) && !url.chars().any(|c| c.is_control() || c == ' ') =>
        {
            Ok(())
        }
        _ => Err(LnError::Invalid(format!(
            "Adresse refusée (hors des sites autorisés) : {}",
            url.chars().take(120).collect::<String>()
        ))),
    }
}

/// True for a Cloudflare / CAPTCHA interstitial. Such pages are reported, never bypassed.
pub fn is_bot_challenge(status: u32, head: &[u8]) -> bool {
    // A 200 that is not HTML (a plugin's JavaScript, an EPUB) may legitimately mention Cloudflare.
    if status == 200 && !head.trim_ascii_start().starts_with(b"<") {
        return false;
    }
    let t = String::from_utf8_lossy(&head[..head.len().min(4000)]).to_lowercase();
    t.contains("challenge-platform")
        || t.contains("just a moment")
        || t.contains("cf-chl")
        || (t.contains("captcha") && matches!(status, 403 | 429 | 503))
}

fn protected() -> LnError {
    LnError::Protected("Ce site est protégé par une vérification anti-robot : ouvre-le dans ton navigateur. Libris ne contourne pas cette protection.".into())
}

/// GETs `url` (at most `max` bytes). With `dest`, the body goes to `<dest>.part` and is renamed on success
/// (the returned body is then empty).
pub fn get(
    url: &str,
    hosts: &[&str],
    max: u64,
    timeout_s: u32,
    dest: Option<&Path>,
) -> Result<Vec<u8>> {
    if !crate::platform::curl().is_file() {
        return Err(LnError::CurlMissing);
    }
    let part: Option<PathBuf> = dest.map(|d| d.with_extension("epub.part"));
    let discard = || {
        if let Some(p) = &part {
            let _ = std::fs::remove_file(p);
        }
    };
    let mut url = url.to_string();
    for _ in 0..6 {
        check(&url, hosts)?;
        let out = part
            .as_ref()
            .map_or_else(|| "-".to_string(), |p| p.to_string_lossy().into_owned());
        let mut child = Command::new(crate::platform::curl())
            .args([
                "-q",
                "-sS",
                "--globoff",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "--max-time",
                &timeout_s.to_string(),
            ])
            .args([
                "--max-filesize",
                &max.to_string(),
                "-A",
                AGENT,
                "-H",
                "Accept-Language: fr",
            ])
            .args([
                "-w",
                "%{stderr}%{http_code} %{redirect_url}",
                "-o",
                &out,
                "--url",
                &url,
            ])
            .env_clear()
            .envs(crate::platform::essential_env())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| LnError::Io(format!("Lancement de curl impossible : {e}")))?;
        let mut body = Vec::new();
        let _ = child
            .stdout
            .take()
            .expect("piped")
            .take(max + 1)
            .read_to_end(&mut body);
        let mut err = String::new();
        let _ = child
            .stderr
            .take()
            .expect("piped")
            .take(4096)
            .read_to_string(&mut err);
        let success = child.wait().map(|s| s.success()).unwrap_or(false);
        // curl's own error message comes first; the `%{stderr}` trailer is the last line.
        let trailer = err.lines().last().unwrap_or("");
        let (code, redirect) = trailer.split_once(' ').unwrap_or((trailer, ""));
        let status: u32 = if success {
            code.trim().parse().unwrap_or(0)
        } else {
            0
        };
        if body.len() as u64 > max || status == 0 {
            discard();
            let why: String = err.trim().chars().take(160).collect();
            return Err(LnError::Source(format!(
                "téléchargement impossible : {why}"
            )));
        }
        if (300..400).contains(&status) && !redirect.trim().is_empty() {
            url = redirect.trim().to_string();
            continue;
        }
        let head = match &part {
            Some(p) => std::fs::File::open(p).ok().map(|f| {
                let mut h = Vec::new();
                let _ = f.take(4000).read_to_end(&mut h);
                h
            }),
            None => Some(body.clone()),
        }
        .unwrap_or_default();
        if status != 200 || is_bot_challenge(status, &head) {
            discard();
            return Err(if is_bot_challenge(status, &head) {
                protected()
            } else {
                LnError::Source(format!("le site a répondu {status}"))
            });
        }
        if let (Some(p), Some(d)) = (&part, dest) {
            std::fs::rename(p, d).map_err(|e| {
                LnError::Io(format!("Écriture de {} impossible : {e}", d.display()))
            })?;
        }
        return Ok(body);
    }
    discard();
    Err(LnError::Source("trop de redirections".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_https_hosts_pass() {
        assert_eq!(
            https_host("https://WWW.Yarashii.fr/x?y"),
            Some("www.yarashii.fr".into())
        );
        assert_eq!(
            https_host("https://ddl.yarashii.fr:443/a"),
            Some("ddl.yarashii.fr".into())
        );
        let hosts = ["www.yarashii.fr"];
        for bad in [
            "http://www.yarashii.fr/",
            "file:///etc/passwd",
            "https://www.yarashii.fr@evil.com/",
            "https://www.yarashii.fr\\@evil.com/",
            "//evil.com",
            "https://yarashii.fr.evil.com/",
            "https://www.yarashii.fr/a b",
        ] {
            assert!(check(bad, &hosts).is_err(), "{bad}");
        }
        assert!(check("https://www.yarashii.fr/a", &hosts).is_ok());
    }

    #[test]
    fn bot_challenges_are_detected() {
        assert!(is_bot_challenge(503, b"<title>Just a moment...</title>"));
        assert!(is_bot_challenge(403, b"please solve the CAPTCHA"));
        assert!(!is_bot_challenge(200, b"<html>ok</html>"));
        assert!(!is_bot_challenge(
            200,
            b"a captcha mention in a normal page"
        ));
        assert!(!is_bot_challenge(
            200,
            b"// detects cf-chl and 'Just a moment' pages\nconst x = 1;"
        ));
    }
}
