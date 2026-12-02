use crate::config::AppConfig;
use crate::device::detect::discover as discover_vivlio;
use serde_json::json;
use tiny_http::{Method, Request};

pub(super) fn route(
    method: &Method,
    path: &str,
    _request: &mut Request,
) -> Option<super::ApiResult> {
    Some(match (method, path) {
        (Method::Get, "/api/stats") => statistics(),
        _ => return None,
    })
}

fn statistics() -> Result<serde_json::Value, String> {
    let config = AppConfig::load().map_err(|error| error.to_string())?;
    let Some(path) = discover_vivlio(config.vivlio_path.as_deref()) else {
        return Ok(
            json!({"available":false,"message":"Branche la Vivlio pour lire les statistiques KOReader."}),
        );
    };
    let source = path.join("applications/koreader/settings/statistics.sqlite3");
    if !source.is_file() {
        return Ok(
            json!({"available":false,"message":"Aucune base de statistiques KOReader trouvée sur la liseuse."}),
        );
    }
    let config_path = crate::config::config_path().map_err(|error| error.to_string())?;
    let cache = config_path
        .parent()
        .ok_or("Dossier de configuration introuvable.")?
        .join("cache/koreader-statistics.sqlite3");
    let mut snapshot = crate::stats::koreader::read_snapshot(&source, &cache)
        .map_err(|error| format!("Lecture des statistiques impossible : {error}"))?;
    link_stats_to_works(
        &mut snapshot,
        &super::library::locked_catalog(&config, Some(&path)),
        &path.join("applications/koreader"),
    );
    Ok(json!({"available":true,"stats":snapshot}))
}

pub(super) fn link_stats_to_works(
    snapshot: &mut crate::stats::summary::StatsSnapshot,
    catalog: &crate::library::catalog::LibraryCatalog,
    koreader_root: &std::path::Path,
) {
    use std::collections::HashMap;
    let fingerprints = crate::device::progress::sidecar_fingerprints(koreader_root);
    let mut by_path = HashMap::new();
    let mut by_name = HashMap::new();
    for item in &catalog.items {
        for copy in &item.copies {
            by_path.insert(copy.relative_path.clone(), item.id.as_str());
            if let Some(name) = copy.relative_path.file_name() {
                by_name.insert(name.to_string_lossy().to_lowercase(), item.id.as_str());
            }
        }
    }
    for book in &mut snapshot.books {
        let Some(path) = fingerprints.get(&book.md5) else {
            continue;
        };
        let by_file_name = || {
            let name = path.file_name()?.to_string_lossy().to_lowercase();
            by_name.get(&name).copied()
        };
        book.work_id = by_path
            .get(path)
            .copied()
            .or_else(by_file_name)
            .map(str::to_owned);
    }
}
