//! Terms and breaks, and the school-day calendar derived from them.

use chrono::{Datelike, NaiveDate, Weekday};
use serde::{Deserialize, Serialize};

use crate::audit;
use crate::auth::Actor;
use crate::db::Pool;
use crate::ids::new_id;
use crate::time::{now_iso, parse_date, parse_weekday_code, weekday_code};
use crate::{CoreError, CoreResult};

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Term {
    pub id: String,
    pub household_id: String,
    pub name: String,
    pub start_date: String,
    pub end_date: String,
    pub school_days: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TermBreak {
    pub id: String,
    pub term_id: String,
    pub name: String,
    pub start_date: String,
    pub end_date: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TermWithBreaks {
    #[serde(flatten)]
    pub term: Term,
    pub breaks: Vec<TermBreak>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewTerm {
    pub name: String,
    pub start_date: String,
    pub end_date: String,
    pub school_days: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TermPatch {
    pub name: Option<String>,
    pub start_date: Option<String>,
    pub end_date: Option<String>,
    pub school_days: Option<String>,
}

fn normalize_days(s: &str) -> CoreResult<String> {
    let mut days: Vec<Weekday> = Vec::new();
    for part in s.split(',').filter(|p| !p.trim().is_empty()) {
        let w = parse_weekday_code(part)?;
        if !days.contains(&w) {
            days.push(w);
        }
    }
    if days.is_empty() {
        return Err(CoreError::invalid("schoolDays", "Pick at least one school day"));
    }
    days.sort_by_key(|w| w.num_days_from_monday());
    Ok(days.iter().map(|w| weekday_code(*w)).collect::<Vec<_>>().join(","))
}

fn check_range(start: &str, end: &str) -> CoreResult<()> {
    let (s, e) = (parse_date(start)?, parse_date(end)?);
    if e < s {
        return Err(CoreError::invalid("endDate", "End date must be on or after the start date"));
    }
    Ok(())
}

pub async fn create(pool: &Pool, actor: &Actor, t: NewTerm) -> CoreResult<Term> {
    let household_id = actor.household_id.as_str();
    if t.name.trim().is_empty() {
        return Err(CoreError::invalid("name", "Name is required"));
    }
    check_range(&t.start_date, &t.end_date)?;
    let days = normalize_days(t.school_days.as_deref().unwrap_or("MO,TU,WE,TH,FR"))?;
    let id = new_id();
    let now = now_iso();
    sqlx::query("INSERT INTO term (id,household_id,name,start_date,end_date,school_days,created_at,updated_at) VALUES (?,?,?,?,?,?,?,?)")
        .bind(&id)
        .bind(household_id)
        .bind(t.name.trim())
        .bind(&t.start_date)
        .bind(&t.end_date)
        .bind(&days)
        .bind(&now)
        .bind(&now)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "term.create", &id, serde_json::json!({})).await?;
    get(pool, &id).await
}

pub async fn get(pool: &Pool, id: &str) -> CoreResult<Term> {
    sqlx::query_as("SELECT * FROM term WHERE id=?")
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("term"))
}

pub async fn update(pool: &Pool, actor: &Actor, id: &str, p: TermPatch) -> CoreResult<Term> {
    let mut t = get_in(pool, actor, id).await?;
    if let Some(v) = p.name {
        t.name = v.trim().to_string();
    }
    if let Some(v) = p.start_date {
        t.start_date = v;
    }
    if let Some(v) = p.end_date {
        t.end_date = v;
    }
    if let Some(v) = p.school_days {
        t.school_days = normalize_days(&v)?;
    }
    check_range(&t.start_date, &t.end_date)?;
    sqlx::query("UPDATE term SET name=?, start_date=?, end_date=?, school_days=?, updated_at=? WHERE id=?")
        .bind(&t.name)
        .bind(&t.start_date)
        .bind(&t.end_date)
        .bind(&t.school_days)
        .bind(now_iso())
        .bind(id)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "term.update", id, serde_json::json!({})).await?;
    get(pool, id).await
}

/// A term in the actor's household.
pub async fn get_in(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<Term> {
    let t = get(pool, id).await?;
    if t.household_id != actor.household_id {
        return Err(CoreError::not_found("term"));
    }
    Ok(t)
}

pub async fn list(pool: &Pool, household_id: &str) -> CoreResult<Vec<TermWithBreaks>> {
    let terms: Vec<Term> = sqlx::query_as("SELECT * FROM term WHERE household_id=? ORDER BY start_date")
        .bind(household_id)
        .fetch_all(pool)
        .await?;
    let mut out = Vec::with_capacity(terms.len());
    for term in terms {
        let breaks = sqlx::query_as("SELECT * FROM term_break WHERE term_id=? ORDER BY start_date")
            .bind(&term.id)
            .fetch_all(pool)
            .await?;
        out.push(TermWithBreaks { term, breaks });
    }
    Ok(out)
}

/// The term a report is about, from the household's terms (`list`): `term_id` when given (one not
/// among them is NotFound), else the term containing `today`, else the first, else
/// Invalid("termId", "Add a term first"). The report card and Hearth's AI report comments and
/// term narrative use this one rule, so they always name the same term.
pub fn pick<'a>(all: &'a [TermWithBreaks], term_id: Option<&str>, today: NaiveDate) -> CoreResult<&'a TermWithBreaks> {
    match term_id {
        Some(id) => all.iter().find(|t| t.term.id == id).ok_or_else(|| CoreError::not_found("term")),
        None => all
            .iter()
            .find(|t| {
                parse_date(&t.term.start_date).is_ok_and(|s| s <= today)
                    && parse_date(&t.term.end_date).is_ok_and(|e| e >= today)
            })
            .or(all.first())
            .ok_or_else(|| CoreError::invalid("termId", "Add a term first")),
    }
}

