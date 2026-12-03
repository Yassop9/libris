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
mod naming;
mod plugins;
mod sandbox;
mod sanitize;
mod yarashii;

pub use download::{DownloadOutcome, Progress};
pub use plugins::UpdateReport;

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

impl fmt::Display for LnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NodeMissing => write!(f, "Node.js est introuvable : installe Node.js 20 ou plus (par exemple avec Homebrew : brew install node), puis relance Libris."),
            Self::DepsMissing(d) => write!(f, "Dépendances du moteur light novels absentes : lance « npm ci » dans {}.", d.display()),
            #[cfg(not(target_os = "macos"))]
            Self::SandboxMissing => write!(f, "Téléchargement de light novels indisponible sous Windows (pas d’isolation des plugins)."),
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
        v
    }

    pub fn status(&self) -> Status {
        let deps = ["cheerio", "undici"]
            .iter()
            .all(|m| self.engine_dir.join("node_modules").join(m).is_dir());
        let (node, sandbox) = (
            sandbox::find_node().is_some(),
            Path::new("/usr/bin/sandbox-exec").is_file(),
        );
        let plugins = self.engine().plugins().len();
        Status {
            node,
            node_hint: "Installe Node.js 20 ou plus (par exemple : brew install node), puis relance Libris.",
            deps,
            deps_hint: format!("Dans le dossier {}, lance : npm ci", self.engine_dir.display()),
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
