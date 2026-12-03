//! Tidying of KOReader reading-progress folders (`.sdr`): preview, then apply what was confirmed.
use crate::config::AppConfig;
use crate::device::detect::discover as discover_vivlio;
use crate::device::sidecar::{self, Mode};
use crate::device::tidy::{self, Op};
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
        (Method::Get, "/api/device/sidecars") => {
            preview(super::query_param(request.url(), "target"))
        }
        (Method::Post, "/api/device/sidecars/apply") => super::read_bytes(request, 4 << 20)
            .and_then(|b| serde_json::from_slice(&b).map_err(|e| format!("Requête invalide : {e}")))
            .and_then(apply),
        _ => return None,
    })
}

fn device() -> Result<PathBuf, String> {
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    discover_vivlio(config.vivlio_path.as_deref()).ok_or_else(|| "Liseuse non connectée.".into())
}

fn target_of(name: Option<&str>, mount: &std::path::Path) -> Result<Mode, String> {
    match name {
        None | Some("") => Ok(sidecar::current_mode(mount)),
        Some(n) => Mode::parse(n).ok_or_else(|| format!("Mode inconnu : {n}")),
    }
}

fn preview(target: Option<String>) -> super::ApiResult {
    let mount = device()?;
    let target = target_of(target.as_deref(), &mount)?;
    Ok(json!(tidy::plan(&mount, target)))
}

#[derive(Deserialize)]
struct ApplyRequest {
    #[serde(default)]
    target: Option<String>,
    ops: Vec<Op>,
    /// Also switch KOReader's `document_metadata_folder` to `target` (the old file is backed up).
    #[serde(default)]
    set_mode: bool,
}

fn apply(req: ApplyRequest) -> super::ApiResult {
    let mount = device()?;
    let target = target_of(req.target.as_deref(), &mount)?;
    if req.ops.is_empty() && !req.set_mode {
        return Err("Rien à faire.".into());
    }
    let stamp = crate::device::transfer::fsops::timestamp();
    let results = tidy::apply(&mount, target, &req.ops, &stamp);
    let mut mode_error = None;
    if req.set_mode {
        mode_error = sidecar::write_mode(&mount, target, &stamp).err();
    }
    let failed = results.iter().filter(|r| !r.ok).count() + usize::from(mode_error.is_some());
    let status = match (failed, results.len()) {
        (0, _) => Status::Success,
        (n, total) if n >= total.max(1) => Status::Failure,
        _ => Status::Partial,
    };
    let mut details: Vec<Detail> = results
        .iter()
        .map(|r| Detail {
            path: r.path.clone(),
            outcome: if r.ok { "Done" } else { "Failed" }.into(),
            message: r.message.clone(),
        })
        .collect();
    if let Some(e) = &mode_error {
        details.push(Detail {
            path: "settings.reader.lua".into(),
            outcome: "Failed".into(),
            message: e.clone(),
        });
    }
    let _ = journal::append(
        &super::data_dir()?,
        "progression",
        "Rangement des progressions KOReader",
        status,
        details,
    );
    Ok(json!({"results": results, "mode": sidecar::current_mode(&mount), "mode_error": mode_error}))
}
