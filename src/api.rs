use crate::config::AppConfig;
use crate::device::detect::{discover as discover_vivlio, is_vivlio_root, status as device_status};
use crate::device::plugins::list_plugins;
use crate::library::catalog::build as build_catalog;
use crate::library::roots::{add_external_root, remove_root};
use crate::library::scanner::scan_directory;
use crate::platform;
use serde::Deserialize;
use serde_json::json;
use std::path::PathBuf;
use tiny_http::{Header, Method, Request, Response, StatusCode};

#[derive(Deserialize)]
struct RootRequest {
    path: String,
}

#[derive(Deserialize)]
struct RemoveRootRequest {
    id: String,
}

pub fn handle(mut request: Request) {
    if !local_host(&request) || !same_origin(&request) {
        respond(
            request,
            StatusCode(403),
            json!({"error":"Origine refusée."}),
        );
        return;
    }

    let path = request.url().split('?').next().unwrap_or_default();
    let result = match (request.method(), path) {
        (&Method::Get, "/api/library/roots") => list_roots(),
        (&Method::Get, "/api/library/catalog") => catalog(),
        (&Method::Get, "/api/library") => scan_roots(),
        (&Method::Get, "/api/device") => device(),
        (&Method::Get, "/api/device/plugins") => device_plugins(),
        (&Method::Get, "/api/stats") => statistics(),
        (&Method::Post, "/api/library/roots") => {
            let body = read_body(&mut request);
            body.and_then(add_root)
        }
        (&Method::Post, "/api/library/roots/select") => select_root(),
        (&Method::Post, "/api/device/select") => select_device(),
        (&Method::Delete, "/api/library/roots") => {
            let body = read_body(&mut request);
            body.and_then(remove_selected_root)
        }
        _ => {
            respond(
                request,
                StatusCode(404),
                json!({"error":"Route introuvable."}),
            );
            return;
        }
    };

    match result {
        Ok(value) => respond(request, StatusCode(200), value),
        Err(message) => respond(request, StatusCode(400), json!({"error":message})),
    }
}

fn list_roots() -> Result<serde_json::Value, String> {
    let config = AppConfig::load().map_err(|error| error.to_string())?;
    Ok(json!({"roots": config.library_roots}))
}

fn scan_roots() -> Result<serde_json::Value, String> {
    let config = AppConfig::load().map_err(|error| error.to_string())?;
    let mut roots: Vec<_> = config
        .library_roots
        .iter()
        .map(|root| {
            if !root.path.is_dir() {
                return json!({"root":root,"available":false,"files":[],"issues":[]});
            }
            match scan_directory(&root.path) {
                Ok(scan) => json!({"root":root,"available":true,"files":scan.files,"issues":scan.issues}),
                Err(error) => json!({"root":root,"available":false,"files":[],"issues":[{"relative_path":"","message":error.to_string()}]}),
            }
        })
        .collect();
    if let Some(path) = discover_vivlio(config.vivlio_path.as_deref()) {
        match scan_directory(&path.join("Livres")) {
            Ok(scan) => roots.push(json!({
                "root":{"id":"vivlio","name":"Vivlio","path":path,"kind":"vivlio"},
                "available":true,"files":scan.files,"issues":scan.issues
            })),
            Err(error) => roots.push(json!({
                "root":{"id":"vivlio","name":"Vivlio","path":path,"kind":"vivlio"},
                "available":false,"files":[],"issues":[{"relative_path":"Livres","message":error.to_string()}]
            })),
        }
    }
    Ok(json!({"roots":roots}))
}

fn catalog() -> Result<serde_json::Value, String> {
    let config = AppConfig::load().map_err(|error| error.to_string())?;
    let vivlio = discover_vivlio(config.vivlio_path.as_deref());
    Ok(json!(build_catalog(&config, vivlio.as_deref())))
}

fn device() -> Result<serde_json::Value, String> {
    let config = AppConfig::load().map_err(|error| error.to_string())?;
    Ok(json!(device_status(config.vivlio_path.as_deref())))
}

fn device_plugins() -> Result<serde_json::Value, String> {
    let config = AppConfig::load().map_err(|error| error.to_string())?;
    let Some(path) = discover_vivlio(config.vivlio_path.as_deref()) else {
        return Ok(json!({"connected":false,"plugins":[]}));
    };
    let plugins =
        list_plugins(&path.join("applications/koreader")).map_err(|error| error.to_string())?;
    Ok(json!({"connected":true,"plugins":plugins}))
}

