//! Send books to the reader (as background jobs with per-file progress), replace them keeping
//! the reading progress, remove them, free space, and restore what was set aside.
use crate::config::AppConfig;
use crate::device::aside;
use crate::device::detect::discover as discover_vivlio;
use crate::device::transfer::{
    self, fsops, replace, ConflictPolicy, FileStatus, ItemKind, Observer, RemoveOutcome,
    TransferItem,
};
use crate::epub::Options;
use crate::jobs::{self, FileState, Job};
use crate::journal::{self, Detail, Status};
use crate::library::catalog::{BookCopy, CatalogItem, LibraryCatalog, SourceKind};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use tiny_http::{Method, Request};

pub(super) fn route(
    method: &Method,
    path: &str,
    request: &mut Request,
) -> Option<super::ApiResult> {
    Some(match (method, path) {
        (Method::Get, "/api/jobs") => Ok(json!({"jobs": jobs::list()})),
        (Method::Post, "/api/jobs/cancel") => {
            parse::<IdRequest>(request).map(|r| json!({"cancelled": jobs::cancel(&r.id)}))
        }
        (Method::Post, "/api/device/send") => parse(request).and_then(send),
        (Method::Post, "/api/device/replace") => parse(request).and_then(replace_on_reader),
        (Method::Post, "/api/device/remove") => parse(request).and_then(remove),
        (Method::Get, "/api/device/missing") => missing(),
        (Method::Post, "/api/device/send-missing") => parse(request).and_then(send_missing),
        (Method::Get, "/api/device/free-space") => free_space_candidates(),
        (Method::Post, "/api/device/free-space") => free_space(),
        (Method::Get, "/api/device/aside") => {
            with_device(|_, device| Ok(json!({"groups": aside::list(&device)})))
        }
        (Method::Post, "/api/device/aside/restore") => parse::<IdRequest>(request).and_then(|r| {
            with_device(|data, device| {
                let restored = aside::restore(&device, &r.id)?;
                let detail = restored
                    .iter()
                    .map(|p| Detail {
                        path: p.clone(),
                        outcome: "Restored".into(),
                        message: "Remis en place".into(),
                    })
                    .collect();
                let _ = journal::append(&data, "restauration", &r.id, Status::Success, detail);
                Ok(json!({"restored": restored}))
            })
        }),
        _ => return None,
    })
}

fn parse<T: serde::de::DeserializeOwned>(request: &mut Request) -> Result<T, String> {
    serde_json::from_str(&super::read_body(request)?).map_err(|e| format!("Requête invalide : {e}"))
}

fn with_device<R>(f: impl FnOnce(PathBuf, PathBuf) -> Result<R, String>) -> Result<R, String> {
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let device = discover_vivlio(config.vivlio_path.as_deref()).ok_or("Liseuse non connectée.")?;
    f(super::data_dir()?, device)
}

#[derive(Deserialize)]
struct IdRequest {
    id: String,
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
    /// `None`: follow the "optimiser à l'envoi" setting.
    #[serde(default)]
    optimize_epub: Option<bool>,
}

#[derive(Deserialize)]
struct ReplaceRequest {
    item_id: String,
    /// Relative to the reader's `Livres` folder, as in the catalog.
    reader_path: PathBuf,
    /// The Mac file that replaces it.
    source: CopyRef,
    #[serde(default)]
    optimize_epub: Option<bool>,
}

#[derive(Deserialize)]
struct RemoveRequest {
    item_id: String,
    /// Relative to the reader's `Livres` folder, as in the catalog.
    relative_path: PathBuf,
    /// The reader holds the only copy: keep it aside (restorable) instead of refusing.
    #[serde(default)]
    only_copy_ok: bool,
}

/// Resolves `relative` under `root`, refusing anything that escapes it (`..`, absolute, file links).
/// Folder links inside the root are followed, as the library scan does (e.g. `Bibliotheque` -> an SSD):
/// the file must then stay under the folder such a link leads to.
pub(super) fn resolve_in_root(root: &Path, relative: &Path) -> Result<PathBuf, String> {
    let refuse = || format!("Chemin refusé : {}", relative.display());
    if relative
        .components()
        .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(refuse());
    }
    let file = crate::library::covers::canonical_book_path(root, relative).map_err(|_| refuse())?;
    file.is_file().then_some(file).ok_or_else(refuse)
}

