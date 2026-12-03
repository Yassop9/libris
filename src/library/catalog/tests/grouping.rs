use super::*;
use crate::library::catalog::CatalogItem;

#[test]
fn groups_exact_copies_across_sources() {
    let temp = TempDir::new();
    let first = temp.0.join("Mac");
    let second = temp.0.join("Disque");
    fs::create_dir_all(&first).unwrap();
    fs::create_dir_all(&second).unwrap();
    fs::write(first.join("Saga Tome 1.epub"), b"identical book content").unwrap();
    fs::write(second.join("renamed-copy.epub"), b"identical book content").unwrap();
    let config = AppConfig {
        library_roots: vec![root(first), root(second)],
        vivlio_path: None,
        suwayomi_url: None,
        suwayomi_downloads: None,
        epub_optim: Default::default(),
    };

    let catalog = build(&config, None);

    assert_eq!(catalog.items.len(), 1);
    let item: &CatalogItem = &catalog.items[0];
    assert_eq!(item.copies.len(), 2);
    assert_eq!(item.copies[0].content_id, item.copies[1].content_id);
    assert!(!item.conflict);
}

#[test]
fn keeps_same_title_in_different_series_separate() {
    let temp = TempDir::new();
    let root_path = temp.0.join("Library");
    let first = root_path.join("Series One");
    let second = root_path.join("Series Two");
    fs::create_dir_all(&first).unwrap();
    fs::create_dir_all(&second).unwrap();
    fs::write(first.join("Book.epub"), b"first book").unwrap();
    fs::write(second.join("Book.epub"), b"second book").unwrap();
    let config = AppConfig {
        library_roots: vec![root(root_path)],
        vivlio_path: None,
        suwayomi_url: None,
        suwayomi_downloads: None,
        epub_optim: Default::default(),
    };

    let catalog = build(&config, None);

    assert_eq!(catalog.items.len(), 2);
    assert_ne!(catalog.items[0].series, catalog.items[1].series);
}

#[test]
fn groups_series_names_with_precomposed_and_decomposed_accents() {
    let temp = TempDir::new();
    let first = temp.0.join("source-one/Détective Conan");
    let second = temp.0.join("source-two/De\u{301}tective Conan");
    fs::create_dir_all(&first).unwrap();
    fs::create_dir_all(&second).unwrap();
    fs::write(first.join("Tome 1.cbz"), b"volume one").unwrap();
    fs::write(second.join("Tome 2.cbz"), b"volume two").unwrap();
    let config = AppConfig {
        library_roots: vec![
            root(temp.0.join("source-one")),
            root(temp.0.join("source-two")),
        ],
        vivlio_path: None,
        suwayomi_url: None,
        suwayomi_downloads: None,
        epub_optim: Default::default(),
    };

    let catalog = build(&config, None);

    assert_eq!(catalog.items.len(), 1);
    assert_eq!(catalog.items[0].copies.len(), 2);
}

#[test]
fn groups_numbered_book_files_as_one_series_work() {
    let temp = TempDir::new();
    let root_path = temp.0.join("Library");
    let series = root_path.join("Romans/Chair de poule");
    fs::create_dir_all(&series).unwrap();
    for (filename, title) in [
        ("Chair de poule - T10 - La colo.epub", "La colo de la peur"),
        ("Chair de poule - T2 - La nuit.epub", "La nuit des pantins"),
        (
            "Chair de poule - T1 - La malédiction.epub",
            "La malédiction",
        ),
    ] {
        write_epub(&series.join(filename), title);
    }
    let config = AppConfig {
        library_roots: vec![root(root_path)],
        vivlio_path: None,
        suwayomi_url: None,
        suwayomi_downloads: None,
        epub_optim: Default::default(),
    };

    let catalog = build(&config, None);

    assert_eq!(catalog.items.len(), 1);
    assert_eq!(catalog.items[0].title, "Chair de poule");
    assert_eq!(catalog.items[0].copies.len(), 3);
    assert_eq!(
        catalog.items[0]
            .copies
            .iter()
            .map(|copy| copy.volume_number.unwrap())
            .collect::<Vec<_>>(),
        [1.0, 2.0, 10.0]
    );
    assert!(catalog.items[0]
        .cover_url
        .as_deref()
        .unwrap()
        .contains("T1%20"));
}

#[test]
fn groups_series_names_with_issue_and_bracket_number_styles() {
    let temp = TempDir::new();
    let root_path = temp.0.join("Library");
    let series = root_path.join("Romans/Chair de poule");
    fs::create_dir_all(&series).unwrap();
    for title in [
        "Chair de Poule 07- Baignade interdite.epub",
        "Chair de poule [14] - Le Pantin Maléfique.epub",
        "Chair de poule - N° 38 - Des appels monstrueux.epub",
    ] {
        fs::write(series.join(title), title.as_bytes()).unwrap();
    }
    let config = AppConfig {
        library_roots: vec![root(root_path)],
        vivlio_path: None,
        suwayomi_url: None,
        suwayomi_downloads: None,
        epub_optim: Default::default(),
    };

    let catalog = build(&config, None);

    assert_eq!(catalog.items.len(), 1);
    assert_eq!(
        crate::library::catalog::text::normalize(&catalog.items[0].title),
        "chairdepoule"
    );
    assert_eq!(
        catalog.items[0]
            .copies
            .iter()
            .map(|copy| copy.volume_number.unwrap())
            .collect::<Vec<_>>(),
        [7.0, 14.0, 38.0]
    );
}

