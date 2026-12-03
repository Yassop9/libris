//! Pure reading-statistics calculations, independent of where the page views come from.

use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// A pause longer than this starts a new reading session.
const SESSION_GAP_SECONDS: i64 = 10 * 60;
/// A day counts towards a streak only with at least one minute of reading.
const STREAK_MIN_SECONDS: u64 = 60;

/// One page view, with its time already capped and converted to local time.
pub struct PageView {
    pub book_id: i64,
    pub page: i64,
    pub start_unix: i64,
    pub seconds: u64,
    pub date: String,
    /// Days since an arbitrary epoch, so consecutive days differ by one.
    pub day_number: i64,
    pub hour: usize,
    /// 0 = Monday … 6 = Sunday.
    pub weekday: usize,
}

pub struct Book {
    pub id: i64,
    pub md5: String,
    pub title: String,
    pub authors: String,
    pub series: String,
}

#[derive(Debug, Serialize)]
pub struct StatsSnapshot {
    /// Longest time counted for one page view, as KOReader's own statistics do.
    pub max_page_seconds: u64,
    pub total_seconds: u64,
    pub total_pages: usize,
    pub books: Vec<BookStats>,
    /// Most recent first.
    pub days: Vec<DayStats>,
    pub sessions: SessionStats,
    pub streak: StreakStats,
    pub best_day: Option<DayStats>,
    /// Seconds read per local hour, 0 to 23.
    pub hours: [u64; 24],
    /// Seconds read per weekday, Monday first.
    pub weekdays: [u64; 7],
}

