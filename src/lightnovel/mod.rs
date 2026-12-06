//! Light novel downloads: search -> novel -> chapters -> EPUB 3, ported from the Gestionnaire Vivlio.
//!
//! Sources: LNReader plugins (French catalog, downloaded at runtime) run by the Node engine in `tools/lnreader`
//! under a sandbox-exec profile, plus Yarashii, a plain HTTPS+HTML site ported to Rust (curl). Yarashii
//! publishes whole EPUB volumes, so its "chapters" are volumes that are downloaded as-is instead of rebuilt.

mod curl;
mod download;
mod engine;
mod epub;
mod html;
mod isolation;
pub(crate) mod naming;
mod plugins;
mod sandbox;
mod sanitize;
mod state;
#[cfg(windows)]
mod win_exec;
mod yarashii;

pub use download::{DownloadOutcome, Progress};
pub use plugins::UpdateReport;
pub use state::Check;

use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum LnError {
    NodeMissing,
    DepsMissing(PathBuf),
    SandboxMissing,
    CurlMissing,
    /// The source answered with an error or could not be reached.
    Source(String),
    /// Anti-bot protection (Cloudflare/CAPTCHA): never bypassed.
    Protected(String),
    /// Stopped after repeated failures; `kept` chapters stay cached for a later resume.
    Interrupted {
        kept: usize,
        reason: String,
    },
    Cancelled {
        kept: usize,
    },
    Invalid(String),
    Io(String),
}

/// The packages ship Node.js; this only shows when it was removed or Libris runs from the sources.
const NODE_HINT: &str = if cfg!(windows) {
    "Réinstalle Libris (Node.js y est inclus) ou installe Node.js 20 ou plus depuis nodejs.org, puis relance Libris."
} else {
    "Réinstalle Libris (Node.js y est inclus) ou installe Node.js 20 ou plus (par exemple : brew install node), puis relance Libris."
};

