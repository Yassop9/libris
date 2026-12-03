//! Journal, reading notes and backups of Libris data.
use crate::{backup, journal, notes};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;
use tiny_http::{Method, Request};

#[derive(Deserialize, Default)]
#[serde(default)]
struct Body {
    work_id: String,
    id: String,
    text: String,
    only_missing: bool,
}

pub(super) fn route(
    method: &Method,
    path: &str,
    request: &mut Request,
) -> Option<super::ApiResult> {
    let known = matches!(
        (method, path),
        (Method::Get, "/api/journal" | "/api/notes" | "/api/backups")
            | (Method::Post, "/api/notes" | "/api/notes/update")
            | (
                Method::Post,
                "/api/backups"
                    | "/api/backups/verify"
                    | "/api/backups/restore"
                    | "/api/backups/export"
            )
            | (Method::Get, "/api/backups/export/status")
            | (Method::Delete, "/api/notes")
    );
    if !known {
        return None;
    }
    Some(handle(method, path, request))
}

/// Copy of the settings (and, on request, of the library's books) to a folder chosen by the user.
mod export {
    use crate::backup_copy::{copy_library, CopyReport, Source};
    use crate::config::AppConfig;
    use serde_json::{json, Value};
    use std::path::Path;
    use std::sync::Mutex;

    #[derive(Clone, Default)]
    struct Job {
        state: &'static str,
        destination: String,
        settings_copy: Option<String>,
        report: CopyReport,
        error: Option<String>,
    }

    static JOB: Mutex<Option<Job>> = Mutex::new(None);

    fn with_job<R>(f: impl FnOnce(&mut Job) -> R) -> R {
        let mut guard = JOB.lock().unwrap_or_else(|p| p.into_inner());
        f(guard.get_or_insert_with(|| Job {
            state: "idle",
            ..Default::default()
        }))
    }

    pub(super) fn status() -> Value {
        let job = with_job(|job| job.clone());
        json!({"state": job.state, "destination": job.destination, "settings_copy": job.settings_copy,
               "report": job.report, "error": job.error})
    }

    pub(super) fn start(data_dir: &Path, with_library: bool) -> super::super::ApiResult {
        if with_job(|job| job.state == "running") {
            return Err("Une copie est déjà en cours.".into());
        }
        let Some(dest) = crate::platform::choose_folder().map_err(|e| e.to_string())? else {
            return Ok(json!({"cancelled": true}));
        };
        run(data_dir, &dest, with_library)
    }

    /// Settings first (small, done before answering), then the books in the background.
    pub(super) fn run(data_dir: &Path, dest: &Path, with_library: bool) -> super::super::ApiResult {
        let backup = crate::backup::create(data_dir, crate::backup::Reason::Manual)?;
        let folder = dest.join("Libris-reglages");
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let copy = crate::backup::export(data_dir, &backup.id, &folder)?;
        let sources: Vec<Source> = if with_library {
            AppConfig::load()
                .map_err(|e| e.to_string())?
                .library_roots
                .into_iter()
                .map(|r| Source {
                    name: r.name,
                    path: r.path,
                })
                .collect()
        } else {
            Vec::new()
        };
        with_job(|job| {
            *job = Job {
                state: if sources.is_empty() {
                    "done"
                } else {
                    "running"
                },
                destination: crate::platform::slash_path(dest),
                settings_copy: Some(crate::platform::slash_path(&copy)),
                ..Default::default()
            }
        });
        if !sources.is_empty() {
            let (data_dir, dest) = (data_dir.to_path_buf(), dest.to_path_buf());
            let stamp = crate::backup::stamp(crate::store::now_secs());
            std::thread::spawn(move || {
                let result = copy_library(&sources, &dest, &stamp, &|report| {
                    with_job(|job| job.report = report.clone())
                });
                let (status, title) = match &result {
                    Ok(r) if r.errors.is_empty() => (
                        crate::journal::Status::Success,
                        format!(
                            "Copie de la bibliothèque : {} fichier(s) copié(s), {} déjà à jour",
                            r.copied, r.unchanged
                        ),
                    ),
                    Ok(r) => (
                        crate::journal::Status::Partial,
                        format!("Copie de la bibliothèque : {} erreur(s)", r.errors.len()),
                    ),
                    Err(e) => (
                        crate::journal::Status::Failure,
                        format!("Copie de la bibliothèque impossible : {e}"),
                    ),
                };
                let _ = crate::journal::append(
                    &data_dir,
                    "copie de la bibliothèque",
                    &title,
                    status,
                    vec![],
                );
                with_job(|job| match result {
                    Ok(report) => {
                        job.state = "done";
                        job.report = report;
                    }
                    Err(error) => {
                        job.state = "error";
                        job.error = Some(error);
                    }
                });
            });
        }
        Ok(status())
    }

