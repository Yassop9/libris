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
         CREATE TABLE Manga (id INTEGER PRIMARY KEY, url TEXT, title TEXT, source BIGINT, thumbnail_url TEXT);
         CREATE TABLE Stats (id INTEGER PRIMARY KEY, is_delete BOOLEAN DEFAULT 0, day INTEGER, manga_id INTEGER, read_duration INT);
         CREATE TABLE History (id INTEGER PRIMARY KEY, is_delete BOOLEAN DEFAULT 0, manga_id INTEGER, read_duration INT);
         CREATE TABLE Chapter (id INTEGER PRIMARY KEY, manga INT, read BOOLEAN);
         CREATE TABLE TrackRecord (id INTEGER PRIMARY KEY, manga_id INT, sync_id INT, remote_id INT, is_delete BOOLEAN DEFAULT 0);
         INSERT INTO Source VALUES (7, 'Src', 'fr');
         INSERT INTO Manga VALUES (1, '/a', 'Alpha Quest', 7, 'https://img.example.com/a.jpg'), (2, '/b', 'Beta', 7, 'http://insecure.example.com/b.jpg');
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
        cover_url: None,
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

#[test]
fn covers_keep_only_https_addresses() {
    let dir = scratch("coverurl");
    let backup = read_backup(&build_tmb(
        &dir,
        "a",
        100,
        &[(1, 20260105, 60), (2, 20260105, 5)],
    ))
    .unwrap();
    let url = |title: &str| {
        backup
            .works
            .iter()
            .find(|w| w.title == title)
            .unwrap()
            .cover_url
            .clone()
    };
    assert_eq!(
        url("Alpha Quest").as_deref(),
        Some("https://img.example.com/a.jpg")
    );
    assert_eq!(url("Beta"), None);
}

#[test]
fn watched_folder_imports_new_backups_oldest_first_and_only_once() {
    let dir = scratch("folder");
    let watch = dir.join("watch");
    fs::create_dir_all(watch.join("sub")).unwrap();
    let newer = build_tmb(&dir, "newer", 200, &[(1, 20260105, 90)]);
    let older = build_tmb(&dir, "older", 100, &[(1, 20260105, 60), (1, 20260106, 10)]);
    fs::rename(&newer, watch.join("newer.tmb")).unwrap();
    fs::rename(&older, watch.join("sub/older.tmb")).unwrap();
    fs::write(watch.join("._older.tmb"), b"junk").unwrap();
    fs::write(watch.join(".later.tmb.icloud"), b"").unwrap();
    fs::write(watch.join("notes.txt"), b"x").unwrap();
    let store = dir.join("store.json");
    let report = import_folder(&store, &watch).unwrap();
    assert_eq!((report.found, report.imported, report.in_cloud), (2, 2, 1));
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    let sum = summary(&store).unwrap();
    assert_eq!(sum.total_seconds, 90 + 10);
    assert_eq!(latest_backup(&store).unwrap(), Some(200));
    let before = fs::read(&store).unwrap();
    let again = import_folder(&store, &watch).unwrap();
    assert_eq!((again.found, again.imported), (2, 0));
    assert_eq!(fs::read(&store).unwrap(), before, "idempotent");
    // A broken backup is reported, the others are still imported.
    fs::write(watch.join("broken.tmb"), b"not a zip").unwrap();
    let report = import_folder(&store, &watch).unwrap();
    assert_eq!((report.imported, report.errors.len()), (0, 1));
    assert!(import_folder(&store, &dir.join("absent")).is_err());
}

#[test]
fn settings_default_to_active_and_persist() {
    let dir = scratch("settings");
    let store = dir.join("store.json");
    assert_eq!(
        settings(&store).unwrap(),
        store::Settings {
            active: true,
            folder: None
        }
    );
    set_settings(&store, Some(false), Some(Some("/x".into()))).unwrap();
    let kept = settings(&store).unwrap();
    assert_eq!((kept.active, kept.folder.as_deref()), (false, Some("/x")));
    set_settings(&store, None, Some(None)).unwrap();
    assert_eq!(settings(&store).unwrap().folder, None);
    // Files written before the settings existed still load, as active.
    fs::write(&store, r#"{"imported":{},"works":{},"days":{}}"#).unwrap();
    assert!(settings(&store).unwrap().active);
}

#[test]
fn summary_lists_reading_dates_and_cumulative_total() {
    let dir = scratch("dates");
    let store = dir.join("store.json");
    let tmb = build_tmb(&dir, "a", 100, &[(1, 20260106, 60), (1, 20260105, 30)]);
    import(&store, &read_backup(&tmb).unwrap(), "s").unwrap();
    let alpha = &summary(&store).unwrap().by_work[0];
    assert_eq!(alpha.dates, ["2026-01-05", "2026-01-06"]);
    assert_eq!((alpha.cumulative_seconds, alpha.has_cover), (900, true));
}

#[test]
fn legacy_archive_fills_missing_cover_addresses_only_with_https() {
    let dir = scratch("legacycover");
    let store = dir.join("store.json");
    let legacy = dir.join("tachimanga.json");
    fs::write(
        &legacy,
        r#"{"oeuvres":{"7|/a":{"titre":"A","couverture_url":"https://x.example.com/a.png"},
                       "7|/b":{"titre":"B","couverture_url":"http://x.example.com/b.png"}},
            "jours":{"7|/a":{"2026-01-05":[10,1]},"7|/b":{"2026-01-05":[10,1]}}}"#,
    )
    .unwrap();
    import_legacy(&store, &legacy).unwrap();
    let covered = |id: &str| {
        works(&store)
            .unwrap()
            .into_iter()
            .find(|w| w.id == id)
            .unwrap()
            .cover_url
    };
    assert_eq!(
        covered("7|/a").as_deref(),
        Some("https://x.example.com/a.png")
    );
    assert_eq!(covered("7|/b"), None);
}

