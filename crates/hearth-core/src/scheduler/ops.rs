//! Editing occurrences: move with scope (this / this and following / all) and per-occurrence status.

use chrono::{Duration, Weekday};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::blocks::{self, Block, BlockPatch, NewBlock};
use super::expand::{exceptions_for, instants};
use crate::auth::Actor;
use crate::db::Pool;
use crate::ids::new_id;
use crate::time::{UtcTime, format_iso, parse_iso, parse_weekday_code, to_local, weekday_code};
use crate::{CoreError, CoreResult, audit, household};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    This,
    Following,
    All,
}

fn split_rule(rule: &str) -> Vec<(String, String)> {
    rule.split(';')
        .filter(|p| !p.is_empty())
        .filter_map(|p| p.split_once('=').map(|(k, v)| (k.to_ascii_uppercase(), v.to_string())))
        .collect()
}

fn join_rule(parts: &[(String, String)]) -> String {
    parts.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(";")
}

fn shift_weekday(w: Weekday, days: i64) -> Weekday {
    let n = (w.num_days_from_monday() as i64 + days).rem_euclid(7);
    let mut d = Weekday::Mon;
    for _ in 0..n {
        d = d.succ();
    }
    d
}

/// Shift plain BYDAY codes (MO, TU…) by `days`; positional codes (+1MO) are left alone.
pub fn shift_byday(rule: &str, days: i64) -> String {
    if days.rem_euclid(7) == 0 {
        return rule.to_string();
    }
    let parts = split_rule(rule)
        .into_iter()
        .map(|(k, v)| {
            if k != "BYDAY" {
                return (k, v);
            }
            let shifted = v
                .split(',')
                .map(|code| match parse_weekday_code(code) {
                    Ok(w) if code.len() == 2 => weekday_code(shift_weekday(w, days)).to_string(),
                    _ => code.to_string(),
                })
                .collect::<Vec<_>>()
                .join(",");
            (k, shifted)
        })
        .collect::<Vec<_>>();
    join_rule(&parts)
}

fn local_day_delta(from: UtcTime, to: UtcTime, tz: Tz) -> i64 {
    (to_local(to, tz).date() - to_local(from, tz).date()).num_days()
}

