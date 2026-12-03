//! User shelves (named collections of works).
use crate::library::shelves;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;
use tiny_http::{Method, Request};

#[derive(Deserialize, Default)]
#[serde(default)]
struct Body {
    id: String,
    name: String,
    shelf_id: String,
    work_id: String,
    add: bool,
    work_ids: Vec<String>,
}

pub(super) fn route(
    method: &Method,
    path: &str,
    request: &mut Request,
) -> Option<super::ApiResult> {
    let known = matches!(
        (method, path),
        (Method::Get, "/api/shelves")
            | (
                Method::Post,
                "/api/shelves"
                    | "/api/shelves/rename"
                    | "/api/shelves/items"
                    | "/api/shelves/order"
            )
            | (Method::Delete, "/api/shelves")
    );
    if !known {
        return None;
    }
    Some(super::data_dir().and_then(|dir| {
        if method == &Method::Get {
            return Ok(json!({"shelves": shelves::list(&dir)?}));
        }
        let body: Body = serde_json::from_str(&super::read_body(request)?)
            .map_err(|e| format!("Requête invalide : {e}"))?;
        mutate(&dir, method, path, &body)
    }))
}

fn mutate(dir: &Path, method: &Method, path: &str, body: &Body) -> Result<Value, String> {
    match (method, path) {
        (Method::Post, "/api/shelves") => Ok(json!({"shelf": shelves::create(dir, &body.name)?})),
        (Method::Post, "/api/shelves/rename") => {
            Ok(json!({"shelf": shelves::rename(dir, &body.id, &body.name)?}))
        }
        (Method::Post, "/api/shelves/order") => {
            Ok(json!({"shelf": shelves::reorder(dir, &body.shelf_id, &body.work_ids)?}))
        }
        (Method::Post, _) => {
            Ok(json!({"shelf": shelves::set_item(dir, &body.shelf_id, &body.work_id, body.add)?}))
        }
        _ => {
            shelves::delete(dir, &body.id)?;
            Ok(json!({"ok": true}))
        }
    }
}