fn volume_text(number: f64) -> String {
    if number.fract() == 0.0 {
        format!("{}", number as i64)
    } else {
        number.to_string()
    }
}

fn transfer_item(item: &CatalogItem, copy: &BookCopy, source: PathBuf) -> TransferItem {
    let stem = copy
        .relative_path
        .file_stem()
        .map_or_else(|| item.title.clone(), |s| s.to_string_lossy().into_owned());
    // "Série - Chapitre 1201" keeps its name: its number is a chapter, not volume 1201.
    let chapter = copy
        .relative_path
        .file_name()
        .and_then(|n| crate::suwayomi::ChapterKey::from_file_name(&n.to_string_lossy()))
        .filter(|key| !key.volume);
    let volume = copy
        .volume_number
        .filter(|_| chapter.is_none())
        .map(volume_text);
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
            .or_else(|| chapter.map(|key| key.series))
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

fn policy_of(name: &str) -> Result<ConflictPolicy, String> {
    match name {
        "" | "ignore" => Ok(ConflictPolicy::Ignore),
        "keep_both" => Ok(ConflictPolicy::KeepBoth),
        "replace" => Ok(ConflictPolicy::Replace),
        other => Err(format!("Politique inconnue : {other}")),
    }
}

fn is_epub(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("epub"))
}

/// Options to optimise with, when optimisation applies to this request.
fn optim_options(config: &AppConfig, asked: Option<bool>) -> Option<Options> {
    asked
        .unwrap_or(config.epub_optim.auto)
        .then(|| config.epub_optim.options.clone())
}

/// Returns the file to send and a note about the optimisation (falls back to the original).
pub(super) fn optimized(source: &Path, cache_dir: &Path, opts: &Options) -> (PathBuf, String) {
    use crate::epub::Outcome;
    use sha2::{Digest, Sha256};
    let keep = |note: String| (source.to_path_buf(), note);
    let stamp = std::fs::metadata(source)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    let key: String = Sha256::digest(format!("{}\0{stamp}\0{opts:?}", source.display()))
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
    match crate::epub::normalize_with(source, &out, opts) {
        Ok(r) => match r.outcome {
            Outcome::Normalized => (out, "EPUB optimisé".into()),
            Outcome::AlreadyNormalized => keep("EPUB déjà optimisé".into()),
            Outcome::NothingToDo => keep("Rien à optimiser".into()),
            Outcome::NotApplicable(why) => keep(format!("Non optimisable : {why}")),
        },
        Err(e) => keep(format!("Optimisation échouée : {e}")),
    }
}

/// Optimised copies sent to the reader: they differ from the Mac original, so this remembers
/// which original (content id) each one came from, and the hash that was written.
#[derive(Serialize, Deserialize, Clone)]
struct SentOptimized {
    original_content_id: String,
    sha256: String,
}

type Registry = std::collections::BTreeMap<String, SentOptimized>;

fn registry_file(data: &Path) -> PathBuf {
    data.join("optimized-sent.json")
}

fn registry(data: &Path) -> Registry {
    crate::store::read_json(&registry_file(data)).unwrap_or_default()
}

fn remember(data: &Path, device_rel: &str, original: &str, sha256: String) {
    let entry = SentOptimized {
        original_content_id: original.into(),
        sha256,
    };
    let _ = crate::store::update_json(&registry_file(data), |r: &mut Registry| {
        r.insert(device_rel.to_string(), entry);
    });
}

/// The Mac copy that proves `reader_copy` is safe elsewhere: same content, or the original of
/// an optimised copy that still matches what was sent.
fn mac_equivalent<'a>(
    item: &'a CatalogItem,
    reader_copy: &BookCopy,
    reg: &Registry,
    device: &Path,
) -> Option<&'a BookCopy> {
    let mac = |id: &str| {
        item.copies
            .iter()
            .find(|c| c.source_kind != SourceKind::Vivlio && c.content_id == id)
    };
    mac(&reader_copy.content_id).or_else(|| {
        let key =
            crate::platform::slash_path(&Path::new("Livres").join(&reader_copy.relative_path));
        let sent = reg.get(&key)?;
        let now = fsops::sha256(&device.join(&key)).ok()?;
        (now == sent.sha256)
            .then(|| mac(&sent.original_content_id))
            .flatten()
    })
}

