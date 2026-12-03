//! Duplicate report, logical overrides (hide / merge) and single-file import.
use crate::config::AppConfig;
use crate::device::detect::discover as discover_vivlio;
use crate::journal::{self, Detail, Status};
use crate::library::catalog::source_id;
use crate::library::{duplicates, import, overrides};
use serde::Deserialize;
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
        (Method::Post, "/api/library/merge") => super::read_body(request).and_then(fuse),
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
    // Only merges whose copies still exist are worth showing; one row per fusion.
    let title_of = |loc: &overrides::Locator| {
        catalog.items.iter().find_map(|item| {
            item.copies
                .iter()
                .any(|c| c.source_id == loc.source_id && c.relative_path == loc.relative_path)
                .then(|| item.title.clone())
        })
    };
    let mut merged: Vec<serde_json::Value> = Vec::new();
    let mut fused: Vec<&str> = Vec::new();
    for m in &current.merges {
        match m.id.as_deref() {
            Some(id) if fused.contains(&id) => {}
            Some(id) => {
                fused.push(id);
                let titles: Vec<String> = current
                    .merges
                    .iter()
                    .filter(|other| other.id.as_deref() == Some(id))
                    .filter_map(|other| title_of(&other.b))
                    .collect();
                if let Some(title) = title_of(&m.a).filter(|_| !titles.is_empty()) {
                    merged.push(
                        json!({"fusion_id": id, "title": title, "other_title": titles.join(" + ")}),
                    );
                }
            }
            None => {
                if let (Some(title), Some(other)) = (title_of(&m.a), title_of(&m.b)) {
                    merged.push(json!({"a": m.a, "b": m.b, "title": title, "other_title": other}));
                }
            }
        }
    }
    let mut groups: Vec<&crate::library::catalog::DuplicateInfo> = Vec::new();
    for info in catalog.items.iter().filter_map(|i| i.duplicates.as_ref()) {
        if !groups.iter().any(|g| g.group == info.group) {
            groups.push(info);
        }
    }
    Ok(json!({
        "mode": current.duplicate_mode,
        "groups": groups,
        "identical": found.identical,
        "same_volume": found.same_volume,
        "suggestions": duplicates::suggest(&catalog),
        "hidden": hidden,
        "merged": merged,
    }))
}

#[derive(Deserialize)]
struct FuseRequest {
    members: Vec<String>,
    principal: String,
    #[serde(default)]
    confirm_different: bool,
    #[serde(default)]
    confirm_progress: bool,
}

/// Merges several catalog entries under one principal. Answers `confirm` (with the progress of
/// every member) instead of merging when files or progress differ and the caller has not confirmed.
fn fuse(body: String) -> super::ApiResult {
    let request: FuseRequest =
        serde_json::from_str(&body).map_err(|e| format!("Requête invalide : {e}"))?;
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let vivlio = discover_vivlio(config.vivlio_path.as_deref());
    let catalog = super::library::locked_catalog(&config, vivlio.as_deref());
    let plan = duplicates::plan_merge(&catalog, &request.members, &request.principal)?;
    let missing: Vec<_> = plan
        .confirm
        .iter()
        .filter(|c| match c {
            duplicates::Confirm::DifferentFiles => !request.confirm_different,
            duplicates::Confirm::DifferentProgress => !request.confirm_progress,
        })
        .collect();
    if !missing.is_empty() {
        return Ok(json!({"confirm": missing, "members": plan.members}));
    }
    let path = overrides::path().ok_or("Dossier de configuration introuvable.")?;
    overrides::update(
        &path,
        overrides::Action::Fuse {
            id: crate::store::new_id(),
            lead: plan.lead,
            others: plan.others,
        },
    )?;
    Ok(json!({"merged": true, "members": plan.members}))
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
