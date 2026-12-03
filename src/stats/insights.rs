//! Calendar, habits and cumulative series built from per-day totals of one or both sources
//! (KOReader on the reader, Tachimanga on the iPhone). Dates are local "YYYY-MM-DD" strings.

use serde::Serialize;
use std::collections::BTreeMap;

/// Weeks shown by the calendar heatmap at once (about 14 months).
pub const CALENDAR_WEEKS: i64 = 61;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SourceDay {
    pub date: String,
    pub koreader: u64,
    pub tachimanga: u64,
    /// KOReader only: Tachimanga records no pages.
    pub pages: usize,
    /// 0 = nothing, 1 < 15 min, 2 < 45 min, 3 < 1 h 30, 4 ≥ 1 h 30.
    pub level: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct UsualRange {
    pub start: usize,
    /// Exclusive, 24 means midnight.
    pub end: usize,
    pub share: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct WeekdayPeak {
    /// 0 = Monday.
    pub day: usize,
    pub share: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CumulativePoint {
    pub date: String,
    pub seconds: u64,
    pub pages: usize,
}

#[derive(Debug, Serialize)]
pub struct Insights {
    pub today: String,
    pub first_day: Option<String>,
    pub total_seconds: u64,
    pub total_pages: usize,
    /// Every day from a Monday up to today, empty days included.
    pub calendar: Vec<SourceDay>,
    pub calendar_weeks: i64,
    pub hours: Option<[u64; 24]>,
    pub usual_range: Option<UsualRange>,
    pub peak_hour: Option<usize>,
    pub weekdays: [u64; 7],
    pub weekday_peak: Option<WeekdayPeak>,
    pub cumulative: Vec<CumulativePoint>,
}

/// `koreader`: (date, seconds, pages); `tachimanga`: (date, seconds); `hours` only exist for
/// KOReader, Tachimanga records no time of day.
pub fn build(
    koreader: &[(String, u64, usize)],
    tachimanga: &[(String, u64)],
    hours: Option<[u64; 24]>,
    today: &str,
) -> Insights {
    let mut by_day: BTreeMap<i64, SourceDay> = BTreeMap::new();
    fn entry<'a>(
        by_day: &'a mut BTreeMap<i64, SourceDay>,
        date: &str,
    ) -> Option<&'a mut SourceDay> {
        let number = day_number(date)?;
        Some(by_day.entry(number).or_insert_with(|| SourceDay {
            date: date.to_owned(),
            ..Default::default()
        }))
    }
    for (date, seconds, pages) in koreader {
        if let Some(day) = entry(&mut by_day, date) {
            day.koreader += seconds;
            day.pages += pages;
        }
    }
    for (date, seconds) in tachimanga {
        if let Some(day) = entry(&mut by_day, date) {
            day.tachimanga += seconds;
        }
    }
    by_day.retain(|_, day| day.koreader + day.tachimanga > 0);
    let today_number = day_number(today).unwrap_or(0);
    let first = by_day.keys().next().copied();

    let mut weekdays = [0u64; 7];
    for (number, day) in &by_day {
        weekdays[weekday(*number)] += day.koreader + day.tachimanga;
    }
    let (start, end) = calendar_window(first, today_number);
    let calendar = (start..=end)
        .map(|number| {
            let mut day = by_day.get(&number).cloned().unwrap_or_else(|| SourceDay {
                date: date_string(number),
                ..Default::default()
            });
            day.level = level(day.koreader + day.tachimanga);
            day
        })
        .collect();
    let cumulative = first.map_or_else(Vec::new, |first| {
        cumulative(
            &by_day,
            first,
            today_number.max(*by_day.keys().last().unwrap_or(&first)),
        )
    });
    Insights {
        today: today.to_owned(),
        first_day: first.map(date_string),
        total_seconds: by_day.values().map(|d| d.koreader + d.tachimanga).sum(),
        total_pages: by_day.values().map(|d| d.pages).sum(),
        calendar,
        calendar_weeks: CALENDAR_WEEKS,
        usual_range: hours.as_ref().and_then(usual_range),
        peak_hour: hours.as_ref().and_then(|h| peak(h)),
        hours,
        weekday_peak: peak(&weekdays).map(|day| WeekdayPeak {
            day,
            share: weekdays[day] as f64 / weekdays.iter().sum::<u64>() as f64,
        }),
        weekdays,
        cumulative,
    }
}

/// First and last day numbers of the calendar: from the Monday of the earlier of the first
/// reading day and `CALENDAR_WEEKS` weeks ago, up to today.
pub fn calendar_window(first: Option<i64>, today: i64) -> (i64, i64) {
    let window_start = today - weekday(today) as i64 - (CALENDAR_WEEKS - 1) * 7;
    let start = first.map_or(window_start, |first| {
        window_start.min(first - weekday(first) as i64)
    });
    (start, today)
}

pub fn level(seconds: u64) -> u8 {
    match seconds / 60 {
        _ if seconds == 0 => 0,
        0..15 => 1,
        15..45 => 2,
        45..90 => 3,
        _ => 4,
    }
}

/// Shortest run of consecutive hours (wrapping past midnight) holding at least half the time;
/// among runs of that length, the one with the most time.
pub fn usual_range(hours: &[u64; 24]) -> Option<UsualRange> {
    let total: u64 = hours.iter().sum();
    if total == 0 {
        return None;
    }
    (1..=24).find_map(|len| {
        (0..24)
            .map(|start| {
                (
                    start,
                    (0..len).map(|i| hours[(start + i) % 24]).sum::<u64>(),
                )
            })
            .filter(|(_, seconds)| seconds * 2 >= total)
            .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
            .map(|(start, seconds)| UsualRange {
                start,
                end: (start + len - 1) % 24 + 1,
                share: seconds as f64 / total as f64,
            })
    })
}

/// Index of the largest value (the first one on ties), none when everything is zero.
fn peak(values: &[u64]) -> Option<usize> {
    let max = *values.iter().max()?;
    (max > 0).then(|| values.iter().position(|v| *v == max).unwrap())
}

fn cumulative(by_day: &BTreeMap<i64, SourceDay>, first: i64, last: i64) -> Vec<CumulativePoint> {
    let (mut seconds, mut pages) = (0, 0);
    (first..=last)
        .map(|number| {
            if let Some(day) = by_day.get(&number) {
                seconds += day.koreader + day.tachimanga;
                pages += day.pages;
            }
            CumulativePoint {
                date: date_string(number),
                seconds,
                pages,
            }
        })
        .collect()
}

/// 0 = Monday; day 0 (1970-01-01) was a Thursday.
fn weekday(number: i64) -> usize {
    (number + 3).rem_euclid(7) as usize
}

/// Days since 1970-01-01 (proleptic Gregorian calendar).
fn day_number(date: &str) -> Option<i64> {
    let mut parts = date.splitn(3, '-').map(str::parse::<i64>);
    let (y, m, d) = (
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
    );
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

fn date_string(number: i64) -> String {
    let z = number + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Today in the Mac's local time zone, as KOReader dates are computed.
pub fn local_today() -> String {
    rusqlite::Connection::open_in_memory()
        .and_then(|db| db.query_row("SELECT date('now', 'localtime')", [], |row| row.get(0)))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ko(date: &str, minutes: u64, pages: usize) -> (String, u64, usize) {
        (date.to_owned(), minutes * 60, pages)
    }

    #[test]
    fn dates_round_trip_and_weekdays_start_on_monday() {
        for date in ["1970-01-01", "2024-02-29", "2025-02-09", "2026-12-02"] {
            assert_eq!(date_string(day_number(date).unwrap()), date);
        }
        assert_eq!(weekday(day_number("2026-11-30").unwrap()), 0); // a Monday
        assert_eq!(weekday(day_number("2025-02-09").unwrap()), 6); // a Sunday
        assert_eq!(day_number("2026-13-01"), None);
    }

    #[test]
    fn buckets_follow_the_legend() {
        let levels: Vec<u8> = [
            0,
            30,
            14 * 60,
            15 * 60,
            44 * 60,
            45 * 60,
            89 * 60,
            90 * 60,
            5 * 3600,
        ]
        .into_iter()
        .map(level)
        .collect();
        assert_eq!(levels, [0, 1, 1, 2, 2, 3, 3, 4, 4]);
    }

    #[test]
    fn usual_range_is_the_shortest_run_with_half_the_time_and_wraps_midnight() {
        let mut hours = [0u64; 24];
        hours[14] = 10;
        hours[18] = 40;
        hours[19] = 20;
        hours[3] = 30;
        let range = usual_range(&hours).unwrap();
        assert_eq!((range.start, range.end), (18, 20));
        assert!((range.share - 0.6).abs() < 1e-9);

        let mut night = [0u64; 24];
        night[23] = 50;
        night[0] = 50;
        night[12] = 60;
        let range = usual_range(&night).unwrap();
        assert_eq!((range.start, range.end), (23, 1));
        assert_eq!(usual_range(&[0; 24]), None);
    }

    #[test]
    fn weekday_share_and_sources_are_merged_per_day() {
        let insights = build(
            &[ko("2026-11-30", 30, 12)],
            &[("2026-11-30".into(), 600), ("2026-12-01".into(), 1200)],
            None,
            "2026-12-02",
        );
        let peak = insights.weekday_peak.unwrap();
        assert_eq!(peak.day, 0);
        assert!((peak.share - 2400.0 / 3600.0).abs() < 1e-9);
        assert_eq!(insights.weekdays[1], 1200);
        assert_eq!(insights.total_seconds, 3600);
        assert_eq!(insights.usual_range, None);
        let monday = insights
            .calendar
            .iter()
            .find(|d| d.date == "2026-11-30")
            .unwrap();
        assert_eq!(
            (
                monday.koreader,
                monday.tachimanga,
                monday.pages,
                monday.level
            ),
            (1800, 600, 12, 2)
        );
    }

    #[test]
    fn calendar_starts_on_a_monday_covers_the_window_and_old_history() {
        let today = "2026-12-02";
        let recent = build(&[ko("2026-12-01", 5, 1)], &[], None, today);
        assert_eq!(recent.calendar.last().unwrap().date, today);
        assert_eq!(weekday(day_number(&recent.calendar[0].date).unwrap()), 0);
        let weeks = (recent.calendar.len() as i64 + 6) / 7;
        assert_eq!(weeks, CALENDAR_WEEKS);

        let old = build(&[], &[("2023-06-15".into(), 120)], None, today);
        assert!(old.calendar[0].date.as_str() <= "2023-06-15");
        assert_eq!(weekday(day_number(&old.calendar[0].date).unwrap()), 0);
        assert_eq!(old.first_day.as_deref(), Some("2023-06-15"));
    }

    #[test]
    fn cumulative_series_runs_daily_from_the_first_day_to_today() {
        let insights = build(
            &[ko("2026-11-28", 10, 5), ko("2026-11-30", 20, 7)],
            &[("2026-11-29".into(), 300)],
            Some([0; 24]),
            "2026-12-01",
        );
        let series: Vec<(&str, u64, usize)> = insights
            .cumulative
            .iter()
            .map(|p| (p.date.as_str(), p.seconds, p.pages))
            .collect();
        assert_eq!(
            series,
            [
                ("2026-11-28", 600, 5),
                ("2026-11-29", 900, 5),
                ("2026-11-30", 2100, 12),
                ("2026-12-01", 2100, 12)
            ]
        );
        assert_eq!(insights.total_pages, 12);
        assert!(build(&[], &[], None, "2026-12-01").cumulative.is_empty());
    }

    /// Imports the old Gestionnaire Vivlio's archive into a temp dir and prints the totals.
    #[test]
    #[ignore = "reads the old app's cache; set LIBRIS_LEGACY_CACHE (e.g. ~/Mangas/.cache)"]
    fn imports_the_old_app_history_read_only() {
        let legacy = std::path::PathBuf::from(std::env::var("LIBRIS_LEGACY_CACHE").unwrap());
        let dir = std::env::temp_dir().join(format!("libris-legacy-{}", crate::store::new_id()));
        let history = dir.join("history.sqlite3");
        let store = dir.join("tachimanga.json");
        let koreader = legacy.join("statistiques_koreader.sqlite3");
        let tachimanga = legacy.join("tachimanga.json");
        let before = (
            std::fs::read(&koreader).unwrap(),
            std::fs::read(&tachimanga).unwrap(),
        );
        crate::stats::koreader::import_copy(&koreader, &dir.join("copy.sqlite3"), &history)
            .unwrap();
        crate::stats::tachimanga::import_legacy(&store, &tachimanga).unwrap();
        let ko = crate::stats::koreader::read_history(&history).unwrap();
        let tm = crate::stats::tachimanga::summary(&store).unwrap();
        let ko_days: Vec<_> = ko
            .days
            .iter()
            .map(|d| (d.date.clone(), d.seconds, d.pages))
            .collect();
        let tm_days: Vec<_> = tm
            .by_day
            .iter()
            .map(|d| (d.day.clone(), d.seconds))
            .collect();
        let today = local_today();
        for (name, insights) in [
            ("koreader", build(&ko_days, &[], Some(ko.hours), &today)),
            ("tachimanga", build(&[], &tm_days, None, &today)),
            ("global", build(&ko_days, &tm_days, Some(ko.hours), &today)),
        ] {
            let window = &insights.calendar[insights
                .calendar
                .len()
                .saturating_sub(CALENDAR_WEEKS as usize * 7)..];
            let days = window
                .iter()
                .filter(|d| d.koreader + d.tachimanga >= 60)
                .count();
            println!(
                "{name}: {:.2} h, {} pages, since {:?}, {days} reading days in window, range {:?}, peak hour {:?}, weekday {:?}",
                insights.total_seconds as f64 / 3600.0,
                insights.total_pages,
                insights.first_day,
                insights.usual_range,
                insights.peak_hour,
                insights.weekday_peak
            );
        }
        assert_eq!(
            (
                std::fs::read(&koreader).unwrap(),
                std::fs::read(&tachimanga).unwrap()
            ),
            before
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
