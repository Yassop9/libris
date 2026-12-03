use super::*;
use crate::library::catalog::build_with;
use crate::library::overrides::{DuplicateMode, Overrides};

/// Two folders holding the same bytes under unrelated names: two entries sharing a file.
fn config_with_twins(temp: &TempDir) -> AppConfig {
    let (first, second) = (temp.0.join("Mac"), temp.0.join("Disque"));
    fs::create_dir_all(&first).unwrap();
    fs::create_dir_all(&second).unwrap();
    fs::write(first.join("Saga Tome 1.epub"), b"identical book content").unwrap();
    fs::write(second.join("renamed-copy.epub"), b"identical book content").unwrap();
    fs::write(second.join("other.epub"), b"something else").unwrap();
    AppConfig {
        library_roots: vec![root(first), root(second)],
        vivlio_path: None,
        suwayomi_url: None,
        suwayomi_downloads: None,
        epub_optim: Default::default(),
    }
}

fn with_mode(mode: DuplicateMode) -> Overrides {
    Overrides {
        duplicate_mode: mode,
        ..Default::default()
    }
}

#[test]
fn all_mode_keeps_entries_apart_and_flags_them() {
    let temp = TempDir::new();
    let config = config_with_twins(&temp);
    let catalog = build_with(&config, None, &with_mode(DuplicateMode::All));
    assert_eq!(catalog.items.len(), 3);
    let flagged: Vec<_> = catalog
        .items
        .iter()
        .filter_map(|i| i.duplicates.as_ref())
        .collect();
    assert_eq!(flagged.len(), 2);
    assert_eq!(flagged[0].group, flagged[1].group);
    assert!(flagged.iter().all(|d| d.hidden == 0 && d.cards.len() == 2));
}

#[test]
fn group_and_hide_modes_fold_entries_into_one() {
    let temp = TempDir::new();
    let config = config_with_twins(&temp);
    for mode in [DuplicateMode::Group, DuplicateMode::Hide] {
        let catalog = build_with(&config, None, &with_mode(mode));
        assert_eq!(catalog.items.len(), 2);
        let folded = catalog
            .items
            .iter()
            .find(|i| i.duplicates.is_some())
            .unwrap();
        let info = folded.duplicates.as_ref().unwrap();
        assert_eq!(
            (folded.copies.len(), info.hidden, info.cards.len()),
            (2, 1, 2)
        );
        assert_eq!(folded.id, info.principal);
    }
}

#[test]
fn chosen_principal_gives_its_id_and_title() {
    let temp = TempDir::new();
    let config = config_with_twins(&temp);
    let all = build_with(&config, None, &with_mode(DuplicateMode::All));
    let info = all.items.iter().find_map(|i| i.duplicates.clone()).unwrap();
    let default_principal = info.principal.clone();
    let other = info
        .cards
        .iter()
        .find(|c| c.id != default_principal)
        .unwrap();
    let mut overrides = with_mode(DuplicateMode::Group);
    overrides
        .principals
        .insert(info.group.clone(), other.id.clone());
    let catalog = build_with(&config, None, &overrides);
    let folded = catalog
        .items
        .iter()
        .find(|i| i.duplicates.is_some())
        .unwrap();
    assert_eq!(folded.id, other.id);
    assert_eq!(folded.title, other.title);
    // A principal that is not in the group is ignored.
    overrides.principals.insert(info.group, "work-nope".into());
    let catalog = build_with(&config, None, &overrides);
    let folded = catalog
        .items
        .iter()
        .find(|i| i.duplicates.is_some())
        .unwrap();
    assert_eq!(folded.id, default_principal);
}