pub async fn add_break(
    pool: &Pool,
    actor: &Actor,
    term_id: &str,
    name: &str,
    start: &str,
    end: &str,
) -> CoreResult<TermBreak> {
    get_in(pool, actor, term_id).await?;
    if name.trim().is_empty() {
        return Err(CoreError::invalid("name", "Name is required"));
    }
    check_range(start, end)?;
    let id = new_id();
    sqlx::query("INSERT INTO term_break (id,term_id,name,start_date,end_date) VALUES (?,?,?,?,?)")
        .bind(&id)
        .bind(term_id)
        .bind(name.trim())
        .bind(start)
        .bind(end)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "term.addBreak", &id, serde_json::json!({ "termId": term_id })).await?;
    Ok(sqlx::query_as("SELECT * FROM term_break WHERE id=?").bind(&id).fetch_one(pool).await?)
}

pub async fn remove_break(pool: &Pool, actor: &Actor, break_id: &str) -> CoreResult<()> {
    if household_of_break(pool, break_id).await? != actor.household_id {
        return Err(CoreError::not_found("break"));
    }
    let r = sqlx::query("DELETE FROM term_break WHERE id=?").bind(break_id).execute(pool).await?;
    if r.rows_affected() == 0 {
        return Err(CoreError::not_found("break"));
    }
    audit::record(pool, Some(actor), "term.removeBreak", break_id, serde_json::json!({})).await?;
    Ok(())
}

/// Household id that owns a term (for authorization).
pub async fn household_of_term(pool: &Pool, term_id: &str) -> CoreResult<String> {
    Ok(get(pool, term_id).await?.household_id)
}

/// Household id that owns a break (for authorization).
pub async fn household_of_break(pool: &Pool, break_id: &str) -> CoreResult<String> {
    sqlx::query_scalar("SELECT t.household_id FROM term_break b JOIN term t ON t.id=b.term_id WHERE b.id=?")
        .bind(break_id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("break"))
}

#[derive(Debug, Clone)]
struct CalTerm {
    start: NaiveDate,
    end: NaiveDate,
    days: Vec<Weekday>,
    breaks: Vec<(NaiveDate, NaiveDate, String)>,
}

/// The household's school-day calendar: terms, school-day sets and breaks.
#[derive(Debug, Clone, Default)]
pub struct SchoolCalendar {
    terms: Vec<CalTerm>,
}

impl SchoolCalendar {
    pub fn from_terms(terms: &[TermWithBreaks]) -> CoreResult<Self> {
        let mut out = Vec::new();
        for t in terms {
            let days = t
                .term
                .school_days
                .split(',')
                .filter(|p| !p.is_empty())
                .map(parse_weekday_code)
                .collect::<CoreResult<Vec<_>>>()?;
            let breaks = t
                .breaks
                .iter()
                .map(|b| Ok((parse_date(&b.start_date)?, parse_date(&b.end_date)?, b.name.clone())))
                .collect::<CoreResult<Vec<_>>>()?;
            out.push(CalTerm {
                start: parse_date(&t.term.start_date)?,
                end: parse_date(&t.term.end_date)?,
                days,
                breaks,
            });
        }
        Ok(Self { terms: out })
    }

    pub async fn load(pool: &Pool, household_id: &str) -> CoreResult<Self> {
        Self::from_terms(&list(pool, household_id).await?)
    }

    /// The name of the break covering `d`, if any.
    pub fn break_on(&self, d: NaiveDate) -> Option<&str> {
        self.terms.iter().flat_map(|t| t.breaks.iter()).find(|(s, e, _)| d >= *s && d <= *e).map(|(_, _, n)| n.as_str())
    }

