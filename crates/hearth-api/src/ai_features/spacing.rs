//! Spacing schedules, computed in code (materials §1.2 and C4): which finished sections of a book
//! are due for review today. Pure: no reads, no clock (the caller passes the household's date).
//!
//! A section is reviewed a fixed number of days after it was marked done ([`REVIEW_SPACING`]). It
//! is **due** when one of those review days fell in the last week, today included. The choice
//! never uses first-try accuracy or mastery bands: those are progress data (D2), and choosing the
//! weakest sections would tell the model which ones the child struggles with in a D1 prompt.
//!
//! A new word list comes back for review on expanding intervals after it is made
//! ([`VOCAB_SPACING`], S332), each moved onto a school day by the household's calendar
//! ([`review_dates`]). The model never chooses a date.

use chrono::{Duration, NaiveDate, Weekday};
use hearth_core::CoreResult;
use hearth_core::analytics::textbooks::Section;
use hearth_core::templates::pacing;
use hearth_core::terms::SchoolCalendar;

/// Days after a section is done on which it comes back for review (S328).
pub const REVIEW_SPACING: [i64; 5] = [2, 7, 21, 45, 90];
/// Days after a word list is made on which it comes back for review (S332): expanding intervals.
pub const VOCAB_SPACING: [i64; 4] = [1, 3, 7, 14];
/// A review day counts as due for this many days, today included.
pub const DUE_WINDOW: i64 = 7;
/// At most this many sections in one quiz.
pub const MAX_PICKS: usize = 4;
/// Fewer due sections than this are topped up with the most recently finished others.
pub const MIN_PICKS: usize = 2;

/// One section chosen for review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pick {
    pub node_id: String,
    pub label: String,
    /// The spacing interval (days after done) that made it due, or `None` for a top-up.
    pub interval: Option<i64>,
}

/// The latest review day of `done_on` in `[today - DUE_WINDOW + 1, today]`, with its interval.
fn due_on(done_on: NaiveDate, today: NaiveDate) -> Option<(NaiveDate, i64)> {
    let from = today - Duration::days(DUE_WINDOW - 1);
    REVIEW_SPACING
        .iter()
        .map(|i| (done_on + Duration::days(*i), *i))
        .filter(|(d, _)| *d >= from && *d <= today)
        .max_by_key(|(d, _)| *d)
}

/// The finished sections to review today, in book order (`sections` is in book order):
/// - due sections (a review day in the last [`DUE_WINDOW`] days), the longest-waiting review day
///   first, then book order, at most [`MAX_PICKS`];
/// - when fewer than [`MIN_PICKS`] are due, topped up with the most recently finished other
///   sections (undated ones last, in book order);
/// - nothing done, nothing picked.
pub fn review_picks(sections: &[Section], today: NaiveDate) -> Vec<Pick> {
    let done: Vec<(usize, &Section)> = sections.iter().enumerate().filter(|(_, s)| s.done).collect();
    let mut due: Vec<(NaiveDate, usize, i64)> =
        done.iter().filter_map(|(i, s)| due_on(s.done_on?, today).map(|(d, iv)| (d, *i, iv))).collect();
    due.sort_by_key(|(d, i, _)| (*d, *i));
    due.truncate(MAX_PICKS);
    let mut chosen: Vec<(usize, Option<i64>)> = due.iter().map(|(_, i, iv)| (*i, Some(*iv))).collect();
    if chosen.len() < MIN_PICKS {
        let mut others: Vec<&(usize, &Section)> =
            done.iter().filter(|(i, _)| !chosen.iter().any(|(c, _)| c == i)).collect();
        // Most recently done first; a section with no date (done before Hearth kept dates) last.
        others.sort_by_key(|(i, s)| (std::cmp::Reverse(s.done_on), *i));
        for (i, _) in others.into_iter().take(MIN_PICKS - chosen.len()) {
            chosen.push((*i, None));
        }
    }
    chosen.sort_by_key(|(i, _)| *i);
    chosen
        .into_iter()
        .map(|(i, interval)| Pick { node_id: sections[i].node_id.clone(), label: sections[i].label.clone(), interval })
        .collect()
}

