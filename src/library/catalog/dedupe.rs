//! Entries of the catalog that hold byte-identical files, and what the duplicate mode does
//! with them: keep them apart ("tous"), or fold each group into one principal entry.
//! Only the catalog's view changes; no file is ever touched.
use super::entries::CatalogEntry;
use super::grouping::work_id;
use super::volume::compare_volume;
use super::{CatalogItem, DuplicateCard, DuplicateInfo, SourceKind};
use crate::library::overrides::DuplicateMode;
use std::collections::{BTreeMap, BTreeSet, HashMap};

fn root(parent: &mut HashMap<String, String>, key: &str) -> String {
    let mut current = key.to_owned();
    while let Some(next) = parent.get(&current).filter(|next| **next != current) {
        current = next.clone();
    }
    current
}

/// Finds the groups of entries (by group key) sharing a file, then applies `mode`:
/// non-principal entries get the principal's key, so they end up in one item.
/// `principals` maps a group id to the item id chosen by the user; otherwise the smallest
/// group key wins, which keeps the ids of works that were already folded together.
pub(super) fn resolve(
    books: &mut [CatalogEntry],
    mode: DuplicateMode,
    principals: &BTreeMap<String, String>,
) -> Vec<DuplicateInfo> {
    let mut parent: HashMap<String, String> = HashMap::new();
    let mut by_content: HashMap<&str, &str> = HashMap::new();
    for book in books.iter() {
        let key = book.group_key.as_str();
        parent
            .entry(key.to_owned())
            .or_insert_with(|| key.to_owned());
        match by_content.get(book.copy.content_id.as_str()) {
            Some(first) => {
                let (a, b) = (root(&mut parent, first), root(&mut parent, key));
                if a != b {
                    let (low, high) = if a < b { (a, b) } else { (b, a) };
                    parent.insert(high, low);
                }
            }
            None => {
                by_content.insert(&book.copy.content_id, key);
            }
        }
    }
    let mut components: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for key in parent.keys().cloned().collect::<Vec<_>>() {
        components
            .entry(root(&mut parent, &key))
            .or_default()
            .insert(key);
    }
    components.retain(|_, keys| keys.len() > 1);

    let mut infos = Vec::new();
    for keys in components.into_values() {
        let mut cards: Vec<DuplicateCard> = Vec::new();
        let mut key_of: HashMap<String, String> = HashMap::new();
        for key in &keys {
            let members: Vec<&CatalogEntry> =
                books.iter().filter(|b| &b.group_key == key).collect();
            let first = members
                .iter()
                .min_by(|l, r| {
                    compare_volume(l.volume_number, r.volume_number)
                        .then_with(|| {
                            l.copy
                                .source_name
                                .to_lowercase()
                                .cmp(&r.copy.source_name.to_lowercase())
                        })
                        .then_with(|| l.copy.relative_path.cmp(&r.copy.relative_path))
                })
                .expect("a component key has entries");
            let places: BTreeSet<String> = members
                .iter()
                .map(|b| {
                    if b.copy.source_kind == SourceKind::Vivlio {
                        "Vivlio".to_owned()
                    } else {
                        b.copy.source_name.clone()
                    }
                })
                .collect();
            let id = work_id(key);
            key_of.insert(id.clone(), key.clone());
            cards.push(DuplicateCard {
                id,
                title: first.title.clone(),
                file_count: members.len(),
                places: places.into_iter().collect(),
            });
        }
        cards.sort_by(|a, b| a.id.cmp(&b.id));
        let group = cards
            .iter()
            .map(|c| c.id.as_str())
            .collect::<Vec<_>>()
            .join("|");
        let chosen = principals.get(&group).filter(|id| key_of.contains_key(*id));
        let principal_key = chosen
            .map(|id| key_of[id].clone())
            .unwrap_or_else(|| keys.iter().next().expect("non-empty").clone());
        let folded = mode != DuplicateMode::All;
        for book in books.iter_mut().filter(|b| keys.contains(&b.group_key)) {
            if book.group_key == principal_key {
                book.lead |= chosen.is_some();
            } else if folded {
                book.group_key = principal_key.clone();
            }
        }
        infos.push(DuplicateInfo {
            group,
            principal: work_id(&principal_key),
            hidden: if folded { cards.len() - 1 } else { 0 },
            cards,
        });
    }
    infos
}

/// Puts each group's info on the item(s) it concerns.
pub(super) fn attach(items: &mut [CatalogItem], infos: Vec<DuplicateInfo>) {
    let index: HashMap<String, usize> = items
        .iter()
        .enumerate()
        .map(|(i, item)| (item.id.clone(), i))
        .collect();
    for info in infos {
        let targets: Vec<&str> = if info.hidden > 0 {
            vec![info.principal.as_str()]
        } else {
            info.cards.iter().map(|c| c.id.as_str()).collect()
        };
        for id in targets {
            if let Some(&i) = index.get(id) {
                items[i].duplicates = Some(info.clone());
            }
        }
    }
}
