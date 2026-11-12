//! Progress through a textbook and its projected finish date at a pace (units per week),
//! counted over real school days (terms, school-day sets, breaks).

use chrono::{Datelike, NaiveDate};
use serde::Serialize;

use super::structure::{Node, nodes};
use super::textbooks;
use crate::CoreResult;
use crate::auth::Actor;
use crate::db::Pool;
use crate::terms::SchoolCalendar;
use crate::time::format_date;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Projection {
    pub done: i64,
    pub total: i64,
    /// What a "unit" is for this book: section, lesson_step, page_range or chapter.
    pub unit_kind: String,
    pub pace: i64,
    pub current_chapter: Option<String>,
    /// `None` when the book has no structure yet.
    pub projected_finish: Option<String>,
}

/// The work units of a book: its sections, else lesson steps, else page ranges, else chapters.
pub fn units(all: &[Node]) -> (String, Vec<&Node>) {
    for kind in ["section", "lesson_step", "page_range", "chapter"] {
        let v: Vec<&Node> = all.iter().filter(|n| n.kind == kind).collect();
        if !v.is_empty() {
            return (kind.to_string(), v);
        }
    }
    ("chapter".into(), vec![])
}

/// Walk school days from `from` (exclusive) consuming `pace` units a week until `remaining`
/// is done. Past the last term, Monday–Friday count as school days.
pub fn finish_date(
    cal: &SchoolCalendar,
    from: NaiveDate,
    remaining: i64,
    pace: i64,
    last_term_end: Option<NaiveDate>,
) -> Option<NaiveDate> {
    if remaining <= 0 {
        return Some(from);
    }
    if pace <= 0 {
        return None;
    }
    // Units per school day, assuming the week's school days (count Mon–Fri when unknown).
    let per_day = pace as f64 / 5.0;
    let mut left = remaining as f64;
    let mut d = from;
    for _ in 0..3660 {
        d = d.succ_opt()?;
        let school = match last_term_end {
            Some(end) if d <= end => cal.is_school_day(d),
            _ => d.weekday().num_days_from_monday() < 5,
        };
        if school {
            left -= per_day;
            if left <= 1e-9 {
                return Some(d);
            }
        }
    }
    None
}

pub async fn projection(
    pool: &Pool,
    actor: &Actor,
    textbook_id: &str,
    pace: Option<i64>,
    today: NaiveDate,
) -> CoreResult<Projection> {
    let tb = textbooks::get(pool, actor, textbook_id).await?;
    let all = nodes(pool, textbook_id).await?;
    let (unit_kind, us) = units(&all);
    let done = us.iter().filter(|n| n.status == "done").count() as i64;
    let total = us.len() as i64;
    let pace = pace.unwrap_or(tb.row.pace_units_per_week).clamp(1, 14);
    let current_chapter = all
        .iter()
        .filter(|n| n.kind == "chapter")
        .find(|c| {
            let kids: Vec<&Node> =
                all.iter().filter(|n| n.parent_id.as_deref() == Some(c.id.as_str()) && n.kind == unit_kind).collect();
            if kids.is_empty() { c.status != "done" } else { kids.iter().any(|k| k.status != "done") }
        })
        .and_then(|c| c.number.clone());
    let projected_finish = if total == 0 {
        None
    } else {
        let household = crate::household::get(pool, &actor.household_id).await?;
        let terms = crate::terms::list(pool, &household.id).await?;
        let cal = SchoolCalendar::from_terms(&terms)?;
        let last_end = terms.iter().filter_map(|t| crate::time::parse_date(&t.term.end_date).ok()).max();
        finish_date(&cal, today, total - done, pace, last_end).map(format_date)
    };
    Ok(Projection { done, total, unit_kind, pace, current_chapter, projected_finish })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::books::structure::{QuickEntry, quick_entry, set_status, tests::sample_textbook};
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;
    use crate::time::parse_date;

    #[tokio::test]
    async fn pace_and_breaks_move_the_date() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let tb = sample_textbook(&pool, &w).await;
        let tree = quick_entry(
            &pool,
            &w.actor,
            QuickEntry { textbook_id: tb.clone(), chapters: 2, sections_per_chapter: vec![5], ..Default::default() },
        )
        .await
        .unwrap();
        for s in &tree[0].children[..2] {
            set_status(&pool, &w.actor, &s.node.id, "done").await.unwrap();
        }
        let today = parse_date("2026-11-09").unwrap(); // Monday
        let p4 = projection(&pool, &w.actor, &tb, Some(4), today).await.unwrap();
        assert_eq!((p4.done, p4.total, p4.unit_kind.as_str()), (2, 10, "section"));
        assert_eq!(p4.current_chapter.as_deref(), Some("1"));
        // 8 units at 4/week = 10 school days: Nov 10–13, 16–20, then Thanksgiving week off -> Nov 30.
        assert_eq!(p4.projected_finish.as_deref(), Some("2026-11-30"));
        let p2 = projection(&pool, &w.actor, &tb, Some(2), today).await.unwrap();
        assert!(p2.projected_finish > p4.projected_finish, "slower pace finishes later");
        // Without the break the same pace finishes a week earlier.
        let cal = SchoolCalendar::default();
        assert_eq!(finish_date(&cal, today, 8, 4, None), Some(parse_date("2026-11-23").unwrap()));
    }
}