#[test]
fn keeps_hors_series_out_of_the_numbered_volume_group() {
    let temp = TempDir::new();
    let root_path = temp.0.join("Library");
    let series = root_path.join("Romans/Chair de poule");
    fs::create_dir_all(&series).unwrap();
    fs::write(
        series.join("Chair de poule - T001 - Tome régulier.epub"),
        b"regular volume",
    )
    .unwrap();
    fs::write(
        series.join("Chair de poule Hors-série T001.epub"),
        b"special volume",
    )
    .unwrap();
    let config = AppConfig {
        library_roots: vec![root(root_path)],
        vivlio_path: None,
        suwayomi_url: None,
        suwayomi_downloads: None,
        epub_optim: Default::default(),
    };

    let catalog = build(&config, None);

    assert_eq!(catalog.items.len(), 2);
    assert_eq!(
        catalog
            .items
            .iter()
            .filter(|item| item.title == "Chair de poule")
            .count(),
        1
    );
}

#[test]
fn groups_epubs_from_explicit_series_metadata() {
    let temp = TempDir::new();
    let root_path = temp.0.join("Library");
    let folder = root_path.join("Romans");
    fs::create_dir_all(&folder).unwrap();
    write_epub_series(
        &folder.join("Premier.epub"),
        "La maison",
        "Chair de poule",
        "1",
    );
    write_epub_series(
        &folder.join("Second.epub"),
        "Le masque",
        "Chair de poule",
        "2",
    );
    let config = AppConfig {
        library_roots: vec![root(root_path)],
        vivlio_path: None,
        suwayomi_url: None,
        suwayomi_downloads: None,
        epub_optim: Default::default(),
    };

    let catalog = build(&config, None);

    assert_eq!(catalog.items.len(), 1);
    assert_eq!(catalog.items[0].title, "Chair de poule");
    assert_eq!(
        catalog.items[0]
            .copies
            .iter()
            .map(|copy| copy.volume_number.unwrap())
            .collect::<Vec<_>>(),
        [1.0, 2.0]
    );
}

#[test]
fn explicit_series_groups_volumes_with_different_author_metadata() {
    let temp = TempDir::new();
    let root_path = temp.0.join("Library");
    let folder = root_path.join("Romans/Chair de poule");
    fs::create_dir_all(&folder).unwrap();
    write_epub_series_author(
        &folder.join("Premier.epub"),
        "La maison",
        "Chair de poule",
        "1",
        "R. L. Stine",
    );
    write_epub_series_author(
        &folder.join("Second.epub"),
        "Le masque",
        "Chair de poule",
        "2",
        "Robert Stine",
    );
    let config = AppConfig {
        library_roots: vec![root(root_path)],
        vivlio_path: None,
        suwayomi_url: None,
        suwayomi_downloads: None,
        epub_optim: Default::default(),
    };

    let catalog = build(&config, None);

    assert_eq!(catalog.items.len(), 1);
    assert_eq!(catalog.items[0].copies.len(), 2);
}

#[test]
fn groups_mixed_comic_and_pdf_volumes_together() {
    let temp = TempDir::new();
    let root_path = temp.0.join("Library");
    let series = root_path.join("Mangas/Detective Conan");
    fs::create_dir_all(&series).unwrap();
    fs::write(series.join("Detective Conan - T005.cbz"), b"comic").unwrap();
    fs::write(series.join("Detective Conan - T006.pdf"), b"pdf volume").unwrap();
    let config = AppConfig {
        library_roots: vec![root(root_path)],
        vivlio_path: None,
        suwayomi_url: None,
        suwayomi_downloads: None,
        epub_optim: Default::default(),
    };

    let catalog = build(&config, None);

    assert_eq!(catalog.items.len(), 1);
    assert_eq!(catalog.items[0].copies.len(), 2);
    assert_eq!(catalog.items[0].content_kind, "manga");
}

#[test]
fn catalog_generates_an_opaque_cover_url_for_unicode_paths() {
    let temp = TempDir::new();
    let root_path = temp.0.join("Library");
    let folder = root_path.join("été");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("Book.epub"), b"not an epub").unwrap();
    let config = AppConfig {
        library_roots: vec![root(root_path.clone())],
        vivlio_path: None,
        suwayomi_url: None,
        suwayomi_downloads: None,
        epub_optim: Default::default(),
    };

    let catalog = build(&config, None);
    let url = catalog.items[0].cover_url.as_deref().unwrap();

    assert!(url.contains("source_id=source-"));
    assert!(url.contains("path=%C3%A9t%C3%A9%2FBook.epub"));
    assert!(!url.contains(&root_path.to_string_lossy().to_string()));
}
