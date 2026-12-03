//! User shelves: named collections of work ids, stored in `shelves.json`.
use crate::store;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Shelf {
    pub id: String,
    pub name: String,
    pub work_ids: Vec<String>,
}

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("shelves.json")
}

fn clean(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Le nom de l’étagère ne peut pas être vide.".into());
    }
    if name.chars().count() > 80 {
        return Err("Le nom de l’étagère est trop long (80 caractères maximum).".into());
    }
    Ok(name.into())
}

pub fn list(data_dir: &Path) -> Result<Vec<Shelf>, String> {
    store::read_json(&file(data_dir))
}

pub fn create(data_dir: &Path, name: &str) -> Result<Shelf, String> {
    let shelf = Shelf {
        id: store::new_id(),
        name: clean(name)?,
        work_ids: Vec::new(),
    };
    let saved = shelf.clone();
    store::update_json(&file(data_dir), move |v: &mut Vec<Shelf>| v.push(shelf))?;
    Ok(saved)
}

pub fn rename(data_dir: &Path, id: &str, name: &str) -> Result<Shelf, String> {
    let name = clean(name)?;
    store::update_json(&file(data_dir), |v: &mut Vec<Shelf>| {
        let shelf = v.iter_mut().find(|s| s.id == id)?;
        shelf.name = name;
        Some(shelf.clone())
    })?
    .ok_or_else(|| "Étagère introuvable.".into())
}

pub fn delete(data_dir: &Path, id: &str) -> Result<(), String> {
    let found = store::update_json(&file(data_dir), |v: &mut Vec<Shelf>| {
        let before = v.len();
        v.retain(|s| s.id != id);
        v.len() < before
    })?;
    if found {
        Ok(())
    } else {
        Err("Étagère introuvable.".into())
    }
}

/// Adds or removes a work; both are idempotent.
pub fn set_item(
    data_dir: &Path,
    shelf_id: &str,
    work_id: &str,
    add: bool,
) -> Result<Shelf, String> {
    if work_id.trim().is_empty() {
        return Err("Œuvre manquante.".into());
    }
    store::update_json(&file(data_dir), |v: &mut Vec<Shelf>| {
        let shelf = v.iter_mut().find(|s| s.id == shelf_id)?;
        shelf.work_ids.retain(|w| w != work_id);
        if add {
            shelf.work_ids.push(work_id.into());
        }
        Some(shelf.clone())
    })?
    .ok_or_else(|| "Étagère introuvable.".into())
}

/// A work whose id changed (its file was renamed or moved): the shelves follow it.
pub fn replace_work(data_dir: &Path, from: &str, to: &str) -> Result<(), String> {
    store::update_json(&file(data_dir), |v: &mut Vec<Shelf>| {
        for shelf in v
            .iter_mut()
            .filter(|s| s.work_ids.iter().any(|w| w == from))
        {
            // Keep the work's place in the shelf's manual order.
            let mut seen = std::collections::HashSet::new();
            shelf.work_ids = std::mem::take(&mut shelf.work_ids)
                .into_iter()
                .map(|w| if w == from { to.to_owned() } else { w })
                .filter(|w| seen.insert(w.clone()))
                .collect();
        }
    })
}

/// Sets the manual order of a shelf. `order` lists work ids in the wanted order; unknown ids are
/// ignored and members it omits keep their relative order at the end, so no work is ever lost.
pub fn reorder(data_dir: &Path, shelf_id: &str, order: &[String]) -> Result<Shelf, String> {
    store::update_json(&file(data_dir), |v: &mut Vec<Shelf>| {
        let shelf = v.iter_mut().find(|s| s.id == shelf_id)?;
        let mut sorted: Vec<String> = Vec::with_capacity(shelf.work_ids.len());
        for id in order {
            if shelf.work_ids.contains(id) && !sorted.contains(id) {
                sorted.push(id.clone());
            }
        }
        let rest: Vec<String> = shelf
            .work_ids
            .iter()
            .filter(|id| !sorted.contains(id))
            .cloned()
            .collect();
        sorted.extend(rest);
        shelf.work_ids = sorted;
        Some(shelf.clone())
    })?
    .ok_or_else(|| "Étagère introuvable.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shelf_lifecycle() {
        let dir = store::test_dir("shelves");
        assert!(list(&dir).unwrap().is_empty());
        assert!(create(&dir, "  ").is_err());
        let shelf = create(&dir, " À lire ").unwrap();
        assert_eq!(shelf.name, "À lire");
        set_item(&dir, &shelf.id, "w1", true).unwrap();
        let again = set_item(&dir, &shelf.id, "w1", true).unwrap();
        assert_eq!(again.work_ids, ["w1"]);
        assert!(set_item(&dir, "nope", "w1", true).is_err());
        assert!(set_item(&dir, &shelf.id, "", true).is_err());
        assert_eq!(rename(&dir, &shelf.id, "Favoris").unwrap().name, "Favoris");
        assert!(rename(&dir, &shelf.id, "").is_err());
        assert!(set_item(&dir, &shelf.id, "w1", false)
            .unwrap()
            .work_ids
            .is_empty());
        delete(&dir, &shelf.id).unwrap();
        assert!(delete(&dir, &shelf.id).is_err());
        assert!(list(&dir).unwrap().is_empty());
    }

    #[test]
    fn manual_order_persists_and_never_loses_works() {
        let dir = store::test_dir("shelves-order");
        let shelf = create(&dir, "Série").unwrap();
        for id in ["a", "b", "c", "d"] {
            set_item(&dir, &shelf.id, id, true).unwrap();
        }
        let order = |ids: &[&str]| ids.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let moved = reorder(&dir, &shelf.id, &order(&["c", "a", "zzz", "c"])).unwrap();
        assert_eq!(moved.work_ids, ["c", "a", "b", "d"]);
        assert_eq!(list(&dir).unwrap()[0].work_ids, ["c", "a", "b", "d"]);
        // A work added later goes last; removing and re-adding moves it to the end.
        set_item(&dir, &shelf.id, "e", true).unwrap();
        set_item(&dir, &shelf.id, "c", false).unwrap();
        assert_eq!(list(&dir).unwrap()[0].work_ids, ["a", "b", "d", "e"]);
        assert!(reorder(&dir, "nope", &[]).is_err());
    }
}