/// Move one occurrence (or a run of them) to `new_start` (and optionally a new duration).
#[allow(clippy::too_many_arguments)]
pub async fn move_occurrence(
    pool: &Pool,
    actor: &Actor,
    block_id: &str,
    occurrence_start: &str,
    new_start: &str,
    new_duration: Option<i64>,
    scope: Scope,
) -> CoreResult<Block> {
    let hid = actor.household_id.clone();
    let b = blocks::get(pool, &hid, block_id).await?;
    if b.row.source == "external" {
        return Err(CoreError::invalid("blockId", "Events from other calendars are read-only"));
    }
    let tz = household::get(pool, &hid).await?.tz();
    let occ = parse_iso(occurrence_start)?;
    let to = parse_iso(new_start)?;
    if let Some(d) = new_duration
        && d <= 0
    {
        return Err(CoreError::invalid("newDuration", "Duration must be more than zero"));
    }
    let detail = json!({ "occurrenceStart": occurrence_start, "newStart": new_start, "scope": scope });
    let Some(rule) = b.row.rrule.clone() else {
        let p = BlockPatch { start_at: Some(format_iso(to)), duration_min: new_duration, ..Default::default() };
        let out = blocks::apply_patch(pool, &hid, block_id, p).await?;
        audit::record(pool, Some(actor), "schedule.moveOccurrence", block_id, detail).await?;
        return Ok(out);
    };
    let base_start = parse_iso(&b.row.start_at)?;
    let scope = if scope == Scope::Following && occ <= base_start { Scope::All } else { scope };
    let out = match scope {
        Scope::This => {
            sqlx::query("DELETE FROM block_exception WHERE block_id=? AND occurrence_start=? AND kind='moved'")
                .bind(block_id)
                .bind(format_iso(occ))
                .execute(pool)
                .await?;
            sqlx::query("INSERT INTO block_exception (id,block_id,occurrence_start,kind,new_start_at,new_duration_min) VALUES (?,?,?,'moved',?,?)")
                .bind(new_id())
                .bind(block_id)
                .bind(format_iso(occ))
                .bind(format_iso(to))
                .bind(new_duration)
                .execute(pool)
                .await?;
            b
        }
        Scope::All => {
            let delta = to - occ;
            let days = local_day_delta(occ, to, tz);
            let p = BlockPatch {
                start_at: Some(format_iso(base_start + delta)),
                duration_min: new_duration,
                rrule: Some(Some(shift_byday(&rule, days))),
                ..Default::default()
            };
            let out = blocks::apply_patch(pool, &hid, block_id, p).await?;
            for e in exceptions_for(pool, block_id).await? {
                let shifted = format_iso(parse_iso(&e.occurrence_start)? + delta);
                sqlx::query("UPDATE block_exception SET occurrence_start=? WHERE id=?")
                    .bind(shifted)
                    .bind(&e.id)
                    .execute(pool)
                    .await?;
            }
            out
        }
        Scope::Following => {
            let mut parts = split_rule(&rule);
            let count = parts.iter().find(|(k, _)| k == "COUNT").and_then(|(_, v)| v.parse::<i64>().ok());
            // End the original series just before this occurrence.
            let until = (occ - Duration::seconds(1)).format("%Y%m%dT%H%M%SZ").to_string();
            let mut original: Vec<_> = parts.iter().filter(|(k, _)| k != "COUNT" && k != "UNTIL").cloned().collect();
            original.push(("UNTIL".into(), until));
            blocks::apply_patch(
                pool,
                &hid,
                block_id,
                BlockPatch { rrule: Some(Some(join_rule(&original))), ..Default::default() },
            )
            .await?;
            // The new series carries on from the new start, with the remaining count if any.
            if let Some(c) = count {
                let before = instants(&rule, base_start, tz, base_start, occ)?.len() as i64;
                for p in parts.iter_mut().filter(|(k, _)| k == "COUNT") {
                    p.1 = (c - before).max(1).to_string();
                }
            }
            let new_rule = shift_byday(&join_rule(&parts), local_day_delta(occ, to, tz));
            sqlx::query("DELETE FROM block_exception WHERE block_id=? AND occurrence_start>=?")
                .bind(block_id)
                .bind(format_iso(occ))
                .execute(pool)
                .await?;
            let nb = NewBlock {
                title: b.row.title.clone(),
                category_id: b.row.category_id.clone(),
                start_at: format_iso(to),
                duration_min: new_duration.unwrap_or(b.row.duration_min),
                rrule: Some(new_rule),
                student_ids: b.student_ids.clone(),
                together: b.together,
                lesson_id: b.row.lesson_id.clone(),
                assignment_id: b.row.assignment_id.clone(),
                pinned: b.row.pinned,
                notes: b.row.notes.clone(),
                source: Some(b.row.source.clone()),
                rhythm_apply_key: None,
            };
            blocks::insert(pool, &hid, &nb).await?
        }
    };
    audit::record(pool, Some(actor), "schedule.moveOccurrence", block_id, detail).await?;
    Ok(out)
}

pub const STATUSES: [&str; 4] = ["planned", "now", "done", "skipped"];

