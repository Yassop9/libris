//! Light novel downloader: sources, search, novel details, EPUB download into a library root.
use crate::config::AppConfig;
use crate::jobs::{self, FileState};
use crate::journal::{self, Detail, Status};
use crate::lightnovel::naming::chapters_label;
use crate::lightnovel::LightNovels;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tiny_http::{Method, Request};

/// One export at a time: the sites are polled politely and the resume cache is not shared.
static DOWNLOAD: Mutex<()> = Mutex::new(());
/// Progress of the running export, read by `GET /api/lightnovels/status` so the UI can poll it.
static PROGRESS: Mutex<Option<Value>> = Mutex::new(None);
/// True while a "check every source" run is going on in the background.
static CHECKING: AtomicBool = AtomicBool::new(false);
/// Most chapters in one EPUB.
const MAX_CHAPTERS: usize = 500;

fn set_progress(value: Option<Value>) {
    *PROGRESS.lock().unwrap_or_else(|p| p.into_inner()) = value;
}

#[derive(Deserialize)]
struct EnabledBody {
    id: String,
    enabled: bool,
}

#[derive(Deserialize)]
struct CheckBody {
    id: Option<String>,
}

/// Starts the check of every enabled source in the background (the UI polls `/status`).
fn check_everything(ln: LightNovels) -> super::ApiResult {
    if CHECKING.swap(true, Ordering::SeqCst) {
        return Ok(json!({"checking": true}));
    }
    std::thread::spawn(move || {
        ln.check_all();
        CHECKING.store(false, Ordering::SeqCst);
    });
    Ok(json!({"checking": true}))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct DownloadBody {
    source: String,
    url: String,
    /// 1-based, inclusive positions in the novel's chapter list.
    chapters: [usize; 2],
    root_id: String,
}

pub(super) fn route(
    method: &Method,
    path: &str,
    request: &mut Request,
) -> Option<super::ApiResult> {
    let known = matches!(
        (method, path),
        (
            Method::Get,
            "/api/lightnovels/sources"
                | "/api/lightnovels/search"
                | "/api/lightnovels/novel"
                | "/api/lightnovels/status"
        ) | (
            Method::Post,
            "/api/lightnovels/download"
                | "/api/lightnovels/plugins/update"
                | "/api/lightnovels/sources/enabled"
                | "/api/lightnovels/sources/check"
        )
    );
    known.then(|| handle(method, path, request))
}

fn engine() -> Result<LightNovels, String> {
    Ok(LightNovels::new(
        LightNovels::default_engine_dir(),
        super::data_dir()?.join("lightnovels"),
    ))
}

fn handle(method: &Method, path: &str, request: &mut Request) -> super::ApiResult {
    let url = request.url().to_owned();
    let param = |name: &str| super::query_param(&url, name).unwrap_or_default();
    let ln = engine()?;
    let fail = |e: crate::lightnovel::LnError| e.to_string();
    match (method, path) {
        (Method::Get, "/api/lightnovels/sources") => Ok(
            json!({"sources": ln.sources(), "status": ln.status(), "checking": CHECKING.load(Ordering::Relaxed)}),
        ),
        (Method::Get, "/api/lightnovels/status") => {
            let progress = PROGRESS.lock().unwrap_or_else(|p| p.into_inner()).clone();
            Ok(
                json!({"status": ln.status(), "progress": progress, "checking": CHECKING.load(Ordering::Relaxed)}),
            )
        }
        (Method::Get, "/api/lightnovels/search") => {
            // No source named: every enabled source answers in parallel, ranked together.
            if param("source").is_empty() {
                let query = param("q");
                if query.trim().chars().count() < 2 {
                    return Err("Tape au moins 2 lettres.".into());
                }
                return Ok(json!(ln.search_all(&query)));
            }
            let results = ln.search(&param("source"), &param("q")).map_err(fail)?;
            Ok(json!({"results": results}))
        }
        (Method::Get, "/api/lightnovels/novel") => {
            let (source, url) = (param("source"), param("url"));
            let novel = ln.novel(&source, &url).map_err(fail)?;
            Ok(json!({"novel": novel, "exported": ln.exported(&source, &url)}))
        }
        (Method::Post, "/api/lightnovels/sources/enabled") => {
            let body: EnabledBody = serde_json::from_str(&super::read_body(request)?)
                .map_err(|_| "Requête invalide.".to_string())?;
            ln.set_enabled(&body.id, body.enabled).map_err(fail)?;
            Ok(json!({"sources": ln.sources()}))
        }
        (Method::Post, "/api/lightnovels/sources/check") => {
            let body: CheckBody = serde_json::from_str(&super::read_body(request)?)
                .map_err(|_| "Requête invalide.".to_string())?;
            match body.id {
                Some(id) => ln.check_source(&id).map_err(fail)?,
                None => return check_everything(ln),
            };
            Ok(json!({"sources": ln.sources(), "checking": false}))
        }
        (Method::Post, "/api/lightnovels/plugins/update") => {
            Ok(json!({"report": ln.update_plugins().map_err(fail)?, "status": ln.status()}))
        }
        _ => {
            let body: DownloadBody = serde_json::from_str(&super::read_body(request)?)
                .map_err(|_| "Requête invalide.".to_string())?;
            download(&ln, &body)
        }
    }
}

fn download(ln: &LightNovels, body: &DownloadBody) -> super::ApiResult {
    let root = {
        let _guard = super::config_lock();
        AppConfig::load()
            .map_err(|e| e.to_string())?
            .library_roots
            .into_iter()
            .find(|root| root.id == body.root_id)
            .ok_or("Dossier de bibliothèque introuvable.")?
    };
    if !root.path.is_dir() {
        return Err("Le dossier de bibliothèque choisi est inaccessible.".into());
    }
    let _busy = DOWNLOAD
        .try_lock()
        .map_err(|_| "Un téléchargement est déjà en cours : attends sa fin.".to_string())?;
    let novel = ln
        .novel(&body.source, &body.url)
        .map_err(|e| e.to_string())?;
    let [first, last] = body.chapters;
    if last >= first && last - first + 1 > MAX_CHAPTERS {
        return Err(format!(
            "{MAX_CHAPTERS} chapitres au maximum par EPUB : réduis la plage."
        ));
    }
    // Also a job, so the download shows (and can be cancelled) with the other running work.
    let job = jobs::start(
        "light novel",
        &novel.title,
        vec![(chapters_label(&(first..=last).collect::<Vec<_>>()), 0)],
    );
    job.update(0, |f| f.state = FileState::Running);
    let outcome = ln.download(
        &novel,
        first,
        last,
        &crate::library::import::books_dir(&root.path),
        job.cancel_flag(),
        &mut |p| {
            set_progress(Some(
                json!({"done": p.done, "total": p.total, "current": p.current, "reused": p.reused}),
            ));
            job.update(0, |f| {
                f.message = format!("{}/{} · {}", p.done, p.total, p.current);
            });
        },
    );
    set_progress(None);
    job.update(0, |f| match &outcome {
        Ok(done) => {
            f.state = FileState::Done;
            f.destination = done.files.first().map(|p| p.display().to_string());
            f.message = if done.failed.is_empty() {
                format!("{} chapitres", done.exported)
            } else {
                format!(
                    "{} chapitres, {} manquants",
                    done.exported,
                    done.failed.len()
                )
            };
        }
        Err(e) => {
            f.state = if job.cancelled() {
                FileState::Cancelled
            } else {
                FileState::Error
            };
            f.message = e.to_string();
        }
    });
    job.finish(
        outcome
            .as_ref()
            .err()
            .filter(|_| !job.cancelled())
            .map(|e| e.to_string()),
    );
    let data = super::data_dir()?;
    match outcome {
        Ok(done) => {
            let files: Vec<String> = done
                .files
                .iter()
                .map(|f| {
                    f.strip_prefix(&root.path)
                        .unwrap_or(f)
                        .display()
                        .to_string()
                })
                .collect();
            let status = if done.failed.is_empty() {
                Status::Success
            } else {
                Status::Partial
            };
            let details = files
                .iter()
                .map(|f| Detail {
                    path: f.clone(),
                    outcome: "créé".into(),
                    message: String::new(),
                })
                .chain(done.failed.iter().map(|m| Detail {
                    path: String::new(),
                    outcome: "ignoré".into(),
                    message: m.clone(),
                }))
                .collect();
            let _ = journal::append(&data, "light novel", &novel.title, status, details);
            Ok(
                json!({"files": files, "exported": done.exported, "reused": done.reused, "failed": done.failed}),
            )
        }
        Err(error) => {
            let detail = Detail {
                path: body.url.clone(),
                outcome: "échec".into(),
                message: error.to_string(),
            };
            let _ = journal::append(
                &data,
                "light novel",
                &novel.title,
                Status::Failure,
                vec![detail],
            );
            Err(error.to_string())
        }
    }
}
