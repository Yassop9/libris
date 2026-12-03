use super::*;
use std::fs;
use std::io::Write;
use zip::write::SimpleFileOptions;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("libris-tm-test-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// stats: (manga_id, day, seconds)
fn build_tmb(dir: &Path, name: &str, created: i64, stats: &[(i64, i64, i64)]) -> PathBuf {
    let db_path = dir.join(format!("{name}.db"));
    let db = Connection::open(&db_path).unwrap();
    db.execute_batch(
        "CREATE TABLE Source (id BIGINT, name TEXT, lang TEXT);
         CREATE TABLE Manga (id INTEGER PRIMARY KEY, url TEXT, title TEXT, source BIGINT);
         CREATE TABLE Stats (id INTEGER PRIMARY KEY, is_delete BOOLEAN DEFAULT 0, day INTEGER, manga_id INTEGER, read_duration INT);
         CREATE TABLE History (id INTEGER PRIMARY KEY, is_delete BOOLEAN DEFAULT 0, manga_id INTEGER, read_duration INT);
         CREATE TABLE Chapter (id INTEGER PRIMARY KEY, manga INT, read BOOLEAN);
         CREATE TABLE TrackRecord (id INTEGER PRIMARY KEY, manga_id INT, sync_id INT, remote_id INT, is_delete BOOLEAN DEFAULT 0);
         INSERT INTO Source VALUES (7, 'Src', 'fr');
         INSERT INTO Manga VALUES (1, '/a', 'Alpha Quest', 7), (2, '/b', 'Beta', 7);
         INSERT INTO History (manga_id, read_duration) VALUES (1, 900);
         INSERT INTO Chapter (manga, read) VALUES (1, 1), (1, 1), (1, 0);
         INSERT INTO TrackRecord (manga_id, sync_id, remote_id) VALUES (1, 2, 111), (1, 1, 222);",
    )
    .unwrap();
    for (manga, day, secs) in stats {
        db.execute(
            "INSERT INTO Stats (day, manga_id, read_duration) VALUES (?1, ?2, ?3)",
            [day, manga, secs],
        )
        .unwrap();
    }
    drop(db);
    let mut inner = zip::ZipWriter::new(File::create(dir.join("inner.zip")).unwrap());
    inner
        .start_file("tachimanga.db", SimpleFileOptions::default())
        .unwrap();
    inner.write_all(&fs::read(&db_path).unwrap()).unwrap();
    inner.finish().unwrap();
    let tmb = dir.join(format!("{name}.tmb"));
    let mut outer = zip::ZipWriter::new(File::create(&tmb).unwrap());
    outer
        .start_file("meta.json", SimpleFileOptions::default())
        .unwrap();
    outer
        .write_all(format!("{{\"createAt\":{created}}}").as_bytes())
        .unwrap();
    outer
        .start_file("contents.zip", SimpleFileOptions::default())
        .unwrap();
    outer
        .write_all(&fs::read(dir.join("inner.zip")).unwrap())
        .unwrap();
    outer.finish().unwrap();
    tmb
}

#[test]
fn parses_works_days_and_trackers() {
    let dir = scratch("parse");
    let tmb = build_tmb(
        &dir,
        "a",
        100,
        &[(1, 20260105, 60), (1, 20260105, 30), (2, 20260106, 10)],
    );
    let backup = read_backup(&tmb).unwrap();
    assert_eq!(backup.created_at, 100);
    let alpha = backup
        .works
        .iter()
        .find(|w| w.title == "Alpha Quest")
        .unwrap();
    assert_eq!(
        (alpha.id.as_str(), alpha.anilist_id, alpha.mal_id),
        ("7|/a", Some(111), Some(222))
    );
    assert_eq!(
        (
            alpha.chapters_read,
            alpha.total_seconds,
            alpha.source_name.as_str()
        ),
        (2, 900, "Src")
    );
    let days: Vec<_> = backup
        .days
        .iter()
        .map(|d| (d.work_id.as_str(), d.day.as_str(), d.seconds))
        .collect();
    assert_eq!(
        days,
        [("7|/a", "2026-01-05", 90), ("7|/b", "2026-01-06", 10)]
    );
}

#[test]
fn reimport_same_checksum_changes_nothing() {
    let dir = scratch("idem");
    let store = dir.join("store.json");
    let backup = read_backup(&build_tmb(&dir, "a", 100, &[(1, 20260105, 60)])).unwrap();
    assert_eq!(import(&store, &backup, "sum1").unwrap().changed_days, 1);
    let before = fs::read(&store).unwrap();
    let again = import(&store, &backup, "sum1").unwrap();
    assert!(again.already_imported);
    assert_eq!(fs::read(&store).unwrap(), before);
}

#[test]
fn successive_backups_merge_by_max() {
    let dir = scratch("merge");
    let store = dir.join("store.json");
    let first = build_tmb(&dir, "a", 100, &[(1, 20260105, 60), (1, 20260106, 50)]);
    let second = build_tmb(
        &dir,
        "b",
        200,
        &[(1, 20260105, 40), (1, 20260106, 80), (1, 20260107, 5)],
    );
    import(&store, &read_backup(&first).unwrap(), "s1").unwrap();
    let report = import(&store, &read_backup(&second).unwrap(), "s2").unwrap();
    assert_eq!(report.changed_days, 2);
    let sum = summary(&store).unwrap();
    assert_eq!(sum.total_seconds, 60 + 80 + 5);
    assert_eq!(sum.by_day[0].day, "2026-01-07");
    assert_eq!(sum.by_work[0].seconds, 145);
}

#[test]
fn legacy_archive_merges_by_max_once_and_stays_untouched() {
    let dir = scratch("legacy");
    let store = dir.join("store.json");
    let backup = read_backup(&build_tmb(&dir, "a", 100, &[(1, 20260105, 60)])).unwrap();
    import(&store, &backup, "sum1").unwrap();
    let legacy = dir.join("tachimanga.json");
    fs::write(
        &legacy,
        r#"{"importees":{"old":{"cree":50}},
            "oeuvres":{"7|/a":{"titre":"Alpha (ancien)","source_id":"7","url":"/a","chapitres_lus":3},
                       "9|/z":{"titre":"Zeta","source_id":"9","url":"/z"}},
            "jours":{"7|/a":{"2026-01-05":[40,50],"2025-02-09":[300,50]},"9|/z":{"2025-02-10":[120,50]}}}"#,
    )
    .unwrap();
    let original = fs::read(&legacy).unwrap();
    assert_eq!(import_legacy(&store, &legacy).unwrap(), 2);
    let after_first = fs::read(&store).unwrap();
    assert_eq!(import_legacy(&store, &legacy).unwrap(), 0);
    assert_eq!(fs::read(&store).unwrap(), after_first);
    assert_eq!(fs::read(&legacy).unwrap(), original);
    let sum = summary(&store).unwrap();
    assert_eq!(sum.total_seconds, 60 + 300 + 120);
    // The real backup's metadata wins over the archive's.
    assert!(sum.by_work.iter().any(|w| w.title == "Alpha Quest"));
    assert_eq!(
        sum.by_day.last().unwrap().titles,
        [("Alpha Quest".to_string(), 300)]
    );
}

