//! EPUB optimisation for KOReader: settings, preview, manual optimisation (copy or replacement
//! with a restorable backup of the original), restoration.
use crate::config::AppConfig;
use crate::epub::backup;
use crate::epub::options::{self, Options, Settings};
use crate::epub::Outcome;
use crate::jobs::{self, FileState};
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
    let body = |request: &mut Request| super::read_body(request);
    Some(match (method, path) {
        (Method::Get, "/api/epub/settings") => settings(),
        (Method::Post, "/api/epub/settings") => body(request)
            .and_then(|b| parse(&b))
            .and_then(save_settings),
        (Method::Post, "/api/epub/preview") => {
            body(request).and_then(|b| parse(&b)).and_then(preview)
        }
        (Method::Post, "/api/epub/optimize") => {
            body(request).and_then(|b| parse(&b)).and_then(optimize)
        }
        (Method::Get, "/api/epub/backups") => list_backups(),
        (Method::Post, "/api/epub/restore") => {
            body(request).and_then(|b| parse(&b)).and_then(restore)
        }
        _ => return None,
    })
}

fn parse<T: serde::de::DeserializeOwned>(body: &str) -> Result<T, String> {
    serde_json::from_str(body).map_err(|e| format!("Requête invalide : {e}"))
}

fn settings() -> super::ApiResult {
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    Ok(json!({
        "auto": config.epub_optim.auto,
        "options": config.epub_optim.options,
        "profile": config.epub_optim.options.profile_id(),
        "profiles": options::PROFILES.iter().map(|(id, name)| json!({
            "id": id, "name": name, "options": options::profile(id)})).collect::<Vec<_>>(),
        "max_heights": options::MAX_HEIGHTS,
    }))
}

#[derive(Deserialize)]
struct SettingsRequest {
    auto: Option<bool>,
    /// A preset id; applied when `options` is absent.
    profile: Option<String>,
    options: Option<Options>,
}

fn save_settings(req: SettingsRequest) -> super::ApiResult {
    let _guard = super::config_lock();
    let mut config = AppConfig::load().map_err(|e| e.to_string())?;
    let mut next: Settings = config.epub_optim.clone();
    if let Some(auto) = req.auto {
        next.auto = auto;
    }
    match (req.options, req.profile) {
        (Some(o), _) => {
            o.validate()?;
            next.options = o;
        }
        (None, Some(p)) => {
            next.options = options::profile(&p).ok_or_else(|| format!("Profil inconnu : {p}"))?
        }
        _ => {}
    }
    config.epub_optim = next;
    config.save().map_err(|e| e.to_string())?;
    settings()
}

#[derive(Deserialize, Clone)]
struct FileRef {
    source_id: String,
    relative_path: PathBuf,
}

fn library_epub(config: &AppConfig, file: &FileRef) -> Result<PathBuf, String> {
    let root = super::library::cover_source_root(config, None, &file.source_id)
        .ok_or("Source introuvable.")?;
    let path = super::transfer::resolve_in_root(&root, &file.relative_path)?;
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("epub"))
    {
        Ok(path)
    } else {
        Err("Seuls les fichiers EPUB peuvent être optimisés.".into())
    }
}

fn preview(file: FileRef) -> super::ApiResult {
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let path = library_epub(&config, &file)?;
    let data = super::data_dir()?;
    let p = backup::preview(
        &path,
        &config.epub_optim.options,
        &data.join("cache/preview"),
    )?;
    Ok(json!(p))
}

#[derive(Deserialize)]
struct OptimizeRequest {
    files: Vec<FileRef>,
    /// `copy` (new file beside the original), `replace` (original saved, restorable) or `cache`
    /// (optimised copy prepared for the next send; the library is not touched).
    mode: String,
}

