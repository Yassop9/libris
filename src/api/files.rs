//! File management of library books: trash with preview, move / rename, integrity check, and
//! opening books or known folders in the system. Every path is a (source id, relative path)
//! pair resolved with the same confinement as covers; nothing here accepts an absolute path.
use super::library::{cover_source_root, resolve_cover_path};
use super::{data_dir, ApiResult};
use crate::config::AppConfig;
use crate::device::detect::discover as discover_vivlio;
use crate::journal::{self, Detail, Status};
use crate::library::catalog::{source_id, CatalogItem};
use crate::library::overrides::Locator;
use crate::library::{files, integrity, scanner};
use crate::platform::{self, Canonical, OpenMode};
use serde::Deserialize;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tiny_http::{Method, Request};

pub(super) fn route(method: &Method, path: &str, request: &mut Request) -> Option<ApiResult> {
    Some(match (method, path) {
        (Method::Post, "/api/library/file/delete-preview") => {
            body(request).and_then(delete_preview)
        }
        (Method::Post, "/api/library/file/delete") => body(request).and_then(delete),
        (Method::Post, "/api/library/file/move") => body(request).and_then(move_book),
        (Method::Get, "/api/library/file/folders") => folders(),
        (Method::Get, "/api/library/integrity") => damaged_list(),
        (Method::Post, "/api/library/integrity/check") => body(request).and_then(check_integrity),
        (Method::Post, "/api/system/open") => body(request).and_then(open),
        (Method::Get, "/api/system/folders") => known_folders(),
        _ => return None,
    })
}

fn body<T: serde::de::DeserializeOwned>(request: &mut Request) -> Result<T, String> {
    serde_json::from_str(&super::read_body(request)?).map_err(|e| format!("Requête invalide : {e}"))
}

#[derive(Deserialize)]
struct BookRef {
    source_id: String,
    relative_path: PathBuf,
}

#[derive(Deserialize)]
struct DeleteRequest {
    source_id: String,
    relative_path: PathBuf,
    confirm_path: String,
}

#[derive(Deserialize)]
pub(super) struct MoveRequest {
    pub(super) source_id: String,
    pub(super) relative_path: PathBuf,
    pub(super) dest_source_id: String,
    #[serde(default)]
    pub(super) folder: String,
    pub(super) name: String,
}

#[derive(Deserialize)]
struct CheckRequest {
    source_id: Option<String>,
    relative_path: Option<PathBuf>,
    #[serde(default)]
    force: bool,
}

#[derive(Deserialize)]
struct OpenRequest {
    /// "book" or "folder".
    what: String,
    #[serde(default)]
    mode: String,
    source_id: Option<String>,
    relative_path: Option<PathBuf>,
    folder: Option<String>,
}

pub(super) struct Located {
    pub(super) path: PathBuf,
    pub(super) vivlio: bool,
    source_id: String,
    relative: PathBuf,
    root: PathBuf,
}

pub(super) fn setup() -> Result<(AppConfig, Option<PathBuf>), String> {
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let vivlio = discover_vivlio(config.vivlio_path.as_deref());
    Ok((config, vivlio))
}

pub(super) fn locate(
    config: &AppConfig,
    vivlio: Option<&Path>,
    source: &str,
    relative: &Path,
) -> Result<Located, String> {
    let root =
        cover_source_root(config, vivlio, source).ok_or("Source introuvable ou débranchée.")?;
    let path = resolve_cover_path(&root, relative)?;
    let vivlio_source = !config
        .library_roots
        .iter()
        .any(|r| source_id(&r.path) == source);
    Ok(Located {
        source_id: source.to_owned(),
        relative: relative.to_path_buf(),
        root,
        path,
        vivlio: vivlio_source,
    })
}

fn locator(l: &Located) -> Locator {
    Locator {
        source_id: l.source_id.clone(),
        relative_path: l.relative.clone(),
    }
}

