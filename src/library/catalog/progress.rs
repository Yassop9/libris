use super::BookCopy;
use crate::device::progress::{ProgressState, ReadingProgress};
use std::collections::HashMap;

pub(super) fn prefer_progress(current: &ReadingProgress, candidate: &ReadingProgress) -> bool {
    if current.state == ProgressState::Unknown && candidate.state != ProgressState::Unknown {
        return true;
    }
    candidate.last_read_unix.unwrap_or_default() > current.last_read_unix.unwrap_or_default()
}

pub(super) fn aggregate_progress(copies: &[BookCopy]) -> Option<ReadingProgress> {
    let mut progress_by_content = HashMap::new();
    for copy in copies {
        if let Some(progress) = &copy.progress {
            match progress_by_content.get(&copy.content_id) {
                Some(current) if !prefer_progress(current, progress) => {}
                _ => {
                    progress_by_content.insert(copy.content_id.clone(), progress.clone());
                }
            }
        }
    }
    if progress_by_content.is_empty() {
        return None;
    }
    let last_read_unix = progress_by_content
        .values()
        .filter_map(|progress| progress.last_read_unix)
        .max();
    // Volumes without a known state (local-only copies, hash-mode metadata) must not hide
    // the progress of the volumes KOReader does know about.
    let progresses: Vec<_> = progress_by_content
        .values()
        .filter(|progress| progress.state != ProgressState::Unknown)
        .collect();
    if progresses.is_empty() {
        return Some(ReadingProgress {
            state: ProgressState::Unknown,
            percent: None,
            last_read_unix,
            partial_md5: None,
        });
    }

    let state = if progresses
        .iter()
        .all(|progress| progress.state == ProgressState::Finished)
    {
        ProgressState::Finished
    } else if progresses
        .iter()
        .all(|progress| progress.state == ProgressState::Unread)
    {
        ProgressState::Unread
    } else {
        ProgressState::Reading
    };
    let percent = progresses
        .iter()
        .filter_map(|progress| progress.percent)
        .sum::<f64>()
        / progresses.len() as f64;
    Some(ReadingProgress {
        state,
        percent: Some(percent),
        last_read_unix,
        partial_md5: None,
    })
}
