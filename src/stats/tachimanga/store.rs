use super::{Backup, UserLinks, Work};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

/// Own file, never mixed with KOReader data.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Store {
    /// checksum -> created_at of the backup
    imported: BTreeMap<String, i64>,
    works: BTreeMap<String, StoredWork>,
    /// work id -> day -> max seconds seen
    days: BTreeMap<String, BTreeMap<String, u64>>,
    #[serde(default)]
    links: UserLinks,
    #[serde(default)]
    settings: Settings,
}

/// Tachimanga options kept with its data (so they travel in backups).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// Off: the history stays on disk but is left out of the statistics.
    #[serde(default = "enabled")]
    pub active: bool,
    /// Folder watched for `.tmb` backups (iCloud, a synced folder…).
    #[serde(default)]
    pub folder: Option<String>,
}

fn enabled() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            active: true,
            folder: None,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredWork {
    #[serde(flatten)]
    work: Work,
    /// created_at of the backup the metadata comes from (newest wins).
    from: i64,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct ImportReport {
    pub already_imported: bool,
    pub new_works: usize,
    /// Days added or raised by this backup.
    pub changed_days: usize,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct DayTotal {
    pub day: String,
    pub seconds: u64,
    pub works: usize,
    /// (title, seconds) of each work read that day, most read first.
    pub titles: Vec<(String, u64)>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct WorkTotal {
    pub work_id: String,
    pub title: String,
    pub seconds: u64,
    pub days: usize,
    pub chapters_read: u32,
    /// Days with reading, oldest first (feeds the timeline).
    pub dates: Vec<String>,
    /// The app's own cumulative total (dated or not): never added to `seconds`.
    pub cumulative_seconds: u64,
    pub has_cover: bool,
}

#[derive(Debug, Default, Serialize, PartialEq, Eq)]
pub struct Summary {
    pub total_seconds: u64,
    pub by_day: Vec<DayTotal>,
    pub by_work: Vec<WorkTotal>,
}

fn load(path: &Path) -> Result<Store, String> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|e| format!("Historique Tachimanga corrompu : {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Store::default()),
        Err(e) => Err(format!(
            "Lecture de l'historique Tachimanga impossible : {e}"
        )),
    }
}

fn save(path: &Path, store: &Store) -> Result<(), String> {
    let io = |e: std::io::Error| format!("Écriture de l'historique Tachimanga impossible : {e}");
    let json = serde_json::to_vec_pretty(store).map_err(|e| e.to_string())?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(io)?;
    }
    let tmp = path.with_extension("json.tmp");
    let mut file = File::create(&tmp).map_err(io)?;
    file.write_all(&json).map_err(io)?;
    file.sync_all().map_err(io)?;
    fs::rename(&tmp, path).map_err(io)
}

pub fn import(store_path: &Path, backup: &Backup, checksum: &str) -> Result<ImportReport, String> {
    let mut store = load(store_path)?;
    if store.imported.contains_key(checksum) {
        return Ok(ImportReport {
            already_imported: true,
            ..Default::default()
        });
    }
    let mut report = ImportReport::default();
    for work in &backup.works {
        match store.works.get(&work.id) {
            None => report.new_works += 1,
            Some(old) if old.from > backup.created_at => continue,
            Some(_) => {}
        }
        let mut stored = StoredWork {
            work: work.clone(),
            from: backup.created_at,
        };
        if stored.work.cover_url.is_none() {
            stored.work.cover_url = store
                .works
                .get(&work.id)
                .and_then(|o| o.work.cover_url.clone());
        }
        store.works.insert(work.id.clone(), stored);
    }
    for reading in &backup.days {
        // Tachimanga stores the day's total, so merging is max, never a sum.
        let seconds = store
            .days
            .entry(reading.work_id.clone())
            .or_default()
            .entry(reading.day.clone())
            .or_insert(0);
        if reading.seconds > *seconds {
            *seconds = reading.seconds;
            report.changed_days += 1;
        }
    }
    store
        .imported
        .insert(checksum.to_string(), backup.created_at);
    save(store_path, &store)?;
    Ok(report)
}

/// The old Gestionnaire Vivlio's archive (`tachimanga.json`): same work ids ("source|url"),
/// one total per (work, day). Read only; merged with the same max rule, so importing it again
/// changes nothing. Returns the number of days added or raised.
pub fn import_legacy(store_path: &Path, legacy: &Path) -> Result<usize, String> {
    #[derive(Deserialize)]
    struct Legacy {
        #[serde(default)]
        importees: BTreeMap<String, LegacyBackup>,
        #[serde(default)]
        oeuvres: BTreeMap<String, LegacyWork>,
        #[serde(default)]
        jours: BTreeMap<String, BTreeMap<String, (u64, i64)>>,
    }
    #[derive(Deserialize)]
    struct LegacyBackup {
        #[serde(default)]
        cree: i64,
    }
    #[derive(Deserialize)]
    struct LegacyWork {
        #[serde(default)]
        titre: String,
        #[serde(default)]
        source_id: String,
        #[serde(default)]
        source: String,
        #[serde(default)]
        url: String,
        #[serde(default)]
        chapitres_lus: u32,
        #[serde(default)]
        secondes_total: u64,
        #[serde(default)]
        couverture_url: Option<String>,
    }
    let bytes =
        fs::read(legacy).map_err(|e| format!("Lecture de l'ancien historique impossible : {e}"))?;
    let old: Legacy = serde_json::from_slice(&bytes)
        .map_err(|e| format!("Ancien historique Tachimanga illisible : {e}"))?;
    let mut store = load(store_path)?;
    let mut changed = 0;
    let mut dirty = false;
    for (id, work) in old.oeuvres {
        let cover = work.couverture_url.filter(|u| u.starts_with("https://"));
        if let Some(known) = store.works.get_mut(&id) {
            if known.work.cover_url.is_none() && cover.is_some() {
                known.work.cover_url = cover;
                dirty = true;
            }
            continue;
        }
        if let std::collections::btree_map::Entry::Vacant(slot) = store.works.entry(id.clone()) {
            dirty = true;
            let work = Work {
                id,
                title: work.titre,
                source_id: work.source_id,
                source_name: work.source,
                url: work.url,
                anilist_id: None,
                mal_id: None,
                chapters_read: work.chapitres_lus,
                cover_url: cover,
                total_seconds: work.secondes_total,
            };
            // from = 0: any real backup imported later replaces this metadata.
            slot.insert(StoredWork { work, from: 0 });
        }
    }
    for (id, days) in old.jours {
        let stored = store.days.entry(id).or_default();
        for (day, (seconds, _)) in days {
            let current = stored.entry(day).or_insert(0);
            if seconds > *current {
                *current = seconds;
                changed += 1;
            }
        }
    }
    for (checksum, backup) in old.importees {
        if let std::collections::btree_map::Entry::Vacant(slot) = store.imported.entry(checksum) {
            slot.insert(backup.cree);
            dirty = true;
        }
    }
    if dirty || changed > 0 {
        save(store_path, &store)?;
    }
    Ok(changed)
}

pub fn is_imported(store_path: &Path, checksum: &str) -> Result<bool, String> {
    Ok(load(store_path)?.imported.contains_key(checksum))
}

/// Creation time of the newest backup imported so far.
pub fn latest_backup(store_path: &Path) -> Result<Option<i64>, String> {
    Ok(load(store_path)?.imported.values().copied().max())
}

pub fn settings(store_path: &Path) -> Result<Settings, String> {
    Ok(load(store_path)?.settings)
}

/// `folder`: `Some(None)` clears it.
pub fn set_settings(
    store_path: &Path,
    active: Option<bool>,
    folder: Option<Option<String>>,
) -> Result<Settings, String> {
    let mut store = load(store_path)?;
    if let Some(active) = active {
        store.settings.active = active;
    }
    if let Some(folder) = folder {
        store.settings.folder = folder;
    }
    save(store_path, &store)?;
    Ok(store.settings)
}

pub fn set_link(
    store_path: &Path,
    work_id: &str,
    candidate_id: Option<&str>,
) -> Result<(), String> {
    let mut store = load(store_path)?;
    store
        .links
        .0
        .insert(work_id.to_string(), candidate_id.map(str::to_string));
    save(store_path, &store)
}

pub fn remove_link(store_path: &Path, work_id: &str) -> Result<(), String> {
    let mut store = load(store_path)?;
    if store.links.0.remove(work_id).is_some() {
        save(store_path, &store)?;
    }
    Ok(())
}

impl UserLinks {
    pub fn load(store_path: &Path) -> Result<Self, String> {
        Ok(load(store_path)?.links)
    }
}

/// Stored works (latest metadata), for matching against the library.
pub fn works(store_path: &Path) -> Result<Vec<Work>, String> {
    Ok(load(store_path)?
        .works
        .into_values()
        .map(|stored| stored.work)
        .collect())
}

pub fn summary(store_path: &Path) -> Result<Summary, String> {
    let store = load(store_path)?;
    type Day = (u64, usize, Vec<(String, u64)>);
    let mut by_day: BTreeMap<&str, Day> = BTreeMap::new();
    let mut by_work = Vec::new();
    for (id, days) in &store.days {
        let stored = store.works.get(id);
        for (day, seconds) in days {
            let entry = by_day.entry(day).or_default();
            entry.0 += seconds;
            entry.1 += 1;
            let title = stored.map_or_else(|| id.clone(), |s| s.work.title.clone());
            entry.2.push((title, *seconds));
        }
        by_work.push(WorkTotal {
            work_id: id.clone(),
            title: stored.map_or_else(|| id.clone(), |s| s.work.title.clone()),
            seconds: days.values().sum(),
            days: days.len(),
            chapters_read: stored.map_or(0, |s| s.work.chapters_read),
            dates: days.keys().cloned().collect(),
            cumulative_seconds: stored.map_or(0, |s| s.work.total_seconds),
            has_cover: stored.is_some_and(|s| s.work.cover_url.is_some()),
        });
    }
    by_work.sort_by(|a, b| {
        b.seconds
            .cmp(&a.seconds)
            .then_with(|| a.work_id.cmp(&b.work_id))
    });
    let by_day: Vec<DayTotal> = by_day
        .into_iter()
        .rev()
        .map(|(day, (seconds, works, mut titles))| {
            titles.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            DayTotal {
                day: day.to_string(),
                seconds,
                works,
                titles,
            }
        })
        .collect();
    Ok(Summary {
        total_seconds: by_day.iter().map(|d| d.seconds).sum(),
        by_day,
        by_work,
    })
}
