#[cfg(target_os = "macos")]
pub mod macos_app;

use std::io;
use std::path::PathBuf;
use std::process::Command;

pub fn choose_folder() -> io::Result<Option<PathBuf>> {
    #[cfg(target_os = "macos")]
    let output = Command::new("osascript")
        .args([
            "-e",
            "POSIX path of (choose folder with prompt \"Choisis un dossier pour Libris\")",
        ])
        .output()?;

    #[cfg(target_os = "windows")]
    let output = Command::new("powershell")
        .args([
            "-NoProfile",
            "-STA",
            "-Command",
            "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.FolderBrowserDialog; if ($d.ShowDialog() -eq 'OK') { $d.SelectedPath }",
        ])
        .output()?;

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    return Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "La sélection native de dossier n’est pas encore prise en charge sur ce système.",
    ));

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        if !output.status.success() {
            return Ok(None);
        }
        let selected = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        Ok((!selected.is_empty()).then(|| PathBuf::from(selected)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenMode {
    /// Default application for a file, file manager for a folder.
    Open,
    /// Show the item selected in Finder / Explorer.
    Reveal,
}

/// Program and arguments that open or reveal `path` on this system.
pub fn open_command(
    mode: OpenMode,
    path: &std::path::Path,
) -> (&'static str, Vec<std::ffi::OsString>) {
    use std::ffi::OsString;
    if cfg!(target_os = "macos") {
        let mut args = Vec::new();
        if mode == OpenMode::Reveal {
            args.push(OsString::from("-R"));
        }
        args.push(path.as_os_str().to_owned());
        ("open", args)
    } else if cfg!(windows) {
        let arg = match mode {
            OpenMode::Open => path.as_os_str().to_owned(),
            OpenMode::Reveal => {
                let mut arg = OsString::from("/select,");
                arg.push(path);
                arg
            }
        };
        ("explorer", vec![arg])
    } else {
        let target = match mode {
            OpenMode::Reveal => path.parent().unwrap_or(path),
            OpenMode::Open => path,
        };
        ("xdg-open", vec![target.as_os_str().to_owned()])
    }
}

/// Opens `path` with the system; the caller has already confined it to a known folder.
pub fn open_path(mode: OpenMode, path: &std::path::Path) -> Result<(), String> {
    let (program, args) = open_command(mode, path);
    let status = Command::new(program)
        .args(args)
        .status()
        .map_err(|error| format!("Impossible de lancer « {program} » : {error}"))?;
    // explorer.exe reports 1 even when it worked.
    if status.success() || cfg!(windows) {
        Ok(())
    } else {
        Err("Le système n’a pas pu ouvrir cet élément (aucune application associée ?).".into())
    }
}

/// Sends `path` to the system trash/recycle bin so it can be put back. Never deletes for good:
/// when no trash is available the call fails and the file stays where it is.
pub fn move_to_trash(path: &std::path::Path) -> Result<(), String> {
    let output = if cfg!(target_os = "macos") {
        let native = std::path::Path::new("/usr/bin/trash");
        if native.exists() {
            Command::new(native).arg(path).output()
        } else {
            // Finder keeps « Put Back » working and handles external volumes' own trash.
            Command::new("osascript")
                .args(["-e", "on run argv", "-e", "tell application \"Finder\" to delete (POSIX file (item 1 of argv) as alias)", "-e", "end run"])
                .arg(path)
                .output()
        }
    } else if cfg!(windows) {
        // Removable and network drives have no recycle bin: Windows would delete for good, so refuse.
        let call = if path.is_dir() { "DeleteDirectory" } else { "DeleteFile" };
        let script = format!("$p = $env:LIBRIS_TRASH_PATH; if ((New-Object System.IO.DriveInfo ([System.IO.Path]::GetPathRoot($p))).DriveType -ne 'Fixed') {{ [Console]::Error.WriteLine('Ce disque n''a pas de Corbeille.'); exit 1 }}; Add-Type -AssemblyName Microsoft.VisualBasic; [Microsoft.VisualBasic.FileIO.FileSystem]::{call}($p, 'OnlyErrorDialogs', 'SendToRecycleBin', 'ThrowException')");
        Command::new("powershell")
            .args(["-NoProfile", "-Command", &script])
            .env("LIBRIS_TRASH_PATH", path)
            .output()
    } else {
        Command::new("gio").arg("trash").arg(path).output()
    }
    .map_err(|error| format!("Corbeille indisponible : {error}"))?;
    if output.status.success() && !path.exists() {
        Ok(())
    } else {
        Err(format!(
            "Corbeille impossible (volume sans corbeille ?), le fichier n’a pas été touché. {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

/// Creates a PDF thumbnail with the native macOS Quick Look tool when available.
/// The caller owns `output_dir` and is responsible for removing it afterward.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // only covers.rs on macOS calls it
pub fn pdf_thumbnail(
    source: &std::path::Path,
    output_dir: &std::path::Path,
) -> io::Result<Option<PathBuf>> {
    #[cfg(target_os = "macos")]
    {
        use std::process::{Command, Stdio};
        use std::thread;
        use std::time::{Duration, Instant};

        if let Ok(mut child) = Command::new("qlmanage")
            .args(["-t", "-s", "512", "-o"])
            .arg(output_dir)
            .arg(source)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            let deadline = Instant::now() + Duration::from_secs(10);
            let status = loop {
                match child.try_wait() {
                    Ok(Some(status)) => break Some(status),
                    Err(_) => {
                        let _ = child.kill();
                        let _ = child.wait();
                        break None;
                    }
                    _ if Instant::now() >= deadline => {
                        let _ = child.kill();
                        let _ = child.wait();
                        break None;
                    }
                    _ => thread::sleep(Duration::from_millis(100)),
                }
            };
            if status.is_some_and(|status| status.success()) {
                let mut thumbnails: Vec<_> = std::fs::read_dir(output_dir)?
                    .filter_map(Result::ok)
                    .map(|entry| entry.path())
                    .filter(|path| path.extension().and_then(|value| value.to_str()) == Some("png"))
                    .collect();
                thumbnails.sort();
                if let Some(thumbnail) = thumbnails.into_iter().next() {
                    return Ok(Some(thumbnail));
                }
            }
        }

        let thumbnail = output_dir.join("cover.png");
        if Command::new("sips")
            .args(["-s", "format", "png"])
            .arg(source)
            .arg("--out")
            .arg(&thumbnail)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
            && std::fs::metadata(&thumbnail).is_ok_and(|metadata| metadata.len() > 8)
        {
            return Ok(Some(thumbnail));
        }
        Ok(None)
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = (source, output_dir);
        Ok(None)
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::pdf_thumbnail;
    use std::fs;
    use std::io::Write;
    use std::path::Path;

    fn minimal_pdf(path: &Path) {
        let content = b"BT /F1 24 Tf 20 100 Td (Libris) Tj ET";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".to_owned(),
            format!("<< /Length {} >>\nstream\n{}\nendstream", content.len(), String::from_utf8_lossy(content)),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        ];
        let mut bytes = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (index, object) in objects.iter().enumerate() {
            offsets.push(bytes.len());
            write!(bytes, "{} 0 obj\n{}\nendobj\n", index + 1, object).unwrap();
        }
        let xref = bytes.len();
        write!(
            bytes,
            "xref\n0 {}\n0000000000 65535 f \n",
            objects.len() + 1
        )
        .unwrap();
        for offset in offsets {
            writeln!(bytes, "{offset:010} 00000 n ").unwrap();
        }
        write!(
            bytes,
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF",
            objects.len() + 1
        )
        .unwrap();
        fs::write(path, bytes).unwrap();
    }

    #[test]
    fn renders_a_pdf_page_when_quick_look_is_unavailable() {
        let temp =
            std::env::temp_dir().join(format!("libris-pdf-thumbnail-{}", std::process::id()));
        fs::create_dir_all(&temp).unwrap();
        let source = temp.join("book.pdf");
        minimal_pdf(&source);

        let thumbnail = pdf_thumbnail(&source, &temp).unwrap().unwrap();

        assert!(thumbnail.is_file());
        assert_eq!(&fs::read(thumbnail).unwrap()[..8], b"\x89PNG\r\n\x1a\n");
        fs::remove_dir_all(temp).unwrap();
    }
}

/// `canonicalize` without Windows' `\\?\` prefix, so stored, shown and compared paths
/// all look like `C:\Users\…` (the prefix also confuses Explorer and PowerShell).
pub trait Canonical {
    fn canonical(&self) -> io::Result<PathBuf>;
}

impl<P: AsRef<std::path::Path>> Canonical for P {
    fn canonical(&self) -> io::Result<PathBuf> {
        let path = std::fs::canonicalize(self)?;
        Ok(strip_verbatim(path))
    }
}

/// The system curl, by absolute path so a program named curl elsewhere in PATH is never run.
/// Windows 10 (1803) and later ship it in System32.
pub fn curl() -> PathBuf {
    if cfg!(windows) {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        PathBuf::from(root).join(r"System32\curl.exe")
    } else {
        PathBuf::from("/usr/bin/curl")
    }
}

/// What a child started with `env_clear()` still needs: Windows sockets fail to start
/// without `SystemRoot`, so curl could not connect at all.
pub fn essential_env() -> Vec<(&'static str, std::ffi::OsString)> {
    if cfg!(windows) {
        std::env::var_os("SystemRoot")
            .map(|root| vec![("SystemRoot", root)])
            .unwrap_or_default()
    } else {
        Vec::new()
    }
}

/// A relative path as the UI and the API spell it: `/` between folders on every system.
pub fn slash_path(path: &std::path::Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.into_owned()
    }
}

fn strip_verbatim(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    // Only `\\?\C:\…` and short enough for the classic API; UNC and long paths keep the prefix.
    match text.strip_prefix(r"\\?\") {
        Some(rest)
            if rest.len() < 260
                && rest.as_bytes().get(1) == Some(&b':')
                && rest.as_bytes()[0].is_ascii_alphabetic() =>
        {
            PathBuf::from(rest)
        }
        _ => path,
    }
}

#[cfg(test)]
mod canonical_tests {
    use super::strip_verbatim;
    use std::path::PathBuf;

    #[test]
    fn drops_only_the_drive_verbatim_prefix() {
        let p = |s: &str| strip_verbatim(PathBuf::from(s));
        assert_eq!(p(r"\\?\C:\Users\a"), PathBuf::from(r"C:\Users\a"));
        assert_eq!(p(r"\\?\UNC\srv\share"), PathBuf::from(r"\\?\UNC\srv\share"));
        assert_eq!(p("/Users/a"), PathBuf::from("/Users/a"));
    }
}

#[cfg(test)]
mod open_tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn open_and_reveal_commands_match_the_system() {
        let (program, args) = open_command(OpenMode::Reveal, Path::new("/a/b.epub"));
        let args: Vec<_> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        if cfg!(target_os = "macos") {
            assert_eq!(
                (program, args),
                ("open", vec!["-R".to_owned(), "/a/b.epub".into()])
            );
        } else if cfg!(windows) {
            assert_eq!(
                (program, args),
                ("explorer", vec!["/select,/a/b.epub".to_owned()])
            );
        }
        let (_, args) = open_command(OpenMode::Open, Path::new("/a"));
        assert_eq!(args.len(), 1);
    }

    /// Real trash, so only run by hand: `cargo test real_trash -- --ignored`. Trashes a temp file
    /// this test creates, checks it left its folder, then removes the trashed copy by its name.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore]
    fn real_trash_takes_a_temp_file() {
        let name = format!("libris-trash-test-{}.txt", crate::store::new_id());
        let file = std::env::temp_dir().join(&name);
        std::fs::write(&file, b"x").unwrap();
        move_to_trash(&file).unwrap();
        assert!(!file.exists());
        let trashed = PathBuf::from(std::env::var("HOME").unwrap())
            .join(".Trash")
            .join(&name);
        assert!(
            trashed.is_file(),
            "the file must be recoverable from the trash"
        );
        std::fs::remove_file(trashed).unwrap();
    }
}
