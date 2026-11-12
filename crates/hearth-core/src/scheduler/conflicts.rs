//! Overlap detection. Overlaps are flagged, never blocked: a parent may intend a read-aloud
//! during lunch. The together lane counts for every student; external events count for their
//! student, or for everyone when not mapped to one.

use chrono::Duration;
use serde::Serialize;

use super::expand::{Occurrence, occurrences};
use crate::CoreResult;
use crate::db::Pool;
use crate::time::{UtcTime, format_iso, parse_iso};

#[derive(Debug, Clone, sqlx::FromRow)]
struct ExternalRow {
    id: String,
    title: String,
    start_at: String,
    end_at: String,
    student_id: Option<String>,
}

/// Imported external events (not yet adopted) in `[from, to)`, as read-only occurrences.
pub async fn external_occurrences(
    pool: &Pool,
    household_id: &str,
    from: UtcTime,
    to: UtcTime,
) -> CoreResult<Vec<Occurrence>> {
    let rows: Vec<ExternalRow> = sqlx::query_as(
        "SELECT e.id, e.title, e.start_at, e.end_at, e.student_id FROM external_event e
         JOIN calendar_link l ON l.id = e.calendar_link_id
         WHERE l.household_id=? AND e.adopted_block_id IS NULL AND e.start_at < ? AND e.end_at > ?",
    )
    .bind(household_id)
    .bind(format_iso(to))
    .bind(format_iso(from))
    .fetch_all(pool)
    .await?;
    let mut out = Vec::new();
    for r in rows {
        let (s, e) = (parse_iso(&r.start_at)?, parse_iso(&r.end_at)?);
        if s < from || s >= to {
            continue;
        }
        out.push(Occurrence {
            block_id: format!("ext:{}", r.id),
            occurrence_start: format_iso(s),
            start: format_iso(s),
            end: format_iso(e),
            duration_min: (e - s).num_minutes().max(1),
            title: r.title,
            category_id: None,
            together: r.student_id.is_none(),
            student_ids: r.student_id.into_iter().collect(),
            status: "planned".into(),
            source: "external".into(),
            pinned: true,
            recurring: false,
            lesson_id: None,
            assignment_id: None,
            notes: None,
        });
    }
    Ok(out)
}

/// Block occurrences plus external events, sorted by start.
pub async fn all_occurrences(
    pool: &Pool,
    household_id: &str,
    from: UtcTime,
    to: UtcTime,
) -> CoreResult<Vec<Occurrence>> {
    let mut v = occurrences(pool, household_id, from, to).await?;
    v.extend(external_occurrences(pool, household_id, from, to).await?);
    v.sort_by(|a, b| a.start.cmp(&b.start).then(a.title.cmp(&b.title)));
    Ok(v)
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OccurrenceRef {
    pub block_id: String,
    pub occurrence_start: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Conflict {
    pub a: OccurrenceRef,
    pub b: OccurrenceRef,
    /// The shared student lane, or `None` when two together blocks overlap.
    pub student_id: Option<String>,
}

fn shared_lane(a: &Occurrence, b: &Occurrence) -> Option<Option<String>> {
    match (a.together, b.together) {
        (true, true) => Some(None),
        (true, false) => b.student_ids.first().cloned().map(Some),
        (false, true) => a.student_ids.first().cloned().map(Some),
        (false, false) => a.student_ids.iter().find(|s| b.student_ids.contains(s)).cloned().map(Some),
    }
}

fn r(o: &Occurrence) -> OccurrenceRef {
    OccurrenceRef { block_id: o.block_id.clone(), occurrence_start: o.occurrence_start.clone(), title: o.title.clone() }
}

/// Overlapping pairs in `[from, to)` that share a lane.
pub fn find_conflicts(occ: &[Occurrence]) -> Vec<Conflict> {
    let mut out = Vec::new();
    for (i, a) in occ.iter().enumerate() {
        for b in &occ[i + 1..] {
            if b.start_utc() >= a.end_utc() {
                continue;
            }
            if a.start_utc() < b.end_utc()
                && b.start_utc() < a.end_utc()
                && let Some(lane) = shared_lane(a, b)
            {
                out.push(Conflict { a: r(a), b: r(b), student_id: lane });
            }
        }
    }
    out
}

pub async fn conflicts(pool: &Pool, household_id: &str, from: UtcTime, to: UtcTime) -> CoreResult<Vec<Conflict>> {
    // Include occurrences that start a little before `from` so an overlap across the edge is seen.
    let occ = all_occurrences(pool, household_id, from - Duration::days(1), to).await?;
    Ok(find_conflicts(&occ)
        .into_iter()
        .filter(|c| {
            c.a.occurrence_start.as_str() >= format_iso(from).as_str()
                || c.b.occurrence_start.as_str() >= format_iso(from).as_str()
        })
        .collect())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::blocks::{NewBlock, create};
    use crate::scheduler::testkit::week;

    pub async fn external(pool: &Pool, household_id: &str, title: &str, start: &str, end: &str, student: Option<&str>) {
        let link = crate::ids::new_id();
        sqlx::query("INSERT INTO calendar_link (id,household_id,provider,config_json) VALUES (?,?,'google','{}')")
            .bind(&link)
            .bind(household_id)
            .execute(pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO external_event (id,calendar_link_id,external_id,title,start_at,end_at,student_id) VALUES (?,?,?,?,?,?,?)")
            .bind(crate::ids::new_id())
            .bind(&link)
            .bind(crate::ids::new_id())
            .bind(title)
            .bind(start)
            .bind(end)
            .bind(student)
            .execute(pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn thursday_dentist_overlaps_park_time() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let hid = w.actor.household_id.clone();
        // Thursday Nov 12: Park time (together) 13:00–14:00 CST; dentist (June) 13:30–14:30.
        create(
            &pool,
            &w.actor,
            NewBlock {
                title: "Park time".into(),
                category_id: w.cat_life.clone(),
                start_at: "2026-11-12T19:00:00Z".into(),
                duration_min: 60,
                together: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
        // Eli's math earlier does not overlap anything.
        create(
            &pool,
            &w.actor,
            NewBlock {
                title: "Math".into(),
                category_id: w.cat_eli.clone(),
                start_at: "2026-11-12T15:00:00Z".into(),
                duration_min: 60,
                student_ids: vec![w.eli.clone()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        external(&pool, &hid, "Dentist", "2026-11-12T19:30:00Z", "2026-11-12T20:30:00Z", Some(&w.june)).await;
        let from = parse_iso("2026-11-09T06:00:00Z").unwrap();
        let to = parse_iso("2026-11-14T06:00:00Z").unwrap();
        let all = all_occurrences(&pool, &hid, from, to).await.unwrap();
        assert_eq!(all.iter().filter(|o| o.source == "external").count(), 1);
        let c = conflicts(&pool, &hid, from, to).await.unwrap();
        assert_eq!(c.len(), 1);
        let titles = [c[0].a.title.as_str(), c[0].b.title.as_str()];
        assert!(titles.contains(&"Park time") && titles.contains(&"Dentist"));
        assert_eq!(c[0].student_id.as_deref(), Some(w.june.as_str()));
    }
}
