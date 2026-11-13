//! Schedule blocks and their lanes. A block sits in one or more student lanes, or in the
//! household ("together") lane, never both.

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::auth::Actor;
use crate::db::Pool;
use crate::ids::new_id;
use crate::time::{format_iso, now_iso, parse_iso};
use crate::{CoreError, CoreResult, audit, categories, household};

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BlockRow {
    pub id: String,
    pub household_id: String,
    pub title: String,
    pub category_id: String,
    pub start_at: String,
    pub duration_min: i64,
    pub rrule: Option<String>,
    pub timezone: String,
    pub lesson_id: Option<String>,
    pub assignment_id: Option<String>,
    pub pinned: bool,
    pub status: String,
    pub notes: Option<String>,
    pub source: String,
    pub external_event_id: Option<String>,
    pub rhythm_apply_key: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    /// Set on a pack's overlay dates (read-only).
    #[sqlx(default)]
    pub source_pack_id: Option<String>,
}

/// A block plus its lanes.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Block {
    #[serde(flatten)]
    pub row: BlockRow,
    /// Student lanes (empty when `together`).
    pub student_ids: Vec<String>,
    pub together: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewBlock {
    pub title: String,
    pub category_id: String,
    /// UTC ISO-8601 start.
    pub start_at: String,
    pub duration_min: i64,
    pub rrule: Option<String>,
    #[serde(default)]
    pub student_ids: Vec<String>,
    #[serde(default)]
    pub together: bool,
    pub lesson_id: Option<String>,
    pub assignment_id: Option<String>,
    #[serde(default)]
    pub pinned: bool,
    pub notes: Option<String>,
    /// `local` (default) or `program` (tentative program-window events).
    pub source: Option<String>,
    pub rhythm_apply_key: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockPatch {
    pub title: Option<String>,
    pub category_id: Option<String>,
    pub start_at: Option<String>,
    pub duration_min: Option<i64>,
    pub rrule: Option<Option<String>>,
    pub student_ids: Option<Vec<String>>,
    pub together: Option<bool>,
    pub lesson_id: Option<Option<String>>,
    pub assignment_id: Option<Option<String>>,
    pub pinned: Option<bool>,
    pub notes: Option<Option<String>>,
}

/// Normalize an RRULE: strip a leading `RRULE:` and check it parses against a sample start.
pub fn normalize_rrule(rrule: &str, tz: chrono_tz::Tz) -> CoreResult<String> {
    let r = rrule.trim().trim_start_matches("RRULE:").trim().to_string();
    if r.is_empty() {
        return Err(CoreError::invalid("rrule", "Repeat rule is empty"));
    }
    super::expand::parse_set(&r, parse_iso("2026-01-05T14:00:00Z")?, tz)?;
    Ok(r)
}

/// The checks `insert` and `apply_patch` run on a block. Public so an AI app's schedule draft is
/// checked when it is proposed exactly as it will be when the guardian accepts it (ADR-106).
pub async fn validate(pool: &Pool, household_id: &str, b: &NewBlock) -> CoreResult<()> {
    if b.title.trim().is_empty() {
        return Err(CoreError::invalid("title", "Title is required"));
    }
    if b.duration_min <= 0 {
        return Err(CoreError::invalid("durationMin", "Duration must be more than zero"));
    }
    parse_iso(&b.start_at)?;
    categories::get(pool, household_id, &b.category_id)
        .await
        .map_err(|_| CoreError::invalid("categoryId", "Category does not belong to this household"))?;
    if b.together && !b.student_ids.is_empty() {
        return Err(CoreError::invalid("lanes", "A together block cannot also list students"));
    }
    if !b.together && b.student_ids.is_empty() {
        return Err(CoreError::invalid("lanes", "Pick at least one student or the together lane"));
    }
    for sid in &b.student_ids {
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM student WHERE id=? AND household_id=?")
            .bind(sid)
            .bind(household_id)
            .fetch_one(pool)
            .await?;
        if n == 0 {
            return Err(CoreError::invalid("studentIds", "Unknown student"));
        }
    }
    Ok(())
}

async fn write_lanes(pool: &Pool, block_id: &str, student_ids: &[String], together: bool) -> CoreResult<()> {
    sqlx::query("DELETE FROM block_lane WHERE block_id=?").bind(block_id).execute(pool).await?;
    if together {
        sqlx::query("INSERT INTO block_lane (block_id, student_id) VALUES (?, NULL)")
            .bind(block_id)
            .execute(pool)
            .await?;
    }
    for sid in student_ids {
        sqlx::query("INSERT INTO block_lane (block_id, student_id) VALUES (?, ?)")
            .bind(block_id)
            .bind(sid)
            .execute(pool)
            .await?;
    }
    Ok(())
}

/// Insert without audit (used by rhythms, the builder and program follows, which audit themselves).
pub async fn insert(pool: &Pool, household_id: &str, b: &NewBlock) -> CoreResult<Block> {
    validate(pool, household_id, b).await?;
    let h = household::get(pool, household_id).await?;
    let rrule = b.rrule.as_deref().filter(|r| !r.trim().is_empty()).map(|r| normalize_rrule(r, h.tz())).transpose()?;
    let start = format_iso(parse_iso(&b.start_at)?);
    let source = b.source.clone().unwrap_or_else(|| "local".into());
    if !["local", "program"].contains(&source.as_str()) {
        return Err(CoreError::invalid("source", "Unknown source"));
    }
    let id = new_id();
    let now = now_iso();
    sqlx::query(
        "INSERT INTO schedule_block (id,household_id,title,category_id,start_at,duration_min,rrule,timezone,lesson_id,assignment_id,pinned,notes,source,rhythm_apply_key,created_at,updated_at)
         VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
    )
    .bind(&id)
    .bind(household_id)
    .bind(b.title.trim())
    .bind(&b.category_id)
    .bind(&start)
    .bind(b.duration_min)
    .bind(&rrule)
    .bind(&h.timezone)
    .bind(&b.lesson_id)
    .bind(&b.assignment_id)
    .bind(b.pinned)
    .bind(&b.notes)
    .bind(&source)
    .bind(&b.rhythm_apply_key)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await?;
    write_lanes(pool, &id, &b.student_ids, b.together).await?;
    get(pool, household_id, &id).await
}

pub async fn create(pool: &Pool, actor: &Actor, b: NewBlock) -> CoreResult<Block> {
    let block = insert(pool, &actor.household_id, &b).await?;
    audit::record(pool, Some(actor), "schedule.createBlock", &block.row.id, json!({ "title": block.row.title }))
        .await?;
    Ok(block)
}

pub async fn get(pool: &Pool, household_id: &str, id: &str) -> CoreResult<Block> {
    let row: BlockRow = sqlx::query_as("SELECT * FROM schedule_block WHERE id=? AND household_id=?")
        .bind(id)
        .bind(household_id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("block"))?;
    let lanes: Vec<(Option<String>,)> =
        sqlx::query_as("SELECT student_id FROM block_lane WHERE block_id=? ORDER BY rowid")
            .bind(id)
            .fetch_all(pool)
            .await?;
    let together = lanes.iter().any(|(s,)| s.is_none());
    let student_ids = lanes.into_iter().filter_map(|(s,)| s).collect();
    Ok(Block { row, student_ids, together })
}

/// All blocks of a household that could produce occurrences (non-external sources).
pub async fn list(pool: &Pool, household_id: &str) -> CoreResult<Vec<Block>> {
    let ids: Vec<String> =
        // Pack overlay dates show only while their pack is enabled (Plugin API v1 §4).
        sqlx::query_scalar("SELECT id FROM schedule_block WHERE household_id=? AND (source_pack_id IS NULL OR source_pack_id IN (SELECT plugin_id FROM active_plugin)) ORDER BY start_at, id")
            .bind(household_id)
            .fetch_all(pool)
            .await?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        out.push(get(pool, household_id, &id).await?);
    }
    Ok(out)
}

