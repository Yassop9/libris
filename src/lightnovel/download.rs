//! Chapter download with resume: every fetched chapter is cached on disk, an interrupted export picks up from there.

use super::epub::{self, Book, Cover};
use super::naming::{chapters_label, library_relative_path};
use super::sanitize::{is_real_chapter, sanitize};
use super::{LnError, Novel, Result};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Hard cap per EPUB, as in the old Gestionnaire.
pub const MAX_CHAPTERS: usize = 500;
/// Consecutive source failures before the export stops (and can be resumed).
const MAX_FAILURES: usize = 3;

pub trait Fetcher {
    fn chapter_html(&self, source: &str, path: &str) -> Result<String>;
    fn cover(&self, source: &str, url: &str) -> Option<Cover>;
}

#[derive(Debug, Clone)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    pub current: String,
    /// Taken from the resume cache instead of the network.
    pub reused: bool,
}

#[derive(Debug, Clone)]
pub struct DownloadOutcome {
    /// Files written under the library root (one EPUB, or one per Yarashii volume).
    pub files: Vec<PathBuf>,
    pub exported: usize,
    pub reused: usize,
    pub failed: Vec<String>,
}

fn short_hash(s: &str, n: usize) -> String {
    Sha256::digest(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>()[..n]
        .to_string()
}

pub fn cache_dir(work: &Path, source: &str, novel_path: &str) -> PathBuf {
    work.join("cache")
        .join(short_hash(&format!("{source}|{novel_path}"), 16))
}

pub fn cached_file(cache: &Path, chapter_path: &str) -> PathBuf {
    cache.join(format!("{}.html", short_hash(chapter_path, 20)))
}

fn host(url: &str) -> String {
    url.split("//")
        .nth(1)
        .and_then(|r| r.split('/').next())
        .unwrap_or("")
        .to_string()
}

#[allow(clippy::too_many_arguments)]
pub fn run<F: Fetcher>(
    f: &F,
    novel: &Novel,
    first: usize,
    last: usize,
    root: &Path,
    cache: &Path,
    pause: Duration,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Progress),
) -> Result<DownloadOutcome> {
    if first < 1 || last < first || last > novel.chapters.len() {
        return Err(LnError::Invalid("Sélection de chapitres invalide.".into()));
    }
    if last - first + 1 > MAX_CHAPTERS {
        return Err(LnError::Invalid(format!(
            "{MAX_CHAPTERS} chapitres au maximum par EPUB."
        )));
    }
    std::fs::create_dir_all(cache)
        .map_err(|e| LnError::Io(format!("Cache de reprise inaccessible : {e}")))?;
    let total = last - first + 1;
    let (mut texts, mut failed, mut reused, mut failures) = (Vec::new(), Vec::new(), 0, 0);
    for i in first..=last {
        let ch = &novel.chapters[i - 1];
        let file = cached_file(cache, &ch.path);
        let step = |reused: bool| Progress {
            done: i - first + 1,
            total,
            current: ch.name.clone(),
            reused,
        };
        if let Ok(body) = std::fs::read_to_string(&file) {
            texts.push((ch.name.clone(), body));
            reused += 1;
            progress(step(true));
            continue;
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(LnError::Cancelled { kept: texts.len() });
        }
        match f.chapter_html(&novel.source, &ch.path) {
            Ok(html) => {
                failures = 0;
                let body = sanitize(&html);
                if is_real_chapter(&body) {
                    let part = file.with_extension("html.part");
                    std::fs::write(&part, &body)
                        .and_then(|_| std::fs::rename(&part, &file))
                        .map_err(|e| LnError::Io(format!("Cache de reprise : {e}")))?;
                    texts.push((ch.name.clone(), body));
                } else {
                    failed.push(format!("{} (contenu vide ou réservé)", ch.name));
                }
            }
            Err(e @ LnError::Protected(_)) => {
                return Err(LnError::Interrupted {
                    kept: texts.len(),
                    reason: e.to_string(),
                })
            }
            Err(e) => {
                failed.push(format!("{} ({e})", ch.name));
                failures += 1;
                if failures >= MAX_FAILURES {
                    return Err(LnError::Interrupted {
                        kept: texts.len(),
                        reason: format!("la source ne répond plus : {e}"),
                    });
                }
            }
        }
        progress(step(false));
        if !pause.is_zero() {
            std::thread::sleep(pause);
        }
    }
    if texts.is_empty() {
        return Err(LnError::Invalid(format!(
            "Aucun chapitre exportable : {}",
            failed
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join("; ")
        )));
    }
    // Named after the requested range, not what succeeded: downloading it again to fill the
    // missing chapters replaces this file instead of adding another one.
    let label = chapters_label(&(first..=last).collect::<Vec<_>>());
    let source_url = if novel.path.starts_with("http") {
        novel.path.clone()
    } else {
        format!(
            "{}/{}",
            novel.site.trim_end_matches('/'),
            novel.path.trim_start_matches('/')
        )
    };
    let book = Book {
        title: label.clone(),
        author: if novel.author.is_empty() {
            "Auteur inconnu".into()
        } else {
            novel.author.clone()
        },
        series: novel.title.clone(),
        series_index: first as u32,
        language: "fr".into(),
        source_url,
        publisher: host(&novel.site),
        summary: sanitize(&novel.summary),
        cover: novel
            .cover
            .as_deref()
            .and_then(|u| f.cover(&novel.source, u)),
        chapters: texts,
        skipped: failed.clone(),
        modified: epub::now_iso(),
    };
    let bytes = epub::build(&book)?;
    let relative_path = library_relative_path(&novel.title, first as u32, &label);
    let file = root.join(relative_path);
    std::fs::create_dir_all(file.parent().expect("parent"))
        .map_err(|e| LnError::Io(format!("Dossier de destination inaccessible : {e}")))?;
    epub::write_atomic(&file, &bytes)?;
    let _ = std::fs::remove_dir_all(cache); // resume cache is useless once the EPUB exists
    Ok(DownloadOutcome {
        files: vec![file],
        exported: book.chapters.len(),
        reused,
        failed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lightnovel::{Chapter, SourceKind};
    use std::cell::RefCell;

    struct Fake {
        calls: RefCell<Vec<String>>,
        /// Paths that fail (network error).
        broken: Vec<&'static str>,
    }

    impl Fetcher for Fake {
        fn chapter_html(&self, _: &str, path: &str) -> Result<String> {
            self.calls.borrow_mut().push(path.to_string());
            if self.broken.contains(&path) {
                return Err(LnError::Source("HTTP 500".into()));
            }
            Ok(format!(
                "<div>{} <script>x</script></div>",
                format!("Texte de {path} avec des mots. ").repeat(12)
            ))
        }
        fn cover(&self, _: &str, _: &str) -> Option<Cover> {
            None
        }
    }

    fn novel(n: usize) -> Novel {
        Novel {
            source: "fake".into(),
            kind: SourceKind::Chapters,
            site: "https://exemple.fr".into(),
            path: "/roman".into(),
            title: "Mon Roman".into(),
            author: "Moi".into(),
            summary: "Résumé".into(),
            cover: None,
            status: None,
            genres: None,
            chapters: (1..=n)
                .map(|i| Chapter {
                    name: format!("Chapitre {i}"),
                    path: format!("/c{i}"),
                    number: Some(i as f64),
                })
                .collect(),
        }
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("libris-ln-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn resume_reuses_cached_chapters_and_cleans_up() {
        let (out, cache) = (tmp("out"), tmp("cache"));
        let no = AtomicBool::new(false);
        let n = novel(5);
        // First run: chapters 3..5 are down -> interrupted after 3 failures, 1 and 2 stay cached.
        let f1 = Fake {
            calls: RefCell::new(vec![]),
            broken: vec!["/c3", "/c4", "/c5"],
        };
        let e = run(
            &f1,
            &n,
            1,
            5,
            &out,
            &cache,
            Duration::ZERO,
            &no,
            &mut |_| {},
        )
        .unwrap_err();
        assert!(matches!(e, LnError::Interrupted { kept: 2, .. }), "{e:?}");
        assert!(e.to_string().contains("reprendre"));
        // Second run: only the missing chapters hit the network.
        let f2 = Fake {
            calls: RefCell::new(vec![]),
            broken: vec![],
        };
        let mut seen = vec![];
        let r = run(&f2, &n, 1, 5, &out, &cache, Duration::ZERO, &no, &mut |p| {
            seen.push((p.done, p.reused))
        })
        .unwrap();
        assert_eq!(*f2.calls.borrow(), vec!["/c3", "/c4", "/c5"]);
        assert_eq!((r.exported, r.reused), (5, 2));
        assert_eq!(
            seen,
            vec![(1, true), (2, true), (3, false), (4, false), (5, false)]
        );
        let file = &r.files[0];
        assert!(file.is_file() && !cache.exists());
        assert!(file.starts_with(out.join("Light Novels/Mon Roman")));
        assert!(file
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("Mon Roman - T001 - Chapitres 1 à 5"));
        assert!(!file.with_extension("epub.part").exists());
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn cancel_keeps_cache_and_empty_chapters_are_reported() {
        let (out, cache) = (tmp("out2"), tmp("cache2"));
        let n = novel(3);
        let stop = AtomicBool::new(true);
        let f = Fake {
            calls: RefCell::new(vec![]),
            broken: vec![],
        };
        let e = run(
            &f,
            &n,
            1,
            3,
            &out,
            &cache,
            Duration::ZERO,
            &stop,
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(e, LnError::Cancelled { kept: 0 });
        assert!(f.calls.borrow().is_empty());
        // One real chapter failure (network) among good ones does not stop the export.
        let f = Fake {
            calls: RefCell::new(vec![]),
            broken: vec!["/c2"],
        };
        let r = run(
            &f,
            &n,
            1,
            3,
            &out,
            &cache,
            Duration::ZERO,
            &AtomicBool::new(false),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!((r.exported, r.failed.len()), (2, 1));
        assert!(r.files[0]
            .file_name()
            .unwrap()
            .to_string_lossy()
            .contains("Chapitres 1 à 3"));
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn invalid_ranges_are_refused() {
        let n = novel(3);
        let no = AtomicBool::new(false);
        let f = Fake {
            calls: RefCell::new(vec![]),
            broken: vec![],
        };
        for (a, b) in [(0, 2), (2, 1), (1, 4)] {
            assert!(run(
                &f,
                &n,
                a,
                b,
                Path::new("/x"),
                Path::new("/y"),
                Duration::ZERO,
                &no,
                &mut |_| {}
            )
            .is_err());
        }
    }
}
