//! Installation, mise à jour, désinstallation et restauration des plugins KOReader.
//!
//! Activer ou désactiver un plugin est un réglage de KOReader : rien ici n'écrit
//! `settings.reader.lua`.
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

type Result<T> = std::result::Result<T, String>;

const MAX_ARCHIVE: u64 = 80 * 1024 * 1024;
const MAX_ENTRIES: usize = 5000;
const HOSTS: [&str; 5] = [
    "github.com",
    "api.github.com",
    "codeload.github.com",
    "objects.githubusercontent.com",
    // GitHub now serves release assets from here.
    "release-assets.githubusercontent.com",
];
// "-YYYYMMDD-HHMMSS"
const STAMP_LEN: usize = 16;

#[derive(Debug, Clone, Copy, Serialize)]
pub struct KnownPlugin {
    /// Dossier du plugin, ex. `bookends.koplugin`.
    pub name: &'static str,
    pub repo: &'static str,
    pub description: &'static str,
}

pub const KNOWN_PLUGINS: &[KnownPlugin] = &[
    KnownPlugin {
        name: "readinginsights.koplugin",
        repo: "peterboda236/readinginsights.koplugin",
        description:
            "Statistiques détaillées : temps, pages, calendrier, séries de jours, objectif annuel.",
    },
    KnownPlugin {
        name: "readingstreak.koplugin",
        repo: "advokatb/readingstreak.koplugin",
        description: "Jours consécutifs de lecture (doublon de Reading insights).",
    },
    KnownPlugin {
        name: "resumemarker.koplugin",
        repo: "birosrichard/resumemarker.koplugin",
        description: "Repère « je me suis arrêté ici » dans la marge (EPUB, FB2, MOBI).",
    },
    KnownPlugin {
        name: "readingruler.koplugin",
        repo: "syakhisk/readingruler.koplugin",
        description: "Règle de lecture qui suit la ligne en cours.",
    },
    KnownPlugin {
        name: "chapter_summariser.koplugin",
        repo: "kar1walsh/chapter_summariser.koplugin",
        description:
            "Résumés de chapitres par IA (Gemini, clé API requise ; doublon de KOAssistant).",
    },
    KnownPlugin {
        name: "koassistant.koplugin",
        repo: "zeeyado/koassistant.koplugin",
        description:
            "Assistant IA pendant la lecture : expliquer, résumer, X-Ray des personnages et lieux.",
    },
    KnownPlugin {
        name: "ankiviewer.koplugin",
        repo: "omer-faruq/ankiviewer.koplugin",
        description: "Réviser des cartes Anki (.apkg) sur la liseuse.",
    },
    KnownPlugin {
        name: "highlightsync.koplugin",
        repo: "gitalexcampos/highlightsync.koplugin",
        description: "Synchronise surlignages, notes et signets via WebDAV ou Dropbox (bêta).",
    },
    KnownPlugin {
        name: "backup.koplugin",
        repo: "ultimatejimmy/backup.koplugin",
        description:
            "Sauvegarde des réglages, de la progression, des statistiques et des annotations.",
    },
    KnownPlugin {
        name: "bookshelf.koplugin",
        repo: "AndyHazz/bookshelf.koplugin",
        description: "Bibliothèque en étagères : accueil, collections, séries.",
    },
    KnownPlugin {
        name: "bookcard.koplugin",
        repo: "peterboda236/bookcard.koplugin",
        description:
            "Fiche du livre en cours (temps, rythme, série), utilisable en écran de veille.",
    },
    KnownPlugin {
        name: "bookends.koplugin",
        repo: "AndyHazz/bookends.koplugin",
        description: "Informations configurables en haut et en bas de page pendant la lecture.",
    },
    KnownPlugin {
        name: "appearance.koplugin",
        repo: "Euphoriyy/appearance.koplugin",
        description: "Apparence : polices de l'interface, couleurs, thèmes.",
    },
];

pub fn find_known(name: &str) -> Option<&'static KnownPlugin> {
    KNOWN_PLUGINS.iter().find(|plugin| plugin.name == name)
}