mod cover_download {
    use super::*;
    use crate::connectors::download::Transport;
    use std::io::Read;

    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3, 4];

    /// Serves `body` on a loopback port until the process ends; returns its base URL.
    fn serve(body: Vec<u8>, hits: std::sync::Arc<std::sync::atomic::AtomicUsize>) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                hits.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf);
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        format!("http://127.0.0.1:{port}")
    }

    /// Loopback HTTP only in tests; production uses `Images` (public HTTPS hosts).
    struct Local;
    impl Transport for Local {
        fn allowed(&self, url: &str) -> bool {
            url.starts_with("http://127.0.0.1:")
        }
        fn get(&self, url: &str, max: u64) -> Result<Vec<u8>, String> {
            let addr = url
                .strip_prefix("http://")
                .and_then(|r| r.split('/').next())
                .unwrap();
            let mut s = std::net::TcpStream::connect(addr).map_err(|e| e.to_string())?;
            s.write_all(b"GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
                .unwrap();
            let mut raw = Vec::new();
            s.take(max + 1024).read_to_end(&mut raw).unwrap();
            let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
            Ok(raw[split..].to_vec())
        }
    }

    fn counter() -> std::sync::Arc<std::sync::atomic::AtomicUsize> {
        Default::default()
    }

    #[test]
    fn downloads_checks_the_image_and_caches_it() {
        let dir = scratch("cover-ok");
        let hits = counter();
        let base = serve(PNG.to_vec(), hits.clone());
        let store = dir.join("store.json");
        fs::write(&store, serde_json::json!({"imported":{},"days":{},"works":{
            "7|/a": {"id":"7|/a","title":"A","source_id":"7","source_name":"","url":"/a","anilist_id":null,
                     "mal_id":null,"chapters_read":0,"total_seconds":0,"cover_url":format!("{base}/a.png"),"from":1}
        }}).to_string()).unwrap();
        let cache = dir.join("covers");
        let (bytes, mime) = covers::cover(&store, &cache, "7|/a", &Local)
            .unwrap()
            .unwrap();
        assert_eq!((bytes.as_slice(), mime), (PNG, "image/png"));
        let again = covers::cover(&store, &cache, "7|/a", &Local)
            .unwrap()
            .unwrap();
        assert_eq!(again.0, PNG);
        assert_eq!(
            hits.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "second call comes from the cache"
        );
        assert_eq!(
            covers::cover(&store, &cache, "unknown", &Local).unwrap(),
            None
        );
    }

    #[test]
    fn refuses_pages_that_are_not_images_and_falls_back_to_same_title() {
        let dir = scratch("cover-fallback");
        let (bad, good) = (counter(), counter());
        let page = serve(b"<html>Just a moment...</html>".to_vec(), bad.clone());
        let image = serve(PNG.to_vec(), good.clone());
        let work = |id: &str, url: &str| {
            serde_json::json!({"id":id,"title":"Same Title","source_id":"7","source_name":"",
            "url":id,"anilist_id":null,"mal_id":null,"chapters_read":0,"total_seconds":0,"cover_url":url,"from":1})
        };
        let store = dir.join("store.json");
        fs::write(&store, serde_json::json!({"imported":{},"days":{},"works":{
            "w1": work("w1", &format!("{page}/x.jpg")), "w2": work("w2", &format!("{image}/y.jpg"))
        }}).to_string()).unwrap();
        let cache = dir.join("covers");
        let found = covers::cover(&store, &cache, "w1", &Local)
            .unwrap()
            .unwrap();
        assert_eq!(
            found.1, "image/png",
            "cover of the same title from another source"
        );
        covers::cover(&store, &cache, "w1", &Local)
            .unwrap()
            .unwrap();
        assert_eq!(
            bad.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "a refusing site is not asked again"
        );
        // Nothing but the image reached the cache.
        assert_eq!(fs::read_dir(&cache).unwrap().count(), 1);
    }

    #[test]
    fn production_transport_never_reaches_loopback_or_plain_http() {
        for url in [
            "http://127.0.0.1:1/a.png",
            "https://127.0.0.1/a.png",
            "https://localhost/a.png",
            "http://example.com/a.png",
            "https://192.168.1.2/a.png",
        ] {
            assert!(!covers::Images.allowed(url), "{url}");
        }
        assert!(covers::Images.allowed("https://img.example.com/a.png"));
    }
}
