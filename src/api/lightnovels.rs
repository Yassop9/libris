//! Light novel downloader: sources, search, novel details, EPUB download into a library root.
use crate::config::AppConfig;
use crate::journal::{self, Detail, Status};
use crate::lightnovel::LightNovels;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;
use tiny_http::{Method, Request};

/// One export at a time: the sites are polled politely and the resume cache is not shared.
static DOWNLOAD: Mutex<()> = Mutex::new(());
/// Progress of the running export, read by `GET /api/lightnovels/status` so the UI can poll it.
static PROGRESS: Mutex<Option<Value>> = Mutex::new(None);

fn set_progress(value: Option<Value>) {
    *PROGRESS.lock().unwrap_or_else(|p| p.into_inner()) = value;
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
            "/api/lightnovels/download" | "/api/lightnovels/plugins/update"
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
        (Method::Get, "/api/lightnovels/sources") => {
            Ok(json!({"sources": ln.sources(), "status": ln.status()}))
        }
        (Method::Get, "/api/lightnovels/status") => {
            let progress = PROGRESS.lock().unwrap_or_else(|p| p.into_inner()).clone();
            Ok(json!({"status": ln.status(), "progress": progress}))
        }
        (Method::Get, "/api/lightnovels/search") => {
            let results = ln.search(&param("source"), &param("q")).map_err(fail)?;
            Ok(json!({"results": results}))
        }
        (Method::Get, "/api/lightnovels/novel") => {
            Ok(json!({"novel": ln.novel(&param("source"), &param("url")).map_err(fail)?}))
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
    let outcome = ln.download(
        &novel,
        first,
        last,
        &root.path,
        &AtomicBool::new(false),
        &mut |p| {
            set_progress(Some(
                json!({"done": p.done, "total": p.total, "current": p.current, "reused": p.reused}),
            ));
        },
    );
    set_progress(None);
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
