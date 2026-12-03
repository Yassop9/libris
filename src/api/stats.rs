use crate::config::AppConfig;
use crate::device::detect::discover as discover_vivlio;
use crate::stats::insights;
use serde_json::json;
use tiny_http::{Method, Request};

pub(super) fn route(
    method: &Method,
    path: &str,
    _request: &mut Request,
) -> Option<super::ApiResult> {
    Some(match (method, path) {
        (Method::Get, "/api/stats") => statistics(),
        _ => return None,
    })
}

fn statistics() -> Result<serde_json::Value, String> {
    let config = AppConfig::load().map_err(|error| error.to_string())?;
    let data_dir = super::data_dir()?;
    import_legacy_once(&data_dir);
    let history = data_dir.join("koreader-history.sqlite3");
    let vivlio = discover_vivlio(config.vivlio_path.as_deref());
    let source = vivlio
        .as_ref()
        .map(|path| path.join("applications/koreader/settings/statistics.sqlite3"))
        .filter(|source| source.is_file());
    let read_error =
        |error: rusqlite::Error| format!("Lecture des statistiques impossible : {error}");
    // The archive keeps every page view ever seen, so a KOReader reset loses nothing.
    let catalog = super::library::locked_catalog(&config, vivlio.as_deref());
    let (snapshot, origin) = match (&source, &vivlio) {
        (Some(source), Some(vivlio)) => {
            let cache = data_dir.join("cache/koreader-statistics.sqlite3");
            let mut snapshot = crate::stats::koreader::read_snapshot(source, &cache, &history)
                .map_err(read_error)?;
            link_stats_to_works(
                &mut snapshot,
                &catalog,
                &vivlio.join("applications/koreader"),
            );
            (Some(snapshot), "vivlio")
        }
        _ if history.is_file() => (
            Some(crate::stats::koreader::read_history(&history).map_err(read_error)?),
            "history",
        ),
        _ => (None, ""),
    };
    let tachimanga = super::tachimanga::active_summary()?;
    let works = works_breakdown(&catalog, snapshot.as_ref())?;
    let today = insights::local_today();
    let ko_days: Vec<(String, u64, usize)> = snapshot.as_ref().map_or_else(Vec::new, |s| {
        s.days
            .iter()
            .map(|d| (d.date.clone(), d.seconds, d.pages))
            .collect()
    });
    let tm_days: Vec<(String, u64)> = tachimanga
        .by_day
        .iter()
        .map(|d| (d.day.clone(), d.seconds))
        .collect();
    let hours = snapshot.as_ref().map(|s| s.hours);
    let message = match (&vivlio, &source) {
        (None, _) => "Branche la Vivlio pour lire les statistiques KOReader.",
        (Some(_), None) => "Aucune base de statistiques KOReader trouvée sur la liseuse.",
        _ => "",
    };
    Ok(json!({
        "available": snapshot.is_some(),
        "source": origin,
        "message": message,
        "stats": snapshot,
        "tachimanga_days": tachimanga.by_day,
        "works": works,
        "insights": {
            "koreader": snapshot.as_ref().map(|_| insights::build(&ko_days, &[], hours, &today)),
            "tachimanga": (!tm_days.is_empty()).then(|| insights::build(&[], &tm_days, None, &today)),
            "global": insights::build(&ko_days, &tm_days, hours, &today),
        },
    }))
}

/// Where the old Gestionnaire Vivlio kept its data. An isolated profile (`LIBRIS_DATA_DIR`: tests,
/// demo) never picks up the user's real history unless `GV_MANGAS` names it explicitly.
fn legacy_root(
    explicit: Option<std::ffi::OsString>,
    isolated: Option<std::ffi::OsString>,
    home: Option<std::ffi::OsString>,
) -> Option<std::path::PathBuf> {
    if let Some(dir) = explicit.filter(|d| !d.is_empty()) {
        return Some(dir.into());
    }
    if isolated.is_some_and(|d| !d.is_empty()) {
        return None;
    }
    home.map(|home| std::path::Path::new(&home).join("Mangas"))
}

