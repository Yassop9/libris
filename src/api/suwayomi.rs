//! Suwayomi: local server status/start, downloaded chapters and import into a library root.
use crate::config::AppConfig;
use crate::device::detect::discover as discover_vivlio;
use crate::journal::{self, Detail, Status};
use crate::platform;
use crate::platform::Canonical;
use crate::suwayomi::{
    self, access, auto, import_chapters_into, new_chapters, scan_downloads, ChapterKey,
    DiskChapter, ImportStatus, DEFAULT_BASE_URL,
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
        (Method::Post, "/api/suwayomi/stop") => stop(),
        (Method::Post, "/api/suwayomi/repos") => {
            body::<RepoRequest>(request, 8 * 1024).and_then(repos)
        }
        (Method::Post, "/api/suwayomi/access") => {
            body::<AccessRequest>(request, 4096).and_then(set_access)
        }
        (Method::Post, "/api/suwayomi/credentials") => regenerate_credentials(),
        (Method::Post, "/api/suwayomi/auto") => {
            body::<AutoRequest>(request, 4096).and_then(set_auto)
        }
        (Method::Get, "/api/suwayomi/koreader") => koreader(),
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

fn body<T: for<'de> Deserialize<'de>>(request: &mut Request, limit: u64) -> Result<T, String> {
    let bytes = super::read_bytes(request, limit)?;
    serde_json::from_slice(&bytes).map_err(|_| "Requête invalide.".to_string())
}

/// Folder where Suwayomi itself saves chapters (read from its `server.conf`), so Libris looks where
/// downloads really land; the folder chosen in Libris only serves when there is no `server.conf`.
pub(super) fn downloads_dir(config: &AppConfig) -> Option<PathBuf> {
    access::downloads_dir(
        access::server_data_dir().as_deref(),
        config.suwayomi_downloads.as_deref(),
    )
}

/// Thumbnail files Suwayomi keeps for its library mangas, by folded title -> cover URL.
fn suwayomi_thumbnails(
    config: &AppConfig,
    downloads: &std::path::Path,
) -> std::collections::HashMap<String, String> {
    let Ok(client) = super::data_dir().and_then(|d| suwayomi::Client::new(&base_url(config), &d))
    else {
        return Default::default();
    };
    let titles = client.library_titles().unwrap_or_default();
    titles
        .into_iter()
        .filter(|(id, _)| thumbnail_file(downloads, *id).is_some())
        .map(|(id, title)| {
            (
                crate::device::transfer::naming::key(&title),
                format!("/api/suwayomi/cover?id={id}"),
            )
        })
        .collect()
}

/// `<id>.<image>` in the `thumbnails` folder of the downloads or of Suwayomi's data.
fn thumbnail_file(downloads: &std::path::Path, id: i64) -> Option<PathBuf> {
    let dirs = [
        Some(downloads.join("thumbnails")),
        access::server_data_dir().map(|d| d.join("thumbnails")),
    ];
    dirs.into_iter().flatten().find_map(|dir| {
        ["jpg", "jpeg", "png", "webp", "gif"]
            .iter()
            .map(|ext| dir.join(format!("{id}.{ext}")))
            .find(|p| p.is_file())
    })
}

pub(super) fn is_cover(path: &str) -> bool {
    path == "/api/suwayomi/cover"
}

/// Serves a Suwayomi thumbnail; the id must be a plain number (no path from the caller).
pub(super) fn cover_response(request: Request) {
    use tiny_http::{Header, Response};
    let file = request
        .url()
        .split_once("?id=")
        .and_then(|(_, id)| id.parse::<i64>().ok())
        .filter(|id| *id >= 0)
        .and_then(|id| {
            let config = AppConfig::load().ok()?;
            thumbnail_file(&downloads_dir(&config)?, id)
        });
    let found = file.and_then(|p| Some((std::fs::read(&p).ok()?, p)));
    let _ = match found {
        Some((bytes, path)) => {
            let mime = match path.extension().and_then(|e| e.to_str()) {
                Some("png") => "image/png",
                Some("webp") => "image/webp",
                Some("gif") => "image/gif",
                _ => "image/jpeg",
            };
            request.respond(
                Response::from_data(bytes)
                    .with_header(Header::from_bytes("Content-Type", mime).expect("MIME valide"))
                    .with_header(
                        Header::from_bytes("Cache-Control", "private, max-age=86400")
                            .expect("en-tête valide"),
                    ),
            )
        }
        None => {
            request.respond(Response::from_string("Couverture introuvable.").with_status_code(404))
        }
    };
}

fn server_conf() -> Result<PathBuf, String> {
    Ok(access::server_data_dir()
        .ok_or("Dossier de données Suwayomi introuvable.")?
        .join("server.conf"))
}

fn status() -> super::ApiResult {
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let dir = super::data_dir()?;
    let settings = access::load(&dir);
    let client = suwayomi::Client::new(&base_url(&config), &dir);
    let url = client
        .as_ref()
        .map_or_else(|_| base_url(&config), |c| c.base_url().to_string());
    let server = client.and_then(|c| {
        // Access may have been widened without a restart yet: the server then still listens on loopback.
        c.status().or_else(|e| {
            c.loopback(&base_url(&config))
                .and_then(|l| l.status())
                .map_err(|_| e)
        })
    });
    let creds = access::server_data_dir().and_then(|d| access::credentials(&d));
    Ok(json!({
        "url": url,
        "running": server.is_ok(),
        "version": server.as_ref().ok().map(|s| s.version.clone()),
        "library_size": server.as_ref().ok().map(|s| s.library_size),
        "extensions": server.as_ref().ok().map(|s| s.extensions.clone()),
        "repos": server.as_ref().ok().map(|s| s.repos.clone()),
        "error": server.err(),
        "installed": suwayomi::default_app_dir().is_some(),
        "started_by_libris": suwayomi::started_by_libris(&dir),
        "access": settings.access,
        "bind_ip": settings.bind_ip,
        "auth": {"enabled": creds.is_some(), "username": creds.map(|c| c.username)},
        "downloads": downloads_dir(&config),
        "downloads_from_server": access::server_data_dir().is_some_and(|d| d.join("server.conf").is_file()),
        "auto_root": auto::load(&dir).root_id,
        "roots": config.library_roots.iter()
            .map(|r| json!({"id": r.id, "name": r.name}))
            .collect::<Vec<_>>(),
    }))
}

fn start() -> super::ApiResult {
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let app_dir = suwayomi::default_app_dir()
        .ok_or("Suwayomi n’est pas installé (dossier Suwayomi-Server… introuvable).")?;
    let data = access::server_data_dir().ok_or("Dossier de données Suwayomi introuvable.")?;
    let message = suwayomi::start(&app_dir, &data, &super::data_dir()?, &base_url(&config))?;
    Ok(json!({"message": message}))
}

fn stop() -> super::ApiResult {
    Ok(json!({"message": suwayomi::stop(&super::data_dir()?)?}))
}

#[derive(Deserialize)]
struct RepoRequest {
    action: String,
    url: String,
}

fn repos(request: RepoRequest) -> super::ApiResult {
    let add = match request.action.as_str() {
        "add" => true,
        "remove" => false,
        _ => return Err("Action inconnue.".into()),
    };
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let client = suwayomi::Client::new(&base_url(&config), &super::data_dir()?)?;
    let repos = client.change_repo(add, &request.url, &suwayomi::verify_repo_online)?;
    Ok(json!({"repos": repos}))
}

#[derive(Deserialize)]
struct AccessRequest {
    access: access::Access,
}

/// Chooses who may reach the server. Anything but `local` generates the Basic Auth credentials (once) and
/// takes effect at the next start; nothing is exposed until then.
fn set_access(request: AccessRequest) -> super::ApiResult {
    let dir = super::data_dir()?;
    let conf = server_conf()?;
    let mut settings = access::load(&dir);
    settings.access = request.access;
    settings.bind_ip = match request.access {
        access::Access::Local => None,
        mode => Some(access::resolve_bind(mode)?),
    };
    let mut text = std::fs::read_to_string(&conf).unwrap_or_default();
    if request.access != access::Access::Local {
        if access::credentials(conf.parent().ok_or("Chemin invalide.")?)
            .is_none_or(|c| c.password.is_empty())
        {
            let password = access::random_password()?;
            text = access::conf_with(
                &text,
                &[
                    ("authMode", "BASIC_AUTH"),
                    ("authUsername", access::USERNAME),
                    ("authPassword", &password),
                ],
            );
        }
        access::write_private(&conf, &text)?;
    }
    access::save(&dir, &settings)?;
    let running = suwayomi::started_by_libris(&dir);
    Ok(json!({
        "access": settings.access,
        "restart_needed": running,
        "message": if running {
            "Accès modifié : arrête puis redémarre Suwayomi pour l’appliquer."
        } else {
            "Accès modifié : il s’appliquera au prochain démarrage de Suwayomi."
        },
    }))
}

fn regenerate_credentials() -> super::ApiResult {
    let dir = super::data_dir()?;
    let conf = server_conf()?;
    let text = std::fs::read_to_string(&conf).unwrap_or_default();
    let password = access::random_password()?;
    let text = access::conf_with(
        &text,
        &[
            ("authMode", "BASIC_AUTH"),
            ("authUsername", access::USERNAME),
            ("authPassword", &password),
        ],
    );
    access::write_private(&conf, &text)?;
    Ok(json!({"restart_needed": suwayomi::started_by_libris(&dir)}))
}

/// What to type into the Suwayomi plugin of KOReader. Includes the password: only served to this same-origin page.
fn koreader() -> super::ApiResult {
    let settings = access::load(&super::data_dir()?);
    let creds = access::server_data_dir().and_then(|d| access::credentials(&d));
    Ok(json!({"config": access::koreader_config(&settings, creds.as_ref())?}))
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
                .key()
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
    let Some(dir) = downloads_dir(config) else {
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
    if downloads_dir(&config).is_none() {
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
    // Covers: Suwayomi's own thumbnail, else the library's, so the page looks like the library.
    let wanted: std::collections::HashSet<String> =
        found.iter().map(|(c, _)| c.series.to_lowercase()).collect();
    let suwayomi_covers = suwayomi_thumbnails(&config, &dir);
    let covers: serde_json::Map<String, serde_json::Value> = catalog
        .items
        .iter()
        .filter_map(|item| {
            let name = item.series.as_deref().unwrap_or(&item.title).to_lowercase();
            Some((name, item.cover_url.clone()?))
        })
        .filter(|(name, _)| wanted.contains(name))
        .map(|(name, url)| (name, url.into()))
        .chain(found.iter().filter_map(|(c, _)| {
            let url = suwayomi_covers.get(&crate::device::transfer::naming::key(&c.series))?;
            Some((c.series.to_lowercase(), url.clone().into()))
        }))
        .collect();
    Ok(json!({"configured": true, "downloads": dir, "chapters": list, "covers": covers}))
}

#[derive(Deserialize)]
struct ImportRequest {
    ids: Vec<String>,
    root_id: String,
}

fn import(request: ImportRequest) -> super::ApiResult {
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let downloads =
        downloads_dir(&config).ok_or("Choisis d’abord le dossier de téléchargements Suwayomi.")?;
    let root = config
        .library_roots
        .iter()
        .find(|r| r.id == request.root_id)
        .ok_or("Dossier de bibliothèque inconnu.")?;
    if request.ids.is_empty() {
        return Err("Aucun chapitre sélectionné.".into());
    }
    Ok(json!(import_into(
        &config,
        &downloads,
        root,
        &request.ids,
        "Import Suwayomi"
    )))
}

/// Imports and journals the outcome under `label`.
/// Folder of each series: the one it already uses under `root`, else next to the other manga series
/// (like `Bibliotheque/<Série>` for the old manager), else `root/<Série>`.
fn destination(root: &std::path::Path, copies: &[(String, PathBuf)]) -> impl Fn(&str) -> PathBuf {
    use crate::device::transfer::naming::{key, sanitize};
    let mut known = std::collections::HashMap::new();
    let mut parents: std::collections::HashMap<PathBuf, usize> = std::collections::HashMap::new();
    for (series, relative) in copies {
        let Some(folder) = relative.parent().filter(|p| !p.as_os_str().is_empty()) else {
            continue;
        };
        known
            .entry(key(series))
            .or_insert_with(|| root.join(folder));
        *parents
            .entry(
                folder
                    .parent()
                    .unwrap_or(std::path::Path::new(""))
                    .to_path_buf(),
            )
            .or_default() += 1;
    }
    let base = parents
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
        .map_or_else(|| root.to_path_buf(), |(parent, _)| root.join(parent));
    move |series: &str| {
        known
            .get(&key(series))
            .cloned()
            .unwrap_or_else(|| base.join(sanitize(series)))
    }
}

fn import_into(
    config: &AppConfig,
    downloads: &std::path::Path,
    root: &crate::library::LibraryRoot,
    ids: &[String],
    label: &str,
) -> crate::suwayomi::ImportReport {
    let vivlio = discover_vivlio(config.vivlio_path.as_deref());
    let catalog = super::library::locked_catalog(config, vivlio.as_deref());
    let root_source = crate::library::catalog::source_id(&root.path);
    let manga_copies: Vec<(String, PathBuf)> = catalog
        .items
        .iter()
        .filter(|item| item.content_kind == "manga")
        .flat_map(|item| {
            let name = item.series.clone().unwrap_or_else(|| item.title.clone());
            item.copies
                .iter()
                .filter(|copy| copy.source_id == root_source)
                .map(move |copy| (name.clone(), copy.relative_path.clone()))
        })
        .collect();
    let report = import_chapters_into(downloads, ids, &destination(&root.path, &manga_copies));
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
            "{label} : {} chapitre(s) vers {}",
            report.entries.len(),
            root.name
        );
        let _ = journal::append(&dir, "suwayomi", &title, status, details);
    }
    report
}

#[derive(Deserialize)]
struct AutoRequest {
    root_id: Option<String>,
}

/// Turns automatic import on (into `root_id`) or off. Turning it on starts from now: chapters
/// already downloaded stay a manual choice.
fn set_auto(request: AutoRequest) -> super::ApiResult {
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    if let Some(id) = &request.root_id {
        if !config.library_roots.iter().any(|r| &r.id == id) {
            return Err("Dossier de bibliothèque inconnu.".into());
        }
    }
    auto::update(&super::data_dir()?, |state| {
        if state.root_id.is_none() && request.root_id.is_some() {
            state.since = crate::store::now_secs();
            state.done.clear();
        }
        state.root_id = request.root_id.clone();
    })?;
    Ok(json!({"auto_root": request.root_id}))
}

/// One round of automatic import (called every minute in the background).
pub fn auto_import_tick() -> Result<(), String> {
    let dir = super::data_dir()?;
    let Some(root_id) = auto::load(&dir).root_id else {
        return Ok(());
    };
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let Some(root) = config.library_roots.iter().find(|r| r.id == root_id) else {
        return Ok(());
    };
    let Some(downloads) = downloads_dir(&config) else {
        return Ok(());
    };
    // Disk unplugged: wait for it rather than marking chapters as handled.
    if !root.path.is_dir() || !downloads.is_dir() {
        return Ok(());
    }
    let state = auto::load(&dir);
    let ids = auto::pending(
        &scan_downloads(&downloads)?,
        &state,
        crate::store::now_secs(),
    );
    if ids.is_empty() {
        return Ok(());
    }
    import_into(
        &config,
        &downloads,
        root,
        &ids,
        "Import automatique Suwayomi",
    );
    // Failures are journaled once and not retried every minute; a manual import stays possible.
    auto::update(&dir, |state| state.done.extend(ids))?;
    Ok(())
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
            volume: false,
            is_folder: false,
            path: PathBuf::new(),
        }
    }

    #[test]
    fn chapters_go_to_the_series_folder_or_beside_the_other_series() {
        let root = std::path::Path::new("/m");
        let copies = [
            (
                "One Piece".to_string(),
                PathBuf::from("Bibliotheque/One Piece/One Piece - Chapitre 1200.cbz"),
            ),
            (
                "Détective Conan".to_string(),
                PathBuf::from("Bibliotheque/Detective Conan/T001.cbz"),
            ),
            (
                "Gamaran".to_string(),
                PathBuf::from("Bibliotheque/Gamaran/T001.cbz"),
            ),
            ("Seul".to_string(), PathBuf::from("Autre/Seul/T001.cbz")),
        ];
        let dest = destination(root, &copies);
        assert_eq!(dest("one piece"), root.join("Bibliotheque/One Piece"));
        assert_eq!(
            dest("Détective Conan"),
            root.join("Bibliotheque/Detective Conan")
        );
        assert_eq!(dest("Blue Lock"), root.join("Bibliotheque/Blue Lock"));
        assert_eq!(destination(root, &[])("Blue Lock"), root.join("Blue Lock"));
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
        // Volume 1 is found as "Série - T001", and is not chapter 1.
        let library = vec![ChapterKey::from_file_name("Akane-banashi - T001.cbz").unwrap()];
        let mut volume = chapter("Akane-banashi", Some("001"));
        volume.volume = true;
        let chapter_one = chapter("Akane-banashi", Some("001"));
        assert_eq!(mark_new(&[volume, chapter_one], &library), [false, true]);
    }
}
