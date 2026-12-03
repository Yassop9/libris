//! Tachimanga reading history: import of `.tmb` backups, library matching and manual links.
use super::ApiResult;
use crate::config::AppConfig;
use crate::stats::tachimanga::{self as tm, Candidate, Match, Summary, UserLinks};
use serde_json::json;
use std::path::PathBuf;
use tiny_http::{Method, Request};

const MAX_BACKUP_BYTES: u64 = 300 * 1024 * 1024;

pub(super) fn route(
    method: &Method,
    path: &str,
    request: &mut Request,
) -> Option<super::ApiResult> {
    Some(match (method, path) {
        (Method::Get, "/api/tachimanga") => overview(),
        (Method::Post, "/api/tachimanga/import") => import_backup(request),
        (Method::Post, "/api/tachimanga/link") => link(request, true),
        (Method::Delete, "/api/tachimanga/link") => link(request, false),
        (Method::Get, "/api/tachimanga/settings") => {
            locked_store().and_then(|(_guard, store)| settings_json(&store))
        }
        (Method::Post, "/api/tachimanga/settings") => change_settings(request),
        (Method::Post, "/api/tachimanga/folder/select") => select_folder(request),
        (Method::Delete, "/api/tachimanga/folder") => clear_folder(),
        (Method::Post, "/api/tachimanga/folder/import") => import_now(),
        _ => return None,
    })
}

pub(super) fn is_cover(path: &str) -> bool {
    path == "/api/tachimanga/cover"
}

/// `GET /api/tachimanga/cover?work=<id>`: cached or freshly downloaded cover of a work.
pub(super) fn cover_response(request: Request) {
    use tiny_http::{Header, Response, StatusCode};
    let found = super::query_param(request.url(), "work")
        .ok_or_else(|| "Œuvre manquante.".to_string())
        .and_then(|work| {
            let dir = super::data_dir()?;
            // No store lock: the file is replaced atomically and the download can be slow.
            let store = dir.join("tachimanga.json");
            tm::covers::cover(
                &store,
                &dir.join("cache/tachimanga-covers"),
                &work,
                &tm::covers::Images,
            )
        });
    let _ = match found {
        Ok(Some((bytes, mime))) => request.respond(
            Response::from_data(bytes)
                .with_header(Header::from_bytes("Content-Type", mime).expect("MIME valide"))
                .with_header(
                    Header::from_bytes("Cache-Control", "private, max-age=86400")
                        .expect("en-tête valide"),
                ),
        ),
        other => {
            let (code, text) = match other {
                Err(message) => (400, message),
                _ => (404, "Couverture introuvable.".into()),
            };
            request.respond(Response::from_string(text).with_status_code(StatusCode(code)))
        }
    };
}

/// Where the Tachimanga app keeps its iCloud backups on a Mac.
#[cfg(target_os = "macos")]
fn default_folder() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    let dir = std::path::Path::new(&home).join("Library/Mobile Documents/iCloud~app~tachimanga");
    dir.is_dir().then_some(dir)
}

#[cfg(not(target_os = "macos"))]
fn default_folder() -> Option<PathBuf> {
    None
}

/// Imports the watched folder at most once a minute, whoever asks (stats page, Tachimanga page).
/// Caller holds the store lock. A missing or unreadable folder is reported by `folder_state`.
fn sync_folder(store: &std::path::Path, force: bool) -> Option<tm::FolderReport> {
    static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    let settings = tm::settings(store).ok()?;
    let folder = settings.folder.filter(|_| settings.active)?;
    let mut last = LAST.lock().unwrap_or_else(|p| p.into_inner());
    if !force && last.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(60)) {
        return None;
    }
    *last = Some(std::time::Instant::now());
    let report = tm::import_folder(store, std::path::Path::new(&folder)).ok()?;
    if report.imported > 0 {
        if let Ok(data_dir) = super::data_dir() {
            let _ = crate::journal::append(
                &data_dir,
                "import Tachimanga",
                &format!(
                    "Import Tachimanga (dossier) : {} sauvegarde(s), {} jours mis à jour",
                    report.imported, report.changed_days
                ),
                crate::journal::Status::Success,
                vec![],
            );
        }
    }
    Some(report)
}

/// Summary used by the statistics: empty while Tachimanga is switched off.
pub(super) fn active_summary() -> Result<Summary, String> {
    let (_guard, store) = locked_store()?;
    if !tm::settings(&store)?.active {
        return Ok(Summary::default());
    }
    sync_folder(&store, false);
    tm::summary(&store)
}

const LATE_DAYS: i64 = 3;

