use crate::config::AppConfig;
use crate::device::detect::{discover as discover_vivlio, is_vivlio_root, status as device_status};
use crate::device::plugins::list_plugins;
use crate::platform;
use serde_json::json;
use tiny_http::{Method, Request};

pub(super) fn route(
    method: &Method,
    path: &str,
    _request: &mut Request,
) -> Option<super::ApiResult> {
    Some(match (method, path) {
        (Method::Get, "/api/device") => device(),
        (Method::Get, "/api/device/plugins") => device_plugins(),
        (Method::Post, "/api/device/select") => select_device(),
        _ => return None,
    })
}

fn device() -> Result<serde_json::Value, String> {
    let config = AppConfig::load().map_err(|error| error.to_string())?;
    Ok(json!(device_status(config.vivlio_path.as_deref())))
}

fn device_plugins() -> Result<serde_json::Value, String> {
    let config = AppConfig::load().map_err(|error| error.to_string())?;
    let Some(path) = discover_vivlio(config.vivlio_path.as_deref()) else {
        return Ok(json!({"connected":false,"plugins":[]}));
    };
    let plugins =
        list_plugins(&path.join("applications/koreader")).map_err(|error| error.to_string())?;
    Ok(json!({"connected":true,"plugins":plugins}))
}

fn select_device() -> Result<serde_json::Value, String> {
    let _config = super::config_lock();
    let Some(path) = platform::choose_folder().map_err(|error| error.to_string())? else {
        return Ok(json!({"cancelled":true}));
    };
    if !is_vivlio_root(&path) {
        return Err("Ce dossier ne ressemble pas à une Vivlio : les dossiers Livres et applications/koreader sont requis.".into());
    }
    let mut config = AppConfig::load().map_err(|error| error.to_string())?;
    config.vivlio_path = Some(path.canonicalize().map_err(|error| error.to_string())?);
    config.save().map_err(|error| error.to_string())?;
    Ok(json!(device_status(config.vivlio_path.as_deref())))
}
