//! Recurrence expansion (RFC 5545 RRULE) plus per-occurrence exceptions, in the household
//! time zone.

use chrono::Duration;
use chrono_tz::Tz;
use rrule::RRuleSet;
use serde::Serialize;

use super::blocks::{self, Block};
use crate::db::Pool;
use crate::time::{UtcTime, format_iso, parse_iso, to_local};
use crate::{CoreError, CoreResult, household};

/// Build an RRULE set anchored at `start` (wall-clock time in `tz`, so 8:00 stays 8:00 across
/// DST changes).
pub fn parse_set(rrule: &str, start: UtcTime, tz: Tz) -> CoreResult<RRuleSet> {
    let local = to_local(start, tz);
    let text = format!("DTSTART;TZID={}:{}\nRRULE:{}", tz.name(), local.format("%Y%m%dT%H%M%S"), rrule);
    text.parse::<RRuleSet>().map_err(|e| CoreError::invalid("rrule", format!("Repeat rule is not valid: {e}")))
}

/// Raw recurrence instants of a rule in `[from, to)`.
pub fn instants(rrule: &str, start: UtcTime, tz: Tz, from: UtcTime, to: UtcTime) -> CoreResult<Vec<UtcTime>> {
    let rtz = rrule::Tz::Tz(tz);
    let set = parse_set(rrule, start, tz)?
        .after((from - Duration::seconds(1)).with_timezone(&rtz))
        .before(to.with_timezone(&rtz));
    Ok(set
        .all(u16::MAX)
        .dates
        .into_iter()
        .map(|d| d.with_timezone(&chrono::Utc))
        .filter(|d| *d >= from && *d < to)
        .collect())
}

#[derive(Debug, Clone, sqlx::FromRow, PartialEq)]
pub struct Exception {
    pub id: String,
    pub block_id: String,
    pub occurrence_start: String,
    pub kind: String,
    pub new_start_at: Option<String>,
    pub new_duration_min: Option<i64>,
    pub status: Option<String>,
}

/// One concrete appearance of a block on the calendar.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Occurrence {
    /// Block id, or `ext:<id>` for an imported external event.
    pub block_id: String,
    /// The occurrence's original start (identifies it for moves and status), UTC ISO.
    pub occurrence_start: String,
    pub start: String,
    pub end: String,
    pub duration_min: i64,
    pub title: String,
    pub category_id: Option<String>,
    pub student_ids: Vec<String>,
    pub together: bool,
    pub status: String,
    /// `local`, `program` or `external`.
    pub source: String,
    pub pinned: bool,
    pub recurring: bool,
    pub lesson_id: Option<String>,
    pub assignment_id: Option<String>,
    pub notes: Option<String>,
}

impl Occurrence {
    pub fn start_utc(&self) -> UtcTime {
        parse_iso(&self.start).expect("occurrence start is ISO")
    }
    pub fn end_utc(&self) -> UtcTime {
        parse_iso(&self.end).expect("occurrence end is ISO")
    }
    /// True if the occurrence is in `student_id`'s lane (the together lane counts for everyone).
    pub fn in_lane(&self, student_id: &str) -> bool {
        self.together || self.student_ids.iter().any(|s| s == student_id)
    }
}

pub async fn exceptions_for(pool: &Pool, block_id: &str) -> CoreResult<Vec<Exception>> {
    Ok(sqlx::query_as("SELECT * FROM block_exception WHERE block_id=?").bind(block_id).fetch_all(pool).await?)
}

/// How far an exception may move an occurrence and still be found by a range query.
const MOVE_PAD_DAYS: i64 = 62;

fn make(b: &Block, occ_start: UtcTime, start: UtcTime, duration: i64, status: &str) -> Occurrence {
    Occurrence {
        block_id: b.row.id.clone(),
        occurrence_start: format_iso(occ_start),
        start: format_iso(start),
        end: format_iso(start + Duration::minutes(duration)),
        duration_min: duration,
        title: b.row.title.clone(),
        category_id: Some(b.row.category_id.clone()),
        student_ids: b.student_ids.clone(),
        together: b.together,
        status: status.to_string(),
        // A pack's calendar dates are a read-only overlay, never program-feed dates.
        source: if b.row.source_pack_id.is_some() { "overlay".into() } else { b.row.source.clone() },
        pinned: b.row.pinned,
        recurring: b.row.rrule.is_some(),
        lesson_id: b.row.lesson_id.clone(),
        assignment_id: b.row.assignment_id.clone(),
        notes: b.row.notes.clone(),
    }
}

/// Expand one block into occurrences starting in `[from, to)`.
pub fn expand_block(
    b: &Block,
    exceptions: &[Exception],
    tz: Tz,
    from: UtcTime,
    to: UtcTime,
) -> CoreResult<Vec<Occurrence>> {
    let start = parse_iso(&b.row.start_at)?;
    let Some(rule) = &b.row.rrule else {
        let mut out = Vec::new();
        if start >= from && start < to {
            out.push(make(b, start, start, b.row.duration_min, &b.row.status));
        }
        return Ok(out);
    };
    let pad = Duration::days(MOVE_PAD_DAYS);
    let mut out = Vec::new();
    for occ in instants(rule, start, tz, from - pad, to + pad)? {
        let key = format_iso(occ);
        let mine: Vec<&Exception> = exceptions.iter().filter(|e| e.occurrence_start == key).collect();
        if mine.iter().any(|e| e.kind == "cancelled") {
            continue;
        }
        let (mut at, mut dur) = (occ, b.row.duration_min);
        if let Some(m) = mine.iter().find(|e| e.kind == "moved") {
            if let Some(ns) = &m.new_start_at {
                at = parse_iso(ns)?;
            }
            dur = m.new_duration_min.unwrap_or(dur);
        }
        let status =
            mine.iter().find(|e| e.kind == "status").and_then(|e| e.status.clone()).unwrap_or_else(|| "planned".into());
        if at >= from && at < to {
            out.push(make(b, occ, at, dur, &status));
        }
    }
    Ok(out)
}