#[derive(Debug, Serialize)]
pub struct InstallReport {
    pub name: String,
    pub version: Option<String>,
    pub sha256: String,
    /// Identifiant de la sauvegarde de l'ancienne version, s'il y en avait une.
    pub backup_id: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Backup {
    pub id: String,
    pub plugin: String,
    /// Horodatage UTC `YYYYMMDD-HHMMSS`.
    pub created: String,
    pub version: Option<String>,
}

fn plugins_dir(root: &Path) -> PathBuf {
    root.join("plugins")
}

/// `<device>/applications/koreader` -> `<device>/Libris/plugins-sauvegarde`.
fn backup_root(root: &Path) -> Result<PathBuf> {
    let device = root
        .parent()
        .and_then(Path::parent)
        .ok_or("Racine KOReader invalide : impossible de situer la liseuse.")?;
    Ok(device.join("Libris").join("plugins-sauvegarde"))
}

/// Copies KOReader's `settings.reader.lua` and `settings` folder before any plugin change.
pub fn backup_koreader_settings(koreader_root: &Path) -> Result<PathBuf> {
    let device = backup_root(koreader_root)?;
    let target = device
        .parent()
        .ok_or("Racine KOReader invalide.")?
        .join("reglages-koreader-sauvegarde")
        .join(super::transfer::fsops::timestamp());
    fs::create_dir_all(&target).map_err(|e| format!("Sauvegarde des réglages impossible : {e}"))?;
    let file = koreader_root.join("settings.reader.lua");
    if file.is_file() {
        fs::copy(&file, target.join("settings.reader.lua")).map_err(|e| e.to_string())?;
    }
    let folder = koreader_root.join("settings");
    if folder.is_dir() {
        super::sidecar::copy_tree(&folder, &target.join("settings")).map_err(|e| e.to_string())?;
    }
    Ok(target)
}

fn check_plugin_name(name: &str) -> Result<()> {
    let ok = name.ends_with(".koplugin")
        && !name.starts_with('.')
        && !name.contains("..")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    ok.then_some(())
        .ok_or_else(|| format!("Nom de plugin invalide : {name}"))
}

pub fn install_or_update(
    koreader_root: &Path,
    plugin: &KnownPlugin,
    archive_path: &Path,
) -> Result<InstallReport> {
    check_plugin_name(plugin.name)?;
    let plugins = plugins_dir(koreader_root);
    if !plugins.is_dir() {
        return Err("Dossier plugins introuvable : la liseuse est-elle branchée ?".into());
    }
    backup_koreader_settings(koreader_root)?;
    let size = fs::metadata(archive_path)
        .map_err(|e| format!("Archive illisible : {e}"))?
        .len();
    if size > MAX_ARCHIVE {
        return Err("Archive trop volumineuse : refusée.".into());
    }
    let bytes = fs::read(archive_path).map_err(|e| format!("Archive illisible : {e}"))?;
    let sha256: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();

    // Extract next to the target (same volume) under a name KOReader ignores.
    let staging = plugins.join(format!(".{}.libris-tmp", plugin.name));
    let _ = fs::remove_dir_all(&staging);
    let result = extract_plugin(&bytes, &staging).and_then(|()| {
        let backup_id = if plugins.join(plugin.name).exists() {
            Some(move_to_backup(koreader_root, plugin.name)?.id)
        } else {
            None
        };
        fs::rename(&staging, plugins.join(plugin.name))
            .map_err(|e| format!("Installation impossible : {e}"))?;
        Ok(backup_id)
    });
    let _ = fs::remove_dir_all(&staging);
    let backup_id = result?;

    let version = read_version(&plugins.join(plugin.name));
    let message = format!(
        "{} installé. Redémarrez KOReader pour le charger ; l'activation se règle dans KOReader (Outils > Plugins).{}",
        plugin.name,
        if backup_id.is_some() { " L'ancienne version est sauvegardée." } else { "" }
    );
    Ok(InstallReport {
        name: plugin.name.into(),
        version,
        sha256,
        backup_id,
        message,
    })
}

/// Validates the whole archive, then extracts the plugin folder into `dest`.
fn extract_plugin(bytes: &[u8], dest: &Path) -> Result<()> {
    let mut zip = zip::ZipArchive::new(io::Cursor::new(bytes))
        .map_err(|_| "Archive illisible ou corrompue.".to_string())?;
    if zip.len() > MAX_ENTRIES {
        return Err("Archive refusée : trop de fichiers.".into());
    }
    let mut names = Vec::new();
    let mut declared: u64 = 0;
    for i in 0..zip.len() {
        let file = zip.by_index_raw(i).map_err(|e| e.to_string())?;
        let raw = file.name().to_owned();
        if raw.starts_with('/') || raw.contains('\\') || raw.split('/').any(|p| p == "..") {
            return Err(format!("Chemin dangereux dans l'archive : {raw}"));
        }
        if file.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000) {
            return Err(format!("Lien symbolique refusé : {raw}"));
        }
        declared = declared.saturating_add(file.size());
        names.push(raw);
    }
    if declared > MAX_ARCHIVE {
        return Err("Archive refusée : contenu décompressé trop volumineux.".into());
    }

