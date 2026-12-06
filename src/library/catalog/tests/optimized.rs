use super::*;
use crate::device::transfer::{fsops, sent};
use crate::library::catalog::{build_in, SourceKind};
use crate::library::overrides::Overrides;

#[test]
fn an_optimised_copy_on_the_reader_joins_its_mac_original() {
    let temp = TempDir::new();
    let (mac, device, data) = (
        temp.0.join("livre"),
        temp.0.join("Vivlio"),
        temp.0.join("data"),
    );
    fs::create_dir_all(mac.join("Livres/Romans/Nelle Lamarr")).unwrap();
    fs::create_dir_all(device.join("Livres/Romans")).unwrap();
    fs::create_dir_all(&data).unwrap();
    write_epub(
        &mac.join("Livres/Romans/Nelle Lamarr/Invitée.epub"),
        "Une invitée",
    );
    // The optimised copy: other bytes, other folder.
    let on_reader = device.join("Livres/Romans/Invitée.epub");
    write_epub(&on_reader, "Une invitée ");
    let config = AppConfig {
        library_roots: vec![root(mac)],
        vivlio_path: None,
        suwayomi_url: None,
        suwayomi_downloads: None,
        epub_optim: Default::default(),
    };
    let overrides = Overrides::default();

    let apart = build_in(&config, Some(&device), &overrides, Some(&data));
    assert_eq!(apart.items.len(), 2, "unrelated until the send is recorded");
    let original = apart
        .items
        .iter()
        .flat_map(|i| &i.copies)
        .find(|c| c.source_kind != SourceKind::Vivlio)
        .unwrap()
        .content_id
        .clone();

    sent::remember(
        &data,
        "Livres/Romans/Invitée.epub",
        &original,
        fsops::sha256(&on_reader).unwrap(),
    );
    let linked = build_in(&config, Some(&device), &overrides, Some(&data));
    assert_eq!(linked.items.len(), 1);
    let item = &linked.items[0];
    assert_eq!(item.copies.len(), 2);
    assert!(
        !item.conflict,
        "an optimised copy is not a conflicting file"
    );
    let reader = item
        .copies
        .iter()
        .find(|c| c.source_kind == SourceKind::Vivlio)
        .unwrap();
    assert_eq!(reader.same_content(), original);
    assert_ne!(reader.content_id, original, "its own content id is kept");

    // Edited on the reader before it was ever checked: no longer the same book.
    let data2 = temp.0.join("data2");
    fs::create_dir_all(&data2).unwrap();
    sent::remember(
        &data2,
        "Livres/Romans/Invitée.epub",
        &original,
        "autre".into(),
    );
    assert_eq!(
        build_in(&config, Some(&device), &overrides, Some(&data2))
            .items
            .len(),
        2
    );
}
