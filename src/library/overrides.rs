//! Logical corrections to the catalog (hidden copies, merged works), stored beside the config.
//! Files on disk are never touched; every override can be undone.
use crate::store;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// A copy, identified like the catalog does: source plus path relative to it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Locator {
    pub source_id: String,
    pub relative_path: PathBuf,
}

/// Two copies standing for the same work: the catalog items holding them are merged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Merge {
    pub a: Locator,
    pub b: Locator,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Overrides {
    pub hidden: Vec<Locator>,
    pub merges: Vec<Merge>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    Hide {
        source_id: String,
        relative_path: PathBuf,
    },
    Unhide {
        source_id: String,
        relative_path: PathBuf,
    },
    Merge {
        a: Locator,
        b: Locator,
    },
    Unmerge {
        a: Locator,
        b: Locator,
    },
}

pub fn path() -> Option<PathBuf> {
    crate::config::config_path()
        .ok()?
        .parent()
        .map(|dir| dir.join("library-overrides.json"))
}

/// Unreadable overrides must not hide the whole library: fall back to none.
pub fn load() -> Overrides {
    // Tests build catalogs from temp dirs and must not read the user's overrides.
    if cfg!(test) {
        return Overrides::default();
    }
    path()
        .and_then(|path| store::read_json(&path).ok())
        .unwrap_or_default()
}

/// Applies `action` to the file at `path` (idempotent). The catalog applies overrides on every
/// build, after its per-file cache, so no cache needs invalidating.
pub fn update(path: &Path, action: Action) -> Result<(), String> {
    store::update_json(path, |ov: &mut Overrides| match action {
        Action::Hide {
            source_id,
            relative_path,
        } => {
            let loc = Locator {
                source_id,
                relative_path,
            };
            if !ov.hidden.contains(&loc) {
                ov.hidden.push(loc);
            }
        }
        Action::Unhide {
            source_id,
            relative_path,
        } => ov
            .hidden
            .retain(|l| l.source_id != source_id || l.relative_path != relative_path),
        Action::Merge { a, b } => {
            if a != b && !ov.merges.iter().any(|m| same_pair(m, &a, &b)) {
                ov.merges.push(Merge { a, b });
            }
        }
        Action::Unmerge { a, b } => ov.merges.retain(|m| !same_pair(m, &a, &b)),
    })
}

/// A copy moved on disk: its hidden flag and merges follow it.
pub fn relocate(path: &Path, from: &Locator, to: &Locator) -> Result<(), String> {
    let swap = |l: &mut Locator| {
        if l == from {
            *l = to.clone();
        }
    };
    store::update_json(path, |ov: &mut Overrides| {
        ov.hidden.iter_mut().for_each(swap);
        for m in &mut ov.merges {
            swap(&mut m.a);
            swap(&mut m.b);
        }
        ov.hidden.dedup();
    })
}

/// A copy gone from disk: drops every override that mentioned it.
pub fn forget(path: &Path, gone: &Locator) -> Result<(), String> {
    store::update_json(path, |ov: &mut Overrides| {
        ov.hidden.retain(|l| l != gone);
        ov.merges.retain(|m| &m.a != gone && &m.b != gone);
    })
}

fn same_pair(m: &Merge, a: &Locator, b: &Locator) -> bool {
    (&m.a == a && &m.b == b) || (&m.a == b && &m.b == a)
}

fn root(parent: &HashMap<String, String>, mut key: String) -> String {
    while let Some(next) = parent.get(&key) {
        key = next.clone();
    }
    key
}

/// Drops hidden entries and unifies the group keys of merged ones. `locator` and `group_key`
/// let the catalog expose its private entry type without this module knowing it.
pub fn apply<E>(
    ov: &Overrides,
    mut entries: Vec<E>,
    locator: fn(&E) -> (&str, &Path),
    group_key: fn(&mut E) -> &mut String,
) -> Vec<E> {
    if !ov.hidden.is_empty() {
        let hidden: HashSet<(&str, &Path)> = ov
            .hidden
            .iter()
            .map(|l| (l.source_id.as_str(), l.relative_path.as_path()))
            .collect();
        entries.retain(|e| !hidden.contains(&locator(e)));
    }
    if ov.merges.is_empty() {
        return entries;
    }
    let mut keys: HashMap<Locator, String> = HashMap::new();
    for e in entries.iter_mut() {
        let (source_id, relative_path) = locator(e);
        let id = Locator {
            source_id: source_id.to_owned(),
            relative_path: relative_path.to_path_buf(),
        };
        keys.insert(id, group_key(e).clone());
    }
    let mut parent: HashMap<String, String> = HashMap::new();
    for m in &ov.merges {
        if let (Some(a), Some(b)) = (keys.get(&m.a), keys.get(&m.b)) {
            let (ra, rb) = (root(&parent, a.clone()), root(&parent, b.clone()));
            if ra != rb {
                parent.insert(rb, ra);
            }
        }
    }
    for e in entries.iter_mut() {
        let key = group_key(e);
        *key = root(&parent, key.clone());
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    struct E(&'static str, &'static str, String);

    fn loc(s: &str, p: &str) -> Locator {
        Locator {
            source_id: s.into(),
            relative_path: p.into(),
        }
    }

    fn run(ov: &Overrides) -> Vec<(String, String)> {
        let entries = vec![
            E("s", "a.cbz", "k1".into()),
            E("s", "b.cbz", "k2".into()),
            E("s", "c.cbz", "k3".into()),
        ];
        apply(ov, entries, |e| (e.0, Path::new(e.1)), |e| &mut e.2)
            .into_iter()
            .map(|e| (e.1.to_owned(), e.2))
            .collect()
    }

    #[test]
    fn hide_and_merge_apply_then_undo() {
        let dir = store::test_dir("overrides");
        let file = dir.join("library-overrides.json");
        let hide = Action::Hide {
            source_id: "s".into(),
            relative_path: "a.cbz".into(),
        };
        update(&file, hide.clone()).unwrap();
        update(&file, hide).unwrap();
        update(
            &file,
            Action::Merge {
                a: loc("s", "b.cbz"),
                b: loc("s", "c.cbz"),
            },
        )
        .unwrap();
        update(
            &file,
            Action::Merge {
                a: loc("s", "c.cbz"),
                b: loc("s", "b.cbz"),
            },
        )
        .unwrap();
        let ov: Overrides = store::read_json(&file).unwrap();
        assert_eq!((ov.hidden.len(), ov.merges.len()), (1, 1));
        assert_eq!(
            run(&ov),
            vec![
                ("b.cbz".to_owned(), "k2".to_owned()),
                ("c.cbz".to_owned(), "k2".to_owned())
            ]
        );

        update(
            &file,
            Action::Unhide {
                source_id: "s".into(),
                relative_path: "a.cbz".into(),
            },
        )
        .unwrap();
        update(
            &file,
            Action::Unmerge {
                a: loc("s", "c.cbz"),
                b: loc("s", "b.cbz"),
            },
        )
        .unwrap();
        let ov: Overrides = store::read_json(&file).unwrap();
        assert_eq!(ov, Overrides::default());
        assert_eq!(run(&ov).len(), 3);
        assert_eq!(run(&ov)[2].1, "k3");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn stale_locators_are_ignored() {
        let ov = Overrides {
            hidden: vec![loc("s", "gone.cbz")],
            merges: vec![Merge {
                a: loc("s", "a.cbz"),
                b: loc("s", "gone.cbz"),
            }],
        };
        assert_eq!(run(&ov).len(), 3);
        assert_eq!(run(&ov)[0].1, "k1");
    }
}
