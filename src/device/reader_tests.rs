//! Simulated Vivlio in a temp folder: tree, `settings.reader.lua`, `.sdr` sidecars in the three
//! KOReader modes. Nothing here touches a real reader.
use super::aside;
use super::sidecar::{self, Mode};
use super::tidy::{self, Action, Issue, Op};
use super::transfer::{
    fsops, replace, ConflictPolicy, FileStatus, ItemKind, Observer, Silent, TransferItem,
};
use std::fs;
use std::path::{Path, PathBuf};

struct Reader(PathBuf);

impl Reader {
    fn new(mode: &str) -> Reader {
        let root = crate::store::test_dir("reader");
        let ko = root.join("applications/koreader");
        fs::create_dir_all(ko.join("settings")).unwrap();
        fs::create_dir_all(root.join("Livres/Romans/Saga")).unwrap();
        fs::write(
            ko.join("settings.reader.lua"),
            format!("-- settings\nreturn {{\n    [\"document_metadata_folder\"] = \"{mode}\",\n    [\"other\"] = true,\n}}\n"),
        )
        .unwrap();
        Reader(root)
    }
    fn book(&self, rel: &str, content: &str) -> PathBuf {
        let p = self.0.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, content).unwrap();
        p
    }
    /// A sidecar for `rel` in `mode`, holding `percent` and the fingerprint of the current file.
    fn progress(&self, mode: Mode, rel: &str, percent: f64) -> PathBuf {
        let md5 = sidecar::md5_of(&self.0, Path::new(rel)).unwrap_or_else(|| "0".repeat(32));
        let dir = sidecar::sdr_path(&self.0, mode, Path::new(rel), Some(&md5)).unwrap();
        fs::create_dir_all(&dir).unwrap();
        let ext = Path::new(rel)
            .extension()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        // A reading position only exists for a real EPUB.
        let real_epub = fs::read(self.0.join(rel)).is_ok_and(|b| b.starts_with(b"PK"));
        let position = if real_epub {
            "    [\"last_xpointer\"] = \"/body/DocFragment[1]/body/p[3]/text().2\",\n"
        } else {
            ""
        };
        fs::write(
            dir.join(format!("metadata.{ext}.lua")),
            format!("    [\"partial_md5_checksum\"] = \"{md5}\",\n    [\"percent_finished\"] = {percent},\n{position}"),
        )
        .unwrap();
        dir
    }
    fn stats(&self, md5: &str) -> PathBuf {
        let db = self
            .0
            .join("applications/koreader/settings/statistics.sqlite3");
        let c = rusqlite::Connection::open(&db).unwrap();
        c.execute("CREATE TABLE book (id INTEGER PRIMARY KEY, md5 TEXT)", [])
            .unwrap();
        c.execute("INSERT INTO book (md5) VALUES (?1)", [md5])
            .unwrap();
        db
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const BOOK: &str = "Livres/Romans/Saga/Saga - T001.epub";

fn text(p: &Path) -> String {
    fs::read_to_string(p).unwrap()
}

fn new_file(r: &Reader, content: &str) -> PathBuf {
    let p = r.0.join("new.epub");
    fs::write(&p, content).unwrap();
    p
}

fn do_replace(
    r: &Reader,
    new: &Path,
    new_rel: Option<&str>,
) -> Result<replace::ReplaceReport, String> {
    replace::replace_book(&r.0, BOOK, new, new_rel, "20260101-000000", &Silent)
}

#[test]
fn replacement_keeps_progress_next_to_the_book() {
    let r = Reader::new("doc");
    r.book(BOOK, "old book content");
    let sdr = r.progress(Mode::Doc, BOOK, 0.4);
    let old_md5 = sidecar::md5_of(&r.0, Path::new(BOOK)).unwrap();
    let report = do_replace(&r, &new_file(&r, "NEW book content"), None).unwrap();
    assert!(report.verified, "{:?}", report.notes);
    assert_eq!(text(&r.0.join(BOOK)), "NEW book content");
    assert!(!fsops::part_path(&r.0.join(BOOK)).exists());
    // The old file is kept (restorable) and the progress is still there, with the new fingerprint.
    assert_eq!(
        text(&r.0.join("Libris/mis-de-cote/20260101-000000").join(BOOK)),
        "old book content"
    );
    let meta = text(&sdr.join("metadata.epub.lua"));
    let new_md5 = sidecar::md5_of(&r.0, Path::new(BOOK)).unwrap();
    assert!(meta.contains(&new_md5) && !meta.contains(&old_md5) && meta.contains("0.4"));
    // A safety copy of the progress was made before the change.
    let saved = r.0.join(
        "Libris/mis-de-cote/20260101-000000/Livres/Romans/Saga/Saga - T001.sdr/metadata.epub.lua",
    );
    assert!(text(&saved).contains(&old_md5));
}

#[test]
fn replacement_follows_central_docsettings() {
    let r = Reader::new("dir");
    r.book(BOOK, "old book content");
    let sdr = r.progress(Mode::Dir, BOOK, 0.7);
    assert!(sdr.starts_with(r.0.join("applications/koreader/docsettings/mnt/ext1")));
    // New name: the central sidecar is renamed with the book.
    let new_rel = "Livres/Romans/Saga/Saga - T001 (optimisé).epub";
    let report = do_replace(&r, &new_file(&r, "NEW book content"), Some(new_rel)).unwrap();
    assert!(report.verified, "{:?}", report.notes);
    assert!(!sdr.exists(), "l'ancienne progression a suivi le livre");
    let moved = r.0.join(
        "applications/koreader/docsettings/mnt/ext1/Livres/Romans/Saga/Saga - T001 (optimisé).sdr",
    );
    assert!(text(&moved.join("metadata.epub.lua")).contains("0.7"));
    assert!(r.0.join(new_rel).is_file());
    assert!(
        !r.0.join(BOOK).exists()
            && r.0
                .join("Libris/mis-de-cote/20260101-000000")
                .join(BOOK)
                .is_file()
    );
}

#[test]
fn replacement_renames_hash_sidecar_to_the_new_fingerprint() {
    let r = Reader::new("hash");
    r.book(BOOK, "old book content");
    let sdr = r.progress(Mode::Hash, BOOK, 0.55);
    let old_md5 = sdr
        .file_name()
        .unwrap()
        .to_string_lossy()
        .trim_end_matches(".sdr")
        .to_string();
    let db = r.stats(&old_md5);
    let report = do_replace(&r, &new_file(&r, "NEW book content"), None).unwrap();
    assert!(
        report.verified && report.statistics_updated,
        "{:?}",
        report.notes
    );
    let new_md5 = sidecar::md5_of(&r.0, Path::new(BOOK)).unwrap();
    assert_ne!(old_md5, new_md5);
    assert!(!sdr.exists());
    let moved = sidecar::sdr_path(&r.0, Mode::Hash, Path::new(BOOK), Some(&new_md5)).unwrap();
    assert!(text(&moved.join("metadata.epub.lua")).contains("0.55"));
    let c = rusqlite::Connection::open(&db).unwrap();
    let n: i64 = c
        .query_row(
            "SELECT COUNT(*) FROM book WHERE md5 = ?1",
            [&new_md5],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(n, 1, "les statistiques restent rattachées au livre");
    // Statistics were saved first.
    assert!(r
        .0
        .join("Libris/mis-de-cote/20260101-000000/_statistiques/statistics.sqlite3")
        .is_file());
}

#[test]
fn replacement_refuses_what_could_lose_data() {
    let r = Reader::new("doc");
    r.book(BOOK, "old book content");
    let sdr = r.progress(Mode::Doc, BOOK, 0.4);
    let new = new_file(&r, "NEW");
    assert!(do_replace(&r, &new, Some("../x.epub")).is_err());
    assert!(replace::replace_book(&r.0, "../x.epub", &new, None, "s", &Silent).is_err());
    fs::write(r.0.join("new.cbz"), "NEW").unwrap();
    assert!(
        do_replace(&r, &r.0.join("new.cbz"), None).is_err(),
        "autre format"
    );
    r.book("Livres/Romans/Saga/occupe.epub", "other");
    assert!(do_replace(&r, &new, Some("Livres/Romans/Saga/occupe.epub")).is_err());
    assert!(do_replace(&r, &r.0.join("absent.epub"), None).is_err());
    assert_eq!(text(&r.0.join(BOOK)), "old book content");
    assert!(sdr.is_dir() && !r.0.join("Libris").exists());
    // Identical content: nothing to do.
    assert!(do_replace(&r, &r.book("same.epub", "old book content"), None).is_err());
}

struct StopAfterFirstChunk;
impl Observer for StopAfterFirstChunk {
    fn cancelled(&self) -> bool {
        true
    }
}

#[test]
fn cancelled_replacement_changes_nothing() {
    let r = Reader::new("doc");
    r.book(BOOK, "old book content");
    let sdr = r.progress(Mode::Doc, BOOK, 0.4);
    let before = text(&sdr.join("metadata.epub.lua"));
    let e = replace::replace_book(
        &r.0,
        BOOK,
        &new_file(&r, "NEW"),
        None,
        "s",
        &StopAfterFirstChunk,
    )
    .unwrap_err();
    assert_eq!(e, fsops::CANCELLED);
    assert_eq!(text(&r.0.join(BOOK)), "old book content");
    assert_eq!(text(&sdr.join("metadata.epub.lua")), before);
    assert!(!fsops::part_path(&r.0.join(BOOK)).exists() && !r.0.join("Libris").exists());
}

#[test]
fn replacement_with_an_optimised_epub_moves_reading_positions() {
    use crate::epub::tests::{sample, tmp};
    let r = Reader::new("doc");
    let dir = tmp();
    let original = sample(&dir);
    let optimized = dir.join("opt.epub");
    crate::epub::normalize_with(&original, &optimized, &crate::epub::Options::default()).unwrap();
    fs::copy(&original, r.book(BOOK, "x")).unwrap();
    let sdr = r.progress(Mode::Doc, BOOK, 0.4);
    let report = replace::replace_book(&r.0, BOOK, &optimized, None, "s", &Silent).unwrap();
    assert!(report.verified, "{:?}", report.notes);
    assert_eq!(report.positions_moved, 1);
    let meta = text(&sdr.join("metadata.epub.lua"));
    assert!(
        meta.contains("/body/DocFragment[1]/body/p[1]/text().2"),
        "{meta}"
    );
    assert!(!meta.contains("p[3]"));
    // And everything can be put back from the aside folder.
    let groups = aside::list(&r.0);
    assert_eq!(groups.len(), 1);
    let restored = aside::restore(&r.0, &groups[0].id).unwrap();
    assert!(restored.iter().any(|p| p == BOOK));
    assert_eq!(
        fs::read(r.0.join(BOOK)).unwrap(),
        fs::read(&original).unwrap()
    );
    assert!(
        text(&sdr.join("metadata.epub.lua")).contains("p[3]"),
        "progression d'origine restaurée"
    );
    // The version that was in place is itself kept, not destroyed.
    assert!(aside::list(&r.0)
        .iter()
        .any(|g| g.id.ends_with("-restauration")));
}

#[test]
fn a_position_that_cannot_be_found_blocks_the_replacement() {
    use crate::epub::tests::{sample, tmp};
    let r = Reader::new("doc");
    let dir = tmp();
    fs::copy(sample(&dir), r.book(BOOK, "x")).unwrap();
    let sdr = r.progress(Mode::Doc, BOOK, 0.4);
    let meta = sdr.join("metadata.epub.lua");
    fs::write(
        &meta,
        text(&meta).replace("p[3]/text().2", "p[99]/text().2"),
    )
    .unwrap();
    let optimized = dir.join("opt.epub");
    crate::epub::normalize_with(
        &dir.join("in.epub"),
        &optimized,
        &crate::epub::Options::default(),
    )
    .unwrap();
    let e = replace::replace_book(&r.0, BOOK, &optimized, None, "s", &Silent).unwrap_err();
    assert!(e.contains("position de lecture"), "{e}");
    assert!(sdr.is_dir() && !r.0.join("Libris").exists());
}

fn item(source: PathBuf) -> TransferItem {
    TransferItem {
        source,
        kind: ItemKind::Novel,
        series: Some("Saga".into()),
        title: "Saga".into(),
        volume: Some("1".into()),
    }
}

#[test]
fn cancelled_copy_leaves_no_partial_file() {
    let r = Reader::new("doc");
    let src = new_file(&r, "contenu à envoyer");
    let report = super::transfer::send_item(
        &r.0,
        &item(src),
        ConflictPolicy::Ignore,
        "s",
        &StopAfterFirstChunk,
    );
    assert_eq!(report.status, FileStatus::Cancelled);
    let dest = r.0.join(report.destination.unwrap());
    assert!(!dest.exists() && !fsops::part_path(&dest).exists());
}

#[test]
fn corrupted_copy_is_refused_and_leaves_nothing() {
    let r = Reader::new("doc");
    let src = new_file(&r, "contenu");
    let dest = r.0.join("Livres/x.epub");
    let e = fsops::copy_verified(&src, &dest, &"0".repeat(64)).unwrap_err();
    assert!(e.contains("empreinte"));
    assert!(!dest.exists() && !fsops::part_path(&dest).exists());
    // A leftover .part from an interrupted copy is overwritten, then removed by the next success.
    fs::write(fsops::part_path(&dest), "reste").unwrap();
    fsops::copy_verified(&src, &dest, &fsops::sha256(&src).unwrap()).unwrap();
    assert_eq!(text(&dest), "contenu");
    assert!(!fsops::part_path(&dest).exists());
}

#[test]
fn tidy_finds_misplaced_orphans_and_conflicts_without_deleting() {
    let r = Reader::new("doc");
    r.book("Livres/Romans/A.epub", "book a");
    r.book("Livres/Romans/B.epub", "book b");
    let a_adjacent = r.progress(Mode::Doc, "Livres/Romans/A.epub", 0.1);
    let b_adjacent = r.progress(Mode::Doc, "Livres/Romans/B.epub", 0.2);
    // B also has a sidecar at the central place: moving would overwrite it.
    r.progress(Mode::Dir, "Livres/Romans/B.epub", 0.9);
    // C's book is gone: its progress is orphaned.
    let c = r.progress(Mode::Doc, "Livres/Romans/C.epub", 0.5);
    // A leftover in the aside folder must never be taken for a live sidecar.
    fs::create_dir_all(r.0.join("Libris/mis-de-cote/s/Livres/Z.sdr")).unwrap();

    let plan = tidy::plan(&r.0, Mode::Dir);
    let by = |suffix: &str| {
        plan.entries
            .iter()
            .find(|e| e.path.ends_with(suffix))
            .unwrap()
    };
    assert_eq!(plan.current_mode, Mode::Doc);
    assert_eq!(by("Romans/A.sdr").issue, Issue::Misplaced);
    assert!(by("Romans/A.sdr")
        .target
        .as_deref()
        .unwrap()
        .contains("docsettings/mnt/ext1/Livres/Romans/A.sdr"));
    assert_eq!(by("Romans/B.sdr").issue, Issue::Conflict);
    assert_eq!(by("Romans/C.sdr").issue, Issue::Orphan);
    assert_eq!(
        plan.well_placed, 1,
        "le rangement central de B est déjà bon"
    );
    assert!(!plan.entries.iter().any(|e| e.path.contains("mis-de-cote")));
    assert_eq!(by("Romans/C.sdr").percent, Some(0.5));

    let ops = [
        Op {
            path: by("Romans/A.sdr").path.clone(),
            action: Action::Move,
        },
        Op {
            path: by("Romans/B.sdr").path.clone(),
            action: Action::Move,
        },
        Op {
            path: by("Romans/C.sdr").path.clone(),
            action: Action::Aside,
        },
        Op {
            path: "Livres/inconnu.sdr".into(),
            action: Action::Aside,
        },
    ];
    let res = tidy::apply(&r.0, Mode::Dir, &ops, "20260102-000000");
    assert_eq!(
        res.iter().map(|x| x.ok).collect::<Vec<_>>(),
        [true, false, true, false]
    );
    assert!(
        !a_adjacent.exists() && b_adjacent.is_dir(),
        "un conflit n'écrase rien"
    );
    assert!(text(
        &r.0.join(
            "applications/koreader/docsettings/mnt/ext1/Livres/Romans/A.sdr/metadata.epub.lua"
        )
    )
    .contains("0.1"));
    // Orphans are set aside, restorable: never deleted.
    assert!(!c.exists());
    assert!(r
        .0
        .join("Libris/mis-de-cote/20260102-000000/Livres/Romans/C.sdr/metadata.epub.lua")
        .is_file());
    aside::restore(&r.0, "20260102-000000").unwrap();
    assert!(c.join("metadata.epub.lua").is_file());
}

#[test]
fn tidy_to_hash_and_back_and_the_mode_setting() {
    let r = Reader::new("doc");
    r.book("Livres/A.epub", "book a");
    r.progress(Mode::Doc, "Livres/A.epub", 0.3);
    let plan = tidy::plan(&r.0, Mode::Hash);
    assert_eq!(plan.entries.len(), 1);
    let op = Op {
        path: plan.entries[0].path.clone(),
        action: Action::Move,
    };
    assert!(tidy::apply(&r.0, Mode::Hash, &[op], "s")[0].ok);
    let md5 = sidecar::md5_of(&r.0, Path::new("Livres/A.epub")).unwrap();
    assert!(r
        .0
        .join(format!(
            "applications/koreader/hashdocsettings/{}/{md5}.sdr",
            &md5[..2]
        ))
        .is_dir());
    assert!(!r.0.join("Livres/A.sdr").exists());
    sidecar::write_mode(&r.0, Mode::Hash, "m").unwrap();
    assert_eq!(sidecar::current_mode(&r.0), Mode::Hash);
    // The hash sidecar is recognised, so putting it next to the book again is a plain move.
    let back = tidy::plan(&r.0, Mode::Doc);
    assert_eq!(back.entries.len(), 1);
    assert_eq!(back.entries[0].issue, Issue::Misplaced);
    assert!(
        tidy::apply(
            &r.0,
            Mode::Doc,
            &[Op {
                path: back.entries[0].path.clone(),
                action: Action::Move
            }],
            "s"
        )[0]
        .ok
    );
    assert!(r.0.join("Livres/A.sdr/metadata.epub.lua").is_file());
    assert!(
        !r.0.join("applications/koreader/hashdocsettings")
            .join(&md5[..2])
            .exists(),
        "dossier vide nettoyé"
    );
    // The previous settings file was backed up, and the other settings survive.
    assert!(
        text(&r.0.join("Libris/mis-de-cote/m/applications/koreader/settings.reader.lua"))
            .contains("\"doc\"")
    );
    assert!(
        text(&r.0.join("applications/koreader/settings.reader.lua")).contains("[\"other\"] = true")
    );
}

#[test]
fn mode_setting_is_inserted_when_absent() {
    let r = Reader::new("doc");
    let file = r.0.join("applications/koreader/settings.reader.lua");
    fs::write(&file, "return {\n    [\"a\"] = 1,\n}\n").unwrap();
    assert_eq!(sidecar::current_mode(&r.0), Mode::Doc);
    sidecar::write_mode(&r.0, Mode::Dir, "m").unwrap();
    assert_eq!(sidecar::current_mode(&r.0), Mode::Dir);
    assert!(text(&file).contains("[\"a\"] = 1"));
}

#[test]
fn restoring_never_overwrites_without_keeping_the_current_file() {
    let r = Reader::new("doc");
    r.book("Livres/A.epub", "v1");
    fsops::set_aside(&r.0, &r.0.join("Livres/A.epub"), "g1").unwrap();
    r.book("Livres/A.epub", "v2 newer");
    aside::restore(&r.0, "g1").unwrap();
    assert_eq!(text(&r.0.join("Livres/A.epub")), "v1");
    let kept = aside::list(&r.0);
    assert_eq!(kept.len(), 1);
    assert!(kept[0].id.ends_with("-restauration") && kept[0].sample[0].ends_with("A.epub"));
    assert!(aside::restore(&r.0, "../x").is_err());
}
