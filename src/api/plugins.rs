//! KOReader plugin management: catalog of known plugins, install/update, uninstall, backups.
use crate::config::AppConfig;
use crate::device::detect::discover as discover_vivlio;
use crate::device::plugin_install::{
    download_release, find_known, install_or_update, list_backups, restore_backup, uninstall,
    KnownPlugin, KNOWN_PLUGINS,
};
use crate::device::plugins::{list_plugins, InstalledPlugin};
use crate::device::rakuyomi;
use crate::journal::{self, Detail, Status};
use serde::Deserialize;
use serde_json::json;
use std::path::PathBuf;
use tiny_http::{Method, Request};

pub(super) fn route(
    method: &Method,
    path: &str,
    request: &mut Request,
) -> Option<super::ApiResult> {
    Some(match (method, path) {
        (Method::Get, "/api/device/plugins") => plugins(),
        (Method::Get, "/api/device/plugins/catalog") => catalog(),
        (Method::Get, "/api/device/plugins/backups") => backups(),
        (Method::Post, "/api/device/plugins/install") => {
            body::<NameRequest>(request).and_then(|r| install(&r.name))
        }
        (Method::Post, "/api/device/plugins/uninstall") => {
            body::<NameRequest>(request).and_then(|r| remove(&r.name))
        }
        (Method::Post, "/api/device/plugins/enable") => {
            body::<EnableRequest>(request).and_then(|r| enable(&r.name, r.enabled))
        }
        (Method::Get, "/api/device/rakuyomi") => rakuyomi_state(),
        (Method::Post, "/api/device/rakuyomi/settings") => {
            body::<RakuyomiRequest>(request).and_then(|r| rakuyomi_update(&r))
        }
        (Method::Post, "/api/device/plugins/restore") => {
            body::<IdRequest>(request).and_then(|r| restore(&r.id))
        }
        _ => return None,
    })
}

#[derive(Deserialize)]
struct NameRequest {
    name: String,
}

#[derive(Deserialize)]
struct EnableRequest {
    /// Plugin name without the `.koplugin` suffix.
    name: String,
    enabled: bool,
}

#[derive(Deserialize)]
struct IdRequest {
    id: String,
}

fn body<T: for<'de> Deserialize<'de>>(request: &mut Request) -> Result<T, String> {
    let text = super::read_body(request)?;
    serde_json::from_str(&text).map_err(|error| error.to_string())
}

fn koreader_root() -> Result<Option<PathBuf>, String> {
    let config = AppConfig::load().map_err(|error| error.to_string())?;
    Ok(discover_vivlio(config.vivlio_path.as_deref())
        .map(|path| path.join("applications/koreader")))
}

fn connected_root() -> Result<PathBuf, String> {
    koreader_root()?.ok_or_else(|| "La liseuse n’est pas branchée.".to_string())
}

fn plugins() -> super::ApiResult {
    let Some(root) = koreader_root()? else {
        return Ok(json!({"connected":false,"plugins":[]}));
    };
    let plugins = list_plugins(&root).map_err(|error| error.to_string())?;
    Ok(json!({"connected":true,"plugins":plugins}))
}

/// `_meta.lua` names omit the `.koplugin` folder suffix that `KNOWN_PLUGINS` carries.
fn catalog_entry(known: &KnownPlugin, installed: &[InstalledPlugin]) -> serde_json::Value {
    let key = known.name.trim_end_matches(".koplugin");
    let found = installed.iter().find(|plugin| plugin.name == key);
    json!({
        "name": known.name,
        "repo": known.repo,
        "description": known.description,
        "installed": found.is_some(),
        "version": found.and_then(|plugin| plugin.version.clone()),
        "enabled": found.map(|plugin| plugin.enabled),
    })
}

fn catalog() -> super::ApiResult {
    let Some(root) = koreader_root()? else {
        return Ok(json!({"connected":false,"plugins":[]}));
    };
    let installed = list_plugins(&root).map_err(|error| error.to_string())?;
    let plugins: Vec<_> = KNOWN_PLUGINS
        .iter()
        .map(|known| catalog_entry(known, &installed))
        .collect();
    Ok(json!({"connected":true,"plugins":plugins}))
}

fn backups() -> super::ApiResult {
    let Some(root) = koreader_root()? else {
        return Ok(json!({"connected":false,"backups":[]}));
    };
    Ok(json!({"connected":true,"backups":list_backups(&root)?}))
}

fn log(title: String, status: Status, path: &str, message: &str) {
    let detail = Detail {
        path: path.into(),
        outcome: if status == Status::Success {
            "ok"
        } else {
            "échec"
        }
        .into(),
        message: message.into(),
    };
    if let Ok(dir) = super::data_dir() {
        let _ = journal::append(&dir, "extension", &title, status, vec![detail]);
    }
}