impl fmt::Display for LnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NodeMissing => write!(f, "Node.js est introuvable. {NODE_HINT}"),
            Self::DepsMissing(d) => write!(f, "Dépendances du moteur light novels absentes : lance « npm ci » dans {}.", d.display()),
            #[cfg(not(any(target_os = "macos", windows)))]
            Self::SandboxMissing => write!(f, "Aucune isolation des plugins n’est validée sur ce système : les sources LNReader sont désactivées par sécurité."),
            #[cfg(windows)]
            Self::SandboxMissing => write!(f, "L’isolation Windows des plugins (AppContainer) est indisponible sur cet ordinateur : les sources LNReader sont désactivées par sécurité."),
            #[cfg(target_os = "macos")]
            Self::SandboxMissing => write!(f, "Le bac à sable macOS (sandbox-exec) est absent de ce Mac : les light novels sont désactivés par sécurité."),
            Self::CurlMissing => write!(f, "curl est introuvable sur cet ordinateur : impossible de contacter ce site."),
            Self::Source(m) => write!(f, "Source indisponible : {m}"),
            Self::Protected(m) => write!(f, "{m}"),
            Self::Interrupted { kept, reason } => write!(f, "Export interrompu ({reason}) : {kept} chapitre(s) récupéré(s) sont gardés ; relance le même export pour reprendre sans les retélécharger."),
            Self::Cancelled { kept } => write!(f, "Export annulé : {kept} chapitre(s) récupéré(s) sont gardés pour une reprise."),
            Self::Invalid(m) => write!(f, "{m}"),
            Self::Io(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for LnError {}

pub type Result<T> = std::result::Result<T, LnError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    /// Chapters fetched one by one and rebuilt as an EPUB.
    Chapters,
    /// Ready-made EPUB volumes downloaded as-is.
    Volumes,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Source {
    pub id: String,
    pub name: String,
    pub site: String,
    pub kind: SourceKind,
    pub installed: bool,
    /// Chosen by the user; a disabled source is skipped by the search.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Result of the last availability check, if any.
    #[serde(default)]
    pub check: Option<Check>,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchHit {
    pub source: String,
    pub name: String,
    pub path: String,
    pub cover: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chapter {
    pub name: String,
    /// Plugin path, or the volume URL for Yarashii.
    pub path: String,
    pub number: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Novel {
    pub source: String,
    pub kind: SourceKind,
    pub site: String,
    pub path: String,
    pub title: String,
    pub author: String,
    pub summary: String,
    pub cover: Option<String>,
    pub status: Option<String>,
    pub genres: Option<String>,
    pub chapters: Vec<Chapter>,
}

/// Entry point. `engine_dir` holds `engine.js` and `node_modules/`; `work_dir` holds the downloaded `plugins/`,
/// the resume cache and `sandbox/`, the only place the sandboxed engine may write.
pub struct LightNovels {
    engine_dir: PathBuf,
    work_dir: PathBuf,
    /// Pause between two chapter requests (politeness towards the sites).
    pub pause: Duration,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NamedHit {
    pub source_name: String,
    #[serde(flatten)]
    pub hit: SearchHit,
}

#[derive(Debug, Serialize)]
pub struct SourceError {
    pub source: String,
    pub state: &'static str,
    pub message: String,
}

#[derive(Debug, Default, Serialize)]
pub struct SearchAll {
    pub results: Vec<NamedHit>,
    pub errors: Vec<SourceError>,
    /// Sources actually queried.
    pub searched: usize,
    /// Enabled sources skipped because they sit behind an anti-bot page.
    pub ignored: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Status {
    pub node: bool,
    pub node_hint: &'static str,
    pub deps: bool,
    pub deps_hint: String,
    pub sandbox: bool,
    pub plugins: usize,
    pub ready: bool,
}

impl LightNovels {
    pub fn new(engine_dir: impl Into<PathBuf>, work_dir: impl Into<PathBuf>) -> Self {
        Self {
            engine_dir: engine_dir.into(),
            work_dir: work_dir.into(),
            pause: Duration::from_secs(1),
        }
    }

    /// Engine shipped with the app (see `resources::lnreader_dir`).
    pub fn default_engine_dir() -> PathBuf {
        crate::resources::lnreader_dir()
    }

    fn plugins_dir(&self) -> PathBuf {
        self.work_dir.join("plugins")
    }

    fn engine(&self) -> engine::Engine {
        engine::Engine::new(
            &self.engine_dir,
            &self.plugins_dir(),
            &self.work_dir.join("sandbox"),
        )
    }

    /// Installed LNReader plugins plus Yarashii. Needs neither Node nor the network.
    pub fn sources(&self) -> Vec<Source> {
        let mut v = self.engine().plugins();
        v.push(yarashii::source());
        let (off, checks) = (
            state::disabled(&self.work_dir),
            state::checks(&self.work_dir),
        );
        for s in &mut v {
            s.enabled = !off.contains(&s.id);
            s.check = checks.get(&s.id).cloned();
        }
        v
    }

    fn known(&self, id: &str) -> Result<Source> {
        self.sources()
            .into_iter()
            .find(|s| s.id == id)
            .ok_or_else(|| LnError::Invalid("Source inconnue.".into()))
    }

    /// Turns a source on or off (kept across restarts).
    pub fn set_enabled(&self, id: &str, on: bool) -> Result<()> {
        self.known(id)?;
        state::set_enabled(&self.work_dir, id, on).map_err(LnError::Io)
    }

    /// One cheap request to the source (the engine enforces a 90 s limit); the outcome is stored and returned.
    pub fn check_source(&self, id: &str) -> Result<Check> {
        self.known(id)?;
        let probe = if id == yarashii::ID {
            yarashii::check()
        } else {
            self.engine().popular(id)
        };
        state::record(&self.work_dir, id, probe.as_ref().err());
        state::checks(&self.work_dir)
            .remove(id)
            .ok_or_else(|| LnError::Io("Résultat de vérification introuvable.".into()))
    }

    /// Checks every enabled source, two at a time (two sites at most, out of politeness).
    pub fn check_all(&self) {
        let ids: Vec<String> = self
            .sources()
            .into_iter()
            .filter(|s| s.enabled)
            .map(|s| s.id)
            .collect();
        for pair in ids.chunks(2) {
            std::thread::scope(|scope| {
                for id in pair {
                    scope.spawn(move || self.check_source(id));
                }
            });
        }
    }

    /// Searches every enabled source that is not behind an anti-bot page, in parallel (four at a time).
    /// A failing source never stops the others; hits are ranked by how many query words their title contains.
    pub fn search_all(&self, query: &str) -> SearchAll {
        let query = query.trim();
        let (mut searched, mut ignored) = (Vec::new(), Vec::new());
        for s in self.sources().into_iter().filter(|s| s.enabled) {
            if s.check.as_ref().is_some_and(|c| c.state == "protected") {
                ignored.push(s.name);
            } else {
                searched.push(s);
            }
        }
        let mut out = SearchAll {
            ignored,
            ..SearchAll::default()
        };
        if query.chars().count() < 2 {
            return out;
        }
        for group in searched.chunks(4) {
            let answers: Vec<_> = std::thread::scope(|scope| {
                let tasks: Vec<_> = group
                    .iter()
                    .map(|s| scope.spawn(move || (s, self.search(&s.id, query))))
                    .collect();
                tasks.into_iter().filter_map(|t| t.join().ok()).collect()
            });
            for (source, answer) in answers {
                match answer {
                    Ok(hits) => {
                        state::record(&self.work_dir, &source.id, None);
                        out.results
                            .extend(hits.into_iter().take(40).map(|hit| NamedHit {
                                source_name: source.name.clone(),
                                hit,
                            }));
                    }
                    Err(e) => {
                        state::record(&self.work_dir, &source.id, Some(&e));
                        out.errors.push(SourceError {
                            source: source.name.clone(),
                            state: state::classify(&e),
                            message: e.to_string().chars().take(160).collect(),
                        });
                    }
                }
            }
        }
        let words: Vec<String> = query
            .to_lowercase()
            .split_whitespace()
            .map(String::from)
            .collect();
        let score = |h: &NamedHit| {
            let t = h.hit.name.to_lowercase();
            words.iter().filter(|w| t.contains(w.as_str())).count()
        };
        out.results.sort_by(|a, b| {
            score(b)
                .cmp(&score(a))
                .then_with(|| a.hit.name.to_lowercase().cmp(&b.hit.name.to_lowercase()))
        });
        out.searched = searched.len();
        out
    }

    /// Chapter paths of this novel already exported by Libris.
    pub fn exported(&self, source: &str, novel: &str) -> std::collections::BTreeSet<String> {
        state::exported(&self.work_dir, source, novel)
    }

    pub fn status(&self) -> Status {
        let deps = ["cheerio", "undici"]
            .iter()
            .all(|m| self.engine_dir.join("node_modules").join(m).is_dir());
        let (node, sandbox) = (sandbox::find_node().is_some(), sandbox::available());
        let plugins = self.engine().plugins().len();
        Status {
            node,
            node_hint: NODE_HINT,
            deps,
            deps_hint: format!(
                "Dans le dossier {}, lance : npm ci",
                self.engine_dir.display()
            ),
            sandbox,
            plugins,
            ready: node && deps && sandbox && plugins > 0,
        }
    }

    /// Downloads the French LNReader plugins from the official repository (HTTPS, hash recorded).
    pub fn update_plugins(&self) -> Result<UpdateReport> {
        plugins::update(&self.plugins_dir())
    }

    pub fn search(&self, source: &str, query: &str) -> Result<Vec<SearchHit>> {
        if source == yarashii::ID {
            return yarashii::search(query);
        }
        self.engine().search(source, query)
    }

    /// Novel details and the complete chapter list.
    pub fn novel(&self, source: &str, path: &str) -> Result<Novel> {
        if source == yarashii::ID {
            return yarashii::novel(path);
        }
        self.engine().novel(source, path)
    }

    /// Downloads chapters `first..=last` (1-based positions in `novel.chapters`) into the library `root`, under
    /// `Light Novels/<Série>/`. Chapters already fetched by an interrupted run are reused; files are written
    /// through `.part` + rename.
    pub fn download(
        &self,
        novel: &Novel,
        first: usize,
        last: usize,
        root: &Path,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<DownloadOutcome> {
        let outcome = self.download_inner(novel, first, last, root, cancel, progress)?;
        let kept = |c: &&Chapter| !outcome.failed.iter().any(|f| f.starts_with(&c.name));
        let range = novel
            .chapters
            .get(first.saturating_sub(1)..last.min(novel.chapters.len()));
        let done = range
            .unwrap_or_default()
            .iter()
            .filter(kept)
            .map(|c| c.path.clone());
        state::mark_exported(&self.work_dir, &novel.source, &novel.path, done.collect());
        Ok(outcome)
    }

    fn download_inner(
        &self,
        novel: &Novel,
        first: usize,
        last: usize,
        root: &Path,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<DownloadOutcome> {
        if novel.kind == SourceKind::Volumes {
            return yarashii::download_volumes(
                novel, first, last, root, self.pause, cancel, progress,
            );
        }
        let cache = download::cache_dir(&self.work_dir, &novel.source, &novel.path);
        download::run(
            &self.engine(),
            novel,
            first,
            last,
            root,
            &cache,
            self.pause,
            cancel,
            progress,
        )
    }
}

#[cfg(test)]
mod live {
    use super::*;

    /// Real network, read-only, temp dirs only: `LIBRIS_LN_LIVE=<source id>:<query> cargo test live -- --nocapture`.
    #[test]
    fn live_search_novel_download() {
        let Ok(spec) = std::env::var("LIBRIS_LN_LIVE") else {
            return;
        };
        let (source, query) = spec.split_once(':').expect("source:query");
        let tmp = std::env::temp_dir().join(format!("libris-ln-live-{}", std::process::id()));
        let mut ln = LightNovels::new(LightNovels::default_engine_dir(), tmp.join("work"));
        ln.pause = Duration::from_millis(300);
        println!(
            "plugins: {:?}",
            ln.update_plugins().map(|r| (r.installed, r.failed))
        );
        println!("status: {:?}", ln.status());
        let hits = ln.search(source, query).unwrap();
        println!("{} résultats, premier : {:?}", hits.len(), hits.first());
        let novel = ln.novel(source, &hits[0].path).unwrap();
        println!(
            "{} / {} / {} chapitres",
            novel.title,
            novel.author,
            novel.chapters.len()
        );
        let out = ln
            .download(
                &novel,
                1,
                2.min(novel.chapters.len()),
                &tmp.join("root"),
                &AtomicBool::new(false),
                &mut |p| println!("{}/{} {}", p.done, p.total, p.current),
            )
            .unwrap();
        println!("{out:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offline() -> (LightNovels, PathBuf) {
        let dir = crate::store::test_dir("ln-sources");
        (LightNovels::new(dir.join("engine"), dir.join("work")), dir)
    }

    #[test]
    fn disabling_a_source_persists_and_removes_it_from_the_search() {
        let (ln, dir) = offline();
        assert!(ln.sources().iter().all(|s| s.enabled));
        ln.set_enabled(yarashii::ID, false).unwrap();
        assert!(
            !ln.sources()
                .iter()
                .find(|s| s.id == yarashii::ID)
                .unwrap()
                .enabled
        );
        // Same folder, new instance: the choice survived. No source is queried, so no network is used.
        let again = LightNovels::new(dir.join("engine"), dir.join("work"));
        let found = again.search_all("re zero");
        assert_eq!((found.searched, found.results.len()), (0, 0));
        again.set_enabled(yarashii::ID, true).unwrap();
        assert!(again.sources().iter().all(|s| s.enabled));
        assert!(matches!(
            again.set_enabled("../x", false),
            Err(LnError::Invalid(_))
        ));
        assert!(again.check_source("inconnue").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn protected_sources_are_reported_not_queried() {
        let (ln, dir) = offline();
        state::record(
            &ln.work_dir,
            yarashii::ID,
            Some(&LnError::Protected("Cloudflare".into())),
        );
        let check = ln.sources().remove(0).check.unwrap();
        assert_eq!(check.state, "protected");
        let found = ln.search_all("dune");
        assert_eq!(found.ignored, ["Yarashii"]);
        assert_eq!(found.searched, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
