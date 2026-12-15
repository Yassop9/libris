//! Shelves as real folders: create a shelf folder, and "Ranger dans ma bibliothèque", which
//! moves the files of a series into a shelf folder with the same safe move as the file manager
//! (confinement, no overwrite, metadata and virtual shelves follow, journal). Always previewed
//! first; the move only runs when the request says `confirm`.
use super::files::{locate, move_book, setup, MoveRequest};
use super::{data_dir, ApiResult};
use crate::journal::{self, Detail, Status};
use crate::library::catalog::source_id;
use crate::library::files::{plan_folder, plan_move};
use crate::platform::Canonical;
use serde::Deserialize;
use serde_json::json;
use std::path::{Path, PathBuf};
use tiny_http::{Method, Request};

const MAX_ITEMS: usize = 500;

pub(super) fn route(method: &Method, path: &str, request: &mut Request) -> Option<ApiResult> {
    let body = |request: &mut Request| super::read_body(request);
    Some(match (method, path) {
        (Method::Post, "/api/shelves/folder") => body(request)
            .and_then(|b| parse(&b))
            .and_then(create_folder),
        (Method::Post, "/api/shelves/tidy") => body(request).and_then(|b| parse(&b)).and_then(tidy),
        (Method::Post, "/api/library/split-pages") => {
            body(request).and_then(|b| parse(&b)).and_then(split_pages)
        }
        _ => return None,
    })
}

fn parse<T: serde::de::DeserializeOwned>(body: &str) -> Result<T, String> {
    serde_json::from_str(body).map_err(|e| format!("Requête invalide : {e}"))
}

#[derive(Deserialize)]
struct FolderRequest {
    dest_source_id: String,
    name: String,
}

#[derive(Deserialize)]
struct Item {
    source_id: String,
    relative_path: PathBuf,
}

#[derive(Deserialize)]
struct TidyRequest {
    items: Vec<Item>,
    dest_source_id: String,
    /// Shelf = top-level folder of the destination library folder; empty means the folder itself.
    #[serde(default)]
    shelf: String,
    #[serde(default)]
    confirm: bool,
}

/// Folder (below the destination root) and file name for a book at `relative`. Layout is
/// `shelf/series/file`: the first folder is the shelf being left, the rest (series) is kept.
/// With a single folder level it is kept too, so no information is ever dropped.
pub fn target_folder(relative: &Path, shelf: &str) -> (String, String) {
    let parts: Vec<String> = relative
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let (name, dirs) = parts
        .split_last()
        .map_or(("", &[][..]), |(n, d)| (n.as_str(), d));
    let keep = if dirs.len() >= 2 { &dirs[1..] } else { dirs };
    let folder: Vec<&str> = std::iter::once(shelf.trim())
        .filter(|s| !s.is_empty())
        .chain(keep.iter().map(String::as_str))
        .collect();
    (folder.join("/"), name.to_owned())
}

fn create_folder(request: FolderRequest) -> ApiResult {
    let name = request.name.trim();
    if name.contains(['/', '\\']) {
        return Err("Le nom d’une étagère ne contient pas de « / ».".into());
    }
    let (config, _) = setup()?;
    let root = config
        .library_roots
        .iter()
        .find(|r| source_id(&r.path) == request.dest_source_id)
        .ok_or("Dossier de bibliothèque introuvable.")?;
    let root = root.path.canonical().map_err(|e| e.to_string())?;
    let folder = plan_folder(&root, name)?;
    if name.is_empty() || folder == root {
        return Err("Le nom de l’étagère ne peut pas être vide.".into());
    }
    if folder.exists() {
        return Err("Cette étagère existe déjà.".into());
    }
    std::fs::create_dir_all(&folder).map_err(|e| format!("Création impossible : {e}"))?;
    if let Ok(data) = data_dir() {
        let detail = Detail {
            path: folder.display().to_string(),
            outcome: "Created".into(),
            message: "Étagère créée.".into(),
        };
        let _ = journal::append(&data, "étagère", name, Status::Success, vec![detail]);
    }
    Ok(json!({"message": format!("Étagère « {name} » créée."), "shelf": name}))
}

