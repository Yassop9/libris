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
    fallback
}

fn epub(path: &Path) -> Option<BookMetadata> {
    let mut archive = ZipArchive::new(File::open(path).ok()?).ok()?;
    let container = archive_text(&mut archive, "META-INF/container.xml")?;
    let opf_path = package_path(&container)?;
    let opf = archive_text(&mut archive, &opf_path)?;
    Some(parse_metadata(&opf, true))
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
    use super::read;
    use std::fs::{self, File};
    use std::io::Write;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    fn temp_file(extension: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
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
}