fn settings_json(store: &std::path::Path) -> Result<serde_json::Value, String> {
    let settings = tm::settings(store)?;
    let latest = tm::latest_backup(store)?;
    let now = crate::store::now_secs() as i64;
    let default = default_folder();
    let reachable = settings
        .folder
        .as_deref()
        .map(|f| std::path::Path::new(f).is_dir());
    Ok(json!({
        "active": settings.active,
        "folder": settings.folder,
        "folder_reachable": reachable,
        "default_folder": default.map(|d| crate::platform::slash_path(&d)),
        "latest_backup": latest,
        "late": settings.active && latest.is_some_and(|created| now - created > LATE_DAYS * 86_400),
        "late_days": LATE_DAYS,
    }))
}

fn change_settings(request: &mut Request) -> ApiResult {
    let body: serde_json::Value =
        serde_json::from_str(&super::read_body(request)?).map_err(|e| e.to_string())?;
    let active = body["active"]
        .as_bool()
        .ok_or("Réglage « actif » manquant.")?;
    let (_guard, store) = locked_store()?;
    tm::set_settings(&store, Some(active), None)?;
    settings_json(&store)
}

fn select_folder(request: &mut Request) -> ApiResult {
    let body: serde_json::Value =
        serde_json::from_str(&super::read_body(request)?).unwrap_or_default();
    let chosen = if body["use_default"].as_bool() == Some(true) {
        Some(default_folder().ok_or("Aucun dossier Tachimanga trouvé sur cet ordinateur.")?)
    } else {
        match crate::platform::choose_folder().map_err(|e| e.to_string())? {
            Some(path) => Some(path),
            None => return Ok(json!({"cancelled": true})),
        }
    };
    set_folder(chosen)
}

fn set_folder(chosen: Option<PathBuf>) -> ApiResult {
    use crate::platform::Canonical;
    let path = chosen.ok_or("Dossier manquant.")?;
    if !path.is_dir() {
        return Err("Dossier introuvable.".into());
    }
    let path = path.canonical().map_err(|e| e.to_string())?;
    let (_guard, store) = locked_store()?;
    tm::set_settings(&store, None, Some(Some(crate::platform::slash_path(&path))))?;
    let report = sync_folder(&store, true);
    Ok(json!({"settings": settings_json(&store)?, "report": report}))
}

fn clear_folder() -> ApiResult {
    let (_guard, store) = locked_store()?;
    tm::set_settings(&store, None, Some(None))?;
    Ok(json!({"settings": settings_json(&store)?}))
}

fn import_now() -> ApiResult {
    let (_guard, store) = locked_store()?;
    let settings = tm::settings(&store)?;
    let folder = settings
        .folder
        .ok_or("Aucun dossier de sauvegardes choisi.")?;
    let report = tm::import_folder(&store, std::path::Path::new(&folder))?;
    Ok(json!({"settings": settings_json(&store)?, "report": report}))
}

/// Read-modify-write on the store file must not interleave between request threads.
pub(super) fn locked_store() -> Result<(std::sync::MutexGuard<'static, ()>, PathBuf), String> {
    static STORE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let guard = STORE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    Ok((guard, super::data_dir()?.join("tachimanga.json")))
}

fn import_backup(request: &mut Request) -> ApiResult {
    let bytes = super::read_bytes(request, MAX_BACKUP_BYTES)?;
    let data_dir = super::data_dir()?;
    let (_guard, store) = locked_store()?;
    let cache = data_dir.join("cache");
    std::fs::create_dir_all(&cache).map_err(|error| error.to_string())?;
    let temp = cache.join(format!("tachimanga-import-{}.tmb", crate::store::new_id()));
    std::fs::write(&temp, bytes).map_err(|error| format!("Écriture impossible : {error}"))?;
    let result = tm::file_checksum(&temp).and_then(|checksum| {
        let backup = tm::read_backup(&temp)?;
        tm::import(&store, &backup, &checksum)
    });
    let _ = std::fs::remove_file(&temp);
    let report = result?;
    if !report.already_imported {
        let title = format!(
            "Import Tachimanga : {} nouvelles œuvres, {} jours mis à jour",
            report.new_works, report.changed_days
        );
        let _ = crate::journal::append(
            &data_dir,
            "import Tachimanga",
            &title,
            crate::journal::Status::Success,
            vec![],
        );
    }
    Ok(json!(report))
}

fn link(request: &mut Request, set: bool) -> ApiResult {
    let body: serde_json::Value =
        serde_json::from_str(&super::read_body(request)?).map_err(|error| error.to_string())?;
    let work_id = body["work_id"].as_str().ok_or("Œuvre manquante.")?;
    let (_guard, store) = locked_store()?;
    if set {
        // item_id null = "not the same work": kept so no suggestion comes back.
        tm::set_link(&store, work_id, body["item_id"].as_str())?;
    } else {
        tm::remove_link(&store, work_id)?;
    }
    Ok(json!({"ok":true}))
}