/// Every block occurrence of a household in `[from, to)`, sorted by start.
pub async fn occurrences(pool: &Pool, household_id: &str, from: UtcTime, to: UtcTime) -> CoreResult<Vec<Occurrence>> {
    let tz = household::get(pool, household_id).await?.tz();
    let mut out = Vec::new();
    for b in blocks::list(pool, household_id).await? {
        let ex = if b.row.rrule.is_some() { exceptions_for(pool, &b.row.id).await? } else { vec![] };
        out.extend(expand_block(&b, &ex, tz, from, to)?);
    }
    out.sort_by(|a, b| a.start.cmp(&b.start).then(a.title.cmp(&b.title)));
    Ok(out)
}

/// [`occurrences`] plus the done and skipped occurrences of deleted blocks kept for their history
/// (ADR-170). Only the Progress habits charts (D1 adherence, D2 time on task) read this; every
/// schedule view uses [`occurrences`], which leaves deleted blocks out.
pub async fn history_occurrences(
    pool: &Pool,
    household_id: &str,
    from: UtcTime,
    to: UtcTime,
) -> CoreResult<Vec<Occurrence>> {
    let tz = household::get(pool, household_id).await?.tz();
    let mut out = occurrences(pool, household_id, from, to).await?;
    for b in blocks::list_deleted(pool, household_id).await? {
        let ex = if b.row.rrule.is_some() { exceptions_for(pool, &b.row.id).await? } else { vec![] };
        out.extend(
            expand_block(&b, &ex, tz, from, to)?.into_iter().filter(|o| o.status == "done" || o.status == "skipped"),
        );
    }
    out.sort_by(|a, b| a.start.cmp(&b.start).then(a.title.cmp(&b.title)));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::blocks::{NewBlock, create};
    use crate::scheduler::testkit::week;

    fn t(s: &str) -> UtcTime {
        parse_iso(s).unwrap()
    }

    async fn insert_exception(pool: &Pool, block: &str, occ: &str, kind: &str, new_start: Option<&str>) {
        sqlx::query("INSERT INTO block_exception (id,block_id,occurrence_start,kind,new_start_at) VALUES (?,?,?,?,?)")
            .bind(crate::ids::new_id())
            .bind(block)
            .bind(occ)
            .bind(kind)
            .bind(new_start)
            .execute(pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn weekly_rule_keeps_local_time_across_dst_and_applies_exceptions() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        // Mondays at 8:00 Chicago, starting before the 2026-11-01 fall-back.
        let b = create(
            &pool,
            &w.actor,
            NewBlock {
                title: "Math".into(),
                category_id: w.cat_eli.clone(),
                start_at: "2026-10-19T13:00:00Z".into(),
                duration_min: 60,
                rrule: Some("FREQ=WEEKLY;BYDAY=MO".into()),
                student_ids: vec![w.eli.clone()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let hid = &w.actor.household_id;
        let occ = occurrences(&pool, hid, t("2026-10-19T00:00:00Z"), t("2026-11-17T00:00:00Z")).await.unwrap();
        let starts: Vec<_> = occ.iter().map(|o| o.start.clone()).collect();
        assert_eq!(
            starts,
            vec![
                "2026-10-19T13:00:00Z",
                "2026-10-26T13:00:00Z",
                "2026-11-02T14:00:00Z",
                "2026-11-09T14:00:00Z",
                "2026-11-16T14:00:00Z"
            ]
        );
        assert!(occ.iter().all(|o| o.recurring && o.status == "planned"));

        insert_exception(&pool, &b.row.id, "2026-11-02T14:00:00Z", "cancelled", None).await;
        insert_exception(&pool, &b.row.id, "2026-11-09T14:00:00Z", "moved", Some("2026-11-11T16:00:00Z")).await;
        let occ = occurrences(&pool, hid, t("2026-10-19T00:00:00Z"), t("2026-11-17T00:00:00Z")).await.unwrap();
        let starts: Vec<_> = occ.iter().map(|o| o.start.clone()).collect();
        assert_eq!(
            starts,
            vec!["2026-10-19T13:00:00Z", "2026-10-26T13:00:00Z", "2026-11-11T16:00:00Z", "2026-11-16T14:00:00Z"]
        );
        let moved = &occ[2];
        assert_eq!(moved.occurrence_start, "2026-11-09T14:00:00Z");
        assert_eq!(moved.end, "2026-11-11T17:00:00Z");
        // A moved occurrence is found even when its original date is outside the range.
        let only = occurrences(&pool, hid, t("2026-11-11T00:00:00Z"), t("2026-11-12T00:00:00Z")).await.unwrap();
        assert_eq!(only.len(), 1);
    }
}
