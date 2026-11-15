//! Day rhythms: reusable day templates ("Standard weekday", "Co-op Wednesday"). Applying a
//! rhythm stamps out single blocks with an idempotency key, so re-applying a date never
//! duplicates.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::blocks::{self, NewBlock};
use crate::auth::Actor;
use crate::db::Pool;
use crate::ids::new_id;
use crate::time::{format_iso, local_to_utc, parse_date, parse_hm};
use crate::{CoreError, CoreResult, audit, categories, household};

pub const TOGETHER: &str = "together";

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RhythmBlockRow {
    pub id: String,
    pub rhythm_id: String,
    pub title: String,
    pub category_id: String,
    pub start_time: String,
    pub duration_min: i64,
    pub lanes_json: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Rhythm {
    pub id: String,
    pub name: String,
    pub blocks: Vec<RhythmBlockRow>,
    /// Earliest start `HH:MM` and latest end `HH:MM` (for "12 blocks · 8:00–3:00").
    pub span: Option<(String, String)>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RhythmBlockInput {
    pub title: String,
    pub category_id: String,
    pub start_time: String,
    pub duration_min: i64,
    /// Student ids and/or `"together"`.
    pub lanes: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RhythmInput {
    pub name: String,
    pub blocks: Vec<RhythmBlockInput>,
}

fn span(blocks: &[RhythmBlockRow]) -> Option<(String, String)> {
    let mut lo: Option<chrono::NaiveTime> = None;
    let mut hi: Option<chrono::NaiveTime> = None;
    for b in blocks {
        let Ok(s) = parse_hm(&b.start_time) else { continue };
        let e = s + chrono::Duration::minutes(b.duration_min);
        lo = Some(lo.map_or(s, |l| l.min(s)));
        hi = Some(hi.map_or(e, |h| h.max(e)));
    }
    Some((lo?.format("%H:%M").to_string(), hi?.format("%H:%M").to_string()))
}

async fn validate(pool: &Pool, household_id: &str, r: &RhythmInput) -> CoreResult<()> {
    if r.name.trim().is_empty() {
        return Err(CoreError::invalid("name", "Name is required"));
    }
    for b in &r.blocks {
        parse_hm(&b.start_time)?;
        if b.duration_min <= 0 || b.title.trim().is_empty() {
            return Err(CoreError::invalid("blocks", "Each block needs a title and a duration"));
        }
        categories::get(pool, household_id, &b.category_id).await?;
        let together = b.lanes.iter().any(|l| l == TOGETHER);
        if b.lanes.is_empty() || (together && b.lanes.len() > 1) {
            return Err(CoreError::invalid("lanes", "Use the together lane or students, not both"));
        }
    }
    Ok(())
}

/// What `create` and `update` check before writing, except the role. AI drafts run it when they
/// are proposed (ADR-106), so a rhythm draft in the inbox is one `rhythm.create` will take.
pub async fn check(pool: &Pool, household_id: &str, r: &RhythmInput) -> CoreResult<()> {
    validate(pool, household_id, r).await
}

async fn write_blocks(pool: &Pool, rhythm_id: &str, blocks: &[RhythmBlockInput]) -> CoreResult<()> {
    sqlx::query("DELETE FROM rhythm_block WHERE rhythm_id=?").bind(rhythm_id).execute(pool).await?;
    for b in blocks {
        sqlx::query("INSERT INTO rhythm_block (id,rhythm_id,title,category_id,start_time,duration_min,lanes_json) VALUES (?,?,?,?,?,?,?)")
            .bind(new_id())
            .bind(rhythm_id)
            .bind(b.title.trim())
            .bind(&b.category_id)
            .bind(&b.start_time)
            .bind(b.duration_min)
            .bind(json!(b.lanes).to_string())
            .execute(pool)
            .await?;
    }
    Ok(())
}

pub async fn get(pool: &Pool, household_id: &str, id: &str) -> CoreResult<Rhythm> {
    let (rid, name): (String, String) = sqlx::query_as("SELECT id, name FROM rhythm WHERE id=? AND household_id=?")
        .bind(id)
        .bind(household_id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("rhythm"))?;
    let blocks: Vec<RhythmBlockRow> =
        sqlx::query_as("SELECT * FROM rhythm_block WHERE rhythm_id=? ORDER BY start_time, rowid")
            .bind(&rid)
            .fetch_all(pool)
            .await?;
    Ok(Rhythm { span: span(&blocks), id: rid, name, blocks })
}

pub async fn list(pool: &Pool, household_id: &str) -> CoreResult<Vec<Rhythm>> {
    let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM rhythm WHERE household_id=? ORDER BY rowid")
        .bind(household_id)
        .fetch_all(pool)
        .await?;
    let mut out = Vec::new();
    for id in ids {
        out.push(get(pool, household_id, &id).await?);
    }
    Ok(out)
}

pub async fn create(pool: &Pool, actor: &Actor, r: RhythmInput) -> CoreResult<Rhythm> {
    validate(pool, &actor.household_id, &r).await?;
    let id = new_id();
    sqlx::query("INSERT INTO rhythm (id,household_id,name) VALUES (?,?,?)")
        .bind(&id)
        .bind(&actor.household_id)
        .bind(r.name.trim())
        .execute(pool)
        .await?;
    write_blocks(pool, &id, &r.blocks).await?;
    audit::record(pool, Some(actor), "rhythm.create", &id, json!({ "name": r.name })).await?;
    get(pool, &actor.household_id, &id).await
}

pub async fn update(pool: &Pool, actor: &Actor, id: &str, r: RhythmInput) -> CoreResult<Rhythm> {
    get(pool, &actor.household_id, id).await?;
    validate(pool, &actor.household_id, &r).await?;
    sqlx::query("UPDATE rhythm SET name=? WHERE id=?").bind(r.name.trim()).bind(id).execute(pool).await?;
    write_blocks(pool, id, &r.blocks).await?;
    audit::record(pool, Some(actor), "rhythm.update", id, json!({})).await?;
    get(pool, &actor.household_id, id).await
}

/// Stamp the rhythm's blocks onto each date. `student_ids` limits student lanes (together
/// blocks always apply). Returns the ids of the blocks it created, so the guardian can undo it.
pub async fn apply(
    pool: &Pool,
    actor: &Actor,
    rhythm_id: &str,
    dates: &[String],
    student_ids: Option<&[String]>,
) -> CoreResult<Vec<String>> {
    let hid = actor.household_id.clone();
    let r = get(pool, &hid, rhythm_id).await?;
    let tz = household::get(pool, &hid).await?.tz();
    let mut created = Vec::new();
    for d in dates {
        let date: NaiveDate = parse_date(d)?;
        for b in &r.blocks {
            let key = format!("{}:{}:{}", r.id, d, b.id);
            let exists: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM schedule_block WHERE household_id=? AND rhythm_apply_key=? AND deleted_at IS NULL")
                    .bind(&hid)
                    .bind(&key)
                    .fetch_one(pool)
                    .await?;
            if exists > 0 {
                continue;
            }
            let lanes: Vec<String> = serde_json::from_str(&b.lanes_json).unwrap_or_default();
            let together = lanes.iter().any(|l| l == TOGETHER);
            let students: Vec<String> = lanes
                .into_iter()
                .filter(|l| l != TOGETHER)
                .filter(|l| student_ids.is_none_or(|ids| ids.contains(l)))
                .collect();
            if !together && students.is_empty() {
                continue;
            }
            let start = local_to_utc(date.and_time(parse_hm(&b.start_time)?), tz);
            let block = blocks::insert(
                pool,
                &hid,
                &NewBlock {
                    title: b.title.clone(),
                    category_id: b.category_id.clone(),
                    start_at: format_iso(start),
                    duration_min: b.duration_min,
                    student_ids: students,
                    together,
                    rhythm_apply_key: Some(key),
                    ..Default::default()
                },
            )
            .await?;
            created.push(block.row.id);
        }
    }
    audit::record(pool, Some(actor), "rhythm.apply", rhythm_id, json!({ "dates": dates, "created": created.len() }))
        .await?;
    Ok(created)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::expand::occurrences;
    use crate::scheduler::testkit::week;
    use crate::time::parse_iso;

    #[tokio::test]
    async fn applying_twice_yields_one_set() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let r = create(
            &pool,
            &w.actor,
            RhythmInput {
                name: "Standard weekday".into(),
                blocks: vec![
                    RhythmBlockInput {
                        title: "Morning basket".into(),
                        category_id: w.cat_together.clone(),
                        start_time: "08:00".into(),
                        duration_min: 30,
                        lanes: vec![TOGETHER.into()],
                    },
                    RhythmBlockInput {
                        title: "Math".into(),
                        category_id: w.cat_eli.clone(),
                        start_time: "08:30".into(),
                        duration_min: 60,
                        lanes: vec![w.eli.clone()],
                    },
                    RhythmBlockInput {
                        title: "Math".into(),
                        category_id: w.cat_june.clone(),
                        start_time: "08:30".into(),
                        duration_min: 30,
                        lanes: vec![w.june.clone()],
                    },
                    RhythmBlockInput {
                        title: "Lunch".into(),
                        category_id: w.cat_meal.clone(),
                        start_time: "12:00".into(),
                        duration_min: 45,
                        lanes: vec![TOGETHER.into()],
                    },
                ],
            },
        )
        .await
        .unwrap();
        assert_eq!(r.span, Some(("08:00".into(), "12:45".into())));
        let dates = vec!["2026-11-09".to_string(), "2026-11-10".to_string()];
        let ids = apply(&pool, &w.actor, &r.id, &dates, None).await.unwrap();
        assert_eq!(ids.len(), 8);
        assert!(apply(&pool, &w.actor, &r.id, &dates, None).await.unwrap().is_empty());
        // ADR-170: a block marked done and then deleted stays as a tombstone, but applying the
        // rhythm again puts that block back.
        let first = blocks::get(&pool, &w.actor.household_id, &ids[0]).await.unwrap();
        crate::scheduler::ops::set_status(&pool, &w.actor, &ids[0], &first.row.start_at, "done").await.unwrap();
        blocks::delete(&pool, &w.actor, &ids[0]).await.unwrap();
        let again = apply(&pool, &w.actor, &r.id, &dates, None).await.unwrap();
        assert_eq!(again.len(), 1);
        let back = blocks::get(&pool, &w.actor.household_id, &again[0]).await.unwrap();
        assert_eq!((back.row.title, back.row.start_at), (first.row.title, first.row.start_at));
        let tombstones: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM schedule_block WHERE deleted_at IS NOT NULL")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(tombstones, 1);
        let occ = occurrences(
            &pool,
            &w.actor.household_id,
            parse_iso("2026-11-09T00:00:00Z").unwrap(),
            parse_iso("2026-11-12T00:00:00Z").unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(occ.len(), 8);
        assert_eq!(occ[0].start, "2026-11-09T14:00:00Z");
        // Limiting to Eli applies only his lane plus together blocks.
        let only = apply(&pool, &w.actor, &r.id, &["2026-11-11".to_string()], Some(std::slice::from_ref(&w.eli)))
            .await
            .unwrap();
        assert_eq!(only.len(), 3);
        assert!(create(&pool, &w.actor, RhythmInput { name: " ".into(), blocks: vec![] }).await.is_err());
    }

    /// `check` refuses what `create` refuses (a blank name, mixed lanes, no minutes, another
    /// household's category) and writes nothing.
    #[tokio::test]
    async fn check_refuses_what_create_refuses() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let (_, other) = crate::testutil::guardian(&pool).await;
        let theirs = categories::by_key(&pool, &other.household_id, "together").await.unwrap().id;
        let block = |cat: &str, minutes: i64, lanes: Vec<String>| RhythmBlockInput {
            title: "Morning basket".into(),
            category_id: cat.into(),
            start_time: "08:00".into(),
            duration_min: minutes,
            lanes,
        };
        let rhythm = |name: &str, b: RhythmBlockInput| RhythmInput { name: name.into(), blocks: vec![b] };
        let hid = w.actor.household_id.as_str();
        let good = rhythm("Co-op day Wednesday", block(&w.cat_together, 30, vec![TOGETHER.into()]));
        check(&pool, hid, &good).await.unwrap();
        for bad in [
            rhythm("  ", block(&w.cat_together, 30, vec![TOGETHER.into()])),
            rhythm("Day", block(&w.cat_together, 30, vec![TOGETHER.into(), w.eli.clone()])),
            rhythm("Day", block(&w.cat_together, 0, vec![TOGETHER.into()])),
        ] {
            assert!(matches!(check(&pool, hid, &bad).await, Err(CoreError::Invalid { .. })));
        }
        let foreign = rhythm("Day", block(&theirs, 30, vec![TOGETHER.into()]));
        assert!(matches!(check(&pool, hid, &foreign).await, Err(CoreError::NotFound(_))));
        let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM rhythm").fetch_one(&pool).await.unwrap();
        assert_eq!(rows, 0, "check writes nothing");
    }
}