struct Obs<'a> {
    job: &'a Job,
    index: usize,
}

impl Observer for Obs<'_> {
    fn cancelled(&self) -> bool {
        self.job.cancelled()
    }
    fn bytes(&self, done: u64) {
        self.job.update(self.index, |f| f.done_bytes = done);
    }
}

/// A file to send, with what the registry needs to remember about it.
struct Planned {
    item: TransferItem,
    original_content_id: String,
}

fn plan_copies(
    config: &AppConfig,
    wanted: &[(&CatalogItem, &BookCopy)],
) -> Result<Vec<Planned>, String> {
    wanted
        .iter()
        .map(|(item, copy)| {
            Ok(Planned {
                item: transfer_item(item, copy, mac_file(config, copy)?),
                original_content_id: copy.content_id.clone(),
            })
        })
        .collect()
}

fn dest_name(item: &TransferItem) -> String {
    transfer::naming::dest_relative(item)
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

fn state_of(status: FileStatus) -> FileState {
    match status {
        FileStatus::Copied => FileState::Done,
        FileStatus::AlreadyPresent | FileStatus::Skipped => FileState::Skipped,
        FileStatus::Failed => FileState::Error,
        FileStatus::Cancelled => FileState::Cancelled,
    }
}

/// Starts the background job and returns at once; the UI polls `/api/jobs`.
fn spawn_send(
    config: &AppConfig,
    device: PathBuf,
    data: PathBuf,
    plans: Vec<Planned>,
    policy: ConflictPolicy,
    opts: Option<Options>,
    title: String,
) -> super::ApiResult {
    if plans.is_empty() {
        return Err("Aucun volume à envoyer.".into());
    }
    let items: Vec<TransferItem> = plans.iter().map(|p| p.item.clone()).collect();
    transfer::check_space(&device, &items)?;
    let files = plans
        .iter()
        .map(|p| {
            (
                dest_name(&p.item),
                std::fs::metadata(&p.item.source).map_or(0, |m| m.len()),
            )
        })
        .collect();
    let job = jobs::start("send", &title, files);
    let id = job.id().to_string();
    let cache = data.join("cache/optimized");
    let _ = config;
    std::thread::spawn(move || {
        run_send(
            &job,
            &device,
            &data,
            &cache,
            plans,
            policy,
            opts.as_ref(),
            &title,
        )
    });
    Ok(json!({"job_id": id}))
}

#[allow(clippy::too_many_arguments)]
fn run_send(
    job: &Arc<Job>,
    device: &Path,
    data: &Path,
    cache: &Path,
    plans: Vec<Planned>,
    policy: ConflictPolicy,
    opts: Option<&Options>,
    title: &str,
) {
    let stamp = fsops::timestamp();
    let (mut details, mut done, mut failed) = (vec![], 0, 0);
    let mut fatal = None;
    for (i, mut plan) in plans.into_iter().enumerate() {
        if job.cancelled() {
            break;
        }
        if !device.is_dir() {
            fatal = Some(
                "La Vivlio a été débranchée : envoi interrompu, aucun fichier partiel conservé."
                    .to_string(),
            );
            break;
        }
        job.update(i, |f| f.state = FileState::Running);
        let mut note = String::new();
        let mut optimized_sha = None;
        if let Some(o) = opts.filter(|_| is_epub(&plan.item.source)) {
            job.update(i, |f| f.message = "Optimisation…".into());
            let original = plan.item.source.clone();
            (plan.item.source, note) = optimized(&original, cache, o);
            if plan.item.source != original {
                optimized_sha = fsops::sha256(&plan.item.source).ok();
            }
            let size = std::fs::metadata(&plan.item.source).map_or(0, |m| m.len());
            job.update(i, |f| f.total_bytes = size);
        }
        let report =
            transfer::send_item(device, &plan.item, policy, &stamp, &Obs { job, index: i });
        let message = if note.is_empty() {
            report.message.clone()
        } else {
            format!("{} ({note})", report.message)
        };
        if report.status == FileStatus::Copied {
            done += 1;
            if let (Some(sha), Some(dest)) = (optimized_sha, &report.destination) {
                remember(data, dest, &plan.original_content_id, sha);
            }
        }
        failed += usize::from(report.status == FileStatus::Failed);
        details.push(Detail {
            path: report
                .destination
                .clone()
                .unwrap_or_else(|| report.source.to_string_lossy().into_owned()),
            outcome: format!("{:?}", report.status),
            message: message.clone(),
        });
        job.update(i, |f| {
            f.state = state_of(report.status);
            f.message = message;
            f.destination = report.destination;
            if report.status == FileStatus::Copied {
                f.done_bytes = f.total_bytes;
            }
        });
        if report.status == FileStatus::Cancelled {
            break;
        }
    }
    job.cancel_pending();
    let status = match (&fatal, failed, done) {
        (Some(_), _, _) => Status::Failure,
        (None, 0, _) => Status::Success,
        (None, _, 0) => Status::Failure,
        _ => Status::Partial,
    };
    if job.cancelled() {
        details.push(Detail {
            path: title.into(),
            outcome: "Cancelled".into(),
            message: "Envoi annulé".into(),
        });
    }
    if let Some(e) = &fatal {
        details.push(Detail {
            path: title.into(),
            outcome: "Refused".into(),
            message: e.clone(),
        });
    }
    let _ = journal::append(data, "envoi", title, status, details);
    job.finish(fatal);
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
    let mut wanted = vec![];
    for w in &req.copies {
        let copy = item
            .copies
            .iter()
            .find(|c| c.source_id == w.source_id && c.relative_path == w.relative_path)
            .ok_or_else(|| format!("Copie inconnue : {}", w.relative_path.display()))?;
        wanted.push((&item, copy));
    }
    let plans = plan_copies(&config, &wanted)?;
    let opts = optim_options(&config, req.optimize_epub);
    spawn_send(
        &config,
        device,
        super::data_dir()?,
        plans,
        policy,
        opts,
        item.title.clone(),
    )
}

/// Mac copies whose content is nowhere on the reader / reader copies nowhere on the Mac.
fn gaps(
    catalog: &LibraryCatalog,
    device: &Path,
    data: &Path,
) -> (Vec<serde_json::Value>, Vec<serde_json::Value>) {
    let reg = registry(data);
    let row = |item: &CatalogItem, c: &BookCopy| {
        json!({"item_id": item.id, "title": item.title, "source_id": c.source_id,
               "relative_path": c.relative_path, "size_bytes": c.size_bytes})
    };
    let (mut to_reader, mut to_mac) = (vec![], vec![]);
    for item in &catalog.items {
        for c in &item.copies {
            if c.source_kind == SourceKind::Vivlio {
                if mac_equivalent(item, c, &reg, device).is_none() {
                    to_mac.push(row(item, c));
                }
            } else if !item.copies.iter().any(|r| {
                r.source_kind == SourceKind::Vivlio
                    && (r.content_id == c.content_id
                        || mac_equivalent(item, r, &reg, device)
                            .is_some_and(|m| m.content_id == c.content_id))
            }) {
                to_reader.push(row(item, c));
            }
        }
    }
    (to_reader, to_mac)
}

fn missing() -> super::ApiResult {
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let Some(device) = discover_vivlio(config.vivlio_path.as_deref()) else {
        return Ok(json!({"connected": false, "to_reader": [], "to_mac": []}));
    };
    let catalog = super::library::locked_catalog(&config, Some(&device));
    let (to_reader, to_mac) = gaps(&catalog, &device, &super::data_dir()?);
    Ok(json!({"connected": true, "to_reader": to_reader, "to_mac": to_mac}))
}

#[derive(Deserialize, Default)]
struct SendMissingRequest {
    #[serde(default)]
    policy: String,
    #[serde(default)]
    optimize_epub: Option<bool>,
}

/// "Envoyer ce qui manque" in one job.
fn send_missing(req: SendMissingRequest) -> super::ApiResult {
    let policy = policy_of(&req.policy)?;
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let device = discover_vivlio(config.vivlio_path.as_deref()).ok_or("Liseuse non connectée.")?;
    let catalog = super::library::locked_catalog(&config, Some(&device));
    let data = super::data_dir()?;
    let (to_reader, _) = gaps(&catalog, &device, &data);
    let mut wanted = vec![];
    for row in &to_reader {
        let (Some(id), Some(src), Some(rel)) = (
            row["item_id"].as_str(),
            row["source_id"].as_str(),
            row["relative_path"].as_str(),
        ) else {
            continue;
        };
        let item = catalog.items.iter().find(|i| i.id == id);
        let copy = item.and_then(|i| {
            i.copies
                .iter()
                .find(|c| c.source_id == src && c.relative_path == Path::new(rel))
        });
        if let (Some(item), Some(copy)) = (item, copy) {
            wanted.push((item, copy));
        }
    }
    let plans = plan_copies(&config, &wanted)?;
    let opts = optim_options(&config, req.optimize_epub);
    spawn_send(
        &config,
        device,
        data,
        plans,
        policy,
        opts,
        "Envoi de ce qui manque sur la liseuse".into(),
    )
}

/// Reader copies with a proven copy on the Mac, removable in one go.
fn free_space_candidates() -> super::ApiResult {
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let Some(device) = discover_vivlio(config.vivlio_path.as_deref()) else {
        return Ok(json!({"connected": false, "files": [], "total_bytes": 0}));
    };
    let catalog = super::library::locked_catalog(&config, Some(&device));
    let reg = registry(&super::data_dir()?);
    let files = freeable(&catalog, &device, &reg);
    let total: u64 = files.iter().map(|(_, c, _)| c.size_bytes).sum();
    let rows: Vec<_> = files
        .iter()
        .map(|(item, c, _)| json!({"item_id": item.id, "title": item.title, "relative_path": c.relative_path, "size_bytes": c.size_bytes}))
        .collect();
    Ok(json!({"connected": true, "files": rows, "total_bytes": total}))
}

fn freeable<'a>(
    catalog: &'a LibraryCatalog,
    device: &Path,
    reg: &Registry,
) -> Vec<(&'a CatalogItem, &'a BookCopy, &'a BookCopy)> {
    let mut out = vec![];
    for item in &catalog.items {
        for c in item
            .copies
            .iter()
            .filter(|c| c.source_kind == SourceKind::Vivlio)
        {
            if let Some(mac) = mac_equivalent(item, c, reg, device) {
                out.push((item, c, mac));
            }
        }
    }
    out
}

