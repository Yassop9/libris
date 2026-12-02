//! Rakuyomi (KOReader plugin) settings: read state, add/remove source-list URLs with a backup first.
use super::transfer::fsops;
use serde::Serialize;
use serde_json::Value;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Serialize)]
pub struct State {
    pub settings_error: Option<String>,
    pub source_lists: Vec<String>,
    pub sources: Vec<String>,
    pub languages: Vec<String>,
    pub storage_path: Option<String>,
    pub storage_size_limit: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Add,
    Remove,
}

pub fn plugin_dir(vivlio: &Path) -> PathBuf {
    vivlio.join("applications/koreader/rakuyomi")
}

/// None when the plugin folder does not exist.
pub fn read(vivlio: &Path) -> Option<State> {
    let dir = plugin_dir(vivlio);
    if !dir.is_dir() {
        return None;
    }
    let mut sources: Vec<String> = fs::read_dir(dir.join("sources"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            e.file_name()
                .to_str()?
                .strip_suffix(".aix")
                .map(str::to_owned)
        })
        .collect();
    sources.sort();
    let mut state = State {
        settings_error: None,
        source_lists: vec![],
        sources,
        languages: vec![],
        storage_path: None,
        storage_size_limit: None,
    };
    match load(&dir.join("settings.json")) {
        Ok(settings) => {
            state.source_lists = list_urls(&settings);
            state.languages = settings["languages"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            let text = |key: &str| settings[key].as_str().map(str::to_owned);
            state.storage_path = text("storage_path");
            state.storage_size_limit = text("storage_size_limit");
        }
        Err(e) => state.settings_error = Some(e),
    }
    Some(state)
}

fn load(path: &Path) -> Result<Value, String> {
    let bytes = fs::read(path).map_err(|e| format!("settings.json illisible : {e}"))?;
    match serde_json::from_slice::<Value>(&bytes) {
        Ok(v) if v.is_object() => Ok(v),
        _ => Err("settings.json n’est pas un JSON valide : rien n’a été modifié.".into()),
    }
}

/// Entries are plain URLs or objects carrying a `url`.
fn entry_url(value: &Value) -> Option<&str> {
    value.as_str().or_else(|| value["url"].as_str())
}

fn list_urls(settings: &Value) -> Vec<String> {
    settings["source_lists"]
        .as_array()
        .map(|a| a.iter().filter_map(entry_url).map(str::to_owned).collect())
        .unwrap_or_default()
}

fn valid_url(url: &str) -> bool {
    url.starts_with("https://")
        && url.ends_with(".json")
        && !url.contains(|c: char| c.is_whitespace() || c == '"')
}

/// Edits `source_lists` in settings.json. Backs the file up to
/// `<vivlio>/Libris/rakuyomi-sauvegarde/<timestamp>/` first, then replaces it atomically.
pub fn update_source_list(vivlio: &Path, action: Action, url: &str) -> Result<State, String> {
    let url = url.trim();
    if !valid_url(url) {
        return Err("Adresse invalide : il faut une adresse https se terminant par .json.".into());
    }
    let settings_path = plugin_dir(vivlio).join("settings.json");
    let mut settings = load(&settings_path)?;
    let mut lists: Vec<Value> = settings["source_lists"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let present = lists.iter().any(|e| entry_url(e) == Some(url));
    match (action, present) {
        (Action::Add, true) => return Err("Ce catalogue est déjà dans la liste.".into()),
        (Action::Remove, false) => return Err("Ce catalogue n’est pas dans la liste.".into()),
        (Action::Add, false) => lists.push(Value::String(url.into())),
        (Action::Remove, true) => lists.retain(|e| entry_url(e) != Some(url)),
    }
    settings["source_lists"] = Value::Array(lists);
    // Serialise and re-parse before touching the device so we never write broken JSON.
    let text = serde_json::to_string_pretty(&settings).map_err(|e| e.to_string())?;
    serde_json::from_str::<Value>(&text).map_err(|e| e.to_string())?;

    backup(vivlio, &settings_path)?;
    let tmp = settings_path.with_extension("json.tmp");
    let write = || -> std::io::Result<()> {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(&tmp, &settings_path)
    };
    write().map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Écriture impossible : {e}. L’ancien fichier est intact.")
    })?;
    read(vivlio).ok_or_else(|| "Dossier Rakuyomi introuvable.".into())
}

