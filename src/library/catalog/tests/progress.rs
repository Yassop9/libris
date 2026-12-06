use super::*;
use crate::library::fingerprint::{quick_hash, same_content};
#[test]

fn copies_vivlio_progress_to_identical_local_copy() {
    use crate::device::progress::ProgressState;

    let temp = TempDir::new();
    let local = temp.0.join("Mac");
    let vivlio = temp.0.join("Vivlio");
    fs::create_dir_all(&local).unwrap();
    fs::create_dir_all(vivlio.join("Livres/Book.sdr")).unwrap();
    fs::create_dir_all(vivlio.join("applications/koreader")).unwrap();
    fs::write(local.join("Book.epub"), b"same exact book").unwrap();
    fs::write(vivlio.join("Livres/Book.epub"), b"same exact book").unwrap();
    fs::write(
        vivlio.join("applications/koreader/settings.reader.lua"),
        "return { [\"document_metadata_folder\"] = \"doc\" }",
    )
    .unwrap();
    fs::write(
        vivlio.join("Livres/Book.sdr/metadata.epub.lua"),
        "    [\"percent_finished\"] = 0.5,\n    [\"summary\"] = {\n        [\"status\"] = \"abandoned\",\n        [\"modified\"] = \"2024-06-05\",\n    },\n",
    )
    .unwrap();
    let config = AppConfig {
        library_roots: vec![LibraryRoot {
            id: "local".into(),
            name: "Mac".into(),
            path: local,
            kind: RootKind::Local,
        }],
        vivlio_path: Some(vivlio.clone()),
        suwayomi_url: None,
        suwayomi_downloads: None,
        epub_optim: Default::default(),
    };

    let catalog = build(&config, Some(&vivlio));

    let item = &catalog.items[0];
    assert_eq!(item.copies.len(), 2);
    assert_eq!(
        item.progress.as_ref().unwrap().state,
        ProgressState::Reading
    );
    assert_eq!(item.progress.as_ref().unwrap().percent, Some(0.5));
    assert!(item
        .copies
        .iter()
        .all(|copy| copy.progress.as_ref().unwrap().percent == Some(0.5)));
}

#[test]
fn quick_hash_collision_does_not_merge_different_files() {
    let temp = TempDir::new();
    let left_root = temp.0.join("left");
    let right_root = temp.0.join("right");
    fs::create_dir_all(&left_root).unwrap();
    fs::create_dir_all(&right_root).unwrap();
    let left = left_root.join("Book.epub");
    let right = right_root.join("Book.epub");
    let mut left_bytes = vec![b'a'; 768 * 1024];
    let mut right_bytes = left_bytes.clone();
    left_bytes[300 * 1024] = b'b';
    right_bytes[300 * 1024] = b'c';
    fs::write(&left, left_bytes).unwrap();
    fs::write(&right, right_bytes).unwrap();

    assert_eq!(quick_hash(&left).unwrap(), quick_hash(&right).unwrap());
    assert!(!same_content(&left, &right).unwrap());

    let config = AppConfig {
        library_roots: vec![root(left_root), root(right_root)],
        vivlio_path: None,
        suwayomi_url: None,
        suwayomi_downloads: None,
        epub_optim: Default::default(),
    };
    let catalog = build(&config, None);

    assert_eq!(catalog.items.len(), 1);
    assert_eq!(catalog.items[0].copies.len(), 2);
    assert_ne!(
        catalog.items[0].copies[0].content_id,
        catalog.items[0].copies[1].content_id
    );
    assert!(catalog.items[0].conflict);
}

#[test]
fn reports_unavailable_roots() {
    let temp = TempDir::new();
    let missing = root(temp.0.join("missing"));
    let config = AppConfig {
        library_roots: vec![missing],
        vivlio_path: None,
        suwayomi_url: None,
        suwayomi_downloads: None,
        epub_optim: Default::default(),
    };

    let catalog = build(&config, None);
    let value = serde_json::to_value(catalog).unwrap();

    assert_eq!(value["sources"][0]["available"], false);
    assert_eq!(value["sources"][0]["issue_count"], 1);
}

#[test]
fn series_progress_ignores_volumes_without_known_state() {
    use crate::device::progress::{ProgressState, ReadingProgress};
    use crate::library::catalog::progress::aggregate_progress;
    use crate::library::catalog::{BookCopy, SourceKind};

    let copy = |id: &str, progress: Option<ReadingProgress>| BookCopy {
        source_id: "source".into(),
        source_name: "Source".into(),
        source_kind: SourceKind::Vivlio,
        relative_path: PathBuf::from(format!("{id}.epub")),
        size_bytes: 1,
        modified_unix: 1,
        content_id: id.into(),
        volume_number: None,
        progress,
        isbn: None,
        original_content_id: None,
    };
    let state = |state, percent, last| ReadingProgress {
        state,
        percent,
        last_read_unix: last,
        partial_md5: None,
    };
    let copies = [
        copy(
            "t1",
            Some(state(ProgressState::Finished, Some(1.0), Some(10))),
        ),
        copy(
            "t2",
            Some(state(ProgressState::Reading, Some(0.5), Some(20))),
        ),
        copy("t3", Some(state(ProgressState::Unread, Some(0.0), None))),
        copy("local-only", None),
        copy("hash-mode", Some(state(ProgressState::Unknown, None, None))),
    ];

    let progress = aggregate_progress(&copies).unwrap();
    assert_eq!(progress.state, ProgressState::Reading);
    assert_eq!(progress.percent, Some(0.5));
    assert_eq!(progress.last_read_unix, Some(20));

    let unknown = aggregate_progress(&copies[3..]).unwrap();
    assert_eq!(unknown.state, ProgressState::Unknown);
}
