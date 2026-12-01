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
