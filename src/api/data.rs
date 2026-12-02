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
                "/api/backups" | "/api/backups/verify" | "/api/backups/restore"
            )
            | (Method::Delete, "/api/notes")
    );
    if !known {
        return None;
    }
    Some(handle(method, path, request))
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
        (Method::Get, _) => backups_list(&dir),
        (Method::Post, "/api/backups") => backups_create(&dir),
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
            Ok(json!({"safety": backup::restore(dir, &body.id)?}))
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
        }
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
