//! File naming, following the old Gestionnaire (`<Série>/<Série> - T007 - <Titre>.epub`), filed under
//! `Light Novels/` because that folder name is what the Libris catalog recognises as light novels.

use std::path::PathBuf;

pub const SERIES_FOLDER: &str = "Light Novels";

/// Makes a string safe as a file name: forbidden characters become spaces, whitespace collapses, edges trimmed.
pub fn safe_name(s: &str) -> String {
    let spaced: String = s
        .chars()
        .map(|c| {
            if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect();
    let n = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    let n = n.trim_matches(|c| c == ' ' || c == '.');
    if n.is_empty() {
        "Sans titre".into()
    } else {
        n.to_string()
    }
}

/// `[1,2,3,7]` -> `Chapitres 1-3, 7`; a single range reads `Chapitres 1 à 4`. Indices start at 1.
pub fn chapters_label(indices: &[usize]) -> String {
    let mut sorted = indices.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for i in sorted.iter().copied() {
        match ranges.last_mut() {
            Some((_, end)) if *end + 1 == i => *end = i,
            _ => ranges.push((i, i)),
        }
    }
    let single = ranges.len() == 1;
    let txt = ranges
        .iter()
        .map(|&(a, b)| match (a == b, single) {
            (true, _) => a.to_string(),
            (false, true) => format!("{a} à {b}"),
            (false, false) => format!("{a}-{b}"),
        })
        .collect::<Vec<_>>()
        .join(", ");
    let txt = if txt.chars().count() < 80 {
        txt
    } else {
        format!("{}…", txt.chars().take(77).collect::<String>())
    };
    format!(
        "{} {txt}",
        if sorted.len() == 1 {
            "Chapitre"
        } else {
            "Chapitres"
        }
    )
}

/// Relative library path of an exported EPUB. The title is omitted when it only repeats the series name.
pub fn library_relative_path(series: &str, index: u32, title: &str) -> PathBuf {
    let key = |s: &str| {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    let suffix = if title.trim().is_empty() || key(title) == key(series) {
        String::new()
    } else {
        format!(" - {title}")
    };
    let stem: String = safe_name(&format!("{series} - T{index:03}{suffix}"))
        .chars()
        .take(180)
        .collect();
    PathBuf::from(SERIES_FOLDER)
        .join(safe_name(series))
        .join(format!("{stem}.epub"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(chapters_label(&[5]), "Chapitre 5");
        assert_eq!(chapters_label(&[1, 2, 3, 4]), "Chapitres 1 à 4");
        assert_eq!(chapters_label(&[7, 1, 2, 3, 7]), "Chapitres 1-3, 7");
    }

    #[test]
    fn library_path_matches_old_convention() {
        let p = library_relative_path("Re:Zero / Histoire", 7, "Chapitres 7 à 9");
        assert_eq!(
            p,
            PathBuf::from(
                "Light Novels/Re Zero Histoire/Re Zero Histoire - T007 - Chapitres 7 à 9.epub"
            )
        );
        let p = library_relative_path("Overlord", 1, "overlord");
        assert_eq!(
            p,
            PathBuf::from("Light Novels/Overlord/Overlord - T001.epub")
        );
        assert_eq!(safe_name("../.."), "Sans titre");
    }
}
