#[cfg(test)]
mod tests {
    use super::{read, ProgressState};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_TEMP_ID: AtomicUsize = AtomicUsize::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let nonce = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("libris-progress-{}-{nonce}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_settings(koreader_root: &Path, mode: &str) {
        fs::create_dir_all(koreader_root).unwrap();
        fs::write(
            koreader_root.join("settings.reader.lua"),
            format!("return {{ [\"document_metadata_folder\"] = \"{mode}\" }}"),
        )
        .unwrap();
    }

    fn write_metadata(folder: &Path, extension: &str, percent: f64, status: &str) {
        fs::create_dir_all(folder).unwrap();
        fs::write(
            folder.join(format!("metadata.{extension}.lua")),
            format!(
                "    [\"partial_md5_checksum\"] = \"0123456789ABCDEF0123456789abcdef\",\n    [\"percent_finished\"] = {percent},\n    [\"summary\"] = {{\n        [\"status\"] = \"{status}\",\n        [\"modified\"] = \"2024-06-05\",\n    }},\n"
            ),
        )
        .unwrap();
    }

    fn mount_from(koreader_root: &Path) -> PathBuf {
        koreader_root
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf()
    }

    #[test]
    fn reads_in_progress_metadata() {
        let temp = TempDir::new();
        let koreader = temp.0.join("Vivlio/applications/koreader");
        let relative = Path::new("Livres/Saga/Book.epub");
        write_settings(&koreader, "doc");
        let sdr = mount_from(&koreader).join("Livres/Saga/Book.sdr");
        write_metadata(&sdr, "epub", 0.375, "abandoned");

        let progress = read(&koreader, relative).unwrap().unwrap();

        assert_eq!(progress.state, ProgressState::Reading);
        assert_eq!(progress.percent, Some(0.375));
        assert!(progress.last_read_unix.is_some());
        assert_eq!(
            progress.partial_md5.as_deref(),
            Some("0123456789abcdef0123456789abcdef")
        );
    }

    #[test]
    fn fingerprints_come_from_adjacent_and_central_sidecars() {
        let temp = TempDir::new();
        let koreader = temp.0.join("Vivlio/applications/koreader");
        write_settings(&koreader, "dir");
        write_metadata(
            &mount_from(&koreader).join("Livres/A.sdr"),
            "epub",
            0.5,
            "reading",
        );
        let central = koreader.join("docsettings/mnt/ext1/Livres/Mangas/S/B - T001.sdr");
        fs::create_dir_all(&central).unwrap();
        fs::write(
            central.join("metadata.cbz.lua"),
            "    [\"partial_md5_checksum\"] = \"ffffffffffffffffffffffffffffffff\",\n",
        )
        .unwrap();

        let found = super::sidecar_fingerprints(&koreader);

        assert_eq!(found.len(), 2);
        assert_eq!(
            found["0123456789abcdef0123456789abcdef"],
            Path::new("Livres/A.epub")
        );
        assert_eq!(
            found["ffffffffffffffffffffffffffffffff"],
            Path::new("Livres/Mangas/S/B - T001.cbz")
        );
    }

    #[test]
    fn marks_complete_book_finished() {
        let temp = TempDir::new();
        let koreader = temp.0.join("Vivlio/applications/koreader");
        let relative = Path::new("Livres/Book.epub");
        write_settings(&koreader, "doc");
        write_metadata(
            &mount_from(&koreader).join("Livres/Book.sdr"),
            "epub",
            1.0,
            "complete",
        );

        let progress = read(&koreader, relative).unwrap().unwrap();

        assert_eq!(progress.state, ProgressState::Finished);
        assert_eq!(progress.percent, Some(1.0));
    }

    #[test]
    fn finds_central_docsettings_in_dir_mode() {
        let temp = TempDir::new();
        let koreader = temp.0.join("Vivlio/applications/koreader");
        let relative = Path::new("Livres/Saga/Book.epub");
        write_settings(&koreader, "dir");
        write_metadata(
            &koreader.join("docsettings/mnt/ext1/Livres/Saga/Book.sdr"),
            "epub",
            0.6,
            "abandoned",
        );

        let progress = read(&koreader, relative).unwrap().unwrap();

        assert_eq!(progress.state, ProgressState::Reading);
        assert_eq!(progress.percent, Some(0.6));
    }

