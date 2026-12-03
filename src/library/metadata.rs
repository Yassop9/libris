use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BookMetadata {
    pub title: String,
    pub author: Option<String>,
    pub series: Option<String>,
    pub series_is_explicit: bool,
    pub volume_number: Option<String>,
    pub number: Option<String>,
    pub language: Option<String>,
    pub fixed_layout: bool,
    /// Digits of the first ISBN-looking `dc:identifier` (EPUB only), used to spot other editions.
    pub isbn: Option<String>,
    /// Archive path of the cover image (or cover page as a last resort), EPUB only.
    pub cover_path: Option<String>,
}

pub fn read(path: &Path) -> BookMetadata {
    let fallback = BookMetadata {
        title: path
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_owned(),
        author: None,
        series: path
            .parent()
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .map(str::to_owned),
        series_is_explicit: false,
        volume_number: None,
        number: None,
        ..Default::default()
    };

    let metadata = match path.extension().and_then(|extension| extension.to_str()) {
        Some(extension) if extension.eq_ignore_ascii_case("epub") => epub(path),
        Some(extension)
            if extension.eq_ignore_ascii_case("cbz") || extension.eq_ignore_ascii_case("zip") =>
        {
            comicinfo(path)
        }
        _ => None,
    };

    metadata.map_or(fallback.clone(), |metadata| merge(fallback, metadata))
}

fn merge(mut fallback: BookMetadata, metadata: BookMetadata) -> BookMetadata {
    if !metadata.title.trim().is_empty() {
        fallback.title = metadata.title;
    }
    fallback.author = metadata.author.filter(|value| !value.trim().is_empty());
    if let Some(series) = metadata.series.filter(|value| !value.trim().is_empty()) {
        fallback.series = Some(series);
        fallback.series_is_explicit = true;
    }
    if metadata
        .volume_number
        .as_deref()
        .is_some_and(|value| !value.trim().is_empty())
    {
        fallback.volume_number = metadata.volume_number;
    }
    if metadata
        .number
        .as_deref()
        .is_some_and(|value| !value.trim().is_empty())
    {
        fallback.number = metadata.number;
    }
    fallback.language = metadata.language.filter(|value| !value.trim().is_empty());
    fallback.fixed_layout = metadata.fixed_layout;
    fallback.isbn = metadata.isbn;
    fallback.cover_path = metadata.cover_path;
    fallback
}

fn epub(path: &Path) -> Option<BookMetadata> {
    let mut archive = ZipArchive::new(File::open(path).ok()?).ok()?;
    let container = archive_text(&mut archive, "META-INF/container.xml")?;
    let opf_path = package_path(&container)?;
    let opf = archive_text(&mut archive, &opf_path)?;
    let mut metadata = parse_metadata(&opf, true);
    metadata.cover_path = find_cover(&opf, &opf_path);
    metadata.fixed_layout |= apple_fixed_layout(&mut archive);
    Some(metadata)
}

fn apple_fixed_layout(archive: &mut ZipArchive<File>) -> bool {
    archive_text(archive, "META-INF/com.apple.ibooks.display-options.xml")
        .is_some_and(|xml| fixed_layout_option(&xml))
}

fn fixed_layout_option(xml: &str) -> bool {
    let mut reader = Reader::from_str(xml);
    let mut in_option = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(event)) if event.local_name().as_ref() == b"option" => {
                in_option =
                    attribute(&event, "name", reader.decoder()).as_deref() == Some("fixed-layout");
            }
            Ok(Event::Text(text)) if in_option => {
                return text.unescape().is_ok_and(|value| value.trim() == "true");
            }
            Ok(Event::Eof) | Err(_) => return false,
            _ => in_option = false,
        }
    }
}

