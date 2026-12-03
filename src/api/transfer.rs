//! Send books to the reader and remove them from it. No global lock: transfers can be long.
use crate::config::AppConfig;
use crate::device::detect::discover as discover_vivlio;
use crate::device::transfer::{self, ConflictPolicy, FileStatus, ItemKind, TransferItem};
use crate::journal::{self, Detail, Status};
use crate::library::catalog::{BookCopy, CatalogItem, LibraryCatalog, SourceKind};
use crate::platform::Canonical;
use serde::Deserialize;
use serde_json::json;
use std::path::{Component, Path, PathBuf};
use tiny_http::{Method, Request};

pub(super) fn route(
    method: &Method,
    path: &str,
    request: &mut Request,
) -> Option<super::ApiResult> {
    Some(match (method, path) {
        (Method::Post, "/api/device/send") => parse(request).and_then(send),
        (Method::Post, "/api/device/remove") => parse(request).and_then(remove),
        _ => return None,
    })
}

fn parse<T: serde::de::DeserializeOwned>(request: &mut Request) -> Result<T, String> {
    serde_json::from_str(&super::read_body(request)?).map_err(|e| format!("Requête invalide : {e}"))
}

#[derive(Deserialize)]
struct CopyRef {
    source_id: String,
    relative_path: PathBuf,
}

#[derive(Deserialize)]
struct SendRequest {
    item_id: String,
    copies: Vec<CopyRef>,
    #[serde(default)]
    policy: String,
    #[serde(default)]
    optimize_epub: bool,
}

#[derive(Deserialize)]
struct RemoveRequest {
    item_id: String,
    /// Relative to the reader's `Livres` folder, as in the catalog.
    relative_path: PathBuf,
}

/// Resolves `relative` under `root`, refusing anything that escapes it (`..`, absolute, symlinks out).
fn resolve_in_root(root: &Path, relative: &Path) -> Result<PathBuf, String> {
    let refuse = || format!("Chemin refusé : {}", relative.display());
    if relative
        .components()
        .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(refuse());
    }
    let file = root.join(relative).canonical().map_err(|_| refuse())?;
    let root = root.canonical().map_err(|_| refuse())?;
    (file.starts_with(&root) && file.is_file())
        .then_some(file)
        .ok_or_else(refuse)
}

fn volume_text(number: f64) -> String {
    if number.fract() == 0.0 {
        format!("{}", number as i64)
    } else {
        number.to_string()
    }
}

fn transfer_item(item: &CatalogItem, copy: &BookCopy, source: PathBuf) -> TransferItem {
    let volume = copy.volume_number.map(volume_text);
    let stem = copy
        .relative_path
        .file_stem()
        .map_or_else(|| item.title.clone(), |s| s.to_string_lossy().into_owned());
    TransferItem {
        source,
        kind: if item.content_kind == "manga" {
            ItemKind::Manga
        } else {
            ItemKind::Novel
        },
        series: item
            .series
            .clone()
            .or_else(|| volume.is_some().then(|| item.title.clone())),
        title: if volume.is_some() {
            item.title.clone()
        } else {
            stem
        },
        volume,
    }
}

fn find_item(catalog: &LibraryCatalog, id: &str) -> Result<CatalogItem, String> {
    catalog
        .items
        .iter()
        .find(|i| i.id == id)
        .cloned()
        .ok_or_else(|| "Livre introuvable dans la bibliothèque.".into())
}

/// Mac files only: the reader is never a source.
fn mac_file(config: &AppConfig, copy: &BookCopy) -> Result<PathBuf, String> {
    if copy.source_kind == SourceKind::Vivlio {
        return Err("Une copie de la liseuse ne peut pas servir de source.".into());
    }
    let root = super::library::cover_source_root(config, None, &copy.source_id)
        .ok_or("Source introuvable.")?;
    resolve_in_root(&root, &copy.relative_path)
}

