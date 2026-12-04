//! Whole-library views for the home page: what is new on the Mac compared with the reader,
//! and where the disk space goes.
use crate::config::AppConfig;
use crate::device::detect::discover as discover_vivlio;
use crate::library::{news, storage};
use serde_json::json;
use std::path::PathBuf;
use tiny_http::{Method, Request};

pub(super) fn route(
    method: &Method,
    path: &str,
    _request: &mut Request,
) -> Option<super::ApiResult> {
    Some(match (method, path) {
        (Method::Get, "/api/library/news") => news_report(),
        (Method::Get, "/api/library/storage") => storage_report(),
        _ => return None,
    })
}

fn news_report() -> super::ApiResult {
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let vivlio = discover_vivlio(config.vivlio_path.as_deref());
    let catalog = super::library::locked_catalog(&config, vivlio.as_deref());
    let found = news::compute(&catalog);
    // Chapters downloaded by Suwayomi that the library does not hold yet (a failure only hides this part).
    let suwayomi = match super::suwayomi::downloads_with_flags(&config, &catalog) {
        Ok(Some((_, chapters))) => json!({
            "configured": true,
            "new": chapters.iter().filter(|(_, new)| *new).count(),
            "total": chapters.len(),
        }),
        Ok(None) => json!({"configured": false}),
        Err(error) => json!({"configured": true, "error": error}),
    };
    Ok(json!({
        "device_connected": vivlio.is_some(),
        "safe": found.safe,
        "ambiguous": found.ambiguous,
        "only_on_reader": found.only_on_reader,
        "suwayomi": suwayomi,
    }))
}

fn storage_report() -> super::ApiResult {
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let vivlio = discover_vivlio(config.vivlio_path.as_deref());
    let catalog = super::library::locked_catalog(&config, vivlio.as_deref());
    let mut places: Vec<_> = config
        .library_roots
        .iter()
        .flat_map(|r| {
            std::iter::once((r.name.clone(), r.path.clone())).chain(storage::linked_places(&r.path))
        })
        .collect();
    if let Some(path) = &vivlio {
        places.push(("Vivlio".to_owned(), path.clone()));
    }
    // The computer's own disk, unless a library folder already lives on it.
    if let Some(data) = crate::config::config_path()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
    {
        places.push(("Cet ordinateur".to_owned(), data));
    }
    let (heaviest, heaviest_on_reader) = storage::heaviest(&catalog, 8);
    Ok(json!({
        "disks": storage::disks(&places),
        "heaviest": heaviest,
        "heaviest_on_reader": heaviest_on_reader,
    }))
}
