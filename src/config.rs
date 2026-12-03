use crate::library::{LibraryRoot, RootKind};
use crate::platform::Canonical;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub library_roots: Vec<LibraryRoot>,
    pub vivlio_path: Option<PathBuf>,
    pub suwayomi_url: Option<String>,
    pub suwayomi_downloads: Option<PathBuf>,
    pub epub_optim: crate::epub::options::Settings,
}

impl AppConfig {
    pub fn load() -> io::Result<Self> {
        let path = config_path()?;
        match fs::read(&path) {
            Ok(contents) => {
                serde_json::from_slice(crate::store::without_bom(&contents)).map_err(invalid_config)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    pub fn save(&self) -> io::Result<()> {
        save_to(&config_path()?, self)
    }
}

pub fn config_path() -> io::Result<PathBuf> {
    // An isolated profile (tests, CI smoke runs, demos) never touches the user's real data.
    if let Some(dir) = std::env::var_os("LIBRIS_DATA_DIR").filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(dir).join("config.json"));
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "Dossier utilisateur introuvable.")
        })?;

    #[cfg(target_os = "macos")]
    let base = home.join("Library/Application Support/Libris");
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join("AppData/Roaming"))
        .join("Libris");
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"))
        .join("libris");

    Ok(base.join("config.json"))
}

pub fn save_to(path: &Path, config: &AppConfig) -> io::Result<()> {
    let parent = path.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Chemin de configuration invalide.",
        )
    })?;
    fs::create_dir_all(parent)?;
    let temporary = path.with_extension("json.tmp");
    let contents = serde_json::to_vec_pretty(config).map_err(invalid_config)?;
    fs::write(&temporary, contents)?;
    fs::rename(temporary, path)
}

fn invalid_config(error: serde_json::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

impl Default for AppConfig {
    fn default() -> Self {
        let local = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .map(|home| home.join("Mangas"))
            .filter(|path| path.is_dir())
            .and_then(|path| path.canonical().ok())
            .map(|path| LibraryRoot::from_path(path, RootKind::Local));
        Self {
            library_roots: local.into_iter().collect(),
            vivlio_path: None,
            suwayomi_url: None,
            suwayomi_downloads: None,
            epub_optim: Default::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{save_to, AppConfig};
    use crate::library::{LibraryRoot, RootKind};
    use std::fs;
    use std::path::PathBuf;

    #[test]
    fn configuration_round_trips_atomically() {
        let nonce = crate::store::new_id();
        let dir = std::env::temp_dir().join(format!("libris-config-{nonce}"));
        let path = dir.join("config.json");
        let config = AppConfig {
            library_roots: vec![LibraryRoot {
                id: "test-root".into(),
                name: "Livres".into(),
                path: PathBuf::from("/tmp/livres"),
                kind: RootKind::External,
            }],
            vivlio_path: Some(PathBuf::from("/Volumes/Vivlio")),
            suwayomi_url: None,
            suwayomi_downloads: Some(PathBuf::from("/tmp/dl")),
            epub_optim: Default::default(),
        };

        save_to(&path, &config).unwrap();
        let restored: AppConfig = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(restored.library_roots.len(), 1);
        assert_eq!(restored.library_roots[0].name, "Livres");
        assert_eq!(restored.vivlio_path, config.vivlio_path);
        assert_eq!(restored.suwayomi_downloads, config.suwayomi_downloads);

        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn old_config_without_suwayomi_fields_still_loads() {
        let old = r#"{"library_roots":[],"vivlio_path":"/Volumes/Vivlio"}"#;
        let config: AppConfig = serde_json::from_str(old).unwrap();
        assert!(config.suwayomi_url.is_none() && config.suwayomi_downloads.is_none());
        assert!(config.vivlio_path.is_some());
    }
}
