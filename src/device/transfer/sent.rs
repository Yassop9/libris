//! Optimised copies sent to the reader: they differ from the Mac original, so this remembers
//! which original (content id) each one came from, and the hash that was written.
use super::fsops;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use unicode_normalization::UnicodeNormalization;

#[derive(Serialize, Deserialize, Clone)]
pub(crate) struct SentOptimized {
    pub(crate) original_content_id: String,
    pub(crate) sha256: String,
    /// Catalog content id of the reader file once its hash was checked, so later catalog
    /// builds recognise it without reading the slow USB reader again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reader_content_id: Option<String>,
}

/// Keyed by the reader path (`Livres/…`).
pub(crate) type Registry = BTreeMap<String, SentOptimized>;

/// The reader (FAT/exFAT seen by macOS) may store `é` decomposed while the registry holds it
/// composed: paths are compared in one form.
fn same_form(path: &str) -> String {
    path.nfc().collect()
}

/// The record of the optimised copy at `device_rel` (`Livres/…`), whatever its accent encoding.
pub(crate) fn lookup<'a>(reg: &'a Registry, device_rel: &str) -> Option<&'a SentOptimized> {
    reg.get(device_rel).or_else(|| {
        let wanted = same_form(device_rel);
        reg.iter()
            .find(|(path, _)| same_form(path) == wanted)
            .map(|(_, sent)| sent)
    })
}

fn registry_file(data: &Path) -> PathBuf {
    data.join("optimized-sent.json")
}

pub(crate) fn registry(data: &Path) -> Registry {
    crate::store::read_json(&registry_file(data)).unwrap_or_default()
}

pub(crate) fn remember(data: &Path, device_rel: &str, original: &str, sha256: String) {
    let entry = SentOptimized {
        original_content_id: original.into(),
        sha256,
        reader_content_id: None,
    };
    let _ = crate::store::update_json(&registry_file(data), |r: &mut Registry| {
        r.insert(device_rel.to_string(), entry);
    });
}

/// Original content id of each optimised copy still on the reader as it was sent, keyed by
/// reader path. `reader` gives the catalog content id of the reader files (by `Livres/…` path).
/// A file is hashed only the first time; a copy edited on the reader afterwards is not linked.
pub(crate) fn originals(
    data: &Path,
    device: &Path,
    reader: &HashMap<String, String>,
) -> HashMap<String, String> {
    let reader: HashMap<String, (&String, &String)> = reader
        .iter()
        .map(|(path, content_id)| (same_form(path), (path, content_id)))
        .collect();
    let mut linked = HashMap::new();
    let mut checked = Vec::new();
    for (key, sent) in registry(data) {
        // `path` is the reader's own spelling: the one to open, and the one callers know.
        let Some(&(path, content_id)) = reader.get(&same_form(&key)) else {
            continue;
        };
        let proven = match &sent.reader_content_id {
            Some(known) => known == content_id,
            None => {
                let same = fsops::sha256(&device.join(path)).is_ok_and(|h| h == sent.sha256);
                if same {
                    checked.push((key, content_id.clone()));
                }
                same
            }
        };
        if proven {
            linked.insert(path.clone(), sent.original_content_id);
        }
    }
    if !checked.is_empty() {
        let _ = crate::store::update_json(&registry_file(data), |r: &mut Registry| {
            for (path, content_id) in checked {
                if let Some(entry) = r.get_mut(&path) {
                    entry.reader_content_id = Some(content_id);
                }
            }
        });
    }
    linked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_an_unchanged_copy_hashing_it_only_once() {
        let data = crate::store::test_dir("sent-originals");
        let device = data.join("r");
        std::fs::create_dir_all(device.join("Livres")).unwrap();
        let file = device.join("Livres/Solo.epub");
        std::fs::write(&file, b"optimise").unwrap();
        remember(
            &data,
            "Livres/Solo.epub",
            "orig",
            fsops::sha256(&file).unwrap(),
        );
        let reader = HashMap::from([("Livres/Solo.epub".to_string(), "opt".to_string())]);
        let linked = originals(&data, &device, &reader);
        assert_eq!(
            linked.get("Livres/Solo.epub").map(String::as_str),
            Some("orig")
        );
        // Checked once: the catalog content id now proves it, even with the file unreadable.
        std::fs::remove_file(&file).unwrap();
        assert_eq!(originals(&data, &device, &reader).len(), 1);
        // Another file at that path since then: no link.
        let other = HashMap::from([("Livres/Solo.epub".to_string(), "autre".to_string())]);
        assert!(originals(&data, &device, &other).is_empty());
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn accents_written_differently_still_match() {
        let data = crate::store::test_dir("sent-accents");
        let reg = Registry::from([(
            "Livres/Romans/Invit\u{e9}e.epub".to_string(),
            SentOptimized {
                original_content_id: "orig".into(),
                sha256: "x".into(),
                reader_content_id: Some("opt".into()),
            },
        )]);
        // The reader lists the same name with `e` + combining acute accent.
        let on_reader = "Livres/Romans/Invite\u{301}e.epub".to_string();
        assert!(lookup(&reg, &on_reader).is_some());
        crate::store::write_atomic(&registry_file(&data), &serde_json::to_vec(&reg).unwrap())
            .unwrap();
        let reader = HashMap::from([(on_reader.clone(), "opt".to_string())]);
        let linked = originals(&data, &data, &reader);
        assert_eq!(linked.get(&on_reader).map(String::as_str), Some("orig"));
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn a_copy_edited_before_its_first_check_is_not_linked() {
        let data = crate::store::test_dir("sent-edited");
        let device = data.join("r");
        std::fs::create_dir_all(device.join("Livres")).unwrap();
        let file = device.join("Livres/Solo.epub");
        std::fs::write(&file, b"optimise").unwrap();
        remember(
            &data,
            "Livres/Solo.epub",
            "orig",
            fsops::sha256(&file).unwrap(),
        );
        std::fs::write(&file, b"modifie").unwrap();
        let reader = HashMap::from([("Livres/Solo.epub".to_string(), "x".to_string())]);
        assert!(originals(&data, &device, &reader).is_empty());
        std::fs::remove_dir_all(data).unwrap();
    }
}