/// Returns the file to send and a note about the optimisation (falls back to the original).
fn optimized(source: &Path, cache_dir: &Path) -> (PathBuf, String) {
    use crate::epub::Outcome;
    use sha2::{Digest, Sha256};
    let keep = |note: String| (source.to_path_buf(), note);
    let stamp = std::fs::metadata(source)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    let key: String = Sha256::digest(format!("{}\0{stamp}", source.display()))
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let out = cache_dir.join(format!("{key}.epub"));
    if out.is_file() {
        return (out, "EPUB optimisé".into());
    }
    if std::fs::create_dir_all(cache_dir).is_err() {
        return keep("Optimisation impossible : original envoyé".into());
    }
    match crate::epub::normalize(source, &out) {
        Ok(r) => match r.outcome {
            Outcome::Normalized => (out, "EPUB optimisé".into()),
            Outcome::AlreadyNormalized => keep("EPUB déjà optimisé".into()),
            Outcome::NothingToDo => keep("Rien à optimiser".into()),
            Outcome::NotApplicable(why) => keep(format!("Non optimisable : {why}")),
        },
        Err(e) => keep(format!("Optimisation échouée : {e}")),
    }
}

fn policy_of(name: &str) -> Result<ConflictPolicy, String> {
    match name {
        "" | "ignore" => Ok(ConflictPolicy::Ignore),
        "keep_both" => Ok(ConflictPolicy::KeepBoth),
        "replace" => Ok(ConflictPolicy::Replace),
        other => Err(format!("Politique inconnue : {other}")),
    }
}

fn send(req: SendRequest) -> super::ApiResult {
    let policy = policy_of(&req.policy)?;
    if req.copies.is_empty() {
        return Err("Aucun volume à envoyer.".into());
    }
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let device = discover_vivlio(config.vivlio_path.as_deref()).ok_or("Liseuse non connectée.")?;
    let catalog = super::library::locked_catalog(&config, Some(&device));
    let item = find_item(&catalog, &req.item_id)?;
    let data = super::data_dir()?;

    let mut items = vec![];
    let mut notes = vec![];
    for wanted in &req.copies {
        let copy = item
            .copies
            .iter()
            .find(|c| c.source_id == wanted.source_id && c.relative_path == wanted.relative_path)
            .ok_or_else(|| format!("Copie inconnue : {}", wanted.relative_path.display()))?;
        let mut source = mac_file(&config, copy)?;
        let mut note = String::new();
        if req.optimize_epub
            && source
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("epub"))
        {
            (source, note) = optimized(&source, &data.join("cache/optimized"));
        }
        items.push(transfer_item(&item, copy, source));
        notes.push(note);
    }

    let report = transfer::send(&device, &items, policy);
    let failed = report
        .files
        .iter()
        .filter(|f| f.status == FileStatus::Failed)
        .count();
    let status = match (report.error.is_some(), failed) {
        (false, 0) => Status::Success,
        (true, _) => Status::Failure,
        (_, n) if n == report.files.len() => Status::Failure,
        _ => Status::Partial,
    };
    let mut details: Vec<Detail> = report
        .files
        .iter()
        .zip(&notes)
        .map(|(f, note)| Detail {
            path: f
                .destination
                .clone()
                .unwrap_or_else(|| f.source.to_string_lossy().into_owned()),
            outcome: format!("{:?}", f.status),
            message: if note.is_empty() {
                f.message.clone()
            } else {
                format!("{} ({note})", f.message)
            },
        })
        .collect();
    if let Some(e) = &report.error {
        details.push(Detail {
            path: item.title.clone(),
            outcome: "Refused".into(),
            message: e.clone(),
        });
    }
    let _ = journal::append(&data, "envoi", &item.title, status, details);
    let files: Vec<_> = report
        .files
        .iter()
        .zip(&notes)
        .map(|(f, note)| {
            json!({"source":f.source,"destination":f.destination,"status":f.status,
                   "message":f.message,"optimization":note})
        })
        .collect();
    Ok(json!({"error":report.error,"files":files}))
}