/// Set one occurrence's status. Single blocks keep it in a column; recurring blocks get a
/// `status` exception so other days are untouched.
pub async fn set_status(
    pool: &Pool,
    actor: &Actor,
    block_id: &str,
    occurrence_start: &str,
    status: &str,
) -> CoreResult<()> {
    if !STATUSES.contains(&status) {
        return Err(CoreError::invalid("status", "Unknown status"));
    }
    let b = blocks::get(pool, &actor.household_id, block_id).await?;
    let old: String = if b.row.rrule.is_none() {
        b.row.status.clone()
    } else {
        let occ = format_iso(parse_iso(occurrence_start)?);
        sqlx::query_scalar(
            "SELECT status FROM block_exception WHERE block_id=? AND occurrence_start=? AND kind='status'",
        )
        .bind(block_id)
        .bind(&occ)
        .fetch_optional(pool)
        .await?
        .flatten()
        .unwrap_or_else(|| b.row.status.clone())
    };
    if b.row.rrule.is_none() {
        sqlx::query("UPDATE schedule_block SET status=?, updated_at=? WHERE id=?")
            .bind(status)
            .bind(crate::time::now_iso())
            .bind(block_id)
            .execute(pool)
            .await?;
    } else {
        let occ = format_iso(parse_iso(occurrence_start)?);
        sqlx::query("DELETE FROM block_exception WHERE block_id=? AND occurrence_start=? AND kind='status'")
            .bind(block_id)
            .bind(&occ)
            .execute(pool)
            .await?;
        sqlx::query("INSERT INTO block_exception (id,block_id,occurrence_start,kind,status) VALUES (?,?,?,'status',?)")
            .bind(new_id())
            .bind(block_id)
            .bind(&occ)
            .bind(status)
            .execute(pool)
            .await?;
    }
    audit::record(
        pool,
        Some(actor),
        "schedule.setStatus",
        block_id,
        json!({ "occurrenceStart": occurrence_start, "status": status }),
    )
    .await?;
    if old != status {
        // PROGRESS_ANALYTICS §2: schedule adherence.
        let occ = format_iso(parse_iso(occurrence_start)?);
        sqlx::query("INSERT INTO block_status_event (id, block_id, occurrence_start, status, at) VALUES (?,?,?,?,?)")
            .bind(new_id())
            .bind(block_id)
            .bind(&occ)
            .bind(status)
            .bind(crate::time::now_iso())
            .execute(pool)
            .await?;
        let ev = json!({ "block_id": block_id, "occurrence": occurrence_start, "old": old, "new": status });
        crate::plugins::events::emit(pool, &actor.household_id, "block.status_changed", ev).await;
    }
    Ok(())
}

