//! Duplicate report, logical overrides (hide / merge) and single-file import.
use crate::config::AppConfig;
use crate::device::detect::discover as discover_vivlio;
use crate::journal::{self, Detail, Status};
use crate::library::catalog::source_id;
use crate::library::{duplicates, import, overrides};
use serde_json::json;
use std::collections::HashMap;
use tiny_http::{Method, Request};

pub(super) fn route(
    method: &Method,
    path: &str,
    request: &mut Request,
) -> Option<super::ApiResult> {
    Some(match (method, path) {
        (Method::Get, "/api/library/duplicates") => report(),
        (Method::Post, "/api/library/overrides") => {
            super::read_body(request).and_then(update_overrides)
        }
        (Method::Post, "/api/library/import") => import_file(request),
        _ => return None,
    })
}

fn report() -> super::ApiResult {
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let vivlio = discover_vivlio(config.vivlio_path.as_deref());
    let catalog = super::library::locked_catalog(&config, vivlio.as_deref());
    let roots: HashMap<_, _> = config
        .library_roots
        .iter()
        .map(|root| (source_id(&root.path), root.path.clone()))
        .collect();
    let found = duplicates::find(&catalog, &roots);
    let current = overrides::load();
    let names: HashMap<_, _> = catalog
        .sources
        .iter()
        .map(|s| (s.source_id.as_str(), s.name.as_str()))
        .collect();
    let hidden: Vec<_> = current
        .hidden
        .iter()
        .map(|l| json!({"source_id": l.source_id, "source_name": names.get(l.source_id.as_str()), "relative_path": l.relative_path}))
        .collect();
    // Only merges whose two copies still exist are worth showing.
    let title_of = |loc: &overrides::Locator| {
        catalog.items.iter().find_map(|item| {
            item.copies
                .iter()
                .any(|c| c.source_id == loc.source_id && c.relative_path == loc.relative_path)
                .then(|| item.title.clone())
        })
    };
    let merged: Vec<_> = current
        .merges
        .iter()
        .filter_map(|m| Some(json!({"a": m.a, "b": m.b, "title": title_of(&m.a)?, "other_title": title_of(&m.b)?})))
        .collect();
    Ok(json!({
        "identical": found.identical,
        "same_volume": found.same_volume,
        "merge_candidates": found.merge_candidates,
        "hidden": hidden,
        "merged": merged,
    }))
}

fn update_overrides(body: String) -> super::ApiResult {
    let action: overrides::Action =
        serde_json::from_str(&body).map_err(|e| format!("Requête invalide : {e}"))?;
    let path = overrides::path().ok_or("Dossier de configuration introuvable.")?;
    overrides::update(&path, action)?;
    Ok(json!({"ok": true}))
}

fn import_file(request: &mut Request) -> super::ApiResult {
    let url = request.url().to_owned();
    let name = super::query_param(&url, "name").ok_or("Nom de fichier manquant.")?;
    let root_id = super::query_param(&url, "root_id").ok_or("Dossier de destination manquant.")?;
    import::check_name(&name)?;
    if request
        .body_length()
        .is_some_and(|n| n as u64 > import::MAX_BYTES)
    {
        return Err("Fichier trop volumineux (2 Go maximum).".into());
    }
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let root = config
        .library_roots
        .iter()
        .find(|root| root.id == root_id)
        .ok_or("Dossier de bibliothèque introuvable.")?;
    let result = import::import(&root.path, &name, request.as_reader(), import::MAX_BYTES);
    let (status, detail) = match &result {
        Ok(done) => (
            Status::Success,
            Detail {
                path: done.relative_path.to_string_lossy().into_owned(),
                outcome: if done.skipped { "Skipped" } else { "Imported" }.into(),
                message: if done.skipped {
                    "Déjà dans la bibliothèque."
                } else {
                    "Importé."
                }
                .into(),
            },
        ),
        Err(message) => (
            Status::Failure,
            Detail {
                path: name.clone(),
                outcome: "Failed".into(),
                message: message.clone(),
            },
        ),
    };
    if let Ok(data) = super::data_dir() {
        let _ = journal::append(&data, "import", &name, status, vec![detail]);
    }
    let done = result?;
    Ok(json!({"relative_path": done.relative_path, "skipped": done.skipped, "root_id": root.id}))
}