/// Update without audit.
pub async fn apply_patch(pool: &Pool, household_id: &str, id: &str, p: BlockPatch) -> CoreResult<Block> {
    let cur = get(pool, household_id, id).await?;
    let mut nb = NewBlock {
        title: p.title.unwrap_or(cur.row.title),
        category_id: p.category_id.unwrap_or(cur.row.category_id),
        start_at: p.start_at.unwrap_or(cur.row.start_at),
        duration_min: p.duration_min.unwrap_or(cur.row.duration_min),
        rrule: p.rrule.unwrap_or(cur.row.rrule),
        student_ids: p.student_ids.unwrap_or(cur.student_ids),
        together: p.together.unwrap_or(cur.together),
        lesson_id: p.lesson_id.unwrap_or(cur.row.lesson_id),
        assignment_id: p.assignment_id.unwrap_or(cur.row.assignment_id),
        pinned: p.pinned.unwrap_or(cur.row.pinned),
        notes: p.notes.unwrap_or(cur.row.notes),
        source: Some(cur.row.source.clone()),
        rhythm_apply_key: cur.row.rhythm_apply_key,
    };
    if nb.together {
        nb.student_ids.clear();
    }
    validate(pool, household_id, &nb).await?;
    let h = household::get(pool, household_id).await?;
    let rrule = nb.rrule.as_deref().filter(|r| !r.trim().is_empty()).map(|r| normalize_rrule(r, h.tz())).transpose()?;
    sqlx::query(
        "UPDATE schedule_block SET title=?, category_id=?, start_at=?, duration_min=?, rrule=?, lesson_id=?, assignment_id=?, pinned=?, notes=?, updated_at=? WHERE id=?",
    )
    .bind(nb.title.trim())
    .bind(&nb.category_id)
    .bind(format_iso(parse_iso(&nb.start_at)?))
    .bind(nb.duration_min)
    .bind(&rrule)
    .bind(&nb.lesson_id)
    .bind(&nb.assignment_id)
    .bind(nb.pinned)
    .bind(&nb.notes)
    .bind(now_iso())
    .bind(id)
    .execute(pool)
    .await?;
    write_lanes(pool, id, &nb.student_ids, nb.together).await?;
    get(pool, household_id, id).await
}

