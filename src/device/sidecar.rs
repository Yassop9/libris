//! KOReader reading-progress sidecars (`.sdr` folders) on the reader, in its three storage modes:
//! next to the book (`doc`), under `docsettings` (`dir`) or under the book's fingerprint (`hash`).
use super::progress;
use crate::library::fingerprint::koreader_partial_md5;
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Doc,
    Dir,
    Hash,
}

impl Mode {
    pub fn parse(name: &str) -> Option<Mode> {
        match name {
            "doc" => Some(Mode::Doc),
            "dir" => Some(Mode::Dir),
            "hash" => Some(Mode::Hash),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Mode::Doc => "doc",
            Mode::Dir => "dir",
            Mode::Hash => "hash",
        }
    }
}

pub fn koreader(mount: &Path) -> PathBuf {
    mount.join("applications/koreader")
}

/// KOReader's own default is `doc` when the setting is absent.
pub fn current_mode(mount: &Path) -> Mode {
    progress::metadata_folder_mode(&koreader(mount))
        .ok()
        .flatten()
        .and_then(|name| Mode::parse(&name))
        .unwrap_or(Mode::Doc)
}

pub fn md5_of(mount: &Path, book: &Path) -> Option<String> {
    koreader_partial_md5(&mount.join(book)).ok()
}

/// Where KOReader keeps (or would keep) the sidecar of `book` in `mode`. `hash` needs the fingerprint.
pub fn sdr_path(mount: &Path, mode: Mode, book: &Path, md5: Option<&str>) -> Option<PathBuf> {
    match mode {
        Mode::Doc => Some(mount.join(book).with_extension("sdr")),
        Mode::Dir => Some(
            koreader(mount)
                .join("docsettings/mnt/ext1")
                .join(book)
                .with_extension("sdr"),
        ),
        Mode::Hash => md5.filter(|m| m.len() > 2).map(|m| {
            koreader(mount)
                .join("hashdocsettings")
                .join(&m[..2])
                .join(format!("{m}.sdr"))
        }),
    }
}

/// Every sidecar of `book` that exists, whatever the current mode.
pub fn existing(mount: &Path, book: &Path, md5: Option<&str>) -> Vec<(Mode, PathBuf)> {
    [Mode::Doc, Mode::Dir, Mode::Hash]
        .into_iter()
        .filter_map(|m| Some((m, sdr_path(mount, m, book, md5)?)))
        .filter(|(_, p)| p.is_dir())
        .collect()
}

/// `metadata.<ext>.lua` files of a sidecar (KOReader's plain-text Lua, never evaluated here).
pub fn metadata_files(sdr: &Path) -> Vec<PathBuf> {
    fs::read_dir(sdr)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("metadata.") && n.ends_with(".lua"))
        })
        .collect()
}

pub fn xpointers(sdr: &Path) -> Vec<String> {
    let mut found = vec![];
    for file in metadata_files(sdr) {
        let text = fs::read_to_string(file).unwrap_or_default();
        let mut rest = text.as_str();
        while let Some(i) = rest.find("\"/body/DocFragment[") {
            let after = &rest[i + 1..];
            let Some(end) = after.find('"') else { break };
            let value = after[..end].to_string();
            if !found.contains(&value) {
                found.push(value);
            }
            rest = &after[end + 1..];
        }
    }
    found
}

/// Replaces quoted Lua strings in one pass (so chained mappings cannot collide).
fn remap(text: &str, map: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('"') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let Some(end) = after.find('"') else {
            out.push_str(&rest[i..]);
            return out;
        };
        let value = &after[..end];
        out.push('"');
        out.push_str(map.get(value).map_or(value, String::as_str));
        out.push('"');
        rest = &after[end + 1..];
    }
    out + rest
}

/// Rewrites quoted values (positions, fingerprint) in the sidecar's metadata files, atomically.
pub fn rewrite(sdr: &Path, map: &HashMap<String, String>) -> io::Result<usize> {
    let mut changed = 0;
    for file in metadata_files(sdr) {
        let text = fs::read_to_string(&file)?;
        let new = remap(&text, map);
        if new != text {
            let tmp = file.with_extension("lua.tmp");
            fs::write(&tmp, new)?;
            fs::rename(&tmp, &file)?;
            changed += 1;
        }
    }
    Ok(changed)
}

/// Recursive copy (used to back sidecars up before touching them).
pub fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Moves a sidecar folder without ever overwriting another one.
pub fn move_sdr(from: &Path, to: &Path) -> Result<(), String> {
    if to.exists() {
        return Err("une progression existe déjà à destination".into());
    }
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    fs::rename(from, to).map_err(|e| e.to_string())
}

/// Removes now-empty folders left under `docsettings`/`hashdocsettings` after a move.
pub fn prune_empty(mount: &Path, mut dir: &Path) {
    let ko = koreader(mount);
    while dir.starts_with(ko.join("docsettings")) || dir.starts_with(ko.join("hashdocsettings")) {
        if dir == ko.join("docsettings") || dir == ko.join("hashdocsettings") {
            break;
        }
        if fs::remove_dir(dir).is_err() {
            break;
        }
        match dir.parent() {
            Some(p) => dir = p,
            None => break,
        }
    }
}

/// Folder where this operation's backups and replaced files go.
pub fn aside_dir(mount: &Path, stamp: &str) -> PathBuf {
    mount.join("Libris/mis-de-cote").join(stamp)
}

/// Copies `path` (file or folder) into the aside folder, mirroring its place on the reader.
pub fn backup_into_aside(mount: &Path, path: &Path, stamp: &str) -> Result<(), String> {
    let rel = path.strip_prefix(mount).map_err(|e| e.to_string())?;
    let target = aside_dir(mount, stamp).join(rel);
    if target.exists() {
        return Ok(()); // already saved for this operation
    }
    if path.is_dir() {
        copy_tree(path, &target).map_err(|e| e.to_string())
    } else {
        if let Some(dir) = target.parent() {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        fs::copy(path, &target)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

/// Switches KOReader's `document_metadata_folder` (the previous file is backed up first).
pub fn write_mode(mount: &Path, mode: Mode, stamp: &str) -> Result<(), String> {
    let file = koreader(mount).join("settings.reader.lua");
    let text = fs::read_to_string(&file)
        .map_err(|_| "KOReader n’a pas encore créé ses réglages sur la liseuse.".to_string())?;
    backup_into_aside(mount, &file, stamp)?;
    let line = format!("[\"document_metadata_folder\"] = \"{}\",", mode.name());
    let mut replaced = false;
    let mut lines: Vec<String> = text
        .lines()
        .map(|l| {
            if l.contains("[\"document_metadata_folder\"]") {
                replaced = true;
                format!("{}{line}", &l[..l.len() - l.trim_start().len()])
            } else {
                l.to_string()
            }
        })
        .collect();
    if !replaced {
        // After the opening `{` of the returned table.
        let at = lines
            .iter()
            .position(|l| l.trim_end().ends_with('{'))
            .map_or(1, |i| i + 1);
        lines.insert(at.min(lines.len()), format!("    {line}"));
    }
    let tmp = file.with_extension("lua.tmp");
    fs::write(&tmp, lines.join("\n") + "\n").map_err(|e| e.to_string())?;
    fs::rename(&tmp, &file).map_err(|e| e.to_string())
}