pub(super) fn log(
    kind: &str,
    title: &str,
    status: Status,
    path: &str,
    outcome: &str,
    message: String,
) {
    if let Ok(dir) = data_dir() {
        let detail = Detail {
            path: path.into(),
            outcome: outcome.into(),
            message,
        };
        let _ = journal::append(&dir, kind, title, status, vec![detail]);
    }
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

fn item_of<'a>(
    catalog: &'a crate::library::catalog::LibraryCatalog,
    source: &str,
    relative: &Path,
) -> Option<&'a CatalogItem> {
    catalog.items.iter().find(|i| {
        i.copies
            .iter()
            .any(|c| c.source_id == source && c.relative_path == relative)
    })
}

// ---------------------------------------------------------------- trash

fn delete_preview(request: BookRef) -> ApiResult {
    let (config, vivlio) = setup()?;
    let book = locate(
        &config,
        vivlio.as_deref(),
        &request.source_id,
        &request.relative_path,
    )?;
    let catalog = super::library::locked_catalog(&config, vivlio.as_deref());
    let item = item_of(&catalog, &book.source_id, &book.relative);
    let me = item.and_then(|i| {
        i.copies
            .iter()
            .find(|c| c.source_id == book.source_id && c.relative_path == book.relative)
    });
    let others: Vec<_> = item
        .iter()
        .flat_map(|i| i.copies.iter())
        .filter(|c| !(c.source_id == book.source_id && c.relative_path == book.relative))
        // Another volume of the same work is not another copy of this book.
        .filter(|c| {
            me.is_some_and(|m| {
                m.content_id == c.content_id
                    || (m.volume_number.is_some() && m.volume_number == c.volume_number)
            })
        })
        .map(|c| {
            json!({
                "source_name": c.source_name, "relative_path": c.relative_path,
                "identical": me.is_some_and(|m| m.content_id == c.content_id),
            })
        })
        .collect();
    let data = data_dir()?;
    let work = item.map(|i| i.id.as_str()).unwrap_or_default();
    let notes = crate::notes::list_for_work(&data, work).map_or(0, |n| n.len());
    let shelves = crate::library::shelves::list(&data).map_or(0, |s| {
        s.iter()
            .filter(|s| s.work_ids.iter().any(|w| w == work))
            .count()
    });
    Ok(json!({
        "path": book.path,
        "relative_path": book.relative,
        "title": item.map(|i| i.title.clone()),
        "source_name": me.map(|c| c.source_name.clone()),
        "size_bytes": std::fs::metadata(&book.path).map_or(0, |m| m.len()),
        "location": if book.vivlio { "Vivlio" } else { "Mac" },
        "others": others,
        "last_copy": others.is_empty(),
        "progress": me.and_then(|c| c.progress.clone()),
        "notes": notes,
        "shelves": shelves,
        "companion": files::companion(&book.path),
        "keeps_progress": book.vivlio,
    }))
}

fn delete(request: DeleteRequest) -> ApiResult {
    let (config, vivlio) = setup()?;
    let book = locate(
        &config,
        vivlio.as_deref(),
        &request.source_id,
        &request.relative_path,
    )?;
    files::confirm_matches(&book.path, &request.confirm_path)?;
    let shown = book.path.to_string_lossy().into_owned();
    match files::trash_book(&book.path, &platform::move_to_trash) {
        Ok(_) => {
            if let Ok(dir) = data_dir() {
                let _ = files::forget_metadata(&dir, &locator(&book));
            }
            let message = "Placé dans la Corbeille (récupérable).".to_owned();
            log(
                "suppression",
                &name_of(&book.path),
                Status::Success,
                &shown,
                "Trashed",
                message.clone(),
            );
            Ok(json!({"message": message}))
        }
        Err(error) => {
            log(
                "suppression",
                &name_of(&book.path),
                Status::Failure,
                &shown,
                "Failed",
                error.clone(),
            );
            Err(error)
        }
    }
}

// ---------------------------------------------------------------- move

