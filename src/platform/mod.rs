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

/// Creates a PDF thumbnail with the native macOS Quick Look tool when available.
/// The caller owns `output_dir` and is responsible for removing it afterward.
pub fn pdf_thumbnail(
    source: &std::path::Path,
    output_dir: &std::path::Path,
) -> io::Result<Option<PathBuf>> {
    #[cfg(target_os = "macos")]
    {
        use std::process::{Command, Stdio};
        use std::thread;
        use std::time::{Duration, Instant};

        let mut child = Command::new("qlmanage")
            .args(["-t", "-s", "512", "-o"])
            .arg(output_dir)
            .arg(source)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let deadline = Instant::now() + Duration::from_secs(60);
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Ok(None);
            }
            thread::sleep(Duration::from_millis(100));
        };
        if !status.success() {
            return Ok(None);
        }
        let mut thumbnails: Vec<_> = std::fs::read_dir(output_dir)?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().and_then(|value| value.to_str()) == Some("png"))
            .collect();
        thumbnails.sort();
        return Ok(thumbnails.into_iter().next());
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = (source, output_dir);
        Ok(None)
    }
}
