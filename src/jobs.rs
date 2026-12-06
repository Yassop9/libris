//! Background jobs kept in memory: per-file progress, polled by the UI, cancelled cooperatively.
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// Finished jobs kept for the "recent transfers" list.
const KEEP_FINISHED: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileState {
    Pending,
    Running,
    Done,
    Skipped,
    Error,
    Cancelled,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileProgress {
    pub name: String,
    pub state: FileState,
    pub message: String,
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub destination: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Running,
    Done,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub state: JobState,
    pub cancel_requested: bool,
    pub started: u64,
    pub finished: Option<u64>,
    pub error: Option<String>,
    pub files: Vec<FileProgress>,
}

pub struct Job {
    id: String,
    kind: String,
    title: String,
    started: u64,
    cancel: AtomicBool,
    inner: Mutex<Inner>,
}

struct Inner {
    state: JobState,
    finished: Option<u64>,
    error: Option<String>,
    files: Vec<FileProgress>,
}

static JOBS: Mutex<Vec<Arc<Job>>> = Mutex::new(Vec::new());

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// Registers a job whose files are `(name, size)`; the caller runs it on its own thread.
pub fn start(kind: &str, title: &str, files: Vec<(String, u64)>) -> Arc<Job> {
    let job = Arc::new(Job {
        id: crate::store::new_id(),
        kind: kind.into(),
        title: title.into(),
        started: crate::store::now_secs(),
        cancel: AtomicBool::new(false),
        inner: Mutex::new(Inner {
            state: JobState::Running,
            finished: None,
            error: None,
            files: files
                .into_iter()
                .map(|(name, total_bytes)| FileProgress {
                    name,
                    state: FileState::Pending,
                    message: String::new(),
                    done_bytes: 0,
                    total_bytes,
                    destination: None,
                })
                .collect(),
        }),
    });
    let mut all = lock(&JOBS);
    all.push(job.clone());
    let finished = all
        .iter()
        .filter(|j| lock(&j.inner).finished.is_some())
        .count();
    if finished > KEEP_FINISHED {
        let mut drop_n = finished - KEEP_FINISHED;
        all.retain(|j| {
            let old = drop_n > 0 && lock(&j.inner).finished.is_some();
            if old {
                drop_n -= 1;
            }
            !old
        });
    }
    job
}

impl Job {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// The flag "Annuler" sets, for work that polls an `AtomicBool` itself.
    pub fn cancel_flag(&self) -> &AtomicBool {
        &self.cancel
    }

    pub fn update(&self, index: usize, change: impl FnOnce(&mut FileProgress)) {
        if let Some(file) = lock(&self.inner).files.get_mut(index) {
            change(file);
        }
    }

    /// Marks every file still pending as cancelled.
    pub fn cancel_pending(&self) {
        for f in &mut lock(&self.inner).files {
            if f.state == FileState::Pending {
                f.state = FileState::Cancelled;
                f.message = "Annulé".into();
            }
        }
    }

    pub fn finish(&self, error: Option<String>) {
        let mut inner = lock(&self.inner);
        inner.state = match (&error, self.cancelled()) {
            (Some(_), _) => JobState::Failed,
            (None, true) => JobState::Cancelled,
            (None, false) => JobState::Done,
        };
        inner.error = error;
        inner.finished = Some(crate::store::now_secs());
    }

    pub fn snapshot(&self) -> Snapshot {
        let inner = lock(&self.inner);
        Snapshot {
            id: self.id.clone(),
            kind: self.kind.clone(),
            title: self.title.clone(),
            state: inner.state,
            cancel_requested: self.cancelled(),
            started: self.started,
            finished: inner.finished,
            error: inner.error.clone(),
            files: inner.files.clone(),
        }
    }
}

/// Newest first.
pub fn list() -> Vec<Snapshot> {
    lock(&JOBS).iter().rev().map(|j| j.snapshot()).collect()
}

/// False when the job does not exist or already ended.
pub fn cancel(id: &str) -> bool {
    let all = lock(&JOBS);
    match all.iter().find(|j| j.id == id) {
        Some(j) if lock(&j.inner).finished.is_none() => {
            j.cancel.store(true, Ordering::Relaxed);
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_files_and_cancellation() {
        let job = start("test", "T", vec![("a".into(), 10), ("b".into(), 5)]);
        job.update(0, |f| f.state = FileState::Done);
        assert!(cancel(job.id()));
        assert!(job.cancelled());
        job.cancel_pending();
        job.finish(None);
        let s = job.snapshot();
        assert_eq!(s.state, JobState::Cancelled);
        assert_eq!(s.files[0].state, FileState::Done);
        assert_eq!(s.files[1].state, FileState::Cancelled);
        assert!(!cancel(job.id()), "a finished job cannot be cancelled");
        assert!(list().iter().any(|j| j.id == s.id));
    }
}
