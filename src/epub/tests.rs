use super::*;
use std::io::Read;
use std::sync::atomic::{AtomicUsize, Ordering};
use zip::ZipArchive;

static N: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn tmp() -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "libris-epub-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    fs::create_dir_all(&d).unwrap();
    d
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut v = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    v.extend(w.to_be_bytes());
    v.extend(h.to_be_bytes());
    v.extend([8, 2, 0, 0, 0, 0, 0, 0, 0]);
    v
}

const CHAPTER: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml"><head><title>t</title><link rel="stylesheet" href="style.css" type="text/css"/></head>
<body><p></p><p id="top"></p><h1 id="c1">Titre</h1><p>Bonjour<br/></p><p> </p><p>Suite &amp; <b>fin</b></p><p><img src="img.png" alt=""/></p><p></p></body></html>"#;
const NAV: &str = r#"<html xmlns="http://www.w3.org/1999/xhtml"><body><nav><ol><li><a href="chapter1.xhtml#c1">Titre</a></li><li><a href="chapter1.xhtml#top">Haut</a></li></ol></nav></body></html>"#;

fn opf(extra_meta: &str) -> String {
    format!(
        r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>T</dc:title><dc:identifier id="id">x</dc:identifier>{extra_meta}</metadata><manifest><item id="c" href="chapter1.xhtml" media-type="application/xhtml+xml"/><item id="n" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/><item id="s" href="style.css" media-type="text/css"/><item id="i" href="img.png" media-type="image/png"/></manifest><spine><itemref idref="c"/></spine></package>"#
    )
}

fn build(path: &Path, files: &[(&str, Vec<u8>)]) {
    let mut w = ZipWriter::new(File::create(path).unwrap());
    w.start_file(
        "mimetype",
        SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
    )
    .unwrap();
    w.write_all(b"application/epub+zip").unwrap();
    for (n, d) in files {
        w.start_file(*n, SimpleFileOptions::default()).unwrap();
        w.write_all(d).unwrap();
    }
    w.finish().unwrap();
}

