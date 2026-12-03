//! HTTPS GET through the system curl (`platform::curl`). Every hop (first URL and each redirect) is checked by `url_allowed`,
//! then its host is resolved here, rejected if any address is non-public, and curl is pinned to the
//! vetted address (`--resolve`) so a second DNS answer cannot redirect the request.
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, ToSocketAddrs};
use std::process::{Command, Stdio};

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

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(a == 0
        || a == 10
        || a == 127
        || a >= 240 // reserved + broadcast
        || (a == 100 && (64..128).contains(&b)) // CGNAT
        || (a == 169 && b == 254)
        || (a == 172 && (16..32).contains(&b))
        || (a == 192 && b == 168)
        || (a == 192 && b == 0 && c <= 2) // IETF protocol + TEST-NET-1
        || (a == 198 && (b == 18 || b == 19)) // benchmarking
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113)
        || ip.is_multicast())
}

/// True only for globally routable unicast addresses.
pub fn ip_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => public_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return public_v4(v4);
            }
            let s = v6.segments();
            let embedded = |hi: u16, lo: u16| {
                public_v4(Ipv4Addr::new(
                    (hi >> 8) as u8,
                    hi as u8,
                    (lo >> 8) as u8,
                    lo as u8,
                ))
            };
            !(v6.is_unspecified()
                || v6.is_loopback()
                || v6.is_multicast()
                || (s[0] & 0xfe00) == 0xfc00 // ULA
                || (s[0] & 0xffc0) == 0xfe80 // link-local
                || (s[0] == 0x2001 && s[1] == 0x0db8) // documentation
                || s[..6] == [0; 6] // IPv4-compatible
                || (s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] && !embedded(s[6], s[7])) // NAT64
                || (s[0] == 0x2002 && !embedded(s[1], s[2]))) // 6to4
        }
    }
}

/// Resolves `host`; fails unless every returned address is public. Returns the one to pin.
pub fn resolve_public(host: &str) -> Result<IpAddr, String> {
    let refused = || "adresse refusée (le site pointe vers un réseau privé)".to_string();
    let addrs: Vec<IpAddr> = (host, 443)
        .to_socket_addrs()
        .map_err(|_| "nom de site introuvable".to_string())?
        .map(|a| a.ip())
        .collect();
    if addrs.is_empty() || !addrs.iter().all(|a| ip_public(*a)) {
        return Err(refused());
    }
    Ok(addrs
        .iter()
        .copied()
        .find(IpAddr::is_ipv4)
        .unwrap_or(addrs[0]))
}

fn host_of(url: &str) -> String {
    let rest = url.strip_prefix("https://").unwrap_or("");
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    authority
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

pub fn get(url: &str, max: u64, timeout_s: u32, accept: &str) -> Result<Vec<u8>, String> {
    get_with_referer(url, max, timeout_s, accept, None)
}

/// Same checks as `get`, with a `Referer` header (some image hosts refuse requests without one).
pub fn get_with_referer(
    url: &str,
    max: u64,
    timeout_s: u32,
    accept: &str,
    referer: Option<&str>,
) -> Result<Vec<u8>, String> {
    let mut url = url.to_string();
    for _ in 0..MAX_HOPS {
        if !url_allowed(&url) {
            return Err("adresse refusée (HTTPS vers un site public uniquement)".into());
        }
        let host = host_of(&url);
        let ip = resolve_public(&host)?;
        let pin = match ip {
            IpAddr::V6(v6) => format!("{host}:443:[{v6}]"),
            IpAddr::V4(v4) => format!("{host}:443:{v4}"),
        };
        let mut child = Command::new(crate::platform::curl())
            .args([
                "-q",
                "--resolve",
                &pin,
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
                &format!("Accept: {accept}"),
            ])
            .args(["-w", "%{stderr}%{http_code} %{redirect_url}"])
            .args(referer.map_or_else(Vec::new, |r| vec!["-e", r]))
            .args(["--url", &url])
            .env_clear()
            .envs(crate::platform::essential_env())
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
    fn classifier_accepts_only_public_addresses() {
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        for ok in [
            "8.8.8.8",
            "1.1.1.1",
            "104.16.0.1",
            "172.15.0.1",
            "172.32.0.1",
            "100.63.0.1",
            "100.128.0.1",
            "2606:4700::1111",
            "::ffff:8.8.8.8",
            "2002:0808:0808::1",
        ] {
            assert!(ip_public(ip(ok)), "{ok}");
        }
        for bad in [
            "0.0.0.0",
            "0.1.2.3",
            "10.0.0.1",
            "127.0.0.1",
            "127.255.0.1",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "100.127.255.255",
            "224.0.0.1",
            "239.1.1.1",
            "255.255.255.255",
            "240.0.0.1",
            "192.0.2.1",
            "198.51.100.7",
            "203.0.113.9",
            "198.18.0.1",
            "::",
            "::1",
            "fe80::1",
            "febf::1",
            "fc00::1",
            "fd12:3456::1",
            "ff02::1",
            "2001:db8::1",
            "::ffff:127.0.0.1",
            "::ffff:10.1.2.3",
            "::ffff:192.168.0.1",
            "::ffff:169.254.169.254",
            "::7f00:1",
            "64:ff9b::7f00:1",
            "2002:7f00:1::1",
        ] {
            assert!(!ip_public(ip(bad)), "{bad}");
        }
    }

    #[test]
    fn resolution_rejects_local_names_and_literals() {
        for host in ["localhost", "ip6-localhost", "127.0.0.1", "0.0.0.0", "::1"] {
            assert!(resolve_public(host).is_err(), "{host}");
        }
        assert_eq!(
            host_of("https://API.Example.com:443/x?y"),
            "api.example.com"
        );
    }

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
