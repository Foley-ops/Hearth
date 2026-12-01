//! Progress analytics (PROGRESS_ANALYTICS.md): metrics, trends and early-warning flags computed
//! deterministically from data Hearth already stores. Nothing here is produced by a model; AI may
//! explain a number later, never make one.
//!
//! Layout: the metric families (`reading`, `textbooks`, `grades`, `habits`, `external`) are pure
//! functions over plain structs, so every number can be checked against a hand-made table. Loading
//! those structs from the database lives with each family and is kept apart from the math.
//! `snapshot` caches results in `metric_snapshot`.

use chrono::{Datelike, Duration, NaiveDate};
use serde::{Deserialize, Serialize};

pub mod balance;
pub mod external;
pub mod flags;
pub mod grades;
pub mod habits;
pub mod lifecycle;
pub mod reading;
pub mod snapshot;
pub mod stats;
pub mod student_view;
pub mod summary;
pub mod textbooks;

/// The range a chart covers (the page's range picker).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Range {
    /// This week and the three whole weeks before it (so the first week on a chart is whole).
    Weeks4,
    /// The current term, or the last 12 weeks when there is none.
    Term,
    /// The school year so far (from July 1).
    Year,
}

impl Range {
    pub fn key(self) -> &'static str {
        match self {
            Range::Weeks4 => "weeks4",
            Range::Term => "term",
            Range::Year => "year",
        }
    }

    pub fn parse(s: &str) -> Option<Range> {
        match s {
            "weeks4" => Some(Range::Weeks4),
            "term" => Some(Range::Term),
            "year" => Some(Range::Year),
            _ => None,
        }
    }

    /// The first and last day (inclusive) the range covers on `today`, given the current term.
    pub fn bounds(self, today: NaiveDate, term: Option<(NaiveDate, NaiveDate)>) -> (NaiveDate, NaiveDate) {
        match self {
            Range::Weeks4 => (week_start(today) - Duration::weeks(3), today),
            Range::Term => match term {
                Some((start, _)) if start <= today => (start, today),
                _ => (today - Duration::weeks(12) + Duration::days(1), today),
            },
            Range::Year => {
                let year = if today.month() >= 7 { today.year() } else { today.year() - 1 };
                (NaiveDate::from_ymd_opt(year, 7, 1).unwrap_or(today), today)
            }
        }
    }
}

/// Monday of the ISO week containing `d`.
pub fn week_start(d: NaiveDate) -> NaiveDate {
    d - Duration::days(d.weekday().num_days_from_monday() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn ranges_cover_the_expected_days() {
        let today = d("2026-11-12");
        assert_eq!(Range::Weeks4.bounds(today, None), (d("2026-10-19"), today));
        assert_eq!(Range::Term.bounds(today, Some((d("2026-08-17"), d("2026-12-18")))), (d("2026-08-17"), today));
        assert_eq!(Range::Term.bounds(today, None), (d("2026-08-21"), today));
        assert_eq!(Range::Year.bounds(today, None), (d("2026-07-01"), today));
        assert_eq!(Range::Year.bounds(d("2027-03-01"), None).0, d("2026-07-01"));
        assert_eq!(week_start(today), d("2026-11-09"));
        assert_eq!(Range::parse(Range::Term.key()), Some(Range::Term));
    }
}