/// Imports, read only, what the old Gestionnaire Vivlio kept on the Mac: its KOReader copy
/// and its Tachimanga archive (where the history since February 2025 lives). Once per run;
/// both merges are idempotent.
pub(super) fn import_legacy_once(data_dir: &std::path::Path) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let Some(root) = legacy_root(
            std::env::var_os("GV_MANGAS"),
            std::env::var_os("LIBRIS_DATA_DIR"),
            std::env::var_os("HOME"),
        ) else {
            return;
        };
        let root = Some(root);
        let Some(legacy) = root.map(|root| root.join(".cache")) else {
            return;
        };
        let koreader = legacy.join("statistiques_koreader.sqlite3");
        if koreader.is_file() {
            let cache = data_dir.join("cache/legacy-koreader-statistics.sqlite3");
            let history = data_dir.join("koreader-history.sqlite3");
            if let Err(error) = crate::stats::koreader::import_copy(&koreader, &cache, &history) {
                eprintln!("Import de l'ancien historique KOReader impossible : {error}");
            }
        }
        let tachimanga = legacy.join("tachimanga.json");
        if tachimanga.is_file() {
            let result = super::tachimanga::locked_store().and_then(|(_guard, store)| {
                crate::stats::tachimanga::import_legacy(&store, &tachimanga)
            });
            if let Err(error) = result {
                eprintln!("{error}");
            }
        }
    });
}

pub(super) fn link_stats_to_works(
    snapshot: &mut crate::stats::summary::StatsSnapshot,
    catalog: &crate::library::catalog::LibraryCatalog,
    koreader_root: &std::path::Path,
) {
    use std::collections::HashMap;
    let fingerprints = crate::device::progress::sidecar_fingerprints(koreader_root);
    let mut by_path = HashMap::new();
    let mut by_name = HashMap::new();
    for item in &catalog.items {
        for copy in &item.copies {
            by_path.insert(copy.relative_path.clone(), item.id.as_str());
            if let Some(name) = copy.relative_path.file_name() {
                by_name.insert(name.to_string_lossy().to_lowercase(), item.id.as_str());
            }
        }
    }
    for book in &mut snapshot.books {
        let Some(path) = fingerprints.get(&book.md5) else {
            continue;
        };
        let by_file_name = || {
            let name = path.file_name()?.to_string_lossy().to_lowercase();
            by_name.get(&name).copied()
        };
        book.work_id = by_path
            .get(path)
            .copied()
            .or_else(by_file_name)
            .map(str::to_owned);
    }
}

/// Reading time per work, reader and Tachimanga together (see `stats::breakdown`).
fn works_breakdown(
    catalog: &crate::library::catalog::LibraryCatalog,
    snapshot: Option<&crate::stats::summary::StatsSnapshot>,
) -> Result<crate::stats::breakdown::Breakdown, String> {
    use crate::stats::breakdown::{build, KoBook, TmWork};
    let item_titles = catalog
        .items
        .iter()
        .map(|item| (item.id.clone(), item.title.clone()))
        .collect();
    let books: Vec<KoBook> = snapshot.map_or_else(Vec::new, |s| {
        s.books
            .iter()
            .map(|b| KoBook {
                title: &b.title,
                series: &b.series,
                seconds: b.seconds,
                pages: b.pages,
                item_id: b.work_id.as_deref(),
            })
            .collect()
    });
    let (_guard, store) = super::tachimanga::locked_store()?;
    let active = crate::stats::tachimanga::settings(&store)?.active;
    let (summary, works, links) = if active {
        (
            crate::stats::tachimanga::summary(&store)?,
            crate::stats::tachimanga::works(&store)?,
            super::tachimanga::confirmed_links(&store, catalog)?,
        )
    } else {
        Default::default()
    };
    let tm: Vec<TmWork> = works
        .iter()
        .map(|w| {
            let total = summary.by_work.iter().find(|t| t.work_id == w.id);
            TmWork {
                work_id: &w.id,
                title: &w.title,
                dated: total.map_or(0, |t| t.seconds),
                cumulative: w.total_seconds,
                item_id: links.get(&w.id).map(String::as_str),
                has_cover: w.cover_url.is_some(),
            }
        })
        .collect();
    Ok(build(&books, &tm, &item_titles))
}

#[cfg(test)]
mod tests {
    use super::legacy_root;
    use std::path::PathBuf;

    #[test]
    fn isolated_profiles_never_import_the_real_legacy_history() {
        let some = |s: &str| Some(std::ffi::OsString::from(s));
        assert_eq!(
            legacy_root(None, None, some("/h")),
            Some(PathBuf::from("/h/Mangas"))
        );
        assert_eq!(legacy_root(None, some("/tmp/profil"), some("/h")), None);
        assert_eq!(
            legacy_root(some("/m"), some("/tmp/profil"), some("/h")),
            Some(PathBuf::from("/m"))
        );
    }
}
