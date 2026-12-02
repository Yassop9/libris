//! Library migration: plan, start (blocking, progress polled from a file), status, folder picker.
use super::ApiResult;
use crate::config::AppConfig;
use crate::journal::{self, Detail, Status};
use crate::library::migrate::{self, Progress};
use crate::platform;
use serde::Deserialize;
use serde_json::json;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use tiny_http::{Method, Request};

static RUNNING: AtomicBool = AtomicBool::new(false);

pub(super) fn route(method: &Method, path: &str, request: &mut Request) -> Option<ApiResult> {
    Some(match (method, path) {
        (Method::Post, "/api/library/migrate/plan") => body(request).and_then(|r| plan(&r)),
        (Method::Post, "/api/library/migrate/start") => body(request).and_then(|r| start(&r)),
        (Method::Get, "/api/library/migrate/status") => status(),
        (Method::Post, "/api/library/migrate/choose") => choose(),
        _ => return None,
    })
}

#[derive(Deserialize)]
struct MigrateRequest {
    root_id: String,
    destination: String,
}

fn body(request: &mut Request) -> Result<MigrateRequest, String> {
    serde_json::from_str(&super::read_body(request)?).map_err(|e| e.to_string())
}

fn progress_file() -> Result<PathBuf, String> {
    Ok(super::data_dir()?.join("cache/migration.json"))
}

/// Resolves the request to (source, canonical destination), refusing overlaps with other sources.
fn resolve(request: &MigrateRequest) -> Result<(PathBuf, PathBuf), String> {
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let root = config
        .library_roots
        .iter()
        .find(|r| r.id == request.root_id)
        .ok_or("Dossier introuvable dans les sources configurées.")?;
    let protected: Vec<PathBuf> = config
        .library_roots
        .iter()
        .filter(|r| r.id != root.id)
        .map(|r| r.path.clone())
        .chain(config.vivlio_path.clone())
        .collect();
    let dest = migrate::validate(&root.path, &PathBuf::from(&request.destination), &protected)?;
    Ok((root.path.clone(), dest))
}

fn plan(request: &MigrateRequest) -> ApiResult {
    let (source, dest) = resolve(request)?;
    let plan = migrate::plan(&source, &dest)?;
    Ok(json!({"plan": plan, "destination": dest}))
}

fn start(request: &MigrateRequest) -> ApiResult {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return Err("Une migration est déjà en cours.".into());
    }
    let result = run(request);
    RUNNING.store(false, Ordering::SeqCst);
    result
}

fn run(request: &MigrateRequest) -> ApiResult {
    let (source, dest) = resolve(request)?;
    let file = progress_file()?;
    let mut progress = Progress {
        root_id: request.root_id.clone(),
        destination: dest.to_string_lossy().into_owned(),
        ..Default::default()
    };
    migrate::run(&source, &dest, &mut progress, &mut |p| {
        migrate::write_progress(&file, p)
    });

    if progress.state == "done" {
        let _lock = super::config_lock();
        let switched = AppConfig::load()
            .map_err(|e| e.to_string())
            .and_then(|mut config| {
                migrate::switch_root(&mut config.library_roots, &request.root_id, dest.clone())?;
                config.save().map_err(|e| e.to_string())
            });
        match switched {
            Ok(()) => progress.switched = true,
            Err(e) => {
                progress.state = "failed".into();
                progress.error = Some(format!("Copie terminée mais bascule impossible : {e}"));
            }
        }
    }
    migrate::write_progress(&file, &progress);
    log(&progress, &source);
    Ok(json!(progress))
}

fn log(progress: &Progress, source: &std::path::Path) {
    let Ok(dir) = super::data_dir() else { return };
    let (status, title) = if progress.switched {
        (Status::Success, "Bibliothèque déplacée")
    } else if progress.copied + progress.skipped > 0 {
        (Status::Partial, "Déplacement de bibliothèque incomplet")
    } else {
        (Status::Failure, "Déplacement de bibliothèque impossible")
    };
    let mut details: Vec<Detail> = progress
        .failed
        .iter()
        .take(50)
        .map(|f| Detail {
            path: f.path.clone(),
            outcome: "échec".into(),
            message: f.message.clone(),
        })
        .collect();
    details.push(Detail {
        path: source.to_string_lossy().into_owned(),
        outcome: "source".into(),
        message: format!(
            "Vers {} : {} copiés, {} déjà présents. Source conservée.",
            progress.destination, progress.copied, progress.skipped
        ),
    });
    let _ = journal::append(&dir, "migration bibliothèque", title, status, details);
}

fn status() -> ApiResult {
    match std::fs::read(progress_file()?) {
        Ok(bytes) => {
            let mut value: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            // A "running" file with no running migration means the app was closed mid-copy.
            if value["state"] == "running" && !RUNNING.load(Ordering::SeqCst) {
                value["state"] = json!("failed");
                value["error"] = json!(
                    "Migration interrompue. Relance-la : les fichiers déjà copiés seront reconnus."
                );
            }
            Ok(value)
        }
        Err(_) => Ok(json!({"state": "idle"})),
    }
}

fn choose() -> ApiResult {
    match platform::choose_folder().map_err(|e| e.to_string())? {
        Some(path) => Ok(json!({"path": path})),
        None => Ok(json!({"cancelled": true})),
    }
}
