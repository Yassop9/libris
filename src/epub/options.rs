//! User-tunable corrections of the EPUB optimisation (the profiles of the Python tool).
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Spaces {
    /// Only blanks that are certainly layout artefacts (edges, around images and titles, page-long runs).
    Certains,
    /// Plus systematic conversion artefacts (a blank between nearly every paragraph).
    Adaptatif,
    /// Plus every isolated blank, scene changes included.
    Tous,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub spaces: Spaces,
    pub trailing_br: bool,
    pub images: bool,
    /// `None` leaves the image height alone; otherwise one of [`MAX_HEIGHTS`].
    pub max_height: Option<String>,
    pub body_margins: bool,
}

pub const MAX_HEIGHTS: [&str; 3] = ["82vh", "90vh", "96vh"];

/// `(id, display name)`.
pub const PROFILES: [(&str, &str); 3] = [
    ("equilibre", "Équilibré"),
    ("illustrations", "Illustrations en grand"),
    (
        "conservateur",
        "Conservateur (anomalies certaines seulement)",
    ),
];

impl Default for Options {
    fn default() -> Self {
        profile("equilibre").unwrap_or_else(|| unreachable!())
    }
}

pub fn profile(id: &str) -> Option<Options> {
    let (spaces, trailing_br, max_height, body_margins) = match id {
        "equilibre" => (Spaces::Adaptatif, true, Some("82vh"), true),
        "illustrations" => (Spaces::Adaptatif, true, Some("96vh"), true),
        "conservateur" => (Spaces::Certains, false, None, false),
        _ => return None,
    };
    Some(Options {
        spaces,
        trailing_br,
        images: true,
        max_height: max_height.map(str::to_owned),
        body_margins,
    })
}

impl Options {
    pub fn validate(&self) -> Result<(), String> {
        match &self.max_height {
            Some(h) if !MAX_HEIGHTS.contains(&h.as_str()) => {
                Err(format!("Hauteur maximale inconnue : {h}"))
            }
            _ => Ok(()),
        }
    }

    /// Preset matching these options, or "personnalise".
    pub fn profile_id(&self) -> &'static str {
        PROFILES
            .iter()
            .find(|(id, _)| profile(id).as_ref() == Some(self))
            .map_or("personnalise", |(id, _)| id)
    }
}

/// Stored in the app config.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Optimise EPUB files automatically when they are sent to the reader.
    pub auto: bool,
    pub options: Options,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            auto: true,
            options: Options::default(),
        }
    }
}