fn walk_folders(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.')
                || name.ends_with(".sdr")
                || !entry.file_type().is_ok_and(|t| t.is_dir())
            {
                continue;
            }
            if let Ok(relative) = entry.path().strip_prefix(root) {
                found.push(platform::slash_path(relative));
            }
            if depth < 5 && found.len() < 2000 {
                stack.push((entry.path(), depth + 1));
            }
        }
    }
    found.sort_by_key(|f| f.to_lowercase());
    found
}

/// Destination choices: every configured root with its existing folders (old `dossiers_livres`).
fn folders() -> ApiResult {
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let roots: Vec<_> = config
        .library_roots
        .iter()
        .filter(|r| r.path.is_dir())
        .map(|r| json!({"source_id": source_id(&r.path), "name": r.name, "folders": walk_folders(&r.path)}))
        .collect();
    Ok(json!({"roots": roots}))
}

/// Book id (source, path) before and after: the work id can change with the file name.
fn work_id(
    config: &AppConfig,
    vivlio: Option<&Path>,
    source: &str,
    relative: &Path,
) -> Option<String> {
    let catalog = super::library::locked_catalog(config, vivlio);
    item_of(&catalog, source, relative).map(|i| i.id.clone())
}

pub(super) fn move_book(request: MoveRequest) -> ApiResult {
    static MOVING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one_at_a_time = MOVING.lock().unwrap_or_else(|p| p.into_inner());
    let (config, vivlio) = setup()?;
    let book = locate(
        &config,
        vivlio.as_deref(),
        &request.source_id,
        &request.relative_path,
    )?;
    if book.vivlio {
        return Err("Les livres de la liseuse ne se déplacent pas d’ici : la progression KOReader est liée à leur emplacement.".into());
    }
    let dest = config
        .library_roots
        .iter()
        .find(|r| source_id(&r.path) == request.dest_source_id)
        .ok_or("Dossier de destination introuvable.")?;
    let dest_root = dest.path.canonical().map_err(|e| e.to_string())?;
    let target = files::plan_move(&dest_root, &book.path, &request.folder, &request.name)?;
    if target == book.path {
        return Ok(json!({"message": "Déjà rangé à cet endroit."}));
    }
    let new_relative = target
        .strip_prefix(&dest_root)
        .map_err(|e| e.to_string())?
        .to_path_buf();
    let before = work_id(&config, vivlio.as_deref(), &book.source_id, &book.relative);
    let shown = format!("{} → {}", book.path.display(), target.display());
    if let Err(error) = files::move_file(&book.path, &target, &platform::move_to_trash) {
        log(
            "déplacement",
            &name_of(&book.path),
            Status::Failure,
            &shown,
            "Failed",
            error.clone(),
        );
        return Err(error);
    }
    files::prune_empty_parents(
        &book.root.canonical().unwrap_or(book.root.clone()),
        &book.path,
    );
    let dest_id = request.dest_source_id.clone();
    let moved = Locator {
        source_id: dest_id.clone(),
        relative_path: new_relative.clone(),
    };
    let data = data_dir()?;
    // The file is already moved: a metadata hiccup is reported, never rolled back.
    let mut warnings = Vec::new();
    if let Err(e) = files::relocate_metadata(&data, &locator(&book), &moved) {
        warnings.push(e);
    }
    let after = work_id(&config, vivlio.as_deref(), &dest_id, &new_relative);
    if let (Some(old), Some(new)) = (before, after) {
        let still_there = work_id_exists(&config, vivlio.as_deref(), &old);
        if old != new && !still_there {
            for result in [
                crate::library::shelves::replace_work(&data, &old, &new),
                crate::notes::replace_work(&data, &old, &new),
            ] {
                if let Err(e) = result {
                    warnings.push(e);
                }
            }
        }
    }
    let message = if warnings.is_empty() {
        "Livre déplacé.".to_owned()
    } else {
        format!("Livre déplacé, mais : {}", warnings.join(" "))
    };
    let status = if warnings.is_empty() {
        Status::Success
    } else {
        Status::Partial
    };
    log(
        "déplacement",
        &name_of(&target),
        status,
        &shown,
        "Moved",
        message.clone(),
    );
    Ok(json!({"message": message, "source_id": dest_id, "relative_path": new_relative}))
}