fn files(
    chapter: &str,
    opf: String,
    extra: Vec<(&'static str, Vec<u8>)>,
) -> Vec<(&'static str, Vec<u8>)> {
    let mut f = vec![
        ("META-INF/container.xml", br#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#.to_vec()),
        ("content.opf", opf.into_bytes()),
        ("chapter1.xhtml", chapter.as_bytes().to_vec()),
        ("nav.xhtml", NAV.as_bytes().to_vec()),
        ("style.css", b"body { margin: 0 }\n".to_vec()),
        ("img.png", png(800, 1000)),
    ];
    f.extend(extra);
    f
}

pub(crate) fn sample(dir: &Path) -> PathBuf {
    let p = dir.join("in.epub");
    build(&p, &files(CHAPTER, opf(""), vec![]));
    p
}

fn entry(p: &Path, name: &str) -> String {
    let mut z = ZipArchive::new(File::open(p).unwrap()).unwrap();
    let mut s = String::new();
    z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
    s
}

#[test]
fn normalizes_validates_and_is_idempotent() {
    let d = tmp();
    let input = sample(&d);
    let before = fs::read(&input).unwrap();
    let out = d.join("out/out.epub");
    let r = normalize(&input, &out).unwrap();
    assert_eq!(r.outcome, Outcome::Normalized, "{r:?}");
    assert!(r.checks.len() >= 5);
    assert_eq!(
        fs::read(&input).unwrap(),
        before,
        "l'original ne doit pas bouger"
    );
    assert!(!part_path(&out).exists());
    assert!(is_normalized(&out) && !is_normalized(&input));

    let ch = entry(&out, "chapter1.xhtml");
    assert!(
        ch.contains(r#"<div id="top" class="vivlio-ancre"></div>"#),
        "{ch}"
    );
    assert!(!ch.contains("<br/>") && ch.contains("vivlio-illu") && ch.starts_with("<?xml"));
    assert!(
        ch.contains("<p> </p>"),
        "un vide isolé entre deux paragraphes de texte est conservé"
    );
    assert!(ch.contains("Suite &amp; <b>fin</b>"));
    validate(&input, &out).unwrap();

    // mimetype first and stored
    let mut z = ZipArchive::new(File::open(&out).unwrap()).unwrap();
    let f = z.by_index(0).unwrap();
    assert_eq!(
        (f.name(), f.compression()),
        ("mimetype", CompressionMethod::Stored)
    );

    let again = d.join("again.epub");
    let r2 = normalize(&out, &again).unwrap();
    assert_eq!(r2.outcome, Outcome::AlreadyNormalized);
    assert!(!again.exists());
}

#[test]
fn skips_fixed_layout_and_drm_and_unparseable() {
    let d = tmp();
    let out = d.join("o.epub");
    let fixed = d.join("fixed.epub");
    build(
        &fixed,
        &files(
            CHAPTER,
            opf(r#"<meta property="rendition:layout">pre-paginated</meta>"#),
            vec![],
        ),
    );
    let drm = d.join("drm.epub");
    let enc = br#"<encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><EncryptedData><EncryptionMethod Algorithm="http://www.w3.org/2001/04/xmlenc#aes128-cbc"/></EncryptedData></encryption>"#;
    build(
        &drm,
        &files(
            CHAPTER,
            opf(""),
            vec![("META-INF/encryption.xml", enc.to_vec())],
        ),
    );
    let fonts = d.join("fonts.epub");
    let font_enc = br#"<encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><EncryptedData><EncryptionMethod Algorithm="http://www.idpf.org/2008/embedding"/></EncryptedData></encryption>"#;
    build(
        &fonts,
        &files(
            CHAPTER,
            opf(""),
            vec![("META-INF/encryption.xml", font_enc.to_vec())],
        ),
    );
    let broken = d.join("broken.epub");
    build(
        &broken,
        &files("<html><body><p>pas fermé</body></html>", opf(""), vec![]),
    );

    for f in [&fixed, &drm, &broken] {
        let r = normalize(f, &out).unwrap();
        assert!(matches!(r.outcome, Outcome::NotApplicable(_)), "{r:?}");
        assert!(!out.exists());
    }
    assert_eq!(
        normalize(&fonts, &out).unwrap().outcome,
        Outcome::Normalized,
        "polices obfusquées : autorisées"
    );
}

#[test]
fn malformed_zip_is_an_error() {
    let d = tmp();
    let bad = d.join("bad.epub");
    fs::write(&bad, b"ceci n'est pas un zip").unwrap();
    assert!(normalize(&bad, &d.join("o.epub"))
        .unwrap_err()
        .contains("illisible"));
    assert!(normalize(&bad, &bad).is_err());
}

#[test]
fn validator_catches_losses() {
    let d = tmp();
    let input = sample(&d);
    let ok = d.join("ok.epub");
    normalize(&input, &ok).unwrap();

    let variants: [(&str, String); 4] = [
        ("texte", CHAPTER.replace("Suite &amp;", "Suite")),
        (
            "images",
            CHAPTER.replace(r#"src="img.png""#, r#"src="autre.png""#),
        ),
        ("ancres perdues", CHAPTER.replace(r#"<p id="top"></p>"#, "")),
        (
            "titres",
            CHAPTER.replace("<h1 id=\"c1\">Titre</h1>", "<p id=\"c1\">Titre</p>"),
        ),
    ];
    for (what, chapter) in variants {
        let bad = d.join("bad.epub");
        build(&bad, &files(&chapter, opf(""), vec![]));
        let e = validate(&input, &bad).unwrap_err();
        assert!(e.contains(what) || e.contains("sommaire"), "{what}: {e}");
    }
}

fn run_with(opts: &Options) -> (PathBuf, Report) {
    let d = tmp();
    let input = sample(&d);
    let out = d.join("out.epub");
    let r = normalize_with(&input, &out, opts).unwrap();
    (out, r)
}

#[test]
fn every_option_changes_the_result() {
    use options::{profile, Spaces};
    // « tous » also removes the isolated blank between two paragraphs (a scene break).
    let (out, _) = run_with(&Options {
        spaces: Spaces::Tous,
        ..Options::default()
    });
    assert!(!entry(&out, "chapter1.xhtml").contains("<p> </p>"));

    // « conservateur » : no <br/> removal, no height limit.
    let (out, r) = run_with(&profile("conservateur").unwrap());
    assert_eq!(r.outcome, Outcome::Normalized, "{r:?}");
    let ch = entry(&out, "chapter1.xhtml");
    assert!(ch.contains("<br/>") && ch.contains("vivlio-illu") && ch.contains("<p> </p>"));
    assert!(entry(&out, "style.css").contains("vivlio-koreader"));
    assert!(!entry(&out, "style.css").contains("max-height"));

    // « illustrations » : taller pictures.
    let (out, _) = run_with(&profile("illustrations").unwrap());
    assert!(entry(&out, "style.css").contains("max-height: 96vh"));
    let (out, _) = run_with(&Options::default());
    assert!(entry(&out, "style.css").contains("max-height: 82vh"));

    // Each switch alone.
    let (out, _) = run_with(&Options {
        trailing_br: false,
        ..Options::default()
    });
    assert!(entry(&out, "chapter1.xhtml").contains("<br/>"));
    let (out, _) = run_with(&Options {
        images: false,
        ..Options::default()
    });
    assert!(!entry(&out, "chapter1.xhtml").contains("vivlio-illu"));
    assert!(Options {
        max_height: Some("50vh".into()),
        ..Options::default()
    }
    .validate()
    .is_err());
    assert_eq!(Options::default().profile_id(), "equilibre");
    assert_eq!(
        profile("conservateur").unwrap().profile_id(),
        "conservateur"
    );
}

#[test]
fn positions_follow_the_optimised_book() {
    let d = tmp();
    let input = sample(&d);
    let out = d.join("out.epub");
    normalize(&input, &out).unwrap();
    let want = |s: &str| s.to_string();
    // Third <p> of the original ("Bonjour") is the first <p> once the empty ones are gone.
    let found = positions::transpose(
        &input,
        &out,
        &[
            want("/body/DocFragment[1]/body/p[3]/text().2"),
            want("/body/DocFragment[1]/body/p[1].0"), // an empty paragraph that was removed
            want("/body/DocFragment[1]/body/p[40]/text().0"), // does not exist
            want("/body/DocFragment[9]/body/p[1]/text().0"), // no such chapter
        ],
    );
    assert_eq!(
        found["/body/DocFragment[1]/body/p[3]/text().2"].as_deref(),
        Some("/body/DocFragment[1]/body/p[1]/text().2")
    );
    assert!(found["/body/DocFragment[1]/body/p[1].0"].is_some());
    assert_eq!(found["/body/DocFragment[1]/body/p[40]/text().0"], None);
    assert_eq!(found["/body/DocFragment[9]/body/p[1]/text().0"], None);
}

#[test]
fn preview_reports_sizes_changes_and_a_sample_without_keeping_files() {
    let d = tmp();
    let input = sample(&d);
    let before = fs::read(&input).unwrap();
    let p = backup::preview(&input, &Options::default(), &d.join("pv")).unwrap();
    assert_eq!(p.outcome, "optimisable");
    assert!(p.size_before > 0 && p.size_after > 0 && !p.changes.is_empty());
    let sample = p.sample.unwrap();
    assert_eq!(sample.document, "chapter1.xhtml");
    assert!(sample.after.contains("vivlio-illu") && !sample.before.contains("vivlio-illu"));
    assert!(sample.after.contains("<style>"));
    assert_eq!(fs::read(&input).unwrap(), before);
    assert_eq!(fs::read_dir(d.join("pv")).unwrap().count(), 0);
}

#[test]
fn replacement_keeps_the_original_and_can_be_undone() {
    let d = tmp();
    let input = sample(&d);
    let original = fs::read(&input).unwrap();
    let store = d.join("backups");
    let (r, made) = backup::replace_with_backup(
        &input,
        &store,
        &Options::default(),
        "src",
        Path::new("in.epub"),
    )
    .unwrap();
    assert_eq!(r.outcome, Outcome::Normalized);
    let b = made.unwrap();
    assert_ne!(fs::read(&input).unwrap(), original);
    assert_eq!(
        fs::read(store.join(&b.file)).unwrap(),
        original,
        "l'original est sauvegardé"
    );
    assert!(is_normalized(&input));
    assert_eq!(backup::backups(&store).len(), 1);
    assert!(!store.join(format!("tmp-{}.epub", b.id)).exists());

    // A file edited since the optimisation is only overwritten on explicit confirmation.
    fs::write(&input, b"modifie").unwrap();
    assert!(backup::restore(&input, &store, &b.id, false).is_err());
    assert_eq!(fs::read(&input).unwrap(), b"modifie");
    backup::restore(&input, &store, &b.id, true).unwrap();
    assert_eq!(fs::read(&input).unwrap(), original);
    assert!(store.join(&b.id).join("avant-restauration.epub").is_file());
    assert!(backup::backups(&store)[0].restored_at.is_some());

    // Optimise again, then once more: already optimised means no replacement and no backup.
    backup::replace_with_backup(
        &input,
        &store,
        &Options::default(),
        "src",
        Path::new("in.epub"),
    )
    .unwrap();
    let (r, made) = backup::replace_with_backup(
        &input,
        &store,
        &Options::default(),
        "src",
        Path::new("in.epub"),
    )
    .unwrap();
    assert_eq!(r.outcome, Outcome::AlreadyNormalized);
    assert!(made.is_none());
}

#[test]
fn copy_mode_never_overwrites() {
    let d = tmp();
    let input = sample(&d);
    let (_, first) = backup::save_copy(&input, &Options::default()).unwrap();
    let (_, second) = backup::save_copy(&input, &Options::default()).unwrap();
    let (first, second) = (first.unwrap(), second.unwrap());
    assert_ne!(first, second);
    assert!(first.is_file() && second.is_file() && input.is_file());
}