    // Plugin root = a folder (depth <= 1) holding _meta.lua and main.lua; prefer `*.koplugin`.
    let has = |name: &str| names.iter().any(|n| n == name);
    let mut candidates: Vec<String> = names
        .iter()
        .filter_map(|n| n.strip_suffix("_meta.lua"))
        .filter(|prefix| {
            prefix.is_empty() || (prefix.ends_with('/') && prefix.matches('/').count() <= 2)
        })
        .filter(|prefix| has(&format!("{prefix}main.lua")))
        .map(str::to_owned)
        .collect();
    candidates.sort_by_key(|p| (!p.trim_end_matches('/').ends_with(".koplugin"), p.len()));
    let prefix = candidates
        .into_iter()
        .next()
        .ok_or("Ce n'est pas un plugin KOReader : _meta.lua ou main.lua absent.")?;

    fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let mut budget = MAX_ARCHIVE;
    for i in 0..zip.len() {
        let mut file = zip.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = file.name().strip_prefix(prefix.as_str()).map(str::to_owned) else {
            continue;
        };
        if rel.is_empty() {
            continue;
        }
        let target = dest.join(&rel);
        if file.is_dir() {
            fs::create_dir_all(&target).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut out = fs::File::create(&target).map_err(|e| e.to_string())?;
        // Declared sizes can lie: enforce the budget on the real stream.
        let copied =
            io::copy(&mut (&mut file).take(budget + 1), &mut out).map_err(|e| e.to_string())?;
        if copied > budget {
            return Err("Archive refusée : contenu décompressé trop volumineux.".into());
        }
        budget -= copied;
    }
    Ok(())
}

fn read_version(plugin_dir: &Path) -> Option<String> {
    let meta = fs::read_to_string(plugin_dir.join("_meta.lua")).ok()?;
    super::plugins::lua_string_field(&meta, "version")
}

pub fn uninstall(koreader_root: &Path, name: &str) -> Result<Backup> {
    check_plugin_name(name)?;
    if !plugins_dir(koreader_root).join(name).is_dir() {
        return Err(format!("{name} n'est pas installé."));
    }
    backup_koreader_settings(koreader_root)?;
    move_to_backup(koreader_root, name)
}

fn move_to_backup(koreader_root: &Path, name: &str) -> Result<Backup> {
    let src = plugins_dir(koreader_root).join(name);
    let version = read_version(&src);
    let root = backup_root(koreader_root)?;
    fs::create_dir_all(&root).map_err(|e| format!("Dossier de sauvegarde inaccessible : {e}"))?;
    let mut secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let (id, created) = loop {
        let created = format_stamp(secs);
        let id = format!("{name}-{created}");
        if !root.join(&id).exists() {
            break (id, created);
        }
        secs += 1;
    };
    fs::rename(&src, root.join(&id)).map_err(|e| format!("Sauvegarde impossible : {e}"))?;
    Ok(Backup {
        id,
        plugin: name.into(),
        created,
        version,
    })
}

pub fn list_backups(koreader_root: &Path) -> Result<Vec<Backup>> {
    let root = backup_root(koreader_root)?;
    let entries = match fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.to_string()),
    };
    let mut backups: Vec<Backup> = entries
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir())
        .filter_map(|e| {
            let id = e.file_name().to_str()?.to_owned();
            let (plugin, created) = split_id(&id)?;
            Some(Backup {
                version: read_version(&e.path()),
                plugin,
                created,
                id,
            })
        })
        .collect();
    backups.sort_by(|a, b| b.created.cmp(&a.created).then(a.plugin.cmp(&b.plugin)));
    Ok(backups)
}