    #[cfg(test)]
    pub(super) fn wait_finished() -> Value {
        loop {
            let value = status();
            if value["state"] != "running" {
                return value;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

fn handle(method: &Method, path: &str, request: &mut Request) -> super::ApiResult {
    let dir = super::data_dir()?;
    let url = request.url().to_owned();
    match (method, path) {
        (Method::Get, "/api/journal") => {
            let limit = super::query_param(&url, "limit").and_then(|v| v.parse().ok());
            journal_list(&dir, limit.unwrap_or(200))
        }
        (Method::Get, "/api/notes") => {
            notes_list(&dir, super::query_param(&url, "work").as_deref())
        }
        (Method::Get, "/api/backups/export/status") => Ok(export::status()),
        (Method::Get, _) => backups_list(&dir),
        (Method::Post, "/api/backups") => backups_create(&dir),
        (Method::Post, "/api/backups/export") => {
            let body: serde_json::Value =
                serde_json::from_str(&super::read_body(request)?).unwrap_or_default();
            export::start(&dir, body["with_library"].as_bool() == Some(true))
        }
        _ => {
            let body: Body = serde_json::from_str(&super::read_body(request)?)
                .map_err(|_| "Requête invalide.".to_string())?;
            mutate(&dir, method, path, &body)
        }
    }
}

fn mutate(dir: &Path, method: &Method, path: &str, body: &Body) -> super::ApiResult {
    match (method, path) {
        (Method::Post, "/api/notes") => {
            Ok(json!({"note": notes::create(dir, &body.work_id, &body.text)?}))
        }
        (Method::Post, "/api/notes/update") => {
            Ok(json!({"note": notes::update(dir, &body.id, &body.text)?}))
        }
        (Method::Delete, "/api/notes") => {
            notes::delete(dir, &body.id)?;
            Ok(json!({"ok": true}))
        }
        (Method::Post, "/api/backups/verify") => {
            Ok(json!({"backup": backup::verify(dir, &body.id)?}))
        }
        (Method::Post, "/api/backups/restore") => {
            Ok(json!({"safety": backup::restore(dir, &body.id, body.only_missing)?}))
        }
        _ => Err("Route introuvable.".into()),
    }
}

fn journal_list(dir: &Path, limit: usize) -> Result<Value, String> {
    Ok(json!({"entries": journal::list(dir, limit.clamp(1, 1000))?}))
}

fn notes_list(dir: &Path, work: Option<&str>) -> Result<Value, String> {
    let list = match work {
        Some(id) => notes::list_for_work(dir, id)?,
        None => notes::list_recent(dir, 50)?,
    };
    Ok(json!({"notes": list}))
}

fn backups_list(dir: &Path) -> Result<Value, String> {
    Ok(json!({"backups": backup::list(dir)?}))
}

fn backups_create(dir: &Path) -> Result<Value, String> {
    Ok(json!({"backup": backup::create(dir, backup::Reason::Manual)?}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store;

    fn body(work_id: &str, id: &str, text: &str) -> Body {
        Body {
            work_id: work_id.into(),
            id: id.into(),
            text: text.into(),
            ..Default::default()
        }
    }

    #[test]
    fn export_copies_settings_to_the_chosen_folder() {
        let dir = store::test_dir("api-export");
        std::fs::write(dir.join("config.json"), "{}").unwrap();
        let disk = store::test_dir("api-export-disk");
        // Settings only: finished at once, no book copied (the book copy itself is tested in backup_copy).
        let done = export::run(&dir, &disk, false).unwrap();
        assert_eq!(done["state"], "done");
        let copy = done["settings_copy"].as_str().unwrap();
        assert!(std::path::Path::new(copy).join("manifest.json").is_file());
        assert!(!disk.join("Livres").exists());
        assert_eq!(export::wait_finished()["state"], "done");
    }

    #[test]
    fn notes_and_backups_round_trip() {
        let dir = store::test_dir("api-data");
        let post = Method::Post;
        let created = mutate(&dir, &post, "/api/notes", &body("w1", "", "Bien")).unwrap();
        let id = created["note"]["id"].as_str().unwrap().to_string();
        assert_eq!(
            notes_list(&dir, Some("w1")).unwrap()["notes"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        let b = backups_create(&dir).unwrap();
        let bid = b["backup"]["id"].as_str().unwrap();
        mutate(&dir, &post, "/api/backups/verify", &body("", bid, "")).unwrap();
        mutate(&dir, &Method::Delete, "/api/notes", &body("", &id, "")).unwrap();
        assert!(notes_list(&dir, Some("w1")).unwrap()["notes"]
            .as_array()
            .unwrap()
            .is_empty());
        mutate(&dir, &post, "/api/backups/restore", &body("", bid, "")).unwrap();
        assert_eq!(
            notes_list(&dir, Some("w1")).unwrap()["notes"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            backups_list(&dir).unwrap()["backups"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert!(journal_list(&dir, 10).unwrap()["entries"]
            .as_array()
            .unwrap()
            .is_empty());
    }
}