fn statistics() -> Result<serde_json::Value, String> {
    let config = AppConfig::load().map_err(|error| error.to_string())?;
    let Some(path) = discover_vivlio(config.vivlio_path.as_deref()) else {
        return Ok(
            json!({"available":false,"message":"Branche la Vivlio pour lire les statistiques KOReader."}),
        );
    };
    let source = path.join("applications/koreader/settings/statistics.sqlite3");
    if !source.is_file() {
        return Ok(
            json!({"available":false,"message":"Aucune base de statistiques KOReader trouvée sur la liseuse."}),
        );
    }
    let config_path = crate::config::config_path().map_err(|error| error.to_string())?;
    let cache = config_path
        .parent()
        .ok_or("Dossier de configuration introuvable.")?
        .join("cache/koreader-statistics.sqlite3");
    let snapshot = crate::stats::koreader::read_snapshot(&source, &cache)
        .map_err(|error| format!("Lecture des statistiques impossible : {error}"))?;
    Ok(json!({"available":true,"stats":snapshot}))
}

fn add_root(body: String) -> Result<serde_json::Value, String> {
    let input: RootRequest = serde_json::from_str(&body).map_err(|error| error.to_string())?;
    let mut config = AppConfig::load().map_err(|error| error.to_string())?;
    let protected = config
        .vivlio_path
        .iter()
        .cloned()
        .chain(discover_vivlio(config.vivlio_path.as_deref()))
        .collect::<Vec<_>>();
    add_external_root(
        &mut config.library_roots,
        &PathBuf::from(input.path),
        &protected,
    )
    .map_err(|error| error.to_string())?;
    config.save().map_err(|error| error.to_string())?;
    Ok(json!({"roots":config.library_roots}))
}

fn select_root() -> Result<serde_json::Value, String> {
    let Some(path) = platform::choose_folder().map_err(|error| error.to_string())? else {
        return Ok(json!({"cancelled":true}));
    };
    let body = json!({"path":path}).to_string();
    add_root(body)
}

fn select_device() -> Result<serde_json::Value, String> {
    let Some(path) = platform::choose_folder().map_err(|error| error.to_string())? else {
        return Ok(json!({"cancelled":true}));
    };
    if !is_vivlio_root(&path) {
        return Err("Ce dossier ne ressemble pas à une Vivlio : les dossiers Livres et applications/koreader sont requis.".into());
    }
    let mut config = AppConfig::load().map_err(|error| error.to_string())?;
    config.vivlio_path = Some(path.canonicalize().map_err(|error| error.to_string())?);
    config.save().map_err(|error| error.to_string())?;
    Ok(json!(device_status(config.vivlio_path.as_deref())))
}

fn remove_selected_root(body: String) -> Result<serde_json::Value, String> {
    let input: RemoveRootRequest =
        serde_json::from_str(&body).map_err(|error| error.to_string())?;
    let mut config = AppConfig::load().map_err(|error| error.to_string())?;
    if !remove_root(&mut config.library_roots, &input.id) {
        return Err("Dossier introuvable dans les sources configurées.".into());
    }
    config.save().map_err(|error| error.to_string())?;
    Ok(json!({"roots":config.library_roots}))
}

fn read_body(request: &mut Request) -> Result<String, String> {
    let mut body = String::new();
    request
        .as_reader()
        .read_to_string(&mut body)
        .map_err(|error| error.to_string())?;
    if body.len() > 16 * 1024 {
        return Err("La requête est trop volumineuse.".into());
    }
    Ok(body)
}

fn local_host(request: &Request) -> bool {
    request
        .headers()
        .iter()
        .find(|header| header.field.equiv("Host"))
        .map(|header| matches!(header.value.as_str(), "127.0.0.1:8766" | "localhost:8766"))
        .unwrap_or(false)
}

fn same_origin(request: &Request) -> bool {
    request
        .headers()
        .iter()
        .find(|header| header.field.equiv("Origin"))
        .map(|header| {
            matches!(
                header.value.as_str(),
                "http://127.0.0.1:8766" | "http://localhost:8766"
            )
        })
        .unwrap_or(true)
}

fn respond(request: Request, status: StatusCode, body: serde_json::Value) {
    let header = Header::from_bytes("Content-Type", "application/json; charset=utf-8")
        .expect("header JSON valide");
    let response = Response::from_string(body.to_string())
        .with_status_code(status)
        .with_header(header);
    let _ = request.respond(response);
}
