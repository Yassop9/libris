//! Reading notebook: free-text notes attached to a work id.
use crate::store;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Note {
    pub id: String,
    pub work_id: String,
    pub text: String,
    pub created: u64,
    pub updated: u64,
}

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("notes.json")
}

fn clean(text: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        Err("La note ne peut pas être vide.".into())
    } else {
        Ok(text.to_string())
    }
}

pub fn create(data_dir: &Path, work_id: &str, text: &str) -> Result<Note, String> {
    let text = clean(text)?;
    if work_id.trim().is_empty() {
        return Err("Œuvre manquante.".into());
    }
    let now = store::now_secs();
    let note = Note {
        id: store::new_id(),
        work_id: work_id.into(),
        text,
        created: now,
        updated: now,
    };
    let saved = note.clone();
    store::update_json(&file(data_dir), move |v: &mut Vec<Note>| v.push(note))?;
    Ok(saved)
}

pub fn update(data_dir: &Path, id: &str, text: &str) -> Result<Note, String> {
    let text = clean(text)?;
    store::update_json(&file(data_dir), |v: &mut Vec<Note>| {
        let note = v.iter_mut().find(|n| n.id == id)?;
        note.text = text;
        note.updated = store::now_secs();
        Some(note.clone())
    })?
    .ok_or_else(|| "Note introuvable.".into())
}

pub fn delete(data_dir: &Path, id: &str) -> Result<(), String> {
    let found = store::update_json(&file(data_dir), |v: &mut Vec<Note>| {
        let before = v.len();
        v.retain(|n| n.id != id);
        v.len() < before
    })?;
    if found {
        Ok(())
    } else {
        Err("Note introuvable.".into())
    }
}

/// A work whose id changed (its file was renamed or moved): its notes follow it.
pub fn replace_work(data_dir: &Path, from: &str, to: &str) -> Result<(), String> {
    store::update_json(&file(data_dir), |v: &mut Vec<Note>| {
        v.iter_mut()
            .filter(|n| n.work_id == from)
            .for_each(|n| n.work_id = to.into());
    })
}

/// Notes of one work, oldest first.
pub fn list_for_work(data_dir: &Path, work_id: &str) -> Result<Vec<Note>, String> {
    let all: Vec<Note> = store::read_json(&file(data_dir))?;
    Ok(all.into_iter().filter(|n| n.work_id == work_id).collect())
}

/// All notes, most recently updated first.
pub fn list_recent(data_dir: &Path, limit: usize) -> Result<Vec<Note>, String> {
    let mut all: Vec<Note> = store::read_json(&file(data_dir))?;
    all.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| b.id.cmp(&a.id)));
    all.truncate(limit);
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crud_with_special_characters() {
        let dir = store::test_dir("notes");
        let text = "Citation « l'été » \"x\"\n\\ 日本語 😀 <b>";
        let n = create(&dir, "oeuvre/é 1", text).unwrap();
        assert_eq!(list_for_work(&dir, "oeuvre/é 1").unwrap()[0].text, text);
        assert!(list_for_work(&dir, "autre").unwrap().is_empty());
        let u = update(&dir, &n.id, "  nouveau ").unwrap();
        assert_eq!(u.text, "nouveau");
        assert_eq!(list_recent(&dir, 10).unwrap().len(), 1);
        assert!(create(&dir, "w", "   ").is_err());
        assert!(update(&dir, &n.id, "").is_err());
        assert!(update(&dir, "nope", "x").is_err());
        delete(&dir, &n.id).unwrap();
        assert!(delete(&dir, &n.id).is_err());
        assert!(list_recent(&dir, 10).unwrap().is_empty());
    }
}