fn work_id_exists(config: &AppConfig, vivlio: Option<&Path>, id: &str) -> bool {
    super::library::locked_catalog(config, vivlio)
        .items
        .iter()
        .any(|i| i.id == id)
}

// ---------------------------------------------------------------- integrity

fn source_roots(config: &AppConfig, vivlio: Option<&Path>) -> Vec<(String, String, PathBuf)> {
    let mut roots: Vec<_> = config
        .library_roots
        .iter()
        .map(|r| (source_id(&r.path), r.name.clone(), r.path.clone()))
        .collect();
    if let Some(v) = vivlio {
        roots.push((source_id(v), "Vivlio".into(), v.join("Livres")));
    }
    roots
}

/// Damaged books known from earlier checks, still unchanged on disk. Reads no archive.
fn damaged_list() -> ApiResult {
    let (config, vivlio) = setup()?;
    let roots = source_roots(&config, vivlio.as_deref());
    let mut list = Vec::new();
    for (source, relative, verdict) in integrity::damaged(&data_dir()?)? {
        let Some((_, name, root)) = roots.iter().find(|r| r.0 == source) else {
            continue;
        };
        if integrity::stamp(&root.join(&relative))
            .is_ok_and(|s| s == (verdict.size, verdict.modified))
        {
            list.push(json!({"source_id": source, "source_name": name, "relative_path": relative, "reason": verdict.damaged}));
        }
    }
    Ok(json!({"damaged": list}))
}

fn check_integrity(request: CheckRequest) -> ApiResult {
    static RUNNING: AtomicBool = AtomicBool::new(false);
    if RUNNING.swap(true, Ordering::SeqCst) {
        return Err("Une vérification est déjà en cours.".into());
    }
    let result = run_check(&request);
    RUNNING.store(false, Ordering::SeqCst);
    result
}

fn run_check(request: &CheckRequest) -> ApiResult {
    let (config, vivlio) = setup()?;
    let data = data_dir()?;
    let mut targets: Vec<(String, String, PathBuf, PathBuf)> = Vec::new(); // source, name, relative, absolute
    if let (Some(source), Some(relative)) = (&request.source_id, &request.relative_path) {
        let book = locate(&config, vivlio.as_deref(), source, relative)?;
        targets.push((source.clone(), String::new(), relative.clone(), book.path));
    } else {
        for (source, name, root) in source_roots(&config, vivlio.as_deref()) {
            let Ok(scan) = scanner::scan_directory(&root) else {
                continue;
            };
            for file in scan
                .files
                .into_iter()
                .filter(|f| integrity::is_checkable(&f.relative_path))
            {
                let path = root.join(&file.relative_path);
                targets.push((source.clone(), name.clone(), file.relative_path, path));
            }
        }
    }
    let (mut checked, mut damaged) = (0, Vec::new());
    for (source, name, relative, path) in targets {
        if !integrity::is_checkable(&path) {
            continue;
        }
        let verdict = integrity::verify(&data, &source, &relative, &path, request.force)?;
        checked += 1;
        if let Some(reason) = verdict.damaged {
            damaged.push(json!({"source_id": source, "source_name": name, "relative_path": relative, "reason": reason}));
        }
    }
    if request.source_id.is_none() {
        let details: Vec<_> = damaged
            .iter()
            .take(100)
            .map(|d| Detail {
                path: d["relative_path"].as_str().unwrap_or_default().into(),
                outcome: "endommagé".into(),
                message: d["reason"].as_str().unwrap_or_default().into(),
            })
            .collect();
        let status = if damaged.is_empty() {
            Status::Success
        } else {
            Status::Partial
        };
        let title = format!(
            "{checked} archive(s) vérifiée(s), {} endommagée(s)",
            damaged.len()
        );
        let _ = journal::append(&data, "vérification", &title, status, details);
    }
    Ok(json!({"checked": checked, "damaged": damaged}))
}

// ---------------------------------------------------------------- open

