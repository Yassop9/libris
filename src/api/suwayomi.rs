//! Suwayomi: local server status/start, downloaded chapters and import into a library root.
use crate::config::AppConfig;
use crate::device::detect::discover as discover_vivlio;
use crate::journal::{self, Detail, Status};
use crate::platform;
use crate::platform::Canonical;
use crate::suwayomi::{
    self, import_chapters, new_chapters, scan_downloads, ChapterKey, DiskChapter, ImportStatus,
    DEFAULT_BASE_URL,
};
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
        (Method::Get, "/api/suwayomi") => status(),
        (Method::Get, "/api/suwayomi/chapters") => chapters(),
        (Method::Post, "/api/suwayomi/downloads/select") => select_downloads(),
        (Method::Post, "/api/suwayomi/start") => start(),
        (Method::Post, "/api/suwayomi/import") => {
            // Ids are relative paths: a large selection outgrows the default 64 KB body limit.
            super::read_bytes(request, 4 * 1024 * 1024)
                .and_then(|bytes| serde_json::from_slice(&bytes).map_err(|e| e.to_string()))
                .and_then(import)
        }
        _ => return None,
    })
}

fn base_url(config: &AppConfig) -> String {
    config
        .suwayomi_url
        .clone()
        .unwrap_or_else(|| DEFAULT_BASE_URL.into())
}

fn status() -> super::ApiResult {
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let url = base_url(&config);
    let server = suwayomi::status(&url);
    Ok(json!({
        "url": url,
        "running": server.is_ok(),
        "version": server.as_ref().ok().map(|s| s.version.clone()),
        "library_size": server.as_ref().ok().map(|s| s.library_size),
        "error": server.err(),
        "installed": suwayomi::default_app_dir().is_some(),
        "downloads": config.suwayomi_downloads,
        "roots": config.library_roots.iter()
            .map(|r| json!({"id": r.id, "name": r.name}))
            .collect::<Vec<_>>(),
    }))
}

fn start() -> super::ApiResult {
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let app_dir = suwayomi::default_app_dir()
        .ok_or("Suwayomi n’est pas installé dans ~/Applications (Suwayomi-Server…).")?;
    // Suwayomi's own default data folder on macOS.
    let home = std::env::var_os("HOME").ok_or("Dossier utilisateur introuvable.")?;
    let data = PathBuf::from(home).join("Library/Application Support/Tachidesk");
    let message = suwayomi::start(&app_dir, &data, &base_url(&config))?;
    Ok(json!({"message": message}))
}

fn select_downloads() -> super::ApiResult {
    let _config = super::config_lock();
    let Some(path) = platform::choose_folder().map_err(|e| e.to_string())? else {
        return Ok(json!({"cancelled": true}));
    };
    let path = path.canonical().map_err(|e| e.to_string())?;
    if !path.is_dir() {
        return Err("Ce chemin n’est pas un dossier.".into());
    }
    let mut config = AppConfig::load().map_err(|e| e.to_string())?;
    config.suwayomi_downloads = Some(path.clone());
    config.save().map_err(|e| e.to_string())?;
    Ok(json!({"downloads": path}))
}

/// Marks each chapter `new` when the library has no file for the same series + number.
/// Chapters without a reliable number are always new (nothing to compare).
fn mark_new(chapters: &[DiskChapter], library: &[ChapterKey]) -> Vec<bool> {
    chapters
        .iter()
        .map(|chapter| {
            chapter
                .number
                .as_deref()
                .and_then(|n| ChapterKey::new(&chapter.series, n))
                .is_none_or(|key| !new_chapters(&[key], library).is_empty())
        })
        .collect()
}

type FlaggedDownloads = (PathBuf, Vec<(DiskChapter, bool)>);

/// Downloaded chapters with their `new` flag (absent from `catalog`); `None` when no downloads
/// folder is configured.
pub(super) fn downloads_with_flags(
    config: &AppConfig,
    catalog: &crate::library::catalog::LibraryCatalog,
) -> Result<Option<FlaggedDownloads>, String> {
    let Some(dir) = config.suwayomi_downloads.clone() else {
        return Ok(None);
    };
    let found = scan_downloads(&dir)?;
    let library: Vec<ChapterKey> = catalog
        .items
        .iter()
        .flat_map(|item| &item.copies)
        .filter_map(|copy| copy.relative_path.file_name()?.to_str())
        .filter_map(ChapterKey::from_file_name)
        .collect();
    let flags = mark_new(&found, &library);
    Ok(Some((dir, found.into_iter().zip(flags).collect())))
}

fn chapters() -> super::ApiResult {
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    if config.suwayomi_downloads.is_none() {
        return Ok(json!({"configured": false, "chapters": []}));
    }
    let vivlio = discover_vivlio(config.vivlio_path.as_deref());
    let catalog = super::library::locked_catalog(&config, vivlio.as_deref());
    let Some((dir, found)) = downloads_with_flags(&config, &catalog)? else {
        return Ok(json!({"configured": false, "chapters": []}));
    };
    let list: Vec<_> = found
        .iter()
        .map(|(c, new)| {
            json!({"id": c.id, "source": c.source, "series": c.series,
                "name": c.chapter_name, "number": c.number, "new": new})
        })
        .collect();
    Ok(json!({"configured": true, "downloads": dir, "chapters": list}))
}

#[derive(Deserialize)]
struct ImportRequest {
    ids: Vec<String>,
    root_id: String,
}

fn import(request: ImportRequest) -> super::ApiResult {
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let downloads = config
        .suwayomi_downloads
        .clone()
        .ok_or("Choisis d’abord le dossier de téléchargements Suwayomi.")?;
    let root = config
        .library_roots
        .iter()
        .find(|r| r.id == request.root_id)
        .ok_or("Dossier de bibliothèque inconnu.")?;
    if request.ids.is_empty() {
        return Err("Aucun chapitre sélectionné.".into());
    }
    let report = import_chapters(&downloads, &root.path, &request.ids);
    let failed = report
        .entries
        .iter()
        .filter(|e| e.status == ImportStatus::Failed)
        .count();
    let status = match failed {
        0 => Status::Success,
        n if n == report.entries.len() => Status::Failure,
        _ => Status::Partial,
    };
    let details = report
        .entries
        .iter()
        .map(|e| Detail {
            path: e.id.clone(),
            outcome: format!("{:?}", e.status).to_lowercase(),
            message: e.message.clone(),
        })
        .collect();
    if let Ok(dir) = super::data_dir() {
        let title = format!(
            "Import Suwayomi : {} chapitre(s) vers {}",
            report.entries.len(),
            root.name
        );
        let _ = journal::append(&dir, "suwayomi", &title, status, details);
    }
    Ok(json!(report))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapter(series: &str, number: Option<&str>) -> DiskChapter {
        DiskChapter {
            id: format!("{series}/{number:?}"),
            source: "S".into(),
            series: series.into(),
            chapter_name: "c".into(),
            number: number.map(String::from),
            is_folder: false,
            path: PathBuf::new(),
        }
    }

    #[test]
    fn marks_only_missing_chapters_as_new() {
        let library = vec![ChapterKey::from_file_name("One Piece - Chapitre 012.cbz").unwrap()];
        let chapters = [
            chapter("One Piece", Some("12")),
            chapter("One Piece", Some("13")),
            chapter("Autre", None),
        ];
        assert_eq!(mark_new(&chapters, &library), [false, true, true]);
    }
}