/// The school day on or after `today + offset` for each offset, strictly increasing: a review that
/// lands on a weekend, a non-school weekday or a break moves to the next school day, and one that
/// would fall on (or before) the previous review's day moves to the school day after it. `days`
/// are the school weekdays and `has_terms` whether the household has any term (without one, every
/// school weekday counts), as `common::school_days` gives them. With terms but no school day ahead
/// it is Invalid ("No school days ahead…"), so a caller learns that before any model call.
pub fn review_dates(
    cal: &SchoolCalendar,
    has_terms: bool,
    days: &[Weekday],
    today: NaiveDate,
    offsets: &[i64],
) -> CoreResult<Vec<NaiveDate>> {
    let mut out: Vec<NaiveDate> = Vec::with_capacity(offsets.len());
    for o in offsets {
        let mut from = today + Duration::days(*o);
        if let Some(last) = out.last() {
            from = from.max(*last + Duration::days(1));
        }
        out.push(pacing::due_dates(cal, has_terms, from, days, 1)?[0]);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    const TODAY: &str = "2026-11-13";

    /// A section done `ago` days before today (`None`: not done; `Some(None)`: done, no date).
    fn sec(n: usize, done: Option<Option<i64>>) -> Section {
        Section {
            node_id: format!("n{n}"),
            label: format!("1.{n}"),
            done: done.is_some(),
            done_on: done.flatten().map(|ago| d(TODAY) - Duration::days(ago)),
            active_minutes: None,
            first_opened: None,
            last_submitted: None,
            first_try_correct: 0,
            first_try_total: 0,
        }
    }

    fn ids(p: &[Pick]) -> Vec<(&str, Option<i64>)> {
        p.iter().map(|p| (p.node_id.as_str(), p.interval)).collect()
    }

    #[test]
    fn review_picks_follow_the_spacing_schedule() {
        // Done 7 days ago (review day today, the 7-day interval) and 2 days ago (the 2-day
        // interval, today) are due; 5 days ago (2-day review 3 days ago) is due too.
        let s = [sec(1, Some(Some(7))), sec(2, Some(Some(2))), sec(3, Some(Some(5)))];
        assert_eq!(ids(&review_picks(&s, d(TODAY))), [("n1", Some(7)), ("n2", Some(2)), ("n3", Some(2))]);
        // Done 15 days ago (reviews 13 and 8 days ago, the next in 6 days) and 30 days ago
        // (reviews 28, 23 and 9 days ago, the next in 15 days) are not due.
        let s = [sec(1, Some(Some(15))), sec(2, Some(Some(30))), sec(3, Some(Some(7))), sec(4, Some(Some(2)))];
        assert_eq!(ids(&review_picks(&s, d(TODAY))), [("n3", Some(7)), ("n4", Some(2))]);
        // The week's edge: a review day 6 days ago is due, 7 days ago is not.
        assert_eq!(ids(&review_picks(&[sec(1, Some(Some(13)))], d(TODAY)))[0], ("n1", Some(7)), "13 = 7 + 6");
        let picks = review_picks(&[sec(1, Some(Some(14))), sec(2, Some(Some(51)))], d(TODAY));
        assert_eq!(ids(&picks), [("n1", None), ("n2", Some(45))], "14 = 7 + 7 is a top-up; 51 = 45 + 6 is due");
        // A section not done is never picked, whatever its dates.
        assert!(review_picks(&[sec(1, None), sec(2, None)], d(TODAY)).is_empty());
    }

    #[test]
    fn oldest_due_first_and_top_up_to_two() {
        // Six due sections: the four whose review day came first, then book order on a tie; the
        // quiz lists them in book order.
        let s = [
            sec(1, Some(Some(2))),  // review today
            sec(2, Some(Some(8))),  // 7-day review yesterday
            sec(3, Some(Some(27))), // 21-day review 6 days ago
            sec(4, Some(Some(4))),  // 2-day review 2 days ago
            sec(5, Some(Some(50))), // 45-day review 5 days ago
            sec(6, Some(Some(7))),  // 7-day review today
        ];
        assert_eq!(
            ids(&review_picks(&s, d(TODAY))),
            [("n2", Some(7)), ("n3", Some(21)), ("n4", Some(2)), ("n5", Some(45))]
        );
        // One due section: topped up with the most recently done other one, then undated ones.
        let s = [sec(1, Some(None)), sec(2, Some(Some(40))), sec(3, Some(Some(2))), sec(4, Some(Some(17)))];
        assert_eq!(ids(&review_picks(&s, d(TODAY))), [("n3", Some(2)), ("n4", None)]);
        // Nothing due: the two most recently done; undated ones only when nothing dated is left.
        let s = [sec(1, Some(None)), sec(2, Some(Some(40))), sec(3, None)];
        assert_eq!(ids(&review_picks(&s, d(TODAY))), [("n1", None), ("n2", None)]);
        assert_eq!(ids(&review_picks(&[sec(1, Some(None))], d(TODAY))), [("n1", None)]);
    }

    #[test]
    fn nothing_done_picks_nothing() {
        assert!(review_picks(&[], d(TODAY)).is_empty());
        assert!(review_picks(&[sec(1, None), sec(2, None)], d(TODAY)).is_empty());
    }

    /// A Monday-to-Friday term from `a` to `b`, with breaks.
    fn calendar(a: &str, b: &str, breaks: &[(&str, &str)]) -> SchoolCalendar {
        use hearth_core::terms::{Term, TermBreak, TermWithBreaks};
        let term = TermWithBreaks {
            term: Term {
                id: "fall".into(),
                household_id: "h".into(),
                name: "Fall".into(),
                start_date: a.into(),
                end_date: b.into(),
                school_days: "MO,TU,WE,TH,FR".into(),
                created_at: String::new(),
                updated_at: String::new(),
            },
            breaks: breaks
                .iter()
                .map(|(s, e)| TermBreak {
                    id: "b".into(),
                    term_id: "fall".into(),
                    name: "Thanksgiving".into(),
                    start_date: (*s).into(),
                    end_date: (*e).into(),
                })
                .collect(),
        };
        SchoolCalendar::from_terms(&[term]).unwrap()
    }

    const MON_FRI: [Weekday; 5] = [Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu, Weekday::Fri];

    #[test]
    fn review_dates_are_school_days_in_order() {
        // A list made on Friday 2026-11-13: +1 is Saturday → Monday 16; +3 is Monday 16 again →
        // Tuesday 17; +7 is Friday 20; +14 is Friday 27, in the Thanksgiving break → Monday 30.
        let friday = d(TODAY);
        assert_eq!(friday.format("%a").to_string(), "Fri");
        let cal = calendar("2026-08-24", "2026-12-18", &[("2026-11-23", "2026-11-27")]);
        let dates = review_dates(&cal, true, &MON_FRI, friday, &VOCAB_SPACING).unwrap();
        assert_eq!(dates, [d("2026-11-16"), d("2026-11-17"), d("2026-11-20"), d("2026-11-30")]);
        assert!(dates.windows(2).all(|w| w[0] < w[1]), "strictly increasing");
        assert!(dates.iter().all(|x| cal.is_school_day(*x) && x.format("%a").to_string() != "Sat"));
        // No term at all: every weekday counts, so the 14-day review stays on Friday 27.
        let none = SchoolCalendar::from_terms(&[]).unwrap();
        let dates = review_dates(&none, false, &MON_FRI, friday, &VOCAB_SPACING).unwrap();
        assert_eq!(dates, [d("2026-11-16"), d("2026-11-17"), d("2026-11-20"), d("2026-11-27")]);
        // A term that ends before the last review: no school day ahead, refused (before any call).
        let short = calendar("2026-08-24", "2026-11-20", &[]);
        let e = review_dates(&short, true, &MON_FRI, friday, &VOCAB_SPACING).unwrap_err();
        assert!(matches!(&e, hearth_core::CoreError::Invalid { field, .. } if field == "days"), "{e:?}");
    }
}
