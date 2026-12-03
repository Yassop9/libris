use super::*;
use std::fs;
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("libris-transfer-{}-{n}", std::process::id()));
        fs::create_dir_all(dir.join("dev")).unwrap();
        fs::create_dir_all(dir.join("mac")).unwrap();
        Tmp(dir)
    }
    fn dev(&self) -> PathBuf {
        self.0.join("dev")
    }
    fn mac(&self, name: &str, data: &str) -> PathBuf {
        let p = self.0.join("mac").join(name);
        fs::write(&p, data).unwrap();
        p
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn manga(source: PathBuf) -> TransferItem {
    TransferItem {
        source,
        kind: ItemKind::Manga,
        series: Some("One: Piece?".into()),
        title: "Tome 7".into(),
        volume: Some("7".into()),
    }
}

fn send_one(t: &Tmp, item: &TransferItem, policy: ConflictPolicy) -> FileReport {
    send(&t.dev(), std::slice::from_ref(item), policy)
        .files
        .remove(0)
}

const REL: &str = "Livres/Mangas/One Piece/One Piece - T007.cbz";

#[test]
fn copies_and_verifies() {
    let t = Tmp::new();
    let r = send_one(&t, &manga(t.mac("a.cbz", "hello")), ConflictPolicy::Ignore);
    assert_eq!(r.status, FileStatus::Copied);
    assert_eq!(r.destination.as_deref(), Some(REL));
    assert_eq!(fs::read_to_string(t.dev().join(REL)).unwrap(), "hello");
    assert!(!t.dev().join(format!("{REL}.part")).exists());
}

#[test]
fn identical_file_is_skipped() {
    let t = Tmp::new();
    let item = manga(t.mac("a.cbz", "hello"));
    send_one(&t, &item, ConflictPolicy::KeepBoth);
    for policy in [
        ConflictPolicy::Ignore,
        ConflictPolicy::KeepBoth,
        ConflictPolicy::Replace,
    ] {
        assert_eq!(
            send_one(&t, &item, policy).status,
            FileStatus::AlreadyPresent
        );
    }
    assert!(!t
        .dev()
        .join("Livres/Mangas/One Piece/One Piece - T007 (2).cbz")
        .exists());
}

#[test]
fn ignore_and_keep_both_on_conflict() {
    let t = Tmp::new();
    send_one(&t, &manga(t.mac("a.cbz", "old")), ConflictPolicy::Ignore);
    let newer = manga(t.mac("b.cbz", "new"));
    assert_eq!(
        send_one(&t, &newer, ConflictPolicy::Ignore).status,
        FileStatus::Skipped
    );
    let r = send_one(&t, &newer, ConflictPolicy::KeepBoth);
    assert_eq!(
        r.destination.as_deref(),
        Some("Livres/Mangas/One Piece/One Piece - T007 (2).cbz")
    );
    assert_eq!(fs::read_to_string(t.dev().join(REL)).unwrap(), "old");
    // Re-sending is recognised as already present, not (3).
    assert_eq!(
        send_one(&t, &newer, ConflictPolicy::KeepBoth).status,
        FileStatus::AlreadyPresent
    );
}

#[test]
fn replace_sets_old_file_aside() {
    let t = Tmp::new();
    send_one(&t, &manga(t.mac("a.cbz", "old")), ConflictPolicy::Ignore);
    let r = send_one(&t, &manga(t.mac("b.cbz", "new")), ConflictPolicy::Replace);
    assert_eq!(r.status, FileStatus::Copied);
    assert_eq!(fs::read_to_string(t.dev().join(REL)).unwrap(), "new");
    let aside = t.dev().join("Libris/mis-de-cote");
    let stamp_dir = fs::read_dir(&aside)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(fs::read_to_string(stamp_dir.join(REL)).unwrap(), "old");
}

#[test]
fn insufficient_space_refuses_batch() {
    let t = Tmp::new();
    let item = manga(t.mac("a.cbz", "hello"));
    let error = check_fits(&[item], 2).unwrap_err();
    assert!(error.contains("Espace insuffisant"));
    assert!(!t.dev().join("Livres").exists());
}

#[test]
fn missing_source_fails_without_leftovers() {
    let t = Tmp::new();
    let r = send_one(
        &t,
        &manga(t.0.join("mac/absent.cbz")),
        ConflictPolicy::Ignore,
    );
    assert_eq!(r.status, FileStatus::Failed);
    assert!(!t.dev().join("Livres").exists());
}

#[test]
fn novel_and_other_layout() {
    let t = Tmp::new();
    let novel = TransferItem {
        source: t.mac("n.EPUB", "x"),
        kind: ItemKind::Novel,
        series: Some("Re:Zero".into()),
        title: "Re Zero".into(),
        volume: Some("3.50".into()),
    };
    assert_eq!(
        naming::dest_relative(&novel),
        PathBuf::from("Livres/Romans/Re Zero/Re Zero - T003.5.epub")
    );
    let other = TransferItem {
        kind: ItemKind::Other,
        series: None,
        volume: None,
        title: "Guide. ".into(),
        ..novel
    };
    assert_eq!(
        naming::dest_relative(&other),
        PathBuf::from("Livres/Guide.epub")
    );
}

#[test]
fn remove_deletes_only_with_identical_copy() {
    let t = Tmp::new();
    let src = t.mac("a.cbz", "hello");
    send_one(&t, &manga(src.clone()), ConflictPolicy::Ignore);
    let same_size_other = t.mac("fake.cbz", "HELLO");
    // Same size but different content: must not delete.
    let out = remove(&t.dev(), REL, &[same_size_other], true).unwrap();
    assert!(matches!(out, RemoveOutcome::SetAside { .. }));
    assert!(!t.dev().join(REL).exists());
    assert_eq!(
        fs::read_dir(t.dev().join("Libris/mis-de-cote"))
            .unwrap()
            .count(),
        1
    );

    send_one(&t, &manga(src.clone()), ConflictPolicy::Ignore);
    assert_eq!(
        remove(&t.dev(), REL, &[src], true).unwrap(),
        RemoveOutcome::Deleted
    );
    assert!(!t.dev().join(REL).exists());
}

#[test]
fn remove_refuses_escaping_paths() {
    let t = Tmp::new();
    let outside = t.mac("secret.txt", "s");
    for rel in [
        "../mac/secret.txt",
        "/etc/hosts",
        "Livres/../../mac/secret.txt",
        "",
    ] {
        assert!(
            remove(&t.dev(), rel, std::slice::from_ref(&outside), true).is_err(),
            "{rel}"
        );
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(t.0.join("mac"), t.dev().join("lien")).unwrap();
        assert!(remove(
            &t.dev(),
            "lien/secret.txt",
            std::slice::from_ref(&outside),
            true
        )
        .is_err());
    }
    assert!(outside.exists());
}

#[test]
fn sanitize_fat32() {
    assert_eq!(
        naming::sanitize("a\\b/c:d*e?f\"g<h>i|j. "),
        "a b c d e f g h i j"
    );
    assert_eq!(naming::sanitize("..."), "Sans titre");
}

#[test]
fn timestamp_shape() {
    let s = fsops::timestamp();
    assert_eq!(s.len(), 15);
    assert_eq!(&s[8..9], "-");
}

#[test]
fn removal_without_a_mac_copy_needs_confirmation_and_keeps_the_progress() {
    let t = Tmp::new();
    send_one(&t, &manga(t.mac("a.cbz", "hello")), ConflictPolicy::Ignore);
    let sdr = t.dev().join("Livres/Mangas/One Piece/One Piece - T007.sdr");
    fs::create_dir_all(&sdr).unwrap();
    fs::write(sdr.join("metadata.cbz.lua"), "x").unwrap();
    assert_eq!(
        remove(&t.dev(), REL, &[], false).unwrap(),
        RemoveOutcome::NeedsConfirmation
    );
    assert!(t.dev().join(REL).is_file(), "refusé : rien n'a bougé");
    assert!(matches!(
        remove(&t.dev(), REL, &[], true).unwrap(),
        RemoveOutcome::SetAside { .. }
    ));
    assert!(
        sdr.join("metadata.cbz.lua").is_file(),
        "la progression n'est jamais touchée"
    );
}
