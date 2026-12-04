use super::*;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("libris-suwa-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_cbz(path: &Path, comic_info: Option<&str>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
    let opts = zip::write::SimpleFileOptions::default();
    zip.start_file("001.jpg", opts).unwrap();
    zip.write_all(b"page").unwrap();
    if let Some(xml) = comic_info {
        zip.start_file("ComicInfo.xml", opts).unwrap();
        zip.write_all(xml.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

/// downloads/mangas/Src/Kingdom/Chapter 12.cbz
fn downloads_with_cbz(root: &Path) -> PathBuf {
    let dl = root.join("dl");
    write_cbz(&dl.join("mangas/Src/Kingdom/Chapter 12.cbz"), None);
    dl
}

#[test]
fn copies_cbz_verified_and_keeps_source() {
    let root = temp("copy");
    let (dl, lib) = (downloads_with_cbz(&root), root.join("lib"));
    let report = import_chapters(&dl, &lib, &["Src/Kingdom/Chapter 12.cbz".into()]);
    let e = &report.entries[0];
    assert_eq!(e.status, ImportStatus::Imported, "{}", e.message);
    assert_eq!(
        e.dest.as_deref(),
        Some(lib.join("Kingdom/Kingdom - Chapitre 012.cbz").as_path())
    );
    assert!(dl.join("mangas/Src/Kingdom/Chapter 12.cbz").exists());
    assert!(!lib.join("Kingdom/Kingdom - Chapitre 012.cbz.part").exists());
    assert_eq!(
        fs::read(e.dest.as_ref().unwrap()).unwrap(),
        fs::read(dl.join("mangas/Src/Kingdom/Chapter 12.cbz")).unwrap()
    );
}

#[test]
fn identical_file_is_skipped_and_different_one_gets_suffix() {
    let root = temp("conflict");
    let (dl, lib) = (downloads_with_cbz(&root), root.join("lib"));
    let sel = ["Src/Kingdom/Chapter 12.cbz".to_string()];
    import_chapters(&dl, &lib, &sel);
    assert_eq!(
        import_chapters(&dl, &lib, &sel).entries[0].status,
        ImportStatus::Skipped
    );

    let existing = lib.join("Kingdom/Kingdom - Chapitre 012.cbz");
    fs::write(&existing, b"someone else's file").unwrap();
    let e = &import_chapters(&dl, &lib, &sel).entries[0];
    assert_eq!(e.status, ImportStatus::Renamed);
    assert_eq!(
        e.dest.as_deref(),
        Some(lib.join("Kingdom/Kingdom - Chapitre 012 (2).cbz").as_path())
    );
    assert_eq!(fs::read(&existing).unwrap(), b"someone else's file");
    // third run: the (2) copy is identical, nothing new
    assert_eq!(
        import_chapters(&dl, &lib, &sel).entries[0].status,
        ImportStatus::Skipped
    );
}

#[test]
#[cfg_attr(windows, ignore = "« : » est interdit dans un nom de dossier Windows")]
fn folder_of_images_becomes_stored_cbz_in_natural_order() {
    let root = temp("folder");
    let chap = root.join("dl/mangas/Src/Some: Series/Chapter 7.5");
    fs::create_dir_all(&chap).unwrap();
    for n in ["10.jpg", "2.jpg", "1.png", "notes.txt", "._1.png"] {
        fs::write(chap.join(n), n.as_bytes()).unwrap();
    }
    let lib = root.join("lib");
    let e = &import_chapters(
        &root.join("dl"),
        &lib,
        &["Src/Some: Series/Chapter 7.5".into()],
    )
    .entries[0];
    assert_eq!(e.status, ImportStatus::Imported, "{}", e.message);
    let dest = e.dest.clone().unwrap();
    assert_eq!(
        dest,
        lib.join("Some Series/Some Series - Chapitre 007.5.cbz")
    );
    let mut zip = zip::ZipArchive::new(fs::File::open(&dest).unwrap()).unwrap();
    let names: Vec<_> = zip.file_names().map(String::from).collect();
    assert_eq!(names, ["1.png", "2.jpg", "10.jpg"]);
    assert_eq!(
        zip.by_index(0).unwrap().compression(),
        zip::CompressionMethod::Stored
    );
    // rebuilding is deterministic, so a second import is a skip
    assert_eq!(
        import_chapters(
            &root.join("dl"),
            &lib,
            &["Src/Some: Series/Chapter 7.5".into()]
        )
        .entries[0]
            .status,
        ImportStatus::Skipped
    );
}

#[test]
fn comic_info_overrides_series_and_number_and_bad_ids_fail() {
    let root = temp("info");
    let dl = root.join("dl");
    write_cbz(
        &dl.join("mangas/Src/dir-name/weird.cbz"),
        Some("<ComicInfo><Series>Real Name</Series><Number>3</Number></ComicInfo>"),
    );
    let found = scan_downloads(&dl).unwrap();
    assert_eq!(
        (found[0].series.as_str(), found[0].number.as_deref()),
        ("Real Name", Some("003"))
    );

    let report = import_chapters(&dl, &root.join("lib"), &["../../etc/passwd".into()]);
    assert_eq!(report.entries[0].status, ImportStatus::Failed);
    assert!(!root.join("lib").exists());
}

#[test]
fn new_chapters_filters_by_series_and_number() {
    let k = |s, n| ChapterKey::new(s, n).unwrap();
    let device = [
        ChapterKey::from_file_name("kingdom - Chapitre 012 (2).cbz").unwrap(),
        k("Kingdom", "11"),
    ];
    let imported = [
        k("Kingdom", "11"),
        k("Kingdom", "12"),
        k("Kingdom", "12.5"),
        k("Kingdom", "12.5"),
        k("Other", "12"),
    ];
    let new = new_chapters(&imported, &device);
    let names: Vec<_> = new
        .iter()
        .map(|c| format!("{} {}", c.series, c.number))
        .collect();
    assert_eq!(names, ["Kingdom 012.5", "Other 012"]);
}

#[test]
fn any_other_folder_is_refused_and_a_failed_import_leaves_no_folder() {
    let root = temp("guard");
    // A Downloads folder: installers, videos… never read as mangas.
    fs::create_dir_all(root.join("Downloads/Jeux/Un jeu/Patches")).unwrap();
    assert!(scan_downloads(&root.join("Downloads"))
        .unwrap_err()
        .contains("mangas"));
    // Picking the `mangas` folder itself still works.
    write_cbz(&root.join("dl/mangas/Src/Kingdom/Chapter 12.cbz"), None);
    assert_eq!(scan_downloads(&root.join("dl/mangas")).unwrap().len(), 1);
    // A chapter folder without images fails without creating the series folder.
    fs::create_dir_all(root.join("dl/mangas/Src/Vide/Chapitre 1")).unwrap();
    let lib = root.join("lib");
    fs::create_dir_all(&lib).unwrap();
    let report = import_chapters(&root.join("dl"), &lib, &["Src/Vide/Chapitre 1".into()]);
    assert_eq!(report.entries[0].status, ImportStatus::Failed);
    assert!(!lib.join("Vide").exists());
    let _ = fs::remove_dir_all(root);
}
