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
        _ => return None,
    })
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
    let summary = tm::summary(&store)?;
    let config = AppConfig::load().map_err(|error| error.to_string())?;
    let vivlio = crate::device::detect::discover(config.vivlio_path.as_deref());
    let catalog = super::library::locked_catalog(&config, vivlio.as_deref());
    // The catalog carries no AniList/MAL ids yet: matching falls back to links and titles.
    let candidates: Vec<Candidate> = catalog
        .items
        .iter()
        .filter(|item| item.content_kind == "manga")
        .map(|item| Candidate {
            id: item.id.clone(),
            title: item.title.clone(),
            ..Default::default()
        })
        .collect();
    let matches = tm::match_works(&tm::works(&store)?, &candidates, &UserLinks::load(&store)?);
    Ok(payload(&summary, &matches, &candidates))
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