fn work(id: &str, title: &str) -> Work {
    Work {
        id: id.into(),
        title: title.into(),
        source_id: "7".into(),
        source_name: String::new(),
        url: format!("/{id}"),
        anilist_id: None,
        mal_id: None,
        chapters_read: 0,
        total_seconds: 0,
    }
}

fn cand(id: &str, title: &str) -> Candidate {
    Candidate {
        id: id.into(),
        title: title.into(),
        ..Default::default()
    }
}

#[test]
fn matching_priorities() {
    let mut w = work("w", "Same Title");
    w.anilist_id = Some(5);
    let mut by_id = cand("by-id", "Other");
    by_id.anilist_id = Some(5);
    let mut by_url = cand("by-url", "Another");
    by_url.source_url = Some("/w".into());
    let all = [cand("by-title", "Same Title"), by_url, by_id];
    let pick = |c: &[Candidate], links: &UserLinks| match_works(std::slice::from_ref(&w), c, links);

    let linked = UserLinks([("w".to_string(), Some("by-title".to_string()))].into());
    assert_eq!(pick(&all, &linked)[0].kind, MatchKind::UserLink);
    let found = &pick(&all, &UserLinks::default())[0];
    assert_eq!(
        (found.candidate_id.as_str(), found.kind),
        ("by-id", MatchKind::TrackerId)
    );
    let found = &pick(&all[..2], &UserLinks::default())[0];
    assert_eq!(
        (found.candidate_id.as_str(), found.kind),
        ("by-url", MatchKind::SourceUrl)
    );
    let rejected = UserLinks([("w".to_string(), None)].into());
    assert!(pick(&all, &rejected).is_empty());
}

#[test]
fn title_only_is_a_suggestion() {
    let found = match_works(
        &[work("w", "Same Title")],
        &[cand("c", "same title")],
        &UserLinks::default(),
    );
    assert_eq!(found[0].kind, MatchKind::Suggestion);
}

#[test]
fn links_persist_and_malformed_archive_fails() {
    let dir = scratch("links");
    let store = dir.join("store.json");
    set_link(&store, "w", Some("c")).unwrap();
    assert_eq!(
        UserLinks::load(&store).unwrap().0["w"],
        Some("c".to_string())
    );
    remove_link(&store, "w").unwrap();
    assert!(UserLinks::load(&store).unwrap().0.is_empty());

    let bad = dir.join("bad.tmb");
    fs::write(&bad, b"not a zip").unwrap();
    assert!(read_backup(&bad)
        .unwrap_err()
        .starts_with("Archive Tachimanga invalide"));
}