/// Cover lookup order: EPUB3 `cover-image` property, EPUB2 `<meta name="cover">`, then `<guide>`.
fn find_cover(opf: &str, opf_path: &str) -> Option<String> {
    let mut reader = Reader::from_str(opf);
    // (id, href, properties)
    let mut items: Vec<(String, String, String)> = Vec::new();
    let (mut meta_cover, mut guide_cover) = (None, None);
    loop {
        match reader.read_event() {
            Ok(Event::Start(event) | Event::Empty(event)) => {
                let decoder = reader.decoder();
                let get = |name| attribute(&event, name, decoder);
                match event.local_name().as_ref() {
                    b"item" => items.push((
                        get("id").unwrap_or_default(),
                        get("href").unwrap_or_default(),
                        get("properties").unwrap_or_default(),
                    )),
                    b"meta" if get("name").as_deref() == Some("cover") => {
                        meta_cover = get("content")
                    }
                    b"reference" if get("type").as_deref() == Some("cover") => {
                        guide_cover = guide_cover.or(get("href"));
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    let href = items
        .iter()
        .find(|item| item.2.split_whitespace().any(|p| p == "cover-image"))
        .or_else(|| {
            items
                .iter()
                .find(|item| Some(&item.0) == meta_cover.as_ref())
        })
        .map(|item| item.1.clone())
        .filter(|href| !href.is_empty())
        .or(guide_cover)?;
    Some(resolve_href(opf_path, &href))
}

/// Resolves a manifest href against the OPF location: strips fragment, percent-decodes, folds `..`.
fn resolve_href(opf_path: &str, href: &str) -> String {
    let href = percent_decode(href.split(['#', '?']).next().unwrap_or_default());
    let mut parts: Vec<&str> = opf_path.split('/').collect();
    parts.pop();
    for part in href.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let decoded = (bytes[index] == b'%')
            .then(|| bytes.get(index + 1..index + 3))
            .flatten()
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match decoded {
            Some(byte) => {
                output.push(byte);
                index += 3;
            }
            None => {
                output.push(bytes[index]);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&output).into_owned()
}

fn comicinfo(path: &Path) -> Option<BookMetadata> {
    let mut archive = ZipArchive::new(File::open(path).ok()?).ok()?;
    let entry = archive
        .file_names()
        .find(|name| name.to_ascii_lowercase().ends_with("comicinfo.xml"))?
        .to_owned();
    let xml = archive_text(&mut archive, &entry)?;
    Some(parse_metadata(&xml, false))
}

fn archive_text(archive: &mut ZipArchive<File>, path: &str) -> Option<String> {
    let mut entry = archive.by_name(path).ok()?;
    let mut text = String::new();
    entry.read_to_string(&mut text).ok()?;
    Some(text)
}

fn package_path(container: &str) -> Option<String> {
    let mut reader = Reader::from_str(container);
    reader.config_mut().trim_text(true);
    loop {
        match reader.read_event().ok()? {
            Event::Start(event) | Event::Empty(event)
                if event.local_name().as_ref() == b"rootfile" =>
            {
                return attribute(&event, "full-path", reader.decoder());
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

fn parse_metadata(xml: &str, epub: bool) -> BookMetadata {
    let mut metadata = BookMetadata::default();
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut text_field: Option<&str> = None;

    loop {
        match reader.read_event() {
            Ok(Event::Start(event)) => {
                let name = event.local_name().as_ref().to_ascii_lowercase();
                text_field = match name.as_slice() {
                    b"title" => Some("title"),
                    b"creator" | b"writer" => Some("author"),
                    b"language" if epub => Some("language"),
                    b"identifier" if epub => Some("identifier"),
                    b"series" => Some("series"),
                    b"volume" => Some("volume_number"),
                    b"number" => Some("number"),
                    b"meta" if epub => {
                        if let Some(key) = attribute(&event, "name", reader.decoder()) {
                            match key.as_str() {
                                "calibre:series" => {
                                    metadata.series =
                                        attribute(&event, "content", reader.decoder());
                                }
                                "calibre:series_index" => {
                                    metadata.volume_number =
                                        attribute(&event, "content", reader.decoder());
                                }
                                _ => {}
                            }
                        }
                        match attribute(&event, "property", reader.decoder()).as_deref() {
                            Some("belongs-to-collection") => Some("series"),
                            Some("group-position") => Some("volume_number"),
                            Some("rendition:layout") => Some("layout"),
                            _ => None,
                        }
                    }
                    _ => None,
                };
            }
            Ok(Event::Empty(event)) if epub && event.local_name().as_ref() == b"meta" => {
                match attribute(&event, "name", reader.decoder()).as_deref() {
                    Some("calibre:series") => {
                        metadata.series = attribute(&event, "content", reader.decoder());
                    }
                    Some("calibre:series_index") => {
                        metadata.volume_number = attribute(&event, "content", reader.decoder());
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(event)) => {
                if let Some(field) = text_field {
                    let value = event
                        .unescape()
                        .ok()
                        .map(|text| text.trim().to_owned())
                        .unwrap_or_default();
                    if !value.is_empty() {
                        match field {
                            "title" => metadata.title = value,
                            "author" => metadata.author = Some(value),
                            "series" => metadata.series = Some(value),
                            "volume_number" => metadata.volume_number = Some(value),
                            "number" => metadata.number = Some(value),
                            "language" => metadata.language = Some(value),
                            "layout" => metadata.fixed_layout = value == "pre-paginated",
                            "identifier" if metadata.isbn.is_none() => {
                                metadata.isbn = isbn_of(&value)
                            }
                            _ => {}
                        }
                    }
                }
            }
            Ok(Event::End(_)) => text_field = None,
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }

    metadata
}

/// The ISBN-10/13 digits of an identifier, when it looks like one (`urn:isbn:…`, 978…, or 10 digits).
fn isbn_of(identifier: &str) -> Option<String> {
    let digits: String = identifier
        .chars()
        .filter(|c| c.is_ascii_digit() || matches!(c, 'x' | 'X'))
        .collect::<String>()
        .to_uppercase();
    let plausible = identifier.to_lowercase().contains("isbn")
        || digits.starts_with("978")
        || digits.starts_with("979")
        || digits.len() == 10;
    (matches!(digits.len(), 10 | 13) && plausible).then_some(digits)
}

fn attribute(
    event: &BytesStart<'_>,
    name: &str,
    decoder: quick_xml::encoding::Decoder,
) -> Option<String> {
    event
        .attributes()
        .with_checks(false)
        .filter_map(Result::ok)
        .find(|attribute| attribute.key.local_name().as_ref() == name.as_bytes())
        .and_then(|attribute| attribute.decode_and_unescape_value(decoder).ok())
        .map(|value| value.into_owned())
}

#[cfg(test)]
mod tests {
    use super::{read, resolve_href, BookMetadata};
    use std::fs::{self, File};
    use std::io::Write;
    use std::path::PathBuf;
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    fn temp_file(extension: &str) -> PathBuf {
        let nonce = crate::store::new_id();
        std::env::temp_dir().join(format!("libris-metadata-{nonce}.{extension}"))
    }

    fn write_archive(path: &PathBuf, entries: &[(&str, &str)]) {
        let mut archive = ZipWriter::new(File::create(path).unwrap());
        for (name, contents) in entries {
            archive
                .start_file(*name, SimpleFileOptions::default())
                .unwrap();
            archive.write_all(contents.as_bytes()).unwrap();
        }
        archive.finish().unwrap();
    }

    #[test]
    fn reads_epub_title_author_and_series() {
        let path = temp_file("epub");
        write_archive(
            &path,
            &[
                (
                    "META-INF/container.xml",
                    r#"<container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#,
                ),
                (
                    "OEBPS/content.opf",
                    r#"<package xmlns:dc="http://purl.org/dc/elements/1.1/"><metadata><dc:title>La Tour</dc:title><dc:creator>Camille Auteur</dc:creator><meta name="calibre:series" content="Les Tours"/></metadata></package>"#,
                ),
            ],
        );

        let metadata = read(&path);

        assert_eq!(metadata.title, "La Tour");
        assert_eq!(metadata.author.as_deref(), Some("Camille Auteur"));
        assert_eq!(metadata.series.as_deref(), Some("Les Tours"));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn reads_cbz_comicinfo() {
        let path = temp_file("cbz");
        write_archive(
            &path,
            &[(
                "ComicInfo.xml",
                "<ComicInfo><Series>Strange Buildings</Series><Writer>Uketsu</Writer><Title>Volume 1</Title></ComicInfo>",
            )],
        );

        let metadata = read(&path);

        assert_eq!(metadata.title, "Volume 1");
        assert_eq!(metadata.author.as_deref(), Some("Uketsu"));
        assert_eq!(metadata.series.as_deref(), Some("Strange Buildings"));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn reads_comicinfo_volume_and_marks_the_series_as_explicit() {
        let path = temp_file("cbz");
        write_archive(
            &path,
            &[(
                "ComicInfo.xml",
                "<ComicInfo><Series>Chair de poule</Series><Volume>2</Volume></ComicInfo>",
            )],
        );

        let metadata = serde_json::to_value(read(&path)).unwrap();

        assert_eq!(metadata["series"], "Chair de poule");
        assert_eq!(metadata["volume_number"], "2");
        assert_eq!(metadata["series_is_explicit"], true);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn reads_epub3_collection_and_position() {
        let path = temp_file("epub");
        write_archive(
            &path,
            &[
                (
                    "META-INF/container.xml",
                    r#"<container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#,
                ),
                (
                    "OEBPS/content.opf",
                    r#"<package><metadata><meta property="belongs-to-collection">Chair de poule</meta><meta property="group-position">2</meta></metadata></package>"#,
                ),
            ],
        );

        let metadata = serde_json::to_value(read(&path)).unwrap();

        assert_eq!(metadata["series"], "Chair de poule");
        assert_eq!(metadata["volume_number"], "2");
        assert_eq!(metadata["series_is_explicit"], true);
        fs::remove_file(path).unwrap();
    }

    fn epub_with(opf: &str, extra: &[(&str, &str)]) -> BookMetadata {
        let path = temp_file("epub");
        let container = r#"<container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#;
        let mut entries = vec![
            ("META-INF/container.xml", container),
            ("OEBPS/content.opf", opf),
        ];
        entries.extend_from_slice(extra);
        write_archive(&path, &entries);
        let metadata = read(&path);
        fs::remove_file(path).unwrap();
        metadata
    }

    #[test]
    fn reads_language_and_rendition_layout() {
        let metadata = epub_with(
            r#"<package><metadata><dc:language>fr</dc:language><meta property="rendition:layout">pre-paginated</meta></metadata></package>"#,
            &[],
        );

        assert_eq!(metadata.language.as_deref(), Some("fr"));
        assert!(metadata.fixed_layout);
    }

    #[test]
    fn detects_apple_fixed_layout_option() {
        let metadata = epub_with(
            "<package><metadata/></package>",
            &[(
                "META-INF/com.apple.ibooks.display-options.xml",
                r#"<display_options><platform name="*"><option name="fixed-layout">true</option></platform></display_options>"#,
            )],
        );

        assert!(metadata.fixed_layout);
    }

    #[test]
    fn finds_cover_by_property_meta_then_guide() {
        let property = epub_with(
            r#"<package><manifest><item id="c" href="img/my%20cover.jpg" properties="cover-image"/></manifest></package>"#,
            &[],
        );
        let legacy = epub_with(
            r#"<package><metadata><meta name="cover" content="c"/></metadata><manifest><item id="c" href="../c.png"/></manifest></package>"#,
            &[],
        );
        let guide = epub_with(
            r#"<package><guide><reference type="cover" href="cover.xhtml#top"/></guide></package>"#,
            &[],
        );

        assert_eq!(
            property.cover_path.as_deref(),
            Some("OEBPS/img/my cover.jpg")
        );
        assert_eq!(legacy.cover_path.as_deref(), Some("c.png"));
        assert_eq!(guide.cover_path.as_deref(), Some("OEBPS/cover.xhtml"));
    }

    #[test]
    fn malformed_epub_does_not_panic() {
        let metadata = epub_with("<package><manifest><item id=", &[]);

        assert!(metadata.cover_path.is_none());
        assert_eq!(resolve_href("a.opf", "%zz%2"), "%zz%2");
        assert_eq!(resolve_href("a/b.opf", "../../../x"), "x");
    }

    #[test]
    fn reads_the_isbn_from_identifiers() {
        let opf = |ids: &str| {
            format!("<package xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><metadata><dc:title>T</dc:title>{ids}</metadata></package>")
        };
        let isbn = |ids: &str| epub_with(&opf(ids), &[]).isbn;
        assert_eq!(
            isbn("<dc:identifier>urn:uuid:1234</dc:identifier><dc:identifier>urn:isbn:978-2-266-32048-1</dc:identifier>").as_deref(),
            Some("9782266320481")
        );
        assert_eq!(
            isbn("<dc:identifier>2070368228</dc:identifier>").as_deref(),
            Some("2070368228")
        );
        assert_eq!(isbn("<dc:identifier>urn:uuid:12345</dc:identifier>"), None);
    }
}