fn tidy(request: TidyRequest) -> ApiResult {
    if request.items.is_empty() || request.items.len() > MAX_ITEMS {
        return Err(format!("Choisis entre 1 et {MAX_ITEMS} livres."));
    }
    let (config, vivlio) = setup()?;
    let dest = config
        .library_roots
        .iter()
        .find(|r| source_id(&r.path) == request.dest_source_id)
        .ok_or("Dossier de destination introuvable.")?;
    let dest_root = dest.path.canonical().map_err(|e| e.to_string())?;
    // The shelf must be one existing folder or none; typos never create folders here.
    let shelf = request.shelf.trim();
    if shelf.contains(['/', '\\']) {
        return Err("Une étagère est un dossier de premier niveau.".into());
    }
    if !shelf.is_empty() && !plan_folder(&dest_root, shelf)?.is_dir() {
        return Err("Cette étagère n’existe pas : crée-la d’abord.".into());
    }
    let mut plan = Vec::new();
    for item in &request.items {
        let (folder, name) = target_folder(&item.relative_path, shelf);
        let mut row = json!({"source_id": item.source_id, "relative_path": item.relative_path, "name": name,
            "target": if folder.is_empty() { name.clone() } else { format!("{folder}/{name}") }});
        let (status, reason) = match locate(
            &config,
            vivlio.as_deref(),
            &item.source_id,
            &item.relative_path,
        ) {
            Err(e) => ("blocked", e),
            Ok(book) if book.vivlio => (
                "reader",
                "Reste sur la liseuse : la progression KOReader est liée à son emplacement.".into(),
            ),
            Ok(book) => match plan_move(&dest_root, &book.path, &folder, &name) {
                Ok(target) if target == book.path => ("already", String::new()),
                Ok(_) => ("move", String::new()),
                Err(e) => ("blocked", e),
            },
        };
        row["status"] = json!(status);
        row["reason"] = json!(reason);
        plan.push((status, row));
    }
    let count = |s: &str| plan.iter().filter(|(status, _)| *status == s).count();
    let movable = count("move");
    if !request.confirm {
        let rows: Vec<_> = plan.into_iter().map(|(_, row)| row).collect();
        return Ok(json!({"preview": true, "movable": movable, "items": rows}));
    }
    let mut moved = 0;
    let mut rows = Vec::new();
    for ((status, mut row), item) in plan.into_iter().zip(&request.items) {
        if status == "move" {
            let (folder, name) = target_folder(&item.relative_path, shelf);
            match move_book(MoveRequest {
                source_id: item.source_id.clone(),
                relative_path: item.relative_path.clone(),
                dest_source_id: request.dest_source_id.clone(),
                folder,
                name,
            }) {
                Ok(_) => {
                    moved += 1;
                    row["status"] = json!("moved");
                }
                Err(e) => {
                    row["status"] = json!("failed");
                    row["reason"] = json!(e);
                }
            }
        }
        rows.push(row);
    }
    let kept = rows.len() - moved;
    let message = if moved == 0 {
        "Rien n’a été déplacé.".to_owned()
    } else {
        format!(
            "{moved} fichier(s) rangé(s) sur le disque{}.",
            if kept > 0 {
                format!(", {kept} laissé(s) en place")
            } else {
                String::new()
            }
        )
    };
    Ok(json!({"preview": false, "moved": moved, "message": message, "items": rows}))
}

#[derive(Deserialize)]
struct SplitRequest {
    title: String,
    items: Vec<Item>,
}

/// Cuts the pages glued into one tall image in a series' CBZ files on the Mac. Each fixed chapter
/// replaces its file; the original goes to the trash, so nothing is lost.
fn split_pages(request: SplitRequest) -> ApiResult {
    if request.items.is_empty() || request.items.len() > MAX_ITEMS {
        return Err(format!("Choisis entre 1 et {MAX_ITEMS} chapitres."));
    }
    let (config, vivlio) = setup()?;
    let (mut chapters, mut images, mut details) = (0, 0, Vec::new());
    let mut failed = 0;
    for item in &request.items {
        let book = match locate(
            &config,
            vivlio.as_deref(),
            &item.source_id,
            &item.relative_path,
        ) {
            Ok(book) if !book.vivlio => book,
            _ => continue, // reader copies are never rewritten here
        };
        if !book
            .path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("cbz"))
        {
            continue;
        }
        let path = item.relative_path.to_string_lossy().into_owned();
        let split = book.path.with_extension("cbz.split");
        let result = crate::library::pages::split_stacked(&book.path, &split).and_then(|cut| {
            if cut == 0 {
                return Ok(0);
            }
            crate::platform::move_to_trash(&book.path).map_err(std::io::Error::other)?;
            std::fs::rename(&split, &book.path)?;
            Ok(cut)
        });
        match result {
            Ok(0) => {}
            Ok(cut) => {
                chapters += 1;
                images += cut;
                details.push(Detail {
                    path,
                    outcome: "Split".into(),
                    message: format!("{cut} image(s) recoupée(s), original à la corbeille"),
                });
            }
            Err(e) => {
                let _ = std::fs::remove_file(&split);
                failed += 1;
                details.push(Detail {
                    path,
                    outcome: "Failed".into(),
                    message: e.to_string(),
                });
            }
        }
    }
    if !details.is_empty() {
        let status = match (chapters, failed) {
            (_, 0) => Status::Success,
            (0, _) => Status::Failure,
            _ => Status::Partial,
        };
        let _ = journal::append(&data_dir()?, "pages", &request.title, status, details);
    }
    Ok(json!({"chapters": chapters, "images": images, "failed": failed}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(relative: &str, shelf: &str) -> String {
        let (folder, name) = target_folder(Path::new(relative), shelf);
        format!("{folder}|{name}")
    }

    #[test]
    fn series_folder_is_kept_and_the_old_shelf_is_replaced() {
        assert_eq!(
            target("Mangas/One Piece/t1.cbz", "Romans"),
            "Romans/One Piece|t1.cbz"
        );
        assert_eq!(
            target("Mangas/One Piece/Arc 1/t1.cbz", "Romans"),
            "Romans/One Piece/Arc 1|t1.cbz"
        );
        assert_eq!(
            target("Mangas/One Piece/t1.cbz", "Mangas"),
            "Mangas/One Piece|t1.cbz"
        );
    }

    #[test]
    fn shallow_layouts_never_lose_a_folder_level() {
        assert_eq!(
            target("One Piece/t1.cbz", "Romans"),
            "Romans/One Piece|t1.cbz"
        );
        assert_eq!(target("t1.cbz", "Romans"), "Romans|t1.cbz");
        assert_eq!(target("t1.cbz", ""), "|t1.cbz");
        assert_eq!(target("Mangas/One Piece/t1.cbz", ""), "One Piece|t1.cbz");
    }
}
