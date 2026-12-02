use super::Work;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default)]
pub struct Candidate {
    pub id: String,
    pub title: String,
    pub anilist_id: Option<i64>,
    pub mal_id: Option<i64>,
    pub source_id: Option<String>,
    pub source_url: Option<String>,
}

/// work id -> Some(candidate id) = lien choisi ; None = « pas la même œuvre » (aucune suggestion).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UserLinks(pub BTreeMap<String, Option<String>>);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchKind {
    UserLink,
    TrackerId,
    SourceUrl,
    /// À confirmer par l'utilisateur : jamais appliqué automatiquement.
    Suggestion,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Match {
    pub work_id: String,
    pub candidate_id: String,
    pub kind: MatchKind,
}

pub fn match_works(works: &[Work], candidates: &[Candidate], links: &UserLinks) -> Vec<Match> {
    works
        .iter()
        .filter_map(|work| match_one(work, candidates, links))
        .collect()
}

fn match_one(work: &Work, candidates: &[Candidate], links: &UserLinks) -> Option<Match> {
    let found = |candidate: &Candidate, kind| Match {
        work_id: work.id.clone(),
        candidate_id: candidate.id.clone(),
        kind,
    };
    match links.0.get(&work.id) {
        Some(None) => return None,
        Some(Some(id)) => {
            if let Some(candidate) = candidates.iter().find(|c| &c.id == id) {
                return Some(found(candidate, MatchKind::UserLink));
            }
        }
        None => {}
    }
    if let Some(c) = candidates.iter().find(|c| same_tracker(work, c)) {
        return Some(found(c, MatchKind::TrackerId));
    }
    if let Some(c) = candidates.iter().find(|c| same_source_url(work, c)) {
        return Some(found(c, MatchKind::SourceUrl));
    }
    let best = candidates
        .iter()
        .map(|c| (similarity(&work.title, &c.title), c))
        .filter(|(score, _)| *score >= 0.8)
        .max_by(|a, b| a.0.total_cmp(&b.0))?;
    Some(found(best.1, MatchKind::Suggestion))
}

fn same_tracker(work: &Work, candidate: &Candidate) -> bool {
    let eq = |a: Option<i64>, b: Option<i64>| a.is_some() && a == b;
    eq(work.anilist_id, candidate.anilist_id) || eq(work.mal_id, candidate.mal_id)
}

fn same_source_url(work: &Work, candidate: &Candidate) -> bool {
    candidate.source_url.as_deref() == Some(work.url.as_str())
        && candidate
            .source_id
            .as_deref()
            .is_none_or(|id| id == work.source_id)
}

fn tokens(title: &str) -> BTreeSet<String> {
    title
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect()
}

/// Jaccard on word sets: cheap and enough for a suggestion the user confirms.
fn similarity(left: &str, right: &str) -> f64 {
    let (a, b) = (tokens(left), tokens(right));
    let union = a.union(&b).count();
    if union == 0 {
        return 0.0;
    }
    a.intersection(&b).count() as f64 / union as f64
}