/// Removes every reader copy proven present on the Mac (full SHA-256 for plain copies). Never touches `.sdr`.
fn free_space() -> super::ApiResult {
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let device = discover_vivlio(config.vivlio_path.as_deref()).ok_or("Liseuse non connectée.")?;
    let catalog = super::library::locked_catalog(&config, Some(&device));
    let data = super::data_dir()?;
    let reg = registry(&data);
    let todo: Vec<(CatalogItem, BookCopy, PathBuf, bool)> = freeable(&catalog, &device, &reg)
        .into_iter()
        .map(|(item, c, mac)| {
            (
                item.clone(),
                c.clone(),
                mac_file(&config, mac).unwrap_or_default(),
                mac.content_id != c.content_id,
            )
        })
        .collect();
    if todo.is_empty() {
        return Err(
            "Rien à libérer : aucun livre de la liseuse n’a de copie vérifiée sur le Mac.".into(),
        );
    }
    let job = jobs::start(
        "free_space",
        "Libérer de la place sur la liseuse",
        todo.iter()
            .map(|(_, c, _, _)| (c.relative_path.to_string_lossy().into_owned(), c.size_bytes))
            .collect(),
    );
    let id = job.id().to_string();
    std::thread::spawn(move || {
        let mut details = vec![];
        for (i, (item, copy, mac, optimized_copy)) in todo.into_iter().enumerate() {
            if job.cancelled() {
                break;
            }
            job.update(i, |f| f.state = FileState::Running);
            let rel = Path::new("Livres").join(&copy.relative_path);
            let rel_text = crate::platform::slash_path(&rel);
            // An optimised copy differs from the original by design: its record is the proof.
            let result = if optimized_copy && mac.is_file() {
                transfer::remove_proven(&device, &rel_text)
            } else {
                transfer::remove(&device, &rel_text, &[mac], false)
            };
            let (state, message) = match result {
                Ok(RemoveOutcome::Deleted) => (
                    FileState::Done,
                    "Retiré (copie vérifiée sur le Mac)".to_string(),
                ),
                Ok(_) => (
                    FileState::Skipped,
                    "Copie du Mac non strictement identique : rien retiré".to_string(),
                ),
                Err(e) => (FileState::Error, e),
            };
            details.push(Detail {
                path: format!("{} · {rel_text}", item.title),
                outcome: format!("{state:?}"),
                message: message.clone(),
            });
            job.update(i, |f| {
                f.state = state;
                f.message = message;
            });
        }
        job.cancel_pending();
        let status = if details.iter().all(|d| d.outcome == "Done") {
            Status::Success
        } else {
            Status::Partial
        };
        let _ = journal::append(&data, "retrait", "Libérer de la place", status, details);
        job.finish(None);
    });
    Ok(json!({"job_id": id}))
}

