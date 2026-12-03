//! Runtime lookup of the files shipped with the app (web UI, light-novel engine).
//! A released binary must never depend on the machine it was built on.
use std::path::{Path, PathBuf};

/// Candidate folders, best first: env override, next to the executable, macOS bundle,
/// then (debug builds only) the source tree.
fn candidates(
    env_var: &str,
    exe_dir: Option<&Path>,
    next_to_exe: &str,
    bundle: &str,
    dev: &str,
) -> Vec<PathBuf> {
    let mut c: Vec<PathBuf> = Vec::new();
    c.extend(std::env::var_os(env_var).map(PathBuf::from));
    if let Some(dir) = exe_dir {
        c.push(dir.join(next_to_exe));
        c.push(dir.join("../Resources").join(bundle));
    }
    #[cfg(debug_assertions)]
    c.push(Path::new(env!("CARGO_MANIFEST_DIR")).join(dev));
    #[cfg(not(debug_assertions))]
    let _ = dev;
    c
}

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()?
        .parent()
        .map(Path::to_path_buf)
}

fn first_with(c: Vec<PathBuf>, marker: &str) -> Option<PathBuf> {
    c.into_iter().find(|p| p.join(marker).is_file())
}

/// Web UI folder (contains `index.html`), or a French error.
pub fn ui_dir() -> Result<PathBuf, String> {
    first_with(
        candidates("LIBRIS_UI_DIR", exe_dir().as_deref(), "ui", "ui", "ui"),
        "index.html",
    )
    .ok_or_else(|| {
        "Interface introuvable : le dossier « ui » doit se trouver à côté de l’application \
         (ou être indiqué par LIBRIS_UI_DIR). Réinstalle Libris."
            .into()
    })
}

/// Folder of the user documentation (`GUIDE.md`…) shown by the help center, if shipped.
pub fn docs_dir() -> Option<PathBuf> {
    first_with(
        candidates(
            "LIBRIS_DOCS_DIR",
            exe_dir().as_deref(),
            "docs",
            "docs",
            "docs",
        ),
        "GUIDE.md",
    )
}

/// Light-novel engine folder. When nothing is installed, returns the first candidate so the
/// "dependencies missing" hint still names a sensible path.
pub fn lnreader_dir() -> PathBuf {
    let c = candidates(
        "LIBRIS_LNREADER_DIR",
        exe_dir().as_deref(),
        // Windows installer and portable zip ship it as `lnreader\` next to libris.exe.
        "lnreader",
        "lnreader",
        "tools/lnreader",
    );
    // An explicit override wins even when incomplete: hints then show the user's own path.
    if std::env::var_os("LIBRIS_LNREADER_DIR").is_some() {
        return c[0].clone();
    }
    first_with(c.clone(), "engine.js")
        .or_else(|| c.into_iter().next())
        .unwrap_or_else(|| PathBuf::from("tools/lnreader"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exe_dir_beats_bundle_and_marker_file_decides() {
        let tmp = std::env::temp_dir().join(format!("libris-res-{}", std::process::id()));
        let exe = tmp.join("MacOS");
        std::fs::create_dir_all(exe.join("ui")).unwrap();
        std::fs::create_dir_all(tmp.join("Resources/ui")).unwrap();
        let c = candidates("LIBRIS_TEST_UNSET", Some(&exe), "ui", "ui", "ui");
        assert_eq!(c[0], exe.join("ui"));
        assert_eq!(c[1], exe.join("../Resources/ui"));
        let only_ours = |c: &[PathBuf]| first_with(c[..2].to_vec(), "index.html");
        assert_eq!(only_ours(&c), None); // empty folders are skipped
        std::fs::write(tmp.join("Resources/ui/index.html"), "x").unwrap();
        assert_eq!(only_ours(&c), Some(exe.join("../Resources/ui")));
        std::fs::write(exe.join("ui/index.html"), "x").unwrap();
        assert_eq!(only_ours(&c), Some(exe.join("ui")));
        let _ = std::fs::remove_dir_all(tmp);
    }

    #[test]
    fn env_override_comes_first() {
        std::env::set_var("LIBRIS_TEST_OVERRIDE", "/somewhere");
        let c = candidates("LIBRIS_TEST_OVERRIDE", None, "ui", "ui", "ui");
        std::env::remove_var("LIBRIS_TEST_OVERRIDE");
        assert_eq!(c[0], PathBuf::from("/somewhere"));
    }

    #[test]
    #[cfg(debug_assertions)]
    fn debug_builds_fall_back_to_the_source_tree() {
        assert!(candidates("LIBRIS_TEST_UNSET", None, "ui", "ui", "ui")
            .last()
            .unwrap()
            .ends_with("ui"));
    }
}
