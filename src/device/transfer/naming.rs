//! Destination layout and FAT32-safe names, ported from the Python tool (`propre`, `numero`, `nom_roman`).

use super::{ItemKind, TransferItem};
use std::path::PathBuf;

const MAX_STEM: usize = 180;

/// FAT32 rejects `\ / : * ? " < > |`, control chars, and trailing dots/spaces.
pub fn sanitize(name: &str) -> String {
    let spaced: String = name
        .chars()
        .map(|c| {
            if "\\/:*?\"<>|".contains(c) || c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect();
    let joined = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = joined.trim_matches(|c| c == '.' || c == ' ');
    if trimmed.is_empty() {
        "Sans titre".into()
    } else {
        trimmed.into()
    }
}

/// "12" -> "012", "7,50" -> "007.5"; anything non-numeric is kept sanitized.
pub(crate) fn volume_number(raw: &str) -> String {
    let raw = raw.trim();
    let (int, dec) = raw.split_once(['.', ',']).unwrap_or((raw, ""));
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    match int.parse::<u32>() {
        Ok(n) if digits(int) && digits(dec) => {
            let dec = dec.trim_end_matches('0');
            if dec.is_empty() {
                format!("{n:03}")
            } else {
                format!("{n:03}.{dec}")
            }
        }
        _ => sanitize(raw),
    }
}

pub(crate) fn key(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Path of the file relative to the device root.
pub fn dest_relative(item: &TransferItem) -> PathBuf {
    let ext = item
        .source
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy().to_lowercase()))
        .unwrap_or_default();
    let title = sanitize(&item.title);
    let series = item
        .series
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(sanitize);
    let volume = item
        .volume
        .as_deref()
        .filter(|v| !v.trim().is_empty())
        .map(volume_number);
    let (dir, stem): (PathBuf, String) = match (item.kind, series, volume) {
        (ItemKind::Manga, Some(s), Some(v)) => (
            ["Livres", "Mangas", &s].iter().collect(),
            format!("{s} - T{v}"),
        ),
        (ItemKind::Manga, Some(s), None) => (["Livres", "Mangas", &s].iter().collect(), title),
        (ItemKind::Manga, None, _) => {
            (["Livres", "Mangas", &title].iter().collect(), title.clone())
        }
        (ItemKind::Novel, Some(s), Some(v)) => {
            let suffix = if key(&title) == key(&s) {
                String::new()
            } else {
                format!(" - {title}")
            };
            (
                ["Livres", "Romans", &s].iter().collect(),
                format!("{s} - T{v}{suffix}"),
            )
        }
        (ItemKind::Novel, _, _) => (["Livres", "Romans"].iter().collect(), title),
        (ItemKind::Other, _, _) => (PathBuf::from("Livres"), title),
    };
    let stem: String = stem.chars().take(MAX_STEM).collect();
    dir.join(format!("{}{ext}", sanitize(&stem)))
}
