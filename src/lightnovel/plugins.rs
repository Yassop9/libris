//! LNReader plugins are downloaded at runtime from the official LNReader repository (never bundled), as the
//! old Gestionnaire did. Each file's SHA-256 is recorded when it is installed and checked before every run,
//! so a plugin modified on disk afterwards is refused. The plugin source is trusted at download time only
//! because it comes from the official repository; execution is sandboxed anyway (see `sandbox.rs`).

use super::{curl, LnError, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

const CATALOG_URL: &str = "https://raw.githubusercontent.com/LNReader/lnreader-plugins/plugins/v3.0.0/.dist/plugins.min.json";
const OFFICIAL_PREFIX: &str = "https://raw.githubusercontent.com/lnreader/lnreader-plugins/";
const LANGUAGE: &str = "Français";
const HOSTS: [&str; 1] = ["raw.githubusercontent.com"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installed {
    pub id: String,
    pub name: String,
    pub site: String,
    pub version: String,
    pub sha256: String,
}

#[derive(Debug, Default, Serialize)]
pub struct UpdateReport {
    pub installed: usize,
    pub failed: Vec<String>,
}

pub fn is_plugin_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn is_official(url: &str) -> bool {
    url.to_lowercase().starts_with(OFFICIAL_PREFIX) && !url.contains("..")
}

/// Plugin file names such as `MassNovel[madara].js` carry brackets and parentheses: percent-encode them.
fn encode_url(url: &str) -> String {
    url.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~/:%".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

pub fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn manifest(dir: &Path) -> std::path::PathBuf {
    dir.join("installed.json")
}

/// Installed plugins; empty when nothing was downloaded yet.
pub fn list(dir: &Path) -> Vec<Installed> {
    std::fs::read(manifest(dir))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Plugin source, only if it still matches the hash recorded at install time.
pub fn read_verified(dir: &Path, id: &str) -> Result<Vec<u8>> {
    let entry = list(dir)
        .into_iter()
        .find(|p| p.id == id)
        .filter(|p| is_plugin_id(&p.id))
        .ok_or_else(|| LnError::Invalid(format!("Source inconnue : {id}")))?;
    let code = std::fs::read(dir.join(format!("{id}.js")))
        .map_err(|e| LnError::Io(format!("Plugin {id} illisible : {e}")))?;
    if sha256_hex(&code) != entry.sha256 {
        return Err(LnError::Invalid(format!("Le plugin {id} a été modifié depuis son installation : relance la mise à jour des plugins.")));
    }
    Ok(code)
}

fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    let part = path.with_extension("part");
    std::fs::write(&part, data)
        .and_then(|_| std::fs::rename(&part, path))
        .map_err(|e| LnError::Io(format!("Écriture de {} impossible : {e}", path.display())))
}

/// Downloads the French plugins listed by the official catalog. `fetch(url, max_bytes)` is injectable for tests.
pub fn update_with(
    dir: &Path,
    catalog_url: &str,
    fetch: &dyn Fn(&str, u64) -> Result<Vec<u8>>,
) -> Result<UpdateReport> {
    if !is_official(catalog_url) {
        return Err(LnError::Invalid(
            "Catalogue refusé : seul le dépôt officiel LNReader est accepté.".into(),
        ));
    }
    let all: Vec<serde_json::Value> = serde_json::from_slice(&fetch(catalog_url, 5 << 20)?)
        .map_err(|e| LnError::Source(format!("catalogue des plugins invalide : {e}")))?;
    let wanted: Vec<_> = all
        .iter()
        .filter(|p| {
            p["lang"]
                .as_str()
                .is_some_and(|l| l.trim_matches('\u{200e}') == LANGUAGE)
        })
        .collect();
    if wanted.is_empty() {
        return Err(LnError::Source(format!(
            "aucun plugin pour la langue « {LANGUAGE} » dans le catalogue"
        )));
    }
    std::fs::create_dir_all(dir)
        .map_err(|e| LnError::Io(format!("Dossier des plugins inaccessible : {e}")))?;
    let (mut kept, mut report) = (Vec::new(), UpdateReport::default());
    for p in wanted {
        let text = |k: &str| p[k].as_str().unwrap_or("").to_string();
        let (id, url) = (text("id"), encode_url(&text("url")));
        if !is_plugin_id(&id) || !is_official(&url) {
            report
                .failed
                .push(format!("{} (adresse hors du dépôt officiel)", text("name")));
            continue;
        }
        match fetch(&url, 2 << 20)
            .and_then(|code| write_atomic(&dir.join(format!("{id}.js")), &code).map(|_| code))
        {
            Ok(code) => kept.push(Installed {
                id,
                name: text("name"),
                site: text("site"),
                version: text("version"),
                sha256: sha256_hex(&code),
            }),
            Err(e) => report.failed.push(format!("{} ({e})", text("name"))),
        }
    }
    if kept.is_empty() {
        return Err(LnError::Source(format!(
            "aucun plugin installé : {}",
            report.failed.join("; ")
        )));
    }
    // The manifest comes last: a plugin is only usable once its hash is recorded.
    write_atomic(
        &manifest(dir),
        serde_json::to_string_pretty(&kept)
            .expect("serializable")
            .as_bytes(),
    )?;
    report.installed = kept.len();
    Ok(report)
}

pub fn update(dir: &Path) -> Result<UpdateReport> {
    update_with(dir, CATALOG_URL, &|url, max| {
        curl::get(url, &HOSTS, max, 60, None)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d =
            std::env::temp_dir().join(format!("libris-ln-plugins-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn catalog() -> String {
        let u =
            |id: &str| format!("{OFFICIAL_PREFIX}plugins/v3.0.0/.js/src/plugins/french/{id}.js");
        serde_json::json!([
            {"id":"alpha","name":"Alpha","site":"https://a.example","lang":"\u{200e}Français","version":"1.0.0","url":u("alpha")},
            {"id":"beta","name":"Beta","site":"https://b.example","lang":"English","version":"1.0.0","url":u("beta")},
            {"id":"evil","name":"Evil","site":"https://c.example","lang":"Français","version":"1.0.0","url":"https://evil.example/evil.js"},
            {"id":"../x","name":"Traversal","site":"https://d.example","lang":"Français","version":"1.0.0","url":u("x")}
        ])
        .to_string()
    }

    fn fetch(url: &str, _: u64) -> Result<Vec<u8>> {
        Ok(if url.ends_with("plugins.min.json") {
            catalog().into_bytes()
        } else {
            format!("// code of {url}").into_bytes()
        })
    }

    #[test]
    fn installs_only_official_french_plugins_with_a_hash() {
        let d = tmp("ok");
        let r = update_with(&d, CATALOG_URL, &fetch).unwrap();
        assert_eq!(r.installed, 1);
        assert_eq!(r.failed.len(), 2, "{:?}", r.failed);
        let l = list(&d);
        assert_eq!(
            l.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            ["alpha"]
        );
        assert!(read_verified(&d, "alpha").is_ok());
        assert!(!d.join("evil.js").exists() && !d.join("beta.js").exists());
        assert!(std::fs::read_dir(&d).unwrap().all(|e| !e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .ends_with(".part")));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn brackets_in_plugin_urls_are_encoded() {
        assert_eq!(
            encode_url("https://h/a/B[x](y z).js"),
            "https://h/a/B%5Bx%5D%28y%20z%29.js"
        );
    }

    #[test]
    fn tampered_or_unknown_plugins_are_refused() {
        let d = tmp("tamper");
        update_with(&d, CATALOG_URL, &fetch).unwrap();
        std::fs::write(d.join("alpha.js"), "process.exit()").unwrap();
        assert!(read_verified(&d, "alpha")
            .unwrap_err()
            .to_string()
            .contains("modifié"));
        assert!(read_verified(&d, "../alpha").is_err());
        assert!(read_verified(&d, "beta").is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn foreign_catalog_is_refused_and_network_error_installs_nothing() {
        let d = tmp("foreign");
        assert!(update_with(&d, "https://evil.example/plugins.json", &fetch).is_err());
        assert!(update_with(&d, CATALOG_URL, &|_, _| Err(LnError::Source(
            "HTTP 500".into()
        )))
        .is_err());
        assert!(list(&d).is_empty());
    }
}
