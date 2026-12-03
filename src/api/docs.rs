//! Help center documentation: the shipped `docs/*.md` rendered as safe HTML, and the images
//! they reference. Nothing outside the docs folder is ever readable through these routes.
use super::{ApiResult, Method, Request};
use crate::markdown;
use crate::platform::Canonical;
use serde_json::json;
use std::path::{Path, PathBuf};
use tiny_http::{Header, Response, StatusCode};

const MAX_PAGE: u64 = 1024 * 1024;
const MAX_IMAGE: u64 = 8 * 1024 * 1024;

pub(super) fn route(method: &Method, path: &str, request: &mut Request) -> Option<ApiResult> {
    Some(match (method, path) {
        (Method::Get, "/api/docs") => list(crate::resources::docs_dir().as_deref()),
        (Method::Get, "/api/docs/page") => {
            let name = super::query_param(request.url(), "name").unwrap_or_default();
            page(crate::resources::docs_dir().as_deref(), &name)
        }
        _ => return None,
    })
}

pub(super) fn is_file_route(path: &str) -> bool {
    path == "/api/docs/file"
}

/// `/api/docs/file?name=…`: an image under the docs folder, or 404.
pub(super) fn file_response(request: Request) {
    let name = super::query_param(request.url(), "name").unwrap_or_default();
    let found = crate::resources::docs_dir()
        .and_then(|dir| resolve(&dir, &name, true))
        .filter(|p| p.metadata().is_ok_and(|m| m.len() <= MAX_IMAGE))
        .and_then(|p| std::fs::read(&p).ok().map(|bytes| (mime(&p), bytes)));
    let Some((mime, bytes)) = found else {
        let _ =
            request.respond(Response::from_string("Introuvable").with_status_code(StatusCode(404)));
        return;
    };
    let header = |n: &str, v: &str| Header::from_bytes(n, v).expect("en-tête valide");
    let _ = request.respond(
        Response::from_data(bytes)
            .with_header(header("Content-Type", mime))
            .with_header(header("X-Content-Type-Options", "nosniff"))
            .with_header(header("Cache-Control", "no-cache")),
    );
}

fn mime(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => "application/octet-stream",
    }
}

/// The file `name` (a `/`-separated relative path) inside `dir`: a Markdown page, or an image
/// when `image` is true. Symbolic links leading outside the folder are refused.
fn resolve(dir: &Path, name: &str, image: bool) -> Option<PathBuf> {
    let allowed = if image {
        markdown::is_image(name)
    } else {
        name.ends_with(".md") && !name.contains('/')
    };
    if !allowed || !markdown::safe_relative(name) || name.split('/').any(|p| p.starts_with('.')) {
        return None;
    }
    let root = dir.canonical().ok()?;
    let file = root.join(name).canonical().ok()?;
    (file.starts_with(&root) && file.is_file()).then_some(file)
}

fn read_page(dir: &Path, name: &str) -> Result<(String, String, String), String> {
    let file = resolve(dir, name, false).ok_or("Page d’aide introuvable.")?;
    if file.metadata().map_or(true, |m| m.len() > MAX_PAGE) {
        return Err("Page d’aide trop volumineuse.".into());
    }
    let text = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
    let category = text
        .trim_start()
        .strip_prefix("<!--")
        .and_then(|rest| rest.split_once("-->"))
        .and_then(|(comment, _)| comment.split_once(':'))
        .map(|(_, value)| value.trim().to_owned())
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| "Divers".into());
    let title = text.lines().find_map(|l| l.strip_prefix("# ")).map_or_else(
        || name.trim_end_matches(".md").to_owned(),
        |t| t.trim().to_owned(),
    );
    Ok((title, category, text))
}

fn list(dir: Option<&Path>) -> ApiResult {
    let Some(dir) = dir else {
        return Ok(json!({"docs": []}));
    };
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".md") && !n.starts_with(['.', '_']))
        .collect();
    names.sort();
    let docs: Vec<_> = names
        .iter()
        .filter_map(|name| {
            let (title, category, _) = read_page(dir, name).ok()?;
            Some(json!({"name": name, "title": title, "category": category}))
        })
        .collect();
    Ok(json!({"docs": docs}))
}

fn page(dir: Option<&Path>, name: &str) -> ApiResult {
    let dir = dir.ok_or("La documentation n’est pas installée avec cette copie de Libris.")?;
    let (title, category, text) = read_page(dir, name)?;
    Ok(json!({"name": name, "title": title, "category": category, "html": markdown::render(&text)}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn docs() -> PathBuf {
        let dir = crate::store::test_dir("docs");
        std::fs::create_dir_all(dir.join("images")).unwrap();
        std::fs::write(
            dir.join("GUIDE.md"),
            "<!-- catégorie : Utiliser -->\n# Guide\n\nTexte <b>x</b> ![i](images/a.png)",
        )
        .unwrap();
        std::fs::write(dir.join("_brouillon.md"), "# Caché").unwrap();
        std::fs::write(dir.join("notes.txt"), "pas une page").unwrap();
        std::fs::write(dir.join("images/a.png"), b"png").unwrap();
        std::fs::write(
            dir.parent().unwrap().join(format!(
                "{}-secret.md",
                dir.file_name().unwrap().to_string_lossy()
            )),
            "secret",
        )
        .unwrap();
        dir
    }

    #[test]
    fn listing_shows_markdown_pages_with_title_and_category() {
        let dir = docs();
        let listed = list(Some(&dir)).unwrap();
        let entries = listed["docs"].as_array().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["name"], "GUIDE.md");
        assert_eq!(entries[0]["title"], "Guide");
        assert_eq!(entries[0]["category"], "Utiliser");
        assert_eq!(list(None).unwrap()["docs"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn page_is_rendered_and_escaped() {
        let dir = docs();
        let html = page(Some(&dir), "GUIDE.md").unwrap()["html"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(
            html.contains("&lt;b&gt;x&lt;/b&gt;")
                && html.contains("/api/docs/file?name=images/a.png")
        );
        assert!(page(Some(&dir), "absent.md").is_err());
        assert!(page(None, "GUIDE.md").is_err());
    }

    #[test]
    fn paths_stay_inside_the_docs_folder() {
        let dir = docs();
        let sibling = format!(
            "../{}-secret.md",
            dir.file_name().unwrap().to_string_lossy()
        );
        for bad in [
            sibling.as_str(),
            "../GUIDE.md",
            "/etc/passwd",
            "images/../../x.md",
            "images\\a.png",
            "C:/x.md",
            ".hidden.md",
            "GUIDE.txt",
            "images/a.png/",
            "",
        ] {
            assert!(
                resolve(&dir, bad, false).is_none() && resolve(&dir, bad, true).is_none(),
                "{bad}"
            );
        }
        assert!(resolve(&dir, "GUIDE.md", false).is_some());
        assert!(resolve(&dir, "images/a.png", true).is_some());
        assert!(
            resolve(&dir, "images/a.png", false).is_none(),
            "an image is not a page"
        );
        assert!(
            resolve(&dir, "GUIDE.md", true).is_none(),
            "a page is not an image"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_symbolic_link_out_of_the_folder_is_refused() {
        let dir = docs();
        let outside = crate::store::test_dir("docs-outside");
        std::fs::write(outside.join("x.png"), b"png").unwrap();
        std::os::unix::fs::symlink(outside.join("x.png"), dir.join("images/leak.png")).unwrap();
        assert!(resolve(&dir, "images/leak.png", true).is_none());
    }
}