fn install(name: &str) -> super::ApiResult {
    let plugin = find_known(name).ok_or("Extension inconnue.")?;
    let root = connected_root()?;
    let result = download_release(plugin.repo).and_then(|archive| {
        let report = install_or_update(&root, plugin, &archive);
        // The download lives in its own temp folder.
        if let Some(dir) = archive.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
        report
    });
    let title = format!("Installation de {}", plugin.name);
    match result {
        Ok(report) => {
            log(title, Status::Success, plugin.name, &report.message);
            Ok(json!(report))
        }
        Err(message) => {
            log(title, Status::Failure, plugin.name, &message);
            Err(message)
        }
    }
}

fn remove(name: &str) -> super::ApiResult {
    let plugin = find_known(name).ok_or("Extension inconnue.")?;
    let root = connected_root()?;
    let title = format!("Désinstallation de {}", plugin.name);
    match uninstall(&root, plugin.name) {
        Ok(backup) => {
            log(
                title,
                Status::Success,
                plugin.name,
                "Sauvegardée avant suppression.",
            );
            Ok(json!({"backup":backup}))
        }
        Err(message) => {
            log(title, Status::Failure, plugin.name, &message);
            Err(message)
        }
    }
}

fn enable(name: &str, enabled: bool) -> super::ApiResult {
    let root = connected_root()?;
    let title = format!(
        "{} de {name}",
        if enabled {
            "Activation"
        } else {
            "Désactivation"
        }
    );
    match crate::device::plugins::set_enabled(&root, name, enabled) {
        Ok(()) => {
            log(
                title,
                Status::Success,
                name,
                "Réglages KOReader sauvegardés avant le changement.",
            );
            Ok(json!({"name": name, "enabled": enabled}))
        }
        Err(message) => {
            log(title, Status::Failure, name, &message);
            Err(message)
        }
    }
}

fn restore(id: &str) -> super::ApiResult {
    let root = connected_root()?;
    let title = format!("Restauration de {id}");
    match restore_backup(&root, id) {
        Ok(report) => {
            log(title, Status::Success, id, &report.message);
            Ok(json!(report))
        }
        Err(message) => {
            log(title, Status::Failure, id, &message);
            Err(message)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed(name: &str, version: &str) -> InstalledPlugin {
        InstalledPlugin {
            name: name.into(),
            enabled: false,
            repository: None,
            version: Some(version.into()),
            description: None,
        }
    }

    #[test]
    fn catalog_entry_matches_meta_name_without_suffix() {
        let known = &KNOWN_PLUGINS[0];
        let key = known.name.trim_end_matches(".koplugin");
        let entry = catalog_entry(known, &[installed(key, "1.2")]);
        assert_eq!(entry["installed"], true);
        assert_eq!(entry["version"], "1.2");
        assert_eq!(entry["enabled"], false);
        let entry = catalog_entry(known, &[installed("autre", "1")]);
        assert_eq!(entry["installed"], false);
        assert!(entry["version"].is_null());
    }
}

#[derive(Deserialize)]
struct RakuyomiRequest {
    /// "add" or "remove" a source-list URL.
    action: String,
    url: String,
}

fn rakuyomi_state() -> super::ApiResult {
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let Some(vivlio) = discover_vivlio(config.vivlio_path.as_deref()) else {
        return Ok(json!({"present": false, "connected": false}));
    };
    Ok(match rakuyomi::read(&vivlio) {
        Some(state) => json!({"present": true, "connected": true, "state": state}),
        None => json!({"present": false, "connected": true}),
    })
}

fn rakuyomi_update(request: &RakuyomiRequest) -> super::ApiResult {
    let action = match request.action.as_str() {
        "add" => rakuyomi::Action::Add,
        "remove" => rakuyomi::Action::Remove,
        _ => return Err("Action inconnue.".into()),
    };
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let vivlio = discover_vivlio(config.vivlio_path.as_deref())
        .ok_or_else(|| "La liseuse n’est pas branchée.".to_string())?;
    let result = rakuyomi::update_source_list(&vivlio, action, &request.url);
    if let Ok(dir) = super::data_dir() {
        let (status, outcome, message) = match &result {
            Ok(_) => (Status::Success, "réussi", String::new()),
            Err(e) => (Status::Failure, "échec", e.clone()),
        };
        let verb = if action == rakuyomi::Action::Add {
            "ajouté"
        } else {
            "retiré"
        };
        let _ = journal::append(
            &dir,
            "réglages Rakuyomi",
            &format!("Catalogue Rakuyomi {verb}"),
            status,
            vec![Detail {
                path: request.url.clone(),
                outcome: outcome.into(),
                message,
            }],
        );
    }
    Ok(json!({"present": true, "connected": true, "state": result?}))
}