    /// True when `d` is inside a term, on one of its school days, and not in a break.
    pub fn is_school_day(&self, d: NaiveDate) -> bool {
        self.terms.iter().any(|t| {
            d >= t.start
                && d <= t.end
                && t.days.contains(&d.weekday())
                && !t.breaks.iter().any(|(s, e, _)| d >= *s && d <= *e)
        })
    }

    /// School days in `[a, b]` inclusive.
    pub fn school_days_between(&self, a: NaiveDate, b: NaiveDate) -> u32 {
        a.iter_days().take_while(|d| *d <= b).filter(|d| self.is_school_day(*d)).count() as u32
    }

    /// The term containing `d`, by index in start order.
    pub fn term_index_on(&self, d: NaiveDate) -> Option<usize> {
        self.terms.iter().position(|t| d >= t.start && d <= t.end)
    }

    /// 1-based school day number of `d` within its term (counting `d` if it is a school day).
    pub fn school_day_number(&self, d: NaiveDate) -> Option<u32> {
        let t = &self.terms[self.term_index_on(d)?];
        Some(self.school_days_between(t.start, d))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::testutil;

    fn d(s: &str) -> NaiveDate {
        parse_date(s).unwrap()
    }

    #[tokio::test]
    async fn pick_names_the_given_current_or_first_term() {
        let pool = open_in_memory().await.unwrap();
        let (h, a) = testutil::guardian(&pool).await;
        assert!(matches!(pick(&[], None, d("2026-11-13")), Err(CoreError::Invalid { .. })), "no term yet");
        for (name, start, end) in [("Fall", "2026-08-17", "2026-12-18"), ("Spring", "2027-01-04", "2027-05-21")] {
            let t = NewTerm { name: name.into(), start_date: start.into(), end_date: end.into(), school_days: None };
            create(&pool, &a, t).await.unwrap();
        }
        let all = list(&pool, &h.id).await.unwrap();
        assert_eq!(pick(&all, None, d("2027-02-01")).unwrap().term.name, "Spring", "the term containing today");
        assert_eq!(pick(&all, None, d("2026-12-25")).unwrap().term.name, "Fall", "between terms: the first");
        assert_eq!(pick(&all, Some(&all[1].term.id), d("2026-11-13")).unwrap().term.name, "Spring");
        assert!(matches!(pick(&all, Some("elsewhere"), d("2026-11-13")), Err(CoreError::NotFound(_))));
    }

    #[tokio::test]
    async fn term_with_one_week_break() {
        let pool = open_in_memory().await.unwrap();
        let (h, a) = testutil::guardian(&pool).await;
        let t = create(
            &pool,
            &a,
            NewTerm {
                name: "Fall term".into(),
                start_date: "2026-08-17".into(),
                end_date: "2026-12-18".into(),
                school_days: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(t.school_days, "MO,TU,WE,TH,FR");
        add_break(&pool, &a, &t.id, "Thanksgiving week", "2026-11-23", "2026-11-27").await.unwrap();
        let cal = SchoolCalendar::load(&pool, &h.id).await.unwrap();
        assert!(cal.is_school_day(d("2026-11-20")));
        assert!(!cal.is_school_day(d("2026-11-21"))); // Saturday
        assert!(!cal.is_school_day(d("2026-11-24"))); // break
        assert!(!cal.is_school_day(d("2026-12-21"))); // after term
        assert_eq!(cal.break_on(d("2026-11-25")), Some("Thanksgiving week"));
        // Nov 16 – Dec 4: three weeks, one is a break -> 10 school days.
        assert_eq!(cal.school_days_between(d("2026-11-16"), d("2026-12-04")), 10);
        assert_eq!(cal.school_day_number(d("2026-08-17")), Some(1));
    }

    #[tokio::test]
    async fn validation_and_updates() {
        let pool = open_in_memory().await.unwrap();
        let (_h, a) = testutil::guardian(&pool).await;
        let bad = create(
            &pool,
            &a,
            NewTerm {
                name: "X".into(),
                start_date: "2026-12-01".into(),
                end_date: "2026-11-01".into(),
                school_days: None,
            },
        )
        .await;
        assert!(bad.is_err());
        let t = create(
            &pool,
            &a,
            NewTerm {
                name: "X".into(),
                start_date: "2026-08-01".into(),
                end_date: "2026-12-01".into(),
                school_days: Some("th,mo".into()),
            },
        )
        .await
        .unwrap();
        assert_eq!(t.school_days, "MO,TH");
        let u = update(&pool, &a, &t.id, TermPatch { school_days: Some("MO,TU,WE,TH".into()), ..Default::default() })
            .await
            .unwrap();
        assert_eq!(u.school_days, "MO,TU,WE,TH");
        let b = add_break(&pool, &a, &t.id, "B", "2026-09-01", "2026-09-02").await.unwrap();
        remove_break(&pool, &a, &b.id).await.unwrap();
        assert!(remove_break(&pool, &a, &b.id).await.is_err());
    }
}
