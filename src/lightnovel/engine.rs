//! Calls to the sandboxed Node engine (one process per command).

use super::download::Fetcher;
use super::epub::{detect_cover, Cover};
use super::{plugins, sandbox, Chapter, LnError, Novel, Result, SearchHit, Source, SourceKind};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub struct Engine {
    dir: PathBuf,
    plugins: PathBuf,
    work: PathBuf,
}

fn text(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string()
}

fn opt(v: &Value, key: &str) -> Option<String> {
    Some(text(v, key)).filter(|s| !s.is_empty())
}

/// Maps an engine error message to a typed error; anti-bot pages are reported, never bypassed.
fn classify(msg: &str) -> LnError {
    let l = msg.to_lowercase();
    if l.contains("bot challenge")
        || l.contains("cloudflare")
        || l.contains("just a moment")
        || l.contains("captcha")
    {
        LnError::Protected("Ce site est protégé par une vérification anti-robot : ouvre-le dans ton navigateur. Libris ne contourne pas cette protection.".into())
    } else {
        LnError::Source(msg.chars().take(300).collect())
    }
}

impl Engine {
    pub fn new(dir: &Path, plugins: &Path, work: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
            plugins: plugins.to_path_buf(),
            work: work.to_path_buf(),
        }
    }

    /// Installed plugins (downloaded by `plugins::update`); empty until the first update.
    pub fn plugins(&self) -> Vec<Source> {
        plugins::list(&self.plugins)
            .into_iter()
            .map(|p| Source {
                id: p.id,
                name: p.name,
                site: p.site,
                kind: SourceKind::Chapters,
                installed: true,
                enabled: true,
                check: None,
            })
            .collect()
    }

    fn site_of(&self, id: &str) -> Result<String> {
        self.plugins()
            .into_iter()
            .find(|s| s.id == id)
            .map(|s| s.site)
            .ok_or_else(|| {
                LnError::Invalid(format!("Source inconnue ou plugins non installés : {id}"))
            })
    }

    fn call(&self, id: &str, command: &str, args: Value, timeout: Duration) -> Result<Value> {
        let code = plugins::read_verified(&self.plugins, id)?; // only installed, unmodified plugins run
        let node = sandbox::check(&self.dir)?;
        let out = sandbox::run(
            &node,
            &self.dir,
            &self.work,
            &[id, command, &args.to_string()],
            &String::from_utf8_lossy(&code),
            timeout,
        )?;
        // The engine prints exactly one JSON line; anything before it (a library warning) is ignored.
        let line = out.lines().rev().find(|l| l.starts_with('{')).unwrap_or("");
        let v: Value = serde_json::from_str(line)
            .map_err(|_| LnError::Source("réponse du moteur illisible".into()))?;
        if v["ok"].as_bool() == Some(true) {
            Ok(v["result"].clone())
        } else {
            Err(classify(v["error"].as_str().unwrap_or("erreur inconnue")))
        }
    }

    pub fn search(&self, id: &str, query: &str) -> Result<Vec<SearchHit>> {
        if query.trim().is_empty() {
            return Err(LnError::Invalid("Saisis un titre à rechercher.".into()));
        }
        let r = self.call(
            id,
            "search",
            json!({"q": query.trim(), "page": 1}),
            Duration::from_secs(90),
        )?;
        Ok(r.as_array()
            .map(|a| {
                a.iter()
                    .filter(|n| !text(n, "path").is_empty())
                    .map(|n| SearchHit {
                        source: id.into(),
                        name: text(n, "name"),
                        path: text(n, "path"),
                        cover: opt(n, "cover"),
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    /// Availability probe: the source's "popular" list must answer and not be empty.
    pub fn popular(&self, id: &str) -> Result<usize> {
        let r = self.call(id, "popular", json!({"page": 1}), Duration::from_secs(90))?;
        match r.as_array().map_or(0, Vec::len) {
            0 => Err(LnError::Source(
                "Plugin cassé : la source ne renvoie aucun roman.".into(),
            )),
            n => Ok(n),
        }
    }

    pub fn novel(&self, id: &str, path: &str) -> Result<Novel> {
        let site = self.site_of(id)?;
        let r = self.call(id, "novel", json!({"path": path}), Duration::from_secs(240))?;
        let chapters = r["chapters"]
            .as_array()
            .map(|a| {
                a.iter()
                    .enumerate()
                    .map(|(i, c)| Chapter {
                        name: opt(c, "name").unwrap_or_else(|| format!("Chapitre {}", i + 1)),
                        path: text(c, "path"),
                        number: c["chapterNumber"].as_f64(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Novel {
            source: id.into(),
            kind: SourceKind::Chapters,
            site,
            path: path.into(),
            title: opt(&r, "name").unwrap_or_else(|| "Sans titre".into()),
            author: text(&r, "author"),
            summary: text(&r, "summary"),
            cover: opt(&r, "cover"),
            status: opt(&r, "status"),
            genres: opt(&r, "genres"),
            chapters,
        })
    }
}

impl Fetcher for Engine {
    fn chapter_html(&self, source: &str, path: &str) -> Result<String> {
        let r = self.call(
            source,
            "chapter",
            json!({"path": path}),
            Duration::from_secs(90),
        )?;
        Ok(r.as_str().unwrap_or("").to_string())
    }

    fn cover(&self, source: &str, url: &str) -> Option<Cover> {
        if !url.starts_with("https://") || url.contains("coverNotAvailable") {
            return None;
        }
        std::fs::create_dir_all(&self.work).ok()?;
        let out = self.work.join(format!("cover-{}.bin", std::process::id()));
        let r = self.call(
            source,
            "image",
            json!({"url": url, "out": out}),
            Duration::from_secs(45),
        );
        let data = r.ok().and_then(|_| std::fs::read(&out).ok());
        let _ = std::fs::remove_file(&out);
        detect_cover(data?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bot_protection_is_classified() {
        assert!(matches!(
            classify("Bot challenge while loading https://x"),
            LnError::Protected(_)
        ));
        assert!(matches!(classify("HTTP 500"), LnError::Source(_)));
    }

    #[test]
    fn unknown_source_never_reaches_node() {
        let e = Engine::new(
            &super::super::LightNovels::default_engine_dir(),
            Path::new("/nonexistent"),
            Path::new("/nonexistent"),
        );
        assert!(matches!(
            e.search("../../etc/passwd", "x"),
            Err(LnError::Invalid(_))
        ));
        assert!(e.plugins().is_empty());
    }
}
