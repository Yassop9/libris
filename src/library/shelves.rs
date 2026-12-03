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
            shelf.work_ids.retain(|w| w != from);
            if !shelf.work_ids.iter().any(|w| w == to) {
                shelf.work_ids.push(to.into());
            }
        }
    })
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
}
