//! What the user decided and what Libris learned about each source, kept in `<work dir>/sources.json`:
//! disabled sources, the result and date of the last availability check, and the chapters already exported.
use super::LnError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    /// `available`, `protected` (anti-bot page), `broken` (plugin out of date) or `unavailable`.
    pub state: String,
    pub message: Option<String>,
    pub checked: u64,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct File {
    disabled: BTreeSet<String>,
    checks: BTreeMap<String, Check>,
    /// `source|novel path` -> chapter paths already exported.
    exported: BTreeMap<String, BTreeSet<String>>,
}

fn path(work: &Path) -> PathBuf {
    work.join("sources.json")
}

fn load(work: &Path) -> File {
    crate::store::read_json(&path(work)).unwrap_or_default()
}

pub fn disabled(work: &Path) -> BTreeSet<String> {
    load(work).disabled
}

pub fn checks(work: &Path) -> BTreeMap<String, Check> {
    load(work).checks
}

pub fn set_enabled(work: &Path, id: &str, on: bool) -> Result<(), String> {
    crate::store::update_json(&path(work), |f: &mut File| {
        if on {
            f.disabled.remove(id);
        } else {
            f.disabled.insert(id.to_string());
        }
    })
}

/// Maps a failure to the state shown to the user (same words as the old manager).
pub fn classify(error: &LnError) -> &'static str {
    if matches!(error, LnError::Protected(_)) {
        return "protected";
    }
    let m = error.to_string().to_lowercase();
    let broken = [
        "plugin cassé",
        "not valid json",
        "unexpected token",
        "is not a function",
        "cannot read prop",
        "is not defined",
        "pas un plugin",
        "illisible",
    ];
    if broken.iter().any(|w| m.contains(w)) {
        "broken"
    } else {
        "unavailable"
    }
}

pub fn record(work: &Path, id: &str, error: Option<&LnError>) {
    let check = Check {
        state: error.map_or("available", classify).into(),
        message: error.map(|e| e.to_string().chars().take(300).collect()),
        checked: crate::store::now_secs(),
    };
    let _ = crate::store::update_json(&path(work), |f: &mut File| {
        f.checks.insert(id.to_string(), check);
    });
}

pub fn mark_exported(work: &Path, source: &str, novel: &str, chapters: Vec<String>) {
    let _ = crate::store::update_json(&path(work), |f: &mut File| {
        f.exported
            .entry(format!("{source}|{novel}"))
            .or_default()
            .extend(chapters);
    });
}

pub fn exported(work: &Path, source: &str, novel: &str) -> BTreeSet<String> {
    load(work)
        .exported
        .remove(&format!("{source}|{novel}"))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_checks_and_exports_persist() {
        let dir = crate::store::test_dir("ln-state");
        assert!(disabled(&dir).is_empty());
        set_enabled(&dir, "a", false).unwrap();
        set_enabled(&dir, "b", false).unwrap();
        set_enabled(&dir, "a", true).unwrap();
        assert_eq!(disabled(&dir), BTreeSet::from(["b".to_string()]));
        record(&dir, "a", None);
        record(&dir, "b", Some(&LnError::Protected("Cloudflare".into())));
        record(
            &dir,
            "c",
            Some(&LnError::Source("x is not a function".into())),
        );
        record(&dir, "d", Some(&LnError::Source("HTTP 500".into())));
        let c = checks(&dir);
        assert_eq!(c["a"].state, "available");
        assert_eq!(c["b"].state, "protected");
        assert_eq!(c["c"].state, "broken");
        assert_eq!(c["d"].state, "unavailable");
        mark_exported(&dir, "s", "/n", vec!["1".into(), "2".into()]);
        mark_exported(&dir, "s", "/n", vec!["2".into(), "3".into()]);
        assert_eq!(exported(&dir, "s", "/n").len(), 3);
        assert!(exported(&dir, "s", "/other").is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
