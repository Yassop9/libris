//! Operation journal: the last 1000 operations, newest listed first.
use crate::store;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const MAX_ENTRIES: usize = 1000;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    #[serde(rename = "réussi")]
    Success,
    #[serde(rename = "partiel")]
    Partial,
    #[serde(rename = "échec")]
    Failure,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Detail {
    pub path: String,
    pub outcome: String,
    pub message: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Entry {
    pub id: String,
    pub time: u64,
    pub kind: String,
    pub title: String,
    pub status: Status,
    pub details: Vec<Detail>,
}

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("journal.json")
}

pub fn append(
    data_dir: &Path,
    kind: &str,
    title: &str,
    status: Status,
    details: Vec<Detail>,
) -> Result<Entry, String> {
    let entry = Entry {
        id: store::new_id(),
        time: store::now_secs(),
        kind: kind.into(),
        title: title.into(),
        status,
        details,
    };
    let saved = entry.clone();
    store::update_json(&file(data_dir), move |v: &mut Vec<Entry>| {
        v.push(entry);
        if v.len() > MAX_ENTRIES {
            v.drain(..v.len() - MAX_ENTRIES);
        }
    })?;
    Ok(saved)
}

pub fn list(data_dir: &Path, limit: usize) -> Result<Vec<Entry>, String> {
    let all: Vec<Entry> = store::read_json(&file(data_dir))?;
    Ok(all.into_iter().rev().take(limit).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps_at_1000_and_lists_newest_first() {
        let dir = store::test_dir("journal");
        let d = vec![Detail {
            path: "/a/é.epub".into(),
            outcome: "ok".into(),
            message: "copié".into(),
        }];
        for i in 0..1005 {
            append(
                &dir,
                "transfert",
                &format!("op {i}"),
                Status::Success,
                d.clone(),
            )
            .unwrap();
        }
        let all = list(&dir, 5000).unwrap();
        assert_eq!(all.len(), MAX_ENTRIES);
        assert_eq!(all[0].title, "op 1004");
        assert_eq!(all[MAX_ENTRIES - 1].title, "op 5");
        assert_eq!(list(&dir, 3).unwrap().len(), 3);
        let json = std::fs::read_to_string(file(&dir)).unwrap();
        assert!(json.contains("réussi"));
    }
}