/// Pack overlay dates are read-only: they belong to the pack, not the household (§5 overlay.ics).
async fn ensure_editable(pool: &Pool, household_id: &str, id: &str) -> CoreResult<()> {
    let src: Option<Option<String>> =
        sqlx::query_scalar("SELECT source_pack_id FROM schedule_block WHERE id=? AND household_id=?")
            .bind(id)
            .bind(household_id)
            .fetch_optional(pool)
            .await?;
    if let Some(Some(pack)) = src {
        return Err(CoreError::invalid("block", format!("This date comes from the {pack} pack and cannot be changed")));
    }
    Ok(())
}

pub async fn update(pool: &Pool, actor: &Actor, id: &str, p: BlockPatch) -> CoreResult<Block> {
    ensure_editable(pool, &actor.household_id, id).await?;
    let b = apply_patch(pool, &actor.household_id, id, p).await?;
    audit::record(pool, Some(actor), "schedule.updateBlock", id, json!({})).await?;
    Ok(b)
}

pub async fn delete(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<()> {
    ensure_editable(pool, &actor.household_id, id).await?;
    get(pool, &actor.household_id, id).await?;
    sqlx::query("DELETE FROM schedule_block WHERE id=?").bind(id).execute(pool).await?;
    audit::record(pool, Some(actor), "schedule.deleteBlock", id, json!({})).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::{Week, week};

    #[tokio::test]
    async fn crud_and_lane_rules() {
        let pool = open_in_memory().await.unwrap();
        let Week { actor, eli, june, cat_eli, cat_together, .. } = week(&pool).await;
        let base = NewBlock {
            title: "Math".into(),
            category_id: cat_eli.clone(),
            start_at: "2026-11-10T15:00:00Z".into(),
            duration_min: 60,
            student_ids: vec![eli.clone()],
            ..Default::default()
        };
        let b = create(&pool, &actor, base.clone()).await.unwrap();
        assert_eq!(b.student_ids, vec![eli.clone()]);
        assert!(!b.together);
        // Together blocks may not also list students.
        let bad = NewBlock { together: true, category_id: cat_together.clone(), ..base.clone() };
        assert!(matches!(create(&pool, &actor, bad).await, Err(CoreError::Invalid { .. })));
        // No lane at all is invalid too.
        let none = NewBlock { student_ids: vec![], ..base.clone() };
        assert!(create(&pool, &actor, none).await.is_err());
        // Category from another household is rejected.
        let foreign = NewBlock { category_id: "nope".into(), ..base.clone() };
        assert!(create(&pool, &actor, foreign).await.is_err());
        // Bad RRULE is rejected.
        let rr = NewBlock { rrule: Some("FREQ=SOMETIMES".into()), ..base.clone() };
        assert!(create(&pool, &actor, rr).await.is_err());
        let u = update(
            &pool,
            &actor,
            &b.row.id,
            BlockPatch {
                student_ids: Some(vec![eli.clone(), june.clone()]),
                duration_min: Some(30),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(u.student_ids.len(), 2);
        assert_eq!(u.row.duration_min, 30);
        let t = update(
            &pool,
            &actor,
            &b.row.id,
            BlockPatch { together: Some(true), category_id: Some(cat_together), ..Default::default() },
        )
        .await
        .unwrap();
        assert!(t.together && t.student_ids.is_empty());
        delete(&pool, &actor, &b.row.id).await.unwrap();
        assert!(get(&pool, &actor.household_id, &b.row.id).await.is_err());
    }
}