fn optimize(req: OptimizeRequest) -> super::ApiResult {
    if !matches!(req.mode.as_str(), "copy" | "replace" | "cache") {
        return Err(format!("Mode inconnu : {}", req.mode));
    }
    if req.files.is_empty() {
        return Err("Aucun EPUB sélectionné.".into());
    }
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let data = super::data_dir()?;
    let paths: Vec<PathBuf> = req
        .files
        .iter()
        .map(|f| library_epub(&config, f))
        .collect::<Result<_, _>>()?;
    let opts = config.epub_optim.options.clone();
    let job = jobs::start(
        "epub_optim",
        if req.mode == "copy" {
            "Optimisation EPUB (copie)"
        } else {
            "Optimisation EPUB (remplacement)"
        },
        paths
            .iter()
            .map(|p| {
                (
                    p.file_name()
                        .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
                    std::fs::metadata(p).map_or(0, |m| m.len()),
                )
            })
            .collect(),
    );
    let id = job.id().to_string();
    std::thread::spawn(move || {
        let backups = data.join("epub-backups");
        let mut details = vec![];
        for (i, (file, path)) in req.files.iter().zip(&paths).enumerate() {
            if job.cancelled() {
                break;
            }
            job.update(i, |f| f.state = FileState::Running);
            let result = if req.mode == "cache" {
                let (out, note) =
                    super::transfer::optimized(path, &data.join("cache/optimized"), &opts);
                let made = out != *path;
                Ok((
                    crate::epub::Report {
                        outcome: if made {
                            Outcome::Normalized
                        } else {
                            Outcome::NothingToDo
                        },
                        changes: vec![note],
                        checks: vec![],
                        modified: vec![],
                    },
                    made.then(|| "copie prête pour l’envoi".to_string()),
                ))
            } else if req.mode == "copy" {
                backup::save_copy(path, &opts)
                    .map(|(r, out)| (r, out.map(|o| o.display().to_string())))
            } else {
                backup::replace_with_backup(
                    path,
                    &backups,
                    &opts,
                    &file.source_id,
                    &file.relative_path,
                )
                .map(|(r, b)| (r, b.map(|b| format!("sauvegarde {}", b.id))))
            };
            let (state, message) = match result {
                Ok((r, made)) => match (&r.outcome, made) {
                    (Outcome::Normalized, Some(made)) => (
                        FileState::Done,
                        format!("{} · {made}", r.changes.join(", ")),
                    ),
                    (Outcome::AlreadyNormalized, _) => {
                        (FileState::Skipped, "Déjà optimisé".to_string())
                    }
                    (Outcome::NotApplicable(why), _) => (FileState::Skipped, why.clone()),
                    _ => (FileState::Skipped, "Rien à optimiser".to_string()),
                },
                Err(e) => (FileState::Error, e),
            };
            details.push(Detail {
                path: file.relative_path.to_string_lossy().into_owned(),
                outcome: format!("{state:?}"),
                message: message.clone(),
            });
            job.update(i, |f| {
                f.state = state;
                f.message = message;
                f.done_bytes = f.total_bytes;
            });
        }
        job.cancel_pending();
        let failed = details.iter().filter(|d| d.outcome == "Error").count();
        let status = match (failed, details.len()) {
            (0, _) => Status::Success,
            (n, t) if n == t => Status::Failure,
            _ => Status::Partial,
        };
        let _ = journal::append(
            &data,
            "optimisation",
            "Optimisation EPUB pour KOReader",
            status,
            details,
        );
        job.finish(None);
    });
    Ok(json!({"job_id": id}))
}

fn list_backups() -> super::ApiResult {
    let data = super::data_dir()?;
    Ok(json!({"backups": backup::backups(&data.join("epub-backups"))}))
}

#[derive(Deserialize)]
struct RestoreRequest {
    id: String,
    #[serde(default)]
    force: bool,
}

fn restore(req: RestoreRequest) -> super::ApiResult {
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let dir = super::data_dir()?.join("epub-backups");
    let b = backup::backups(&dir)
        .into_iter()
        .find(|b| b.id == req.id)
        .ok_or("Sauvegarde introuvable.")?;
    let path = library_epub(
        &config,
        &FileRef {
            source_id: b.source_id.clone(),
            relative_path: b.relative_path.clone(),
        },
    )?;
    backup::restore(&path, &dir, &req.id, req.force)?;
    let detail = Detail {
        path: b.relative_path.to_string_lossy().into_owned(),
        outcome: "Restored".into(),
        message: "Original remis en place".into(),
    };
    let _ = journal::append(
        &super::data_dir()?,
        "optimisation",
        "Restauration d’un EPUB original",
        Status::Success,
        vec![detail],
    );
    Ok(json!({"restored": true}))
}