fn backup(vivlio: &Path, settings: &Path) -> Result<PathBuf, String> {
    let base = vivlio.join("Libris/rakuyomi-sauvegarde");
    fs::create_dir_all(&base).map_err(|e| format!("Sauvegarde impossible : {e}"))?;
    let stamp = fsops::timestamp();
    // create_dir fails if the folder exists, so two edits in one second never overwrite a backup.
    for n in 0..100 {
        let dir = base.join(if n == 0 {
            stamp.clone()
        } else {
            format!("{stamp}-{n}")
        });
        if fs::create_dir(&dir).is_ok() {
            let copy = dir.join("settings.json");
            fs::copy(settings, &copy).map_err(|e| format!("Sauvegarde impossible : {e}"))?;
            return Ok(copy);
        }
    }
    Err("Sauvegarde impossible : dossier de sauvegarde indisponible.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vivlio(settings: &str) -> PathBuf {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let v = std::env::temp_dir().join(format!("libris-raku-{}-{n}", std::process::id()));
        let dir = plugin_dir(&v);
        fs::create_dir_all(dir.join("sources")).unwrap();
        fs::write(dir.join("sources/multi.webtoon.aix"), "x").unwrap();
        fs::write(dir.join("settings.json"), settings).unwrap();
        v
    }

    const OLD: &str = r#"{"source_lists":["https://a.example/index.json"],"languages":["fr"],"storage_size_limit":"3 GB"}"#;

    #[test]
    fn reads_settings_and_sources() {
        let v = vivlio(OLD);
        let s = read(&v).unwrap();
        assert_eq!(s.source_lists, ["https://a.example/index.json"]);
        assert_eq!(
            (s.sources, s.languages),
            (vec!["multi.webtoon".to_string()], vec!["fr".to_string()])
        );
        assert!(read(Path::new("/nonexistent-libris")).is_none());
        fs::remove_dir_all(v).unwrap();
    }

    #[test]
    fn add_and_remove_back_up_first_and_keep_other_keys() {
        let v = vivlio(OLD);
        let url = "https://b.example/list.json";
        let s = update_source_list(&v, Action::Add, url).unwrap();
        assert_eq!(s.source_lists.len(), 2);
        let saved: Value =
            serde_json::from_slice(&fs::read(plugin_dir(&v).join("settings.json")).unwrap())
                .unwrap();
        assert_eq!(saved["storage_size_limit"], "3 GB");
        let backups: Vec<_> = fs::read_dir(v.join("Libris/rakuyomi-sauvegarde"))
            .unwrap()
            .flatten()
            .collect();
        assert_eq!(backups.len(), 1);
        let old = fs::read_to_string(backups[0].path().join("settings.json")).unwrap();
        assert_eq!(old, OLD);
        assert!(update_source_list(&v, Action::Add, url).is_err());
        let s = update_source_list(&v, Action::Remove, url).unwrap();
        assert_eq!(s.source_lists, ["https://a.example/index.json"]);
        assert!(!plugin_dir(&v).join("settings.json.tmp").exists());
        fs::remove_dir_all(v).unwrap();
    }

    #[test]
    fn invalid_json_and_bad_urls_are_refused_without_writing() {
        let v = vivlio("{ not json");
        assert!(update_source_list(&v, Action::Add, "https://b.example/l.json").is_err());
        assert_eq!(
            fs::read_to_string(plugin_dir(&v).join("settings.json")).unwrap(),
            "{ not json"
        );
        assert!(!v.join("Libris").exists());
        assert!(read(&v).unwrap().settings_error.is_some());
        fs::write(plugin_dir(&v).join("settings.json"), OLD).unwrap();
        assert!(update_source_list(&v, Action::Add, "http://b.example/l.json").is_err());
        assert!(update_source_list(&v, Action::Add, "https://b.example/l.txt").is_err());
        fs::remove_dir_all(v).unwrap();
    }
}