    #[test]
    fn hash_mode_reads_sidecars_stored_under_the_fingerprint() {
        let temp = TempDir::new();
        let koreader = temp.0.join("Vivlio/applications/koreader");
        let relative = Path::new("Livres/Book.epub");
        write_settings(&koreader, "doc");
        assert_eq!(
            read(&koreader, relative).unwrap().unwrap().state,
            ProgressState::Unread
        );

        fs::write(
            koreader.join("settings.reader.lua"),
            "return { [\"document_metadata_folder\"] = \"hash\" }",
        )
        .unwrap();
        let missing_book = read(&koreader, relative).unwrap().unwrap();
        assert_eq!(missing_book.state, ProgressState::Unknown);

        let book = mount_from(&koreader).join(relative);
        fs::create_dir_all(book.parent().unwrap()).unwrap();
        fs::write(&book, b"contenu du livre").unwrap();
        assert_eq!(
            read(&koreader, relative).unwrap().unwrap().state,
            ProgressState::Unread
        );
        let md5 = crate::library::fingerprint::koreader_partial_md5(&book).unwrap();
        write_metadata(
            &koreader.join(format!("hashdocsettings/{}/{md5}.sdr", &md5[..2])),
            "epub",
            0.5,
            "reading",
        );
        let progress = read(&koreader, relative).unwrap().unwrap();
        assert_eq!(progress.state, ProgressState::Reading);
        assert_eq!(progress.percent, Some(0.5));
    }
}
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgressState {
    Reading,
    Finished,
    Unread,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReadingProgress {
    pub state: ProgressState,
    pub percent: Option<f64>,
    pub last_read_unix: Option<u64>,
    /// KOReader's fingerprint of the file when first opened; links statistics to the book
    /// even if the file was changed later.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub partial_md5: Option<String>,
}

/// Reads KOReader's plain-text Lua metadata without evaluating or changing it.
pub fn read(koreader_root: &Path, relative_book: &Path) -> io::Result<Option<ReadingProgress>> {
    if relative_book.as_os_str().is_empty()
        || relative_book.is_absolute()
        || relative_book.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Le chemin du livre doit être relatif à la liseuse.",
        ));
    }
    let Some(extension) = relative_book
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)
    else {
        return Ok(None);
    };
    let mode = metadata_folder_mode(koreader_root)?;
    let mount = koreader_root
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Racine Vivlio invalide."))?;
    let metadata_name = format!("metadata.{extension}.lua");
    if mode.as_deref() == Some("hash") {
        // KOReader keeps these sidecars under the file's fingerprint, not next to the file.
        let Ok(md5) = crate::library::fingerprint::koreader_partial_md5(&mount.join(relative_book))
        else {
            return Ok(Some(unknown_progress()));
        };
        let folder = koreader_root
            .join("hashdocsettings")
            .join(&md5[..2])
            .join(format!("{md5}.sdr"));
        return Ok(Some(
            read_sdr(&folder, &metadata_name)?.unwrap_or_else(never_opened),
        ));
    }

    let mut adjacent = mount.join(relative_book);
    adjacent.set_extension("sdr");
    if let Some(progress) = read_sdr(&adjacent, &metadata_name)? {
        return Ok(Some(progress));
    }

    if mode.as_deref() == Some("dir") {
        let mut central = koreader_root
            .join("docsettings/mnt/ext1")
            .join(relative_book);
        central.set_extension("sdr");
        if let Some(progress) = read_sdr(&central, &metadata_name)? {
            return Ok(Some(progress));
        }
    }

    Ok(Some(never_opened()))
}

/// KOReader writes a sidecar as soon as a book is opened: none means never opened.
fn never_opened() -> ReadingProgress {
    ReadingProgress {
        state: ProgressState::Unread,
        percent: Some(0.0),
        last_read_unix: None,
        partial_md5: None,
    }
}

/// Maps KOReader fingerprints to book paths (relative to the reader's root) from every
/// sidecar, including those left in `docsettings` after the book itself was removed.
pub fn sidecar_fingerprints(koreader_root: &Path) -> HashMap<String, PathBuf> {
    let mut found = HashMap::new();
    if let Some(mount) = koreader_root.parent().and_then(Path::parent) {
        collect_sidecars(mount, mount, &mut found);
    }
    let central = koreader_root.join("docsettings/mnt/ext1");
    collect_sidecars(&central, &central, &mut found);
    found
}