#[derive(Debug, Serialize)]
pub struct BookStats {
    pub title: String,
    pub authors: String,
    pub series: String,
    pub seconds: u64,
    pub pages: usize,
    pub last_read_unix: Option<i64>,
    #[serde(skip)]
    pub md5: String,
    /// Library work this KOReader book belongs to, filled in by the caller.
    pub work_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DayStats {
    pub date: String,
    pub seconds: u64,
    pub pages: usize,
    /// Books read that day, most read first.
    pub books: Vec<DayBook>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DayBook {
    pub title: String,
    pub seconds: u64,
    pub pages: usize,
}

#[derive(Debug, Default, Serialize)]
pub struct SessionStats {
    pub count: usize,
    pub average_seconds: u64,
    pub longest_seconds: u64,
    pub longest_start_unix: Option<i64>,
}

#[derive(Debug, Default, Serialize)]
pub struct StreakStats {
    pub current_days: usize,
    pub best_days: usize,
}

/// `views` must be sorted by start time; `today` uses the same numbering as `day_number`.
pub fn summarize(
    views: &[PageView],
    books: Vec<Book>,
    today: i64,
    max_page_seconds: u64,
) -> StatsSnapshot {
    let mut book_stats: BTreeMap<i64, BookStats> = books
        .into_iter()
        .map(|book| {
            let stats = BookStats {
                title: book.title,
                authors: book.authors,
                series: book.series,
                seconds: 0,
                pages: 0,
                last_read_unix: None,
                md5: book.md5,
                work_id: None,
            };
            (book.id, stats)
        })
        .collect();
    type DayBooks = BTreeMap<i64, (u64, BTreeSet<i64>)>;
    let mut days = BTreeMap::<i64, (String, u64, BTreeSet<(i64, i64)>, DayBooks)>::new();
    let mut pages = BTreeSet::new();
    let mut hours = [0u64; 24];
    let mut weekdays = [0u64; 7];

    for view in views {
        if let Some(book) = book_stats.get_mut(&view.book_id) {
            book.seconds += view.seconds;
            book.last_read_unix = Some(view.start_unix);
            if view.page > 0 && pages.insert((view.book_id, view.page)) {
                book.pages += 1;
            }
        }
        let day = days
            .entry(view.day_number)
            .or_insert_with(|| (view.date.clone(), 0, BTreeSet::new(), BTreeMap::new()));
        day.1 += view.seconds;
        let day_book = day.3.entry(view.book_id).or_default();
        day_book.0 += view.seconds;
        if view.page > 0 {
            day.2.insert((view.book_id, view.page));
            day_book.1.insert(view.page);
        }
        hours[view.hour.min(23)] += view.seconds;
        weekdays[view.weekday.min(6)] += view.seconds;
    }

    let streak = streaks(&days, today);
    let day_stats: Vec<DayStats> = days
        .into_values()
        .rev()
        .map(|(date, seconds, day_pages, day_books)| {
            let mut books: Vec<DayBook> = day_books
                .into_iter()
                .map(|(id, (seconds, pages))| DayBook {
                    title: book_stats
                        .get(&id)
                        .map_or_else(String::new, |b| b.title.clone()),
                    seconds,
                    pages: pages.len(),
                })
                .collect();
            books.sort_by(|a, b| {
                b.seconds
                    .cmp(&a.seconds)
                    .then_with(|| a.title.cmp(&b.title))
            });
            DayStats {
                date,
                seconds,
                pages: day_pages.len(),
                books,
            }
        })
        .collect();
    let best_day = day_stats
        .iter()
        .max_by(|left, right| {
            left.seconds
                .cmp(&right.seconds)
                .then(right.date.cmp(&left.date))
        })
        .cloned();
    let mut books: Vec<BookStats> = book_stats.into_values().collect();
    books.sort_by(|left, right| {
        right
            .seconds
            .cmp(&left.seconds)
            .then_with(|| left.title.cmp(&right.title))
    });

    StatsSnapshot {
        max_page_seconds,
        total_seconds: views.iter().map(|view| view.seconds).sum(),
        total_pages: pages.len(),
        books,
        days: day_stats,
        sessions: sessions(views),
        streak,
        best_day,
        hours,
        weekdays,
    }
}

fn sessions(views: &[PageView]) -> SessionStats {
    let mut durations: Vec<(i64, u64)> = Vec::new();
    let mut previous_end = None;
    for view in views {
        let continues =
            previous_end.is_some_and(|end| view.start_unix - end <= SESSION_GAP_SECONDS);
        if continues {
            durations.last_mut().unwrap().1 += view.seconds;
        } else {
            durations.push((view.start_unix, view.seconds));
        }
        previous_end = Some(view.start_unix + view.seconds as i64);
    }
    let total: u64 = durations.iter().map(|session| session.1).sum();
    let longest = durations.iter().max_by_key(|session| session.1);
    SessionStats {
        count: durations.len(),
        average_seconds: total.checked_div(durations.len() as u64).unwrap_or(0),
        longest_seconds: longest.map_or(0, |session| session.1),
        longest_start_unix: longest.map(|session| session.0),
    }
}

fn streaks<T, U, V>(days: &BTreeMap<i64, (T, u64, U, V)>, today: i64) -> StreakStats {
    let read: Vec<i64> = days
        .iter()
        .filter(|(_, day)| day.1 >= STREAK_MIN_SECONDS)
        .map(|(number, _)| *number)
        .collect();
    let mut best = 0;
    let mut run = 0;
    for (index, day) in read.iter().enumerate() {
        run = if index > 0 && read[index - 1] == day - 1 {
            run + 1
        } else {
            1
        };
        best = best.max(run);
    }
    // A streak is still alive when the last reading day is today or yesterday.
    let current = match read.last() {
        Some(last) if today - last <= 1 => run,
        _ => 0,
    };
    StreakStats {
        current_days: current,
        best_days: best,
    }
}

#[cfg(test)]
mod tests {
    use super::{summarize, Book, PageView};

    fn view(book_id: i64, page: i64, start_unix: i64, seconds: u64, day_number: i64) -> PageView {
        PageView {
            book_id,
            page,
            start_unix,
            seconds,
            date: format!("jour-{day_number:02}"),
            day_number,
            hour: 21,
            weekday: 4,
        }
    }

    fn book(id: i64, title: &str) -> Book {
        Book {
            id,
            title: title.to_owned(),
            authors: String::new(),
            series: String::new(),
            md5: String::new(),
        }
    }

    #[test]
    fn sessions_split_on_pauses_longer_than_ten_minutes() {
        let views = [
            view(1, 1, 0, 60, 10),
            view(1, 2, 660, 60, 10), // 10 min after the previous page ended: same session
            view(1, 3, 1_400, 30, 10), // 11 min 20 s later: new session
        ];
        let stats = summarize(&views, vec![book(1, "A")], 10, 120);

        assert_eq!(stats.sessions.count, 2);
        assert_eq!(stats.sessions.longest_seconds, 120);
        assert_eq!(stats.sessions.average_seconds, 75);
        assert_eq!(stats.sessions.longest_start_unix, Some(0));
    }

    #[test]
    fn streaks_need_a_minute_a_day_and_survive_until_tomorrow_ends() {
        let views = [
            view(1, 1, 0, 120, 1),
            view(1, 2, 100_000, 120, 2),
            view(1, 3, 200_000, 30, 3), // under a minute: breaks the streak
            view(1, 4, 300_000, 90, 4),
            view(1, 5, 400_000, 90, 5),
            view(1, 6, 500_000, 90, 6),
        ];
        let books = || vec![book(1, "A")];

        assert_eq!(summarize(&views, books(), 7, 120).streak.current_days, 3);
        assert_eq!(summarize(&views, books(), 7, 120).streak.best_days, 3);
        assert_eq!(summarize(&views, books(), 8, 120).streak.current_days, 0);
    }

    #[test]
    fn days_books_hours_and_records_count_distinct_pages() {
        let views = [
            view(1, 1, 0, 40, 1),
            view(1, 1, 50, 20, 1),
            view(2, 1, 100, 30, 1),
            view(1, 2, 90_000, 100, 2),
        ];
        let stats = summarize(&views, vec![book(1, "A"), book(2, "B")], 2, 120);

        assert_eq!(stats.total_seconds, 190);
        assert_eq!(stats.total_pages, 3);
        assert_eq!(stats.days[0].date, "jour-02");
        assert_eq!(stats.days[1].pages, 2);
        assert_eq!(stats.days[1].books[0].title, "A");
        assert_eq!(
            (stats.days[1].books[0].seconds, stats.days[1].books[0].pages),
            (60, 1)
        );
        assert_eq!(stats.days[1].books[1].title, "B");
        assert_eq!(stats.best_day.unwrap().date, "jour-02");
        assert_eq!(stats.books[0].title, "A");
        assert_eq!(stats.books[0].pages, 2);
        assert_eq!(stats.books[0].last_read_unix, Some(90_000));
        assert_eq!(stats.hours[21], 190);
        assert_eq!(stats.weekdays[4], 190);
    }
}
