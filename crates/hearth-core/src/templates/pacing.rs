//! Pacing: one unit of work per chosen weekday, skipping days that are not school days
//! (outside terms, the term's non-school days, and breaks).

use chrono::{Datelike, NaiveDate, Weekday};

use crate::terms::SchoolCalendar;
use crate::{CoreError, CoreResult};

/// Due dates for `count` units starting on `start` (inclusive), on the given weekdays only.
/// When `calendar` has no term at all, every chosen weekday counts.
pub fn due_dates(
    calendar: &SchoolCalendar,
    has_terms: bool,
    start: NaiveDate,
    weekdays: &[Weekday],
    count: usize,
) -> CoreResult<Vec<NaiveDate>> {
    if weekdays.is_empty() {
        return Err(CoreError::invalid("days", "Pick at least one school day"));
    }
    let mut out = Vec::with_capacity(count);
    let mut d = start;
    let mut guard = 0;
    while out.len() < count {
        if weekdays.contains(&d.weekday()) && (!has_terms || calendar.is_school_day(d)) {
            out.push(d);
        }
        d = d.succ_opt().ok_or_else(|| CoreError::internal("date overflow"))?;
        guard += 1;
        if guard > 3660 {
            return Err(CoreError::invalid("days", "No school days ahead to place this work; check the term dates"));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terms::{Term, TermBreak, TermWithBreaks};
    use crate::time::{format_date, parse_date};

    fn fall() -> SchoolCalendar {
        let term = Term {
            id: "t".into(),
            household_id: "h".into(),
            name: "Fall".into(),
            start_date: "2026-08-17".into(),
            end_date: "2026-12-18".into(),
            school_days: "MO,TU,WE,TH,FR".into(),
            created_at: String::new(),
            updated_at: String::new(),
        };
        let brk = TermBreak {
            id: "b".into(),
            term_id: "t".into(),
            name: "Thanksgiving week".into(),
            start_date: "2026-11-23".into(),
            end_date: "2026-11-27".into(),
        };
        SchoolCalendar::from_terms(&[TermWithBreaks { term, breaks: vec![brk] }]).unwrap()
    }

    #[test]
    fn mon_to_thu_across_a_break() {
        let days = [Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu];
        let dates = due_dates(&fall(), true, parse_date("2026-11-18").unwrap(), &days, 6).unwrap();
        let s: Vec<_> = dates.into_iter().map(format_date).collect();
        assert_eq!(s, vec!["2026-11-18", "2026-11-19", "2026-11-30", "2026-12-01", "2026-12-02", "2026-12-03"]);
        assert!(due_dates(&fall(), true, parse_date("2026-11-18").unwrap(), &[], 1).is_err());
        // Without terms every chosen weekday counts.
        let free = due_dates(&SchoolCalendar::default(), false, parse_date("2026-11-23").unwrap(), &days, 2).unwrap();
        assert_eq!(free.into_iter().map(format_date).collect::<Vec<_>>(), vec!["2026-11-23", "2026-11-24"]);
    }
}
