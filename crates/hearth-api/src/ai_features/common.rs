//! Small pieces several features share: a student as the model may see them, the household's
//! local date, and the school calendar the generators pace by. Everything here reads through
//! household-scoped hearth-core functions.

use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc, Weekday};
use hearth_core::analytics::lifecycle::{self, StoredFlag};
use hearth_core::students::Student;
use hearth_core::templates::pacing;
use hearth_core::terms::{self, SchoolCalendar};
use hearth_core::{CoreError, CoreResult, household, time};
use serde_json::{Value, json};

use crate::Ctx;

/// The longest name `student_brief` sends (input schemas: `"maxLength": 120`).
pub const NAME_MAX: usize = 120;
/// The longest grade label `student_brief` sends (input schemas: `"maxLength": 40`).
pub const GRADE_MAX: usize = 40;

/// A student as a prompt may carry them: the name (the gateway masks it) and the grade label
/// (`""` when none; a prompt never gets `null`). Never a birthdate or an id. Neither field has a
/// length limit where it is entered, so both are fitted to the schema limits here: the name by
/// whole words only (a cut word would no longer be masked as part of the name), the grade label
/// by characters.
pub fn student_brief(s: &Student) -> Value {
    let mut name = String::new();
    for w in s.display_name.split_whitespace() {
        let extra = if name.is_empty() { 0 } else { 1 };
        if name.chars().count() + extra + w.chars().count() > NAME_MAX {
            break;
        }
        if extra == 1 {
            name.push(' ');
        }
        name.push_str(w);
    }
    let grade: String = s.grade_label.as_deref().unwrap_or_default().trim().chars().take(GRADE_MAX).collect();
    json!({ "name": name, "grade": grade })
}

/// The household's local date at `now`.
pub async fn local_today(ctx: &Ctx, now: DateTime<Utc>) -> CoreResult<NaiveDate> {
    let h = household::get(ctx.pool(), &ctx.actor()?.household_id).await?;
    Ok(time::local_date(now, h.tz()))
}

/// At most `n` characters (schema limits; a code-written title is never cut in practice).
pub fn cut(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// A flag of this household that is still open (active, or snoozed for now). Guardians only and
/// household-scoped (`lifecycle::get`: another household's flag is NotFound); a dismissed or
/// resolved flag is Invalid, so nothing is explained about a finding that is gone.
pub async fn live_flag(ctx: &Ctx, id: &str) -> CoreResult<StoredFlag> {
    let f = lifecycle::get(ctx.pool(), ctx.actor()?, id).await?;
    if f.status == "active" || f.status == "snoozed" {
        Ok(f)
    } else {
        Err(CoreError::invalid("flagId", "This flag is no longer active"))
    }
}

const MON_FRI: [Weekday; 5] = [Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu, Weekday::Fri];

/// The calendar the generators use: the household's terms, whether it has any, and the school
/// weekdays of the term containing `today` (Monday to Friday when no term does). The same inputs
/// `templates::commit` passes to `pacing::due_dates`.
pub async fn school_days(ctx: &Ctx, today: NaiveDate) -> CoreResult<(SchoolCalendar, bool, Vec<Weekday>)> {
    let list = terms::list(ctx.pool(), &ctx.actor()?.household_id).await?;
    let cal = SchoolCalendar::from_terms(&list)?;
    let days = list
        .iter()
        .find(|t| {
            let a = time::parse_date(&t.term.start_date).ok();
            let b = time::parse_date(&t.term.end_date).ok();
            matches!((a, b), (Some(a), Some(b)) if a <= today && today <= b)
        })
        .map(|t| {
            t.term.school_days.split(',').filter_map(|d| time::parse_weekday_code(d.trim()).ok()).collect::<Vec<_>>()
        })
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| MON_FRI.to_vec());
    Ok((cal, !list.is_empty(), days))
}

/// The next `n` school days from `from` (inclusive).
pub fn next_school_days(
    cal: &SchoolCalendar,
    has_terms: bool,
    from: NaiveDate,
    days: &[Weekday],
    n: usize,
) -> CoreResult<Vec<NaiveDate>> {
    pacing::due_dates(cal, has_terms, from, days, n)
}