/// Replaces a book on the reader by a Mac file (optimised or newer) keeping the reading progress.
fn replace_on_reader(req: ReplaceRequest) -> super::ApiResult {
    let config = AppConfig::load().map_err(|e| e.to_string())?;
    let device = discover_vivlio(config.vivlio_path.as_deref()).ok_or("Liseuse non connectée.")?;
    let catalog = super::library::locked_catalog(&config, Some(&device));
    let item = find_item(&catalog, &req.item_id)?;
    let on_reader = item
        .copies
        .iter()
        .find(|c| c.source_kind == SourceKind::Vivlio && c.relative_path == req.reader_path)
        .ok_or("Cette copie n’est pas sur la liseuse.")?;
    let mac = item
        .copies
        .iter()
        .find(|c| {
            c.source_id == req.source.source_id && c.relative_path == req.source.relative_path
        })
        .ok_or("Copie du Mac inconnue.")?;
    let source = mac_file(&config, mac)?;
    let opts = optim_options(&config, req.optimize_epub);
    let data = super::data_dir()?;
    let reader_rel =
        crate::platform::slash_path(&Path::new("Livres").join(&on_reader.relative_path));
    let job = jobs::start(
        "replace",
        &format!("Remplacer {}", item.title),
        vec![(reader_rel.clone(), mac.size_bytes)],
    );
    let (id, title, original_id) = (
        job.id().to_string(),
        item.title.clone(),
        mac.content_id.clone(),
    );
    std::thread::spawn(move || {
        // One replacement at a time: they all touch KOReader's settings and statistics.
        static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|p| p.into_inner());
        job.update(0, |f| f.state = FileState::Running);
        let mut note = String::new();
        let mut source = source;
        let mut optimized_sha = None;
        if let Some(o) = opts.as_ref().filter(|_| is_epub(&source)) {
            job.update(0, |f| f.message = "Optimisation…".into());
            let original = source.clone();
            (source, note) = optimized(&original, &data.join("cache/optimized"), o);
            if source != original {
                optimized_sha = fsops::sha256(&source).ok();
            }
        }
        let result = replace::replace_book(
            &device,
            &reader_rel,
            &source,
            None,
            &fsops::timestamp(),
            &Obs {
                job: &job,
                index: 0,
            },
        );
        let (state, message, status) = match &result {
            Ok(r) => {
                if let Some(sha) = optimized_sha {
                    remember(&data, &r.book, &original_id, sha);
                }
                let mut parts = vec!["Remplacé".to_string()];
                if !note.is_empty() {
                    parts.push(note);
                }
                if r.positions_moved > 0 {
                    parts.push(format!(
                        "{} position(s) de lecture transposée(s)",
                        r.positions_moved
                    ));
                }
                if !r.sidecars.is_empty() {
                    parts.push("progression conservée".into());
                }
                parts.push(if r.verified {
                    "vérifié".into()
                } else {
                    format!("à vérifier : {}", r.notes.join(" ; "))
                });
                parts.push(format!("ancienne version : {}", r.aside));
                (
                    if r.verified {
                        FileState::Done
                    } else {
                        FileState::Error
                    },
                    parts.join(" · "),
                    if r.verified {
                        Status::Success
                    } else {
                        Status::Partial
                    },
                )
            }
            Err(e) if e == fsops::CANCELLED => (
                FileState::Cancelled,
                "Annulé : rien n’a été modifié".into(),
                Status::Failure,
            ),
            Err(e) => (FileState::Error, e.clone(), Status::Failure),
        };
        job.update(0, |f| {
            f.state = state;
            f.message = message.clone();
            f.destination = result.as_ref().ok().map(|r| r.book.clone());
        });
        let detail = Detail {
            path: reader_rel,
            outcome: format!("{state:?}"),
            message,
        };
        let _ = journal::append(&data, "remplacement", &title, status, vec![detail]);
        job.finish(None);
    });
    Ok(json!({"job_id": id}))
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
    let data = super::data_dir()?;
    let mac_copies: Vec<PathBuf> = item
        .copies
        .iter()
        .filter(|c| c.source_kind != SourceKind::Vivlio && c.content_id == on_reader.content_id)
        .filter_map(|c| mac_file(&config, c).ok())
        .collect();
    let device_rel = Path::new("Livres").join(&req.relative_path);
    let rel_text = crate::platform::slash_path(&device_rel);
    let optimized_original = mac_equivalent(&item, on_reader, &registry(&data), &device)
        .filter(|m| m.content_id != on_reader.content_id)
        .and_then(|m| mac_file(&config, m).ok());
    let result = if optimized_original.is_some() {
        transfer::remove_proven(&device, &rel_text)
    } else {
        transfer::remove(&device, &rel_text, &mac_copies, req.only_copy_ok)
    };
    let (status, outcome, message) = match &result {
        Ok(RemoveOutcome::Deleted) => (
            Status::Success,
            "Deleted",
            "Supprimé (copie identique sur le Mac)".to_owned(),
        ),
        Ok(RemoveOutcome::SetAside { destination }) => (
            Status::Success,
            "SetAside",
            format!("Mis de côté : {destination}"),
        ),
        Ok(RemoveOutcome::NeedsConfirmation) => return Ok(json!({"outcome": "NeedsConfirmation"})),
        Err(e) => (Status::Failure, "Failed", e.clone()),
    };
    let detail = Detail {
        path: rel_text,
        outcome: outcome.into(),
        message,
    };
    let _ = journal::append(&data, "retrait", &item.title, status, vec![detail]);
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
        // A chapter keeps "Chapitre" on the reader: chapter 1201 is not volume 1201.
        let t = transfer_item(
            &item("manga", None),
            &copy(
                Some(1201.0),
                "Bibliotheque/One Piece/One Piece - Chapitre 1201.cbz",
            ),
            "/x/c.cbz".into(),
        );
        assert_eq!(
            crate::device::transfer::naming::dest_relative(&t),
            PathBuf::from("Livres/Mangas/One Piece/One Piece - Chapitre 1201.cbz")
        );
        let t = transfer_item(
            &item("manga", None),
            &copy(Some(3.0), "B/B - T003.cbz"),
            "/x/b.cbz".into(),
        );
        assert_eq!(
            crate::device::transfer::naming::dest_relative(&t),
            PathBuf::from("Livres/Mangas/Berserk/Berserk - T003.cbz")
        );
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
            // A folder link (library on another disk) is followed, a file link inside it is not.
            let disk = dir.join("ssd");
            std::fs::create_dir_all(disk.join("One Piece")).unwrap();
            std::fs::write(disk.join("One Piece/c.cbz"), b"x").unwrap();
            std::os::unix::fs::symlink(dir.join("secret.epub"), disk.join("One Piece/l.epub"))
                .unwrap();
            std::os::unix::fs::symlink(&disk, root.join("Bibliotheque")).unwrap();
            assert!(resolve_in_root(&root, Path::new("Bibliotheque/One Piece/c.cbz")).is_ok());
            assert!(resolve_in_root(&root, Path::new("Bibliotheque/One Piece/l.epub")).is_err());
            assert!(resolve_in_root(&root, Path::new("Bibliotheque/../secret.epub")).is_err());
        }
    }

    fn reader_and_plans(dir: &Path, names: &[&str]) -> (PathBuf, Vec<Planned>) {
        let device = dir.join("reader");
        std::fs::create_dir_all(device.join("Livres")).unwrap();
        let plans = names
            .iter()
            .map(|n| {
                let src = dir.join(format!("{n}.epub"));
                std::fs::write(&src, format!("contenu {n}")).unwrap();
                Planned {
                    item: transfer_item(
                        &item("book", None),
                        &copy(None, &format!("{n}.epub")),
                        src,
                    ),
                    original_content_id: "c".into(),
                }
            })
            .collect();
        (device, plans)
    }

    #[test]
    fn a_job_reports_each_file_and_can_be_cancelled_before_it_starts() {
        let dir = crate::store::test_dir("send-job");
        let (device, plans) = reader_and_plans(&dir, &["A", "B"]);
        let files = plans.iter().map(|p| (dest_name(&p.item), 10)).collect();
        let job = jobs::start("send", "Test", files);
        run_send(
            &job,
            &device,
            &dir,
            &dir.join("cache"),
            plans,
            ConflictPolicy::Ignore,
            None,
            "Test",
        );
        let s = job.snapshot();
        assert_eq!(s.state, jobs::JobState::Done);
        assert!(
            s.files
                .iter()
                .all(|f| f.state == FileState::Done && f.done_bytes > 0),
            "{s:?}"
        );
        assert!(
            device.join("Livres/Romans/A.epub").is_file()
                && device.join("Livres/Romans/B.epub").is_file()
        );
        // The same files again: ignored as already present, not an error.
        let (_, again) = reader_and_plans(&dir, &["A"]);
        let job = jobs::start("send", "Test", vec![("A.epub".into(), 1)]);
        run_send(
            &job,
            &device,
            &dir,
            &dir.join("cache"),
            again,
            ConflictPolicy::Ignore,
            None,
            "Test",
        );
        assert_eq!(job.snapshot().files[0].state, FileState::Skipped);

        // Cancelled up front: nothing is written, every file is marked cancelled.
        let (device2, plans) = reader_and_plans(&dir.join("2"), &["C", "D"]);
        let job = jobs::start(
            "send",
            "Test",
            plans.iter().map(|p| (dest_name(&p.item), 1)).collect(),
        );
        assert!(jobs::cancel(job.id()));
        run_send(
            &job,
            &device2,
            &dir,
            &dir.join("cache"),
            plans,
            ConflictPolicy::Ignore,
            None,
            "Test",
        );
        let s = job.snapshot();
        assert_eq!(s.state, jobs::JobState::Cancelled);
        assert!(s.files.iter().all(|f| f.state == FileState::Cancelled));
        assert!(std::fs::read_dir(device2.join("Livres"))
            .unwrap()
            .next()
            .is_none());
        // Both runs were journaled.
        assert_eq!(journal::list(&dir, 10).unwrap().len(), 3);
    }

    #[test]
    fn an_unplugged_reader_stops_the_job_cleanly() {
        let dir = crate::store::test_dir("send-unplugged");
        let (device, plans) = reader_and_plans(&dir, &["A"]);
        std::fs::remove_dir_all(&device).unwrap();
        let job = jobs::start("send", "Test", vec![("A.epub".into(), 1)]);
        run_send(
            &job,
            &device,
            &dir,
            &dir.join("cache"),
            plans,
            ConflictPolicy::Ignore,
            None,
            "Test",
        );
        let s = job.snapshot();
        assert_eq!(s.state, jobs::JobState::Failed);
        assert!(s.error.unwrap().contains("débranchée"));
    }

    #[test]
    fn optimised_copies_are_proven_by_their_original() {
        let dir = crate::store::test_dir("registry");
        let device = dir.join("r");
        std::fs::create_dir_all(device.join("Livres")).unwrap();
        std::fs::write(device.join("Livres/Solo.epub"), b"optimise").unwrap();
        let mut it = item("book", None);
        let mut reader = copy(None, "Solo.epub");
        reader.source_kind = SourceKind::Vivlio;
        reader.content_id = "opt".into();
        let mut mac = copy(None, "Solo.epub");
        mac.content_id = "orig".into();
        it.copies = vec![reader.clone(), mac];
        let mut reg = Registry::new();
        assert!(mac_equivalent(&it, &reader, &reg, &device).is_none());
        remember(
            &dir,
            "Livres/Solo.epub",
            "orig",
            fsops::sha256(&device.join("Livres/Solo.epub")).unwrap(),
        );
        reg = registry(&dir);
        assert_eq!(
            mac_equivalent(&it, &reader, &reg, &device)
                .unwrap()
                .content_id,
            "orig"
        );
        // Edited on the reader since it was sent: no longer proven.
        std::fs::write(device.join("Livres/Solo.epub"), b"autre").unwrap();
        assert!(mac_equivalent(&it, &reader, &reg, &device).is_none());
    }

    #[test]
    fn policies() {
        assert_eq!(policy_of("replace").unwrap(), ConflictPolicy::Replace);
        assert!(policy_of("x").is_err());
    }
}