/// The stamp has a fixed length, so names containing `_` or `-` split unambiguously.
fn split_id(id: &str) -> Option<(String, String)> {
    let cut = id.len().checked_sub(STAMP_LEN)?;
    let (name, stamp) = id.split_at_checked(cut)?;
    let stamp = stamp.strip_prefix('-')?;
    let valid = stamp.len() == 15
        && stamp.bytes().enumerate().all(|(i, b)| {
            if i == 8 {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        });
    (valid && check_plugin_name(name).is_ok()).then(|| (name.to_owned(), stamp.to_owned()))
}

pub fn restore_backup(koreader_root: &Path, id: &str) -> Result<InstallReport> {
    let (name, _) = split_id(id).ok_or("Identifiant de sauvegarde invalide.")?;
    let src = backup_root(koreader_root)?.join(id);
    if !src.is_dir() {
        return Err("Sauvegarde introuvable.".into());
    }
    let plugins = plugins_dir(koreader_root);
    if !plugins.is_dir() {
        return Err("Dossier plugins introuvable : la liseuse est-elle branchée ?".into());
    }
    backup_koreader_settings(koreader_root)?;
    let backup_id = if plugins.join(&name).exists() {
        Some(move_to_backup(koreader_root, &name)?.id)
    } else {
        None
    };
    fs::rename(&src, plugins.join(&name)).map_err(|e| format!("Restauration impossible : {e}"))?;
    Ok(InstallReport {
        version: read_version(&plugins.join(&name)),
        message: format!("{name} restauré. Redémarrez KOReader pour le recharger."),
        sha256: String::new(),
        backup_id,
        name,
    })
}

fn format_stamp(secs: u64) -> String {
    // Civil-from-days (Howard Hinnant), UTC.
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

// ---- Téléchargement (curl du système, GitHub uniquement) ----

fn check_url(url: &str) -> Result<()> {
    let host = url
        .strip_prefix("https://")
        .and_then(|r| r.split(['/', '?', '#']).next());
    match host {
        Some(h) if HOSTS.contains(&h) => Ok(()),
        _ => Err(format!(
            "Source refusée (GitHub uniquement) : {}",
            url.chars().take(100).collect::<String>()
        )),
    }
}

/// GET with manual redirects so every hop is checked against the host allowlist.
fn fetch(url: &str, out: &Path) -> Result<()> {
    let mut url = url.to_owned();
    for _ in 0..5 {
        check_url(&url)?;
        let output = Command::new(crate::platform::curl())
            .args([
                "-sS",
                "--max-time",
                "60",
                "--proto",
                "=https",
                "--max-filesize",
            ])
            .arg(MAX_ARCHIVE.to_string())
            .args([
                "-A",
                "Libris",
                "-H",
                "Accept: application/vnd.github+json",
                "-o",
            ])
            .arg(out)
            .args(["-w", "%{http_code} %{redirect_url}", &url])
            .output()
            .map_err(|e| format!("curl introuvable : {e}"))?;
        if !output.status.success() {
            return Err(format!(
                "GitHub injoignable : {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        let report = String::from_utf8_lossy(&output.stdout).into_owned();
        let (code, redirect) = report.split_once(' ').unwrap_or((&report, ""));
        match code {
            "200" => return Ok(()),
            "301" | "302" | "303" | "307" | "308" if !redirect.is_empty() => {
                url = redirect.to_owned()
            }
            other => return Err(format!("GitHub a répondu {other}.")),
        }
    }
    Err("Trop de redirections.".into())
}

/// Downloads the latest release zip (or the default-branch zipball when there is none).
pub fn download_release(repo: &str) -> Result<PathBuf> {
    let valid = repo.split_once('/').is_some_and(|(owner, name)| {
        [owner, name].iter().all(|p| {
            !p.is_empty()
                && !p.starts_with('.')
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        })
    });
    if !valid {
        return Err(format!("Dépôt invalide : {repo}"));
    }
    let nonce = crate::store::new_id();
    let dir = std::env::temp_dir().join(format!("libris-plugin-{nonce}"));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let result = download_into(repo, &dir);
    if result.is_err() {
        let _ = fs::remove_dir_all(&dir);
    }
    result
}

fn download_into(repo: &str, dir: &Path) -> Result<PathBuf> {
    let json_path = dir.join("meta.json");
    let read_json = |path: &Path| -> Result<serde_json::Value> {
        serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|_| "Réponse GitHub illisible.".to_string())
    };
    let stem = repo
        .split('/')
        .nth(1)
        .unwrap_or_default()
        .split('.')
        .next()
        .unwrap_or_default()
        .to_lowercase();
    let mut url = None;
    // A 404 here simply means "no release": fall back to the default branch.
    if fetch(
        &format!("https://api.github.com/repos/{repo}/releases/latest"),
        &json_path,
    )
    .is_ok()
    {
        let release = read_json(&json_path)?;
        let mut zips: Vec<(&str, &str)> = release["assets"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| Some((a["name"].as_str()?, a["browser_download_url"].as_str()?)))
            .filter(|(name, _)| name.ends_with(".zip"))
            .collect();
        zips.sort_by_key(|(name, _)| (!name.to_lowercase().contains(&stem), name.to_owned()));
        url = zips
            .first()
            .map(|(_, u)| (*u).to_owned())
            .or_else(|| release["zipball_url"].as_str().map(str::to_owned));
    }
    let url = match url {
        Some(url) => url,
        None => {
            fetch(&format!("https://api.github.com/repos/{repo}"), &json_path)?;
            let branch = read_json(&json_path)?["default_branch"]
                .as_str()
                .unwrap_or("main")
                .to_owned();
            format!("https://codeload.github.com/{repo}/zip/refs/heads/{branch}")
        }
    };
    let archive = dir.join("plugin.zip");
    fetch(&url, &archive)?;
    Ok(archive)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const PLUGIN: KnownPlugin = KnownPlugin {
        name: "my_plug-in.koplugin",
        repo: "a/b",
        description: "",
    };

    struct Device(PathBuf);
    impl Device {
        fn new() -> Self {
            let nonce = crate::store::new_id();
            let dir = std::env::temp_dir().join(format!("libris-install-{nonce}"));
            fs::create_dir_all(dir.join("applications/koreader/plugins")).unwrap();
            Device(dir)
        }
        fn root(&self) -> PathBuf {
            self.0.join("applications/koreader")
        }
        fn zip(&self, name: &str, files: &[(&str, &str)]) -> PathBuf {
            let path = self.0.join(name);
            let mut writer = zip::ZipWriter::new(fs::File::create(&path).unwrap());
            for (file, body) in files {
                writer
                    .start_file(*file, zip::write::SimpleFileOptions::default())
                    .unwrap();
                writer.write_all(body.as_bytes()).unwrap();
            }
            writer.finish().unwrap();
            path
        }
    }
    impl Drop for Device {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn good(device: &Device, version: &str) -> PathBuf {
        let meta = format!("return {{ name = \"my_plug-in\", version = \"{version}\" }}");
        device.zip(
            &format!("{version}.zip"),
            &[
                ("repo-main/_meta.lua", &meta),
                ("repo-main/main.lua", "return 1"),
                ("repo-main/sub/x.lua", "x"),
            ],
        )
    }

    #[test]
    fn installs_from_github_style_archive() {
        let d = Device::new();
        let report = install_or_update(&d.root(), &PLUGIN, &good(&d, "1.0")).unwrap();
        assert_eq!(report.version.as_deref(), Some("1.0"));
        assert!(report.backup_id.is_none());
        assert!(d
            .root()
            .join("plugins/my_plug-in.koplugin/sub/x.lua")
            .is_file());
        assert!(!d
            .root()
            .join("plugins/.my_plug-in.koplugin.libris-tmp")
            .exists());
    }

    #[test]
    fn update_backs_up_and_restore_round_trips_with_underscores() {
        let d = Device::new();
        install_or_update(&d.root(), &PLUGIN, &good(&d, "1.0")).unwrap();
        let report = install_or_update(&d.root(), &PLUGIN, &good(&d, "2.0")).unwrap();
        let backups = list_backups(&d.root()).unwrap();
        assert_eq!(backups.len(), 1);
        assert_eq!(backups[0].plugin, "my_plug-in.koplugin");
        assert_eq!(backups[0].version.as_deref(), Some("1.0"));
        assert_eq!(report.backup_id.as_deref(), Some(backups[0].id.as_str()));
        assert!(d
            .0
            .join("Libris/plugins-sauvegarde")
            .join(&backups[0].id)
            .is_dir());

        let restored = restore_backup(&d.root(), &backups[0].id).unwrap();
        assert_eq!(restored.version.as_deref(), Some("1.0"));
        // The replaced 2.0 is itself backed up.
        let after = list_backups(&d.root()).unwrap();
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].version.as_deref(), Some("2.0"));
    }

    #[test]
    fn uninstall_moves_instead_of_deleting() {
        let d = Device::new();
        install_or_update(&d.root(), &PLUGIN, &good(&d, "1.0")).unwrap();
        let backup = uninstall(&d.root(), PLUGIN.name).unwrap();
        assert!(!d.root().join("plugins/my_plug-in.koplugin").exists());
        assert!(d
            .0
            .join("Libris/plugins-sauvegarde")
            .join(&backup.id)
            .join("main.lua")
            .is_file());
        assert!(uninstall(&d.root(), PLUGIN.name).is_err());
        restore_backup(&d.root(), &backup.id).unwrap();
        assert!(d
            .root()
            .join("plugins/my_plug-in.koplugin/main.lua")
            .is_file());
    }

    #[test]
    fn refuses_malicious_or_invalid_archives() {
        let d = Device::new();
        let ok = [("p.koplugin/_meta.lua", "x"), ("p.koplugin/main.lua", "x")];
        let mut traversal = ok.to_vec();
        traversal.push(("p.koplugin/../../evil.lua", "x"));
        let mut absolute = ok.to_vec();
        absolute.push(("/etc/evil.lua", "x"));
        let no_main = [("p.koplugin/_meta.lua", "x")];
        for (i, files) in [traversal, absolute, no_main.to_vec()].iter().enumerate() {
            let zip = d.zip(&format!("bad{i}.zip"), files);
            assert!(
                install_or_update(&d.root(), &PLUGIN, &zip).is_err(),
                "case {i}"
            );
        }
        fs::write(d.0.join("junk.zip"), b"not a zip").unwrap();
        assert!(install_or_update(&d.root(), &PLUGIN, &d.0.join("junk.zip")).is_err());
        assert!(!d.0.join("evil.lua").exists());
        assert_eq!(fs::read_dir(d.root().join("plugins")).unwrap().count(), 0);
    }

    #[test]
    fn rejects_unsafe_names_ids_and_hosts() {
        let d = Device::new();
        let bad = KnownPlugin {
            name: "../x.koplugin",
            ..PLUGIN
        };
        assert!(install_or_update(&d.root(), &bad, &good(&d, "1")).is_err());
        assert!(restore_backup(&d.root(), "../x.koplugin-20200101-000000").is_err());
        assert!(check_url("https://evil.example/x").is_err());
        assert!(check_url("http://github.com/x").is_err());
        assert!(check_url("https://github.com.evil.io/x").is_err());
        assert!(check_url("https://codeload.github.com/a/b/zip/refs/heads/main").is_ok());
        assert_eq!(format_stamp(0), "19700101-000000");
        assert_eq!(format_stamp(1_700_000_000), "20231114-221320");
    }
}