/// The school days of `[a, b]`.
pub fn school_days_in(
    cal: &SchoolCalendar,
    has_terms: bool,
    days: &[Weekday],
    a: NaiveDate,
    b: NaiveDate,
) -> Vec<NaiveDate> {
    a.iter_days()
        .take_while(|d| *d <= b)
        .filter(|d| days.contains(&d.weekday()) && (!has_terms || cal.is_school_day(*d)))
        .collect()
}

/// The school days on or after today + each offset, strictly increasing (a collision moves to the
/// next school day).
pub async fn school_days_after(ctx: &Ctx, offsets: &[i64]) -> CoreResult<Vec<NaiveDate>> {
    let today = local_today(ctx, Utc::now()).await?;
    let (cal, has, days) = school_days(ctx, today).await?;
    let mut out: Vec<NaiveDate> = Vec::with_capacity(offsets.len());
    for o in offsets {
        let mut from = today + Duration::days(*o);
        if let Some(last) = out.last() {
            from = from.max(*last + Duration::days(1));
        }
        out.push(next_school_days(&cal, has, from, &days, 1)?[0]);
    }
    Ok(out)
}

/// A date range for titles: "Nov 9–13", "Nov 30 – Dec 4", "Dec 28, 2026 – Jan 1, 2027".
pub fn short_range(a: NaiveDate, b: NaiveDate) -> String {
    if a == b {
        a.format("%b %-d").to_string()
    } else if a.year() != b.year() {
        format!("{} – {}", a.format("%b %-d, %Y"), b.format("%b %-d, %Y"))
    } else if a.month() == b.month() {
        format!("{}–{}", a.format("%b %-d"), b.day())
    } else {
        format!("{} – {}", a.format("%b %-d"), b.format("%b %-d"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn short_ranges_read_naturally() {
        assert_eq!(short_range(d("2026-11-09"), d("2026-11-13")), "Nov 9–13");
        assert_eq!(short_range(d("2026-11-30"), d("2026-12-04")), "Nov 30 – Dec 4");
        assert_eq!(short_range(d("2026-12-28"), d("2027-01-01")), "Dec 28, 2026 – Jan 1, 2027");
        assert_eq!(short_range(d("2026-11-09"), d("2026-11-09")), "Nov 9");
    }

    #[tokio::test]
    async fn student_brief_fits_the_schema_limits() {
        let k = crate::testkit::Kit::new().await;
        let mut s = hearth_core::students::get_in(&k.app.pool, &k.guardian, &k.eli).await.unwrap();
        assert_eq!(student_brief(&s), json!({ "name": "Eli", "grade": s.grade_label.clone().unwrap_or_default() }));
        s.grade_label = None;
        assert_eq!(student_brief(&s)["grade"], "", "never null");
        // Free text with no limit where it is typed: a long grade label is cut, a long name keeps
        // whole words only (so every word sent is still masked as part of the name).
        s.grade_label = Some(format!("  {}  ", "Kindergarten and first grade, combined".repeat(2)));
        s.display_name = format!("Eli {}", "Alexander ".repeat(20));
        let b = student_brief(&s);
        assert_eq!(b["grade"].as_str().unwrap().chars().count(), GRADE_MAX);
        let name = b["name"].as_str().unwrap();
        assert!(name.chars().count() <= NAME_MAX && name.starts_with("Eli Alexander"), "{name}");
        assert!(name.split(' ').skip(1).all(|w| w == "Alexander"), "{name}");
    }

    #[tokio::test]
    async fn school_days_follow_the_term() {
        let k = crate::testkit::Kit::new().await;
        let ctx = Ctx::new(k.app.clone(), Some(k.guardian.clone()), None);
        // No term: Monday to Friday, every week.
        let (cal, has, days) = school_days(&ctx, d("2026-11-11")).await.unwrap();
        assert!(!has);
        assert_eq!(school_days_in(&cal, has, &days, d("2026-11-09"), d("2026-11-15")).len(), 5);
        assert_eq!(next_school_days(&cal, has, d("2026-11-14"), &days, 2).unwrap(), [d("2026-11-16"), d("2026-11-17")]);
        let after = school_days_after(&ctx, &[1, 1, 3]).await.unwrap();
        assert!(after.windows(2).all(|w| w[0] < w[1]), "{after:?}");
        assert!(after.iter().all(|x| days.contains(&x.weekday())));
    }
}