fn overview() -> ApiResult {
    // Before taking the store lock: the legacy import takes it too.
    super::stats::import_legacy_once(&super::data_dir()?);
    let (_guard, store) = locked_store()?;
    let settings = settings_json(&store)?;
    if settings["active"] == false {
        return Ok(json!({"imported": false, "active": false, "settings": settings}));
    }
    sync_folder(&store, false);
    let summary = tm::summary(&store)?;
    let config = AppConfig::load().map_err(|error| error.to_string())?;
    let vivlio = crate::device::detect::discover(config.vivlio_path.as_deref());
    let catalog = super::library::locked_catalog(&config, vivlio.as_deref());
    // The catalog carries no AniList/MAL ids yet: matching falls back to links and titles.
    let candidates = candidates(&catalog);
    let matches = tm::match_works(&tm::works(&store)?, &candidates, &UserLinks::load(&store)?);
    let mut value = payload(&summary, &matches, &candidates);
    value["active"] = json!(true);
    value["settings"] = settings_json(&store)?;
    Ok(value)
}

/// Manga of the library, the possible targets of a link. The catalog carries no AniList/MAL ids
/// yet: matching falls back to links and titles.
fn candidates(catalog: &crate::library::catalog::LibraryCatalog) -> Vec<Candidate> {
    catalog
        .items
        .iter()
        .filter(|item| item.content_kind == "manga")
        .map(|item| Candidate {
            id: item.id.clone(),
            title: item.title.clone(),
            ..Default::default()
        })
        .collect()
}

/// work id -> library item for every confirmed link (suggestions are never applied).
pub(super) fn confirmed_links(
    store: &std::path::Path,
    catalog: &crate::library::catalog::LibraryCatalog,
) -> Result<std::collections::HashMap<String, String>, String> {
    let matches = tm::match_works(
        &tm::works(store)?,
        &candidates(catalog),
        &UserLinks::load(store)?,
    );
    Ok(matches
        .into_iter()
        .filter(|m| m.kind != tm::MatchKind::Suggestion)
        .map(|m| (m.work_id, m.candidate_id))
        .collect())
}

/// Summary joined with each work's library match, plus the choices for a manual link.
fn payload(summary: &Summary, matches: &[Match], candidates: &[Candidate]) -> serde_json::Value {
    let title_of = |id: &str| {
        candidates
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.title.as_str())
    };
    let works: Vec<_> = summary
        .by_work
        .iter()
        .map(|work| {
            let found = matches.iter().find(|m| m.work_id == work.work_id);
            json!({
                "work_id": work.work_id, "title": work.title, "seconds": work.seconds,
                "days": work.days, "chapters_read": work.chapters_read,
                "dates": work.dates, "has_cover": work.has_cover,
                "cumulative_seconds": work.cumulative_seconds,
                "match": found.map(|m| json!({
                    "kind": m.kind, "item_id": m.candidate_id,
                    "item_title": title_of(&m.candidate_id),
                })),
            })
        })
        .collect();
    json!({
        "imported": !summary.by_work.is_empty(),
        "total_seconds": summary.total_seconds,
        "by_day": summary.by_day,
        "works": works,
        "items": candidates.iter().map(|c| json!({"id": c.id, "title": c.title})).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::tachimanga::{MatchKind, WorkTotal};

    #[test]
    fn payload_joins_matches_by_work() {
        let work = |id: &str| WorkTotal {
            work_id: id.into(),
            title: id.into(),
            seconds: 45,
            days: 1,
            chapters_read: 2,
            dates: vec!["2026-01-05".into()],
            cumulative_seconds: 0,
            has_cover: false,
        };
        let summary = Summary {
            total_seconds: 90,
            by_day: vec![],
            by_work: vec![work("w1"), work("w2")],
        };
        let candidates = vec![Candidate {
            id: "c1".into(),
            title: "Alpha".into(),
            ..Default::default()
        }];
        let matches = vec![Match {
            work_id: "w1".into(),
            candidate_id: "c1".into(),
            kind: MatchKind::Suggestion,
        }];
        let value = payload(&summary, &matches, &candidates);
        assert_eq!(value["works"][0]["match"]["kind"], "suggestion");
        assert_eq!(value["works"][0]["match"]["item_title"], "Alpha");
        assert!(value["works"][1]["match"].is_null());
        assert_eq!(value["imported"], true);
    }
}