fn open_mode(mode: &str) -> Result<OpenMode, String> {
    match mode {
        "" | "open" => Ok(OpenMode::Open),
        "reveal" => Ok(OpenMode::Reveal),
        _ => Err("Action inconnue.".into()),
    }
}

/// Identifier → folder, for the folders the app knows about. Nothing else can be opened.
fn folder_table(
    config: &AppConfig,
    vivlio: Option<&Path>,
    data: &Path,
) -> Vec<(String, String, PathBuf)> {
    let mut table: Vec<_> = source_roots(config, vivlio)
        .into_iter()
        .map(|(id, name, path)| {
            (
                format!("library:{id}"),
                format!("Bibliothèque : {name}"),
                path,
            )
        })
        .collect();
    table.push((
        "data".into(),
        "Données de Libris".into(),
        data.to_path_buf(),
    ));
    table.push(("backups".into(), "Sauvegardes".into(), data.join("backups")));
    table.push((
        "connectors".into(),
        "Connecteurs".into(),
        data.join("connectors"),
    ));
    if let Some(dir) = super::suwayomi::downloads_dir(config) {
        table.push((
            "suwayomi_downloads".into(),
            "Téléchargements Suwayomi".into(),
            dir,
        ));
    }
    if let Some(dir) = crate::suwayomi::default_app_dir() {
        table.push(("suwayomi".into(), "Dossier Suwayomi".into(), dir));
    }
    table
}

fn known_folders() -> ApiResult {
    let (config, vivlio) = setup()?;
    let table = folder_table(&config, vivlio.as_deref(), &data_dir()?);
    Ok(
        json!({"folders": table.iter().map(|(id, label, path)| json!({"id": id, "label": label, "path": path})).collect::<Vec<_>>()}),
    )
}

fn open(request: OpenRequest) -> ApiResult {
    let mode = open_mode(&request.mode)?;
    let (config, vivlio) = setup()?;
    let path = match request.what.as_str() {
        "book" => {
            let (Some(source), Some(relative)) = (&request.source_id, &request.relative_path)
            else {
                return Err("Livre manquant.".into());
            };
            locate(&config, vivlio.as_deref(), source, relative)?.path
        }
        "folder" => {
            let id = request.folder.as_deref().ok_or("Dossier manquant.")?;
            let data = data_dir()?;
            let (_, _, path) = folder_table(&config, vivlio.as_deref(), &data)
                .into_iter()
                .find(|(known, _, _)| known == id)
                .ok_or("Dossier inconnu.")?;
            // The app's own folders may not exist yet; the user's folders must.
            if matches!(id, "data" | "backups" | "connectors") {
                std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
            }
            if !path.is_dir() {
                return Err("Dossier introuvable (disque débranché ?).".into());
            }
            path.canonical().map_err(|e| e.to_string())?
        }
        _ => return Err("Cible inconnue.".into()),
    };
    platform::open_path(mode, &path)?;
    Ok(json!({"ok": true}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_mode_rejects_unknown_values() {
        assert_eq!(open_mode("").unwrap(), OpenMode::Open);
        assert_eq!(open_mode("reveal").unwrap(), OpenMode::Reveal);
        assert!(open_mode("rm").is_err());
    }

    #[test]
    fn folder_table_only_offers_known_folders() {
        let config = AppConfig::default();
        let table = folder_table(&config, None, Path::new("/data"));
        let ids: Vec<_> = table.iter().map(|t| t.0.as_str()).collect();
        assert!(ids.contains(&"data") && ids.contains(&"backups") && ids.contains(&"connectors"));
        assert!(table
            .iter()
            .all(|(_, _, p)| p.starts_with("/data") || p.is_absolute()));
    }

    #[test]
    fn walk_folders_lists_nested_visible_folders() {
        let dir = crate::store::test_dir("walk");
        std::fs::create_dir_all(dir.join("A/B")).unwrap();
        std::fs::create_dir_all(dir.join(".cache")).unwrap();
        std::fs::create_dir_all(dir.join("A/Livre.sdr")).unwrap();
        assert_eq!(walk_folders(&dir), ["A", "A/B"]);
    }
}
