//! HTTPS GET through `/usr/bin/curl`. Every hop (first URL and each redirect) is checked by `url_allowed`.
//! Limit: the check is on the host name; a public name resolving to a private address is not detected.
use std::io::Read;
use std::process::{Command, Stdio};

const CURL: &str = "/usr/bin/curl";
const AGENT: &str = "Libris/0.1 (connecteur personnel)";
const MAX_HOPS: usize = 5;

/// Public DNS names only: no IP literal, no single-label or local-network name.
pub fn host_allowed(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    let last = labels.last().copied().unwrap_or("");
    host.len() <= 253
        && labels.len() >= 2
        && host
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
        && labels
            .iter()
            .all(|l| !l.is_empty() && !l.starts_with('-') && !l.ends_with('-'))
        // Numeric forms such as 127.1 or 2130706433 are IP literals in disguise.
        && !last.bytes().all(|b| b.is_ascii_digit())
        && !last.starts_with("0x")
        && ![
            "local", "localhost", "internal", "lan", "home", "corp", "intranet", "test", "invalid",
            "arpa",
        ]
        .contains(&last)
}

/// Plain `https://host[:443]/…` URL on an allowed host. Also the redirect-hop check.
pub fn url_allowed(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    if url.len() > 2000 || url.chars().any(|c| c.is_control() || c == ' ' || c == '\\') {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains(['@', '[']) {
        return false;
    }
    let host = match authority.split_once(':') {
        Some((host, "443")) => host,
        Some(_) => return false,
        None => authority,
    };
    host_allowed(&host.to_ascii_lowercase())
}

pub fn get(url: &str, max: u64, timeout_s: u32) -> Result<Vec<u8>, String> {
    let mut url = url.to_string();
    for _ in 0..MAX_HOPS {
        if !url_allowed(&url) {
            return Err("adresse refusée (HTTPS vers un site public uniquement)".into());
        }
        let mut child = Command::new(CURL)
            .args([
                "-q",
                "-sS",
                "--globoff",
                "--proto",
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
                "Accept: application/json",
            ])
            .args(["-w", "%{stderr}%{http_code} %{redirect_url}", "--url", &url])
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("curl introuvable : {e}"))?;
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
        let ok = child.wait().map(|s| s.success()).unwrap_or(false);
        let trailer = err.lines().last().unwrap_or("");
        let (code, redirect) = trailer.split_once(' ').unwrap_or((trailer, ""));
        let status: u32 = if ok {
            code.trim().parse().unwrap_or(0)
        } else {
            0
        };
        if status == 0 || body.len() as u64 > max {
            let why: String = err.trim().chars().take(120).collect();
            return Err(format!("requête impossible : {why}"));
        }
        if (300..400).contains(&status) && !redirect.trim().is_empty() {
            url = redirect.trim().to_string();
            continue;
        }
        return if status == 200 {
            Ok(body)
        } else {
            Err(format!("le site a répondu {status}"))
        };
    }
    Err("trop de redirections".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_public_hosts_pass_including_redirect_hops() {
        for ok in [
            "https://openlibrary.org/search.json?q=a",
            "https://API.example.com:443/x",
        ] {
            assert!(url_allowed(ok), "{ok}");
        }
        for bad in [
            "http://openlibrary.org/",
            "https://localhost/x",
            "https://127.0.0.1/x",
            "https://2130706433/x",
            "https://127.1/x",
            "https://[::1]/x",
            "https://intranet/x",
            "https://printer.local/x",
            "https://a.internal/x",
            "https://user@openlibrary.org/",
            "https://openlibrary.org:8443/",
            "https://openlibrary.org/a b",
            "file:///etc/passwd",
            "https://192.168.1.10/x",
        ] {
            assert!(!url_allowed(bad), "{bad}");
        }
    }
}
