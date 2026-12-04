//! Automatic import of the chapters Suwayomi downloads, into one library folder.
//!
//! Only chapters downloaded after the option was turned on are imported (an older backlog stays a
//! manual choice), each one once, and only when nothing has changed in it for `SETTLE_SECS`: a
//! chapter still being downloaded waits for the next round.
use super::scan::DiskChapter;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;
use std::time::UNIX_EPOCH;

const FILE: &str = "suwayomi-auto.json";
pub const SETTLE_SECS: u64 = 90;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoImport {
    /// Library folder that receives the chapters; `None` when the option is off.
    pub root_id: Option<String>,
    /// When the option was turned on (Unix seconds): older downloads are left alone.
    pub since: u64,
    /// Chapters already handled (download-relative ids), imported or not.
    pub done: BTreeSet<String>,
}

pub fn load(libris_dir: &Path) -> AutoImport {
    crate::store::read_json(&libris_dir.join(FILE)).unwrap_or_default()
}

pub fn update<R>(libris_dir: &Path, f: impl FnOnce(&mut AutoImport) -> R) -> Result<R, String> {
    crate::store::update_json(&libris_dir.join(FILE), f)
}

/// Last change inside a chapter (file, or folder of images), in Unix seconds.
fn last_change(path: &Path) -> Option<u64> {
    let secs = |p: &Path| {
        p.metadata()
            .and_then(|m| m.modified())
            .ok()?
            .duration_since(UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs())
    };
    let own = secs(path)?;
    if !path.is_dir() {
        return Some(own);
    }
    let inner = std::fs::read_dir(path)
        .ok()?
        .flatten()
        .filter_map(|e| secs(&e.path()))
        .max();
    Some(inner.map_or(own, |t| t.max(own)))
}

/// Ids of the chapters to import now.
pub fn pending(chapters: &[DiskChapter], state: &AutoImport, now: u64) -> Vec<String> {
    chapters
        .iter()
        .filter(|c| !state.done.contains(&c.id))
        .filter(|c| {
            last_change(&c.path)
                .is_some_and(|t| t >= state.since && now.saturating_sub(t) >= SETTLE_SECS)
        })
        .map(|c| c.id.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn chapter(path: &Path, id: &str) -> DiskChapter {
        DiskChapter {
            id: id.into(),
            source: "S".into(),
            series: "One Piece".into(),
            chapter_name: id.into(),
            number: None,
            volume: false,
            is_folder: path.is_dir(),
            path: path.to_path_buf(),
        }
    }

    #[test]
    fn only_new_settled_chapters_not_seen_before() {
        let dir = crate::store::test_dir("suwayomi-auto");
        let file = dir.join("c1.cbz");
        fs::write(&file, b"x").unwrap();
        let folder = dir.join("c2");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("001.webp"), b"x").unwrap();
        let t = last_change(&file).unwrap();
        let chapters = [chapter(&file, "c1"), chapter(&folder, "c2")];
        let mut state = AutoImport {
            root_id: Some("r".into()),
            since: t - 10,
            done: BTreeSet::new(),
        };
        // Still being written: wait.
        assert!(pending(&chapters, &state, t + 5).is_empty());
        assert_eq!(
            pending(&chapters, &state, t + SETTLE_SECS + 5),
            ["c1", "c2"]
        );
        state.done.insert("c1".into());
        assert_eq!(pending(&chapters, &state, t + SETTLE_SECS + 5), ["c2"]);
        // Downloaded before the option was turned on: left alone.
        state.since = t + 100;
        assert!(pending(&chapters, &state, t + 1000).is_empty());
        fs::remove_dir_all(dir).ok();
    }
}