fn collect_sidecars(base: &Path, directory: &Path, found: &mut HashMap<String, PathBuf>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_directory = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if !is_directory
            || name.starts_with('.')
            || name == "applications"
            || (base == directory && name == "Libris")
        {
            continue;
        }
        let path = entry.path();
        let Some(stem) = name.strip_suffix(".sdr") else {
            collect_sidecars(base, &path, found);
            continue;
        };
        for metadata in fs::read_dir(&path).into_iter().flatten().flatten() {
            let file = metadata.file_name().to_string_lossy().into_owned();
            let Some(extension) = file
                .strip_prefix("metadata.")
                .and_then(|rest| rest.strip_suffix(".lua"))
            else {
                continue;
            };
            let contents = fs::read_to_string(metadata.path()).unwrap_or_default();
            if let Some(md5) = parse_progress(&contents).partial_md5 {
                let relative = path.strip_prefix(base).unwrap_or(&path);
                let book = relative.with_file_name(format!("{stem}.{extension}"));
                found.insert(md5, book);
            }
        }
    }
}

pub(crate) fn metadata_folder_mode(koreader_root: &Path) -> io::Result<Option<String>> {
    let settings = match fs::read_to_string(koreader_root.join("settings.reader.lua")) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    Ok(settings.lines().find_map(|line| {
        let value = lua_value(line, "document_metadata_folder")?;
        quoted_value(value).map(str::to_owned)
    }))
}

fn read_sdr(folder: &Path, metadata_name: &str) -> io::Result<Option<ReadingProgress>> {
    let path = folder.join(metadata_name);
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    Ok(Some(parse_progress(&contents)))
}

pub(crate) fn parse_progress(contents: &str) -> ReadingProgress {
    let mut percent = None;
    let mut status = None;
    let mut modified = None;
    let mut partial_md5 = None;
    let mut in_summary = false;
    for line in contents.lines().map(str::trim) {
        if line.starts_with("[\"summary\"]") && line.ends_with('{') {
            in_summary = true;
            continue;
        }
        if in_summary && (line == "}," || line == "}") {
            in_summary = false;
            continue;
        }
        if let Some(value) = lua_value(line, "partial_md5_checksum") {
            partial_md5 = quoted_value(value)
                .filter(|md5| md5.len() == 32 && md5.bytes().all(|byte| byte.is_ascii_hexdigit()))
                .map(str::to_ascii_lowercase);
        } else if let Some(value) = lua_value(line, "percent_finished") {
            percent = value
                .trim_end_matches(',')
                .parse::<f64>()
                .ok()
                .filter(|value| value.is_finite() && (0.0..=1.0).contains(value));
        } else if in_summary {
            if let Some(value) = lua_value(line, "status") {
                status = quoted_value(value).map(str::to_owned);
            } else if let Some(value) = lua_value(line, "modified") {
                modified = quoted_value(value).and_then(date_unix);
            }
        }
    }

    let state =
        if status.as_deref() == Some("complete") || percent.is_some_and(|value| value >= 0.995) {
            ProgressState::Finished
        } else if percent == Some(0.0) && status.is_none() {
            ProgressState::Unread
        } else if percent.is_some() {
            ProgressState::Reading
        } else {
            ProgressState::Unknown
        };
    ReadingProgress {
        state,
        percent: if state == ProgressState::Finished {
            Some(1.0)
        } else {
            percent
        },
        last_read_unix: modified,
        partial_md5,
    }
}

fn lua_value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let prefix = format!("[\"{key}\"]");
    let (_, value) = line.split_once(&prefix)?;
    Some(value.trim_start().strip_prefix('=')?.trim())
}

fn quoted_value(value: &str) -> Option<&str> {
    value.trim_start().strip_prefix('"')?.split('"').next()
}

fn date_unix(value: &str) -> Option<u64> {
    let mut parts = value.split('-');
    let year = parts.next()?.parse::<i64>().ok()?;
    let month = parts.next()?.parse::<i64>().ok()?;
    let day = parts.next()?.parse::<i64>().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let adjusted_year = year - i64::from(month <= 2);
    let era = if adjusted_year >= 0 {
        adjusted_year / 400
    } else {
        (adjusted_year - 399) / 400
    };
    let year_of_era = adjusted_year - era * 400;
    let adjusted_month = month + if month > 2 { -3 } else { 9 };
    let day_of_year = (153 * adjusted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146097 + day_of_era - 719468;
    u64::try_from(days).ok().map(|days| days * 86_400)
}

fn unknown_progress() -> ReadingProgress {
    ReadingProgress {
        state: ProgressState::Unknown,
        percent: None,
        last_read_unix: None,
        partial_md5: None,
    }
}
