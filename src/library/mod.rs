use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub mod catalog;
pub mod covers;
pub mod duplicates;
pub mod files;
pub mod fingerprint;
pub mod import;
pub mod integrity;
pub mod md5;
pub mod metadata;
pub mod migrate;
pub mod news;
pub mod overrides;
pub mod pages;
pub mod reader;
pub mod roots;
pub mod scanner;
pub mod shelves;
pub mod storage;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RootKind {
    Local,
    External,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryRoot {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub kind: RootKind,
}

impl LibraryRoot {
    pub fn from_path(path: PathBuf, kind: RootKind) -> Self {
        let id = path.to_string_lossy().into_owned();
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("Bibliothèque")
            .to_owned();
        Self {
            id,
            name,
            path,
            kind,
        }
    }
}