fn remove(req: RemoveRequest) -> super::ApiResult {
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let device = discover_vivlio(config.vivlio_path.as_deref()).ok_or("Liseuse non connectée.")?;
    let catalog = super::library::locked_catalog(&config, Some(&device));
    let item = find_item(&catalog, &req.item_id)?;
    let on_reader = item
        .copies
        .iter()
        .find(|c| c.source_kind == SourceKind::Vivlio && c.relative_path == req.relative_path)
        .ok_or("Cette copie n’est pas sur la liseuse.")?;
    let mac_copies: Vec<PathBuf> = item
        .copies
        .iter()
        .filter(|c| c.source_kind != SourceKind::Vivlio && c.content_id == on_reader.content_id)
        .filter_map(|c| mac_file(&config, c).ok())
        .collect();
    let device_rel = Path::new("Livres").join(&req.relative_path);
    let result = transfer::remove(&device, &device_rel.to_string_lossy(), &mac_copies);
    let (status, outcome, message) = match &result {
        Ok(transfer::RemoveOutcome::Deleted) => (
            Status::Success,
            "Deleted",
            "Supprimé (copie identique sur le Mac)".to_owned(),
        ),
        Ok(transfer::RemoveOutcome::SetAside { destination }) => (
            Status::Success,
            "SetAside",
            format!("Mis de côté : {destination}"),
        ),
        Err(e) => (Status::Failure, "Failed", e.clone()),
    };
    let detail = Detail {
        path: device_rel.to_string_lossy().into_owned(),
        outcome: outcome.into(),
        message,
    };
    let _ = journal::append(
        &super::data_dir()?,
        "retrait",
        &item.title,
        status,
        vec![detail],
    );
    Ok(json!({"outcome": result?}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(kind: &str, series: Option<&str>) -> CatalogItem {
        CatalogItem {
            id: "i".into(),
            title: "Berserk".into(),
            series: series.map(str::to_owned),
            author: None,
            formats: vec![],
            content_kind: kind.into(),
            conflict: false,
            size_bytes: 0,
            copies: vec![],
            progress: None,
            cover_url: None,
            duplicates: None,
        }
    }

    fn copy(volume: Option<f64>, path: &str) -> BookCopy {
        BookCopy {
            source_id: "s".into(),
            source_name: "S".into(),
            source_kind: SourceKind::Local,
            relative_path: path.into(),
            size_bytes: 1,
            modified_unix: 0,
            content_id: "c".into(),
            volume_number: volume,
            progress: None,
            isbn: None,
        }
    }

    #[test]
    fn maps_catalog_copy_to_transfer_item() {
        let t = transfer_item(
            &item("manga", None),
            &copy(Some(7.5), "a/b.cbz"),
            "/x/b.cbz".into(),
        );
        assert_eq!(t.kind, ItemKind::Manga);
        assert_eq!(t.series.as_deref(), Some("Berserk"));
        assert_eq!(t.volume.as_deref(), Some("7.5"));
        let t = transfer_item(
            &item("light_novel", Some("Saga")),
            &copy(Some(3.0), "c.epub"),
            "/x".into(),
        );
        assert_eq!(
            (t.kind, t.series.as_deref(), t.volume.as_deref()),
            (ItemKind::Novel, Some("Saga"), Some("3"))
        );
        let t = transfer_item(&item("book", None), &copy(None, "d/Solo.epub"), "/x".into());
        assert_eq!((t.series, t.volume, t.title.as_str()), (None, None, "Solo"));
    }

    #[test]
    fn resolve_stays_inside_root() {
        let dir = crate::store::test_dir("transfer-resolve");
        let root = dir.join("root");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("sub/a.epub"), b"x").unwrap();
        std::fs::write(dir.join("secret.epub"), b"x").unwrap();
        assert!(resolve_in_root(&root, Path::new("sub/a.epub")).is_ok());
        assert!(resolve_in_root(&root, Path::new("../secret.epub")).is_err());
        assert!(resolve_in_root(&root, Path::new("/etc/hosts")).is_err());
        assert!(resolve_in_root(&root, Path::new("sub")).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.join("secret.epub"), root.join("link.epub")).unwrap();
            assert!(resolve_in_root(&root, Path::new("link.epub")).is_err());
        }
    }

    #[test]
    fn policies() {
        assert_eq!(policy_of("replace").unwrap(), ConflictPolicy::Replace);
        assert!(policy_of("x").is_err());
    }
}