/// Log something already done as a one-off block marked done (`schedule.logDone`; voice logging,
/// S348, ADR-148; usable by hand). Guardians only. No repeat rule, no program source or rhythm key,
/// and the start must not be in the future. It is `blocks::create` (same checks and audit) then
/// [`set_status`] (same audit and events); if marking it done fails, the new block is removed again
/// ([`blocks::purge`]).
/// Attendance follows from the done block, so nothing else is written.
pub async fn log_done(pool: &Pool, actor: &Actor, mut b: NewBlock) -> CoreResult<Block> {
    actor.require_guardian()?;
    if b.rrule.as_deref().is_some_and(|r| !r.trim().is_empty()) {
        return Err(CoreError::invalid("rrule", "A logged block happens once"));
    }
    b.rrule = None;
    b.source = None;
    b.rhythm_apply_key = None;
    if parse_iso(&b.start_at)? > chrono::Utc::now() {
        return Err(CoreError::invalid("startAt", "You can only log what has already happened"));
    }
    let block = blocks::create(pool, actor, b).await?;
    if let Err(e) = set_status(pool, actor, &block.row.id, &block.row.start_at, "done").await {
        let _ = blocks::purge(pool, actor, &block.row.id).await;
        return Err(e);
    }
    blocks::get(pool, &actor.household_id, &block.row.id).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::expand::occurrences;
    use crate::scheduler::testkit::week;

    fn t(s: &str) -> UtcTime {
        parse_iso(s).unwrap()
    }

    async fn weekly(pool: &Pool, w: &crate::scheduler::testkit::Week) -> Block {
        blocks::create(
            pool,
            &w.actor,
            NewBlock {
                title: "Math".into(),
                category_id: w.cat_eli.clone(),
                start_at: "2026-11-02T15:00:00Z".into(), // Mondays 9:00 CST
                duration_min: 60,
                rrule: Some("FREQ=WEEKLY;BYDAY=MO".into()),
                student_ids: vec![w.eli.clone()],
                ..Default::default()
            },
        )
        .await
        .unwrap()
    }

    async fn starts(pool: &Pool, hid: &str) -> Vec<String> {
        occurrences(pool, hid, t("2026-11-01T00:00:00Z"), t("2026-12-01T00:00:00Z"))
            .await
            .unwrap()
            .into_iter()
            .map(|o| o.start)
            .collect()
    }

    #[test]
    fn byday_shift() {
        assert_eq!(shift_byday("FREQ=WEEKLY;BYDAY=MO,WE", 1), "FREQ=WEEKLY;BYDAY=TU,TH");
        assert_eq!(shift_byday("FREQ=WEEKLY;BYDAY=SU", 1), "FREQ=WEEKLY;BYDAY=MO");
        assert_eq!(shift_byday("FREQ=MONTHLY;BYDAY=+1MO", 1), "FREQ=MONTHLY;BYDAY=+1MO");
    }

    #[tokio::test]
    async fn move_this_only() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = weekly(&pool, &w).await;
        move_occurrence(&pool, &w.actor, &b.row.id, "2026-11-09T15:00:00Z", "2026-11-10T16:00:00Z", None, Scope::This)
            .await
            .unwrap();
        assert_eq!(
            starts(&pool, &w.actor.household_id).await,
            vec![
                "2026-11-02T15:00:00Z",
                "2026-11-10T16:00:00Z",
                "2026-11-16T15:00:00Z",
                "2026-11-23T15:00:00Z",
                "2026-11-30T15:00:00Z"
            ]
        );
    }

    #[tokio::test]
    async fn move_this_and_following() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = weekly(&pool, &w).await;
        let nb = move_occurrence(
            &pool,
            &w.actor,
            &b.row.id,
            "2026-11-16T15:00:00Z",
            "2026-11-17T15:00:00Z",
            None,
            Scope::Following,
        )
        .await
        .unwrap();
        assert_ne!(nb.row.id, b.row.id);
        assert_eq!(nb.row.rrule.as_deref(), Some("FREQ=WEEKLY;BYDAY=TU"));
        assert_eq!(
            starts(&pool, &w.actor.household_id).await,
            vec!["2026-11-02T15:00:00Z", "2026-11-09T15:00:00Z", "2026-11-17T15:00:00Z", "2026-11-24T15:00:00Z"]
        );
    }

    #[tokio::test]
    async fn status_per_occurrence() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let daily = blocks::create(
            &pool,
            &w.actor,
            NewBlock {
                title: "Reading".into(),
                category_id: w.cat_eli.clone(),
                start_at: "2026-11-09T15:00:00Z".into(),
                duration_min: 30,
                rrule: Some("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR".into()),
                student_ids: vec![w.eli.clone()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        set_status(&pool, &w.actor, &daily.row.id, "2026-11-10T15:00:00Z", "done").await.unwrap();
        set_status(&pool, &w.actor, &daily.row.id, "2026-11-10T15:00:00Z", "done").await.unwrap();
        let occ = occurrences(&pool, &w.actor.household_id, t("2026-11-09T00:00:00Z"), t("2026-11-14T00:00:00Z"))
            .await
            .unwrap();
        let st: Vec<_> = occ.iter().map(|o| o.status.as_str()).collect();
        assert_eq!(st, vec!["planned", "done", "planned", "planned", "planned"]);
        assert!(set_status(&pool, &w.actor, &daily.row.id, "2026-11-10T15:00:00Z", "finished").await.is_err());
        let single = weekly(&pool, &w).await;
        blocks::apply_patch(
            &pool,
            &w.actor.household_id,
            &single.row.id,
            BlockPatch { rrule: Some(None), ..Default::default() },
        )
        .await
        .unwrap();
        set_status(&pool, &w.actor, &single.row.id, "2026-11-02T15:00:00Z", "now").await.unwrap();
        assert_eq!(blocks::get(&pool, &w.actor.household_id, &single.row.id).await.unwrap().row.status, "now");
    }

    #[tokio::test]
    async fn move_all() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = weekly(&pool, &w).await;
        move_occurrence(
            &pool,
            &w.actor,
            &b.row.id,
            "2026-11-09T15:00:00Z",
            "2026-11-11T14:00:00Z",
            Some(30),
            Scope::All,
        )
        .await
        .unwrap();
        assert_eq!(
            starts(&pool, &w.actor.household_id).await,
            vec!["2026-11-04T14:00:00Z", "2026-11-11T14:00:00Z", "2026-11-18T14:00:00Z", "2026-11-25T14:00:00Z"]
        );
        let after = blocks::get(&pool, &w.actor.household_id, &b.row.id).await.unwrap();
        assert_eq!(after.row.duration_min, 30);
        assert_eq!(after.row.rrule.as_deref(), Some("FREQ=WEEKLY;BYDAY=WE"));
    }

    /// S262: each real status change of an occurrence is recorded for schedule adherence.
    #[tokio::test]
    async fn status_changes_are_recorded_per_occurrence() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let b = weekly(&pool, &w).await;
        set_status(&pool, &w.actor, &b.row.id, "2026-11-02T15:00:00Z", "done").await.unwrap();
        set_status(&pool, &w.actor, &b.row.id, "2026-11-02T15:00:00Z", "done").await.unwrap(); // unchanged
        set_status(&pool, &w.actor, &b.row.id, "2026-11-09T15:00:00Z", "skipped").await.unwrap();
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT occurrence_start, status FROM block_status_event WHERE block_id=? ORDER BY occurrence_start",
        )
        .bind(&b.row.id)
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            rows,
            [
                ("2026-11-02T15:00:00Z".to_string(), "done".to_string()),
                ("2026-11-09T15:00:00Z".to_string(), "skipped".to_string())
            ]
        );
    }
    /// S348: a logged block is a one-off already marked done, counted by attendance; a repeat rule,
    /// a future start, a co-teacher and a bad category are refused, and nothing is created.
    #[tokio::test]
    async fn log_done_creates_a_done_one_off() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let hid = w.actor.household_id.clone();
        let tz: Tz = "America/Chicago".parse().unwrap();
        let walk = NewBlock {
            title: "Nature walk".into(),
            category_id: w.cat_together.clone(),
            start_at: "2026-11-10T16:00:00Z".into(),
            duration_min: 60,
            together: true,
            ..Default::default()
        };
        let b = log_done(&pool, &w.actor, walk.clone()).await.unwrap();
        assert_eq!((b.row.status.as_str(), b.row.rrule.as_deref(), b.row.source.as_str()), ("done", None, "local"));
        assert!(b.together);
        let day = chrono::NaiveDate::from_ymd_opt(2026, 11, 10).unwrap();
        let s = crate::attendance::summary(&pool, &hid, tz, &w.eli, day, day).await.unwrap();
        assert_eq!((s.days, s.minutes), (1, 60));

        let count = || async {
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM schedule_block").fetch_one(&pool).await.unwrap()
        };
        let before = count().await;
        let weekly = NewBlock { rrule: Some("FREQ=WEEKLY;BYDAY=TU".into()), ..walk.clone() };
        let e = log_done(&pool, &w.actor, weekly).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "rrule"), "{e:?}");
        let later = format_iso(chrono::Utc::now() + Duration::hours(2));
        let e = log_done(&pool, &w.actor, NewBlock { start_at: later, ..walk.clone() }).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "startAt"), "{e:?}");
        let co = Actor { role: crate::auth::Role::Coteacher, user_id: "co".into(), ..w.actor.clone() };
        let e = log_done(&pool, &co, walk.clone()).await.unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
        let e = log_done(&pool, &w.actor, NewBlock { category_id: "nope".into(), ..walk }).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "categoryId"), "{e:?}");
        assert_eq!(count().await, before, "nothing was created");
    }
}
