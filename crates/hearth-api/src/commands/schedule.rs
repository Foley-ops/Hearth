//! schedule.* and rhythm.* commands.

use hearth_core::scheduler::blocks::{self, BlockPatch, NewBlock};
use hearth_core::scheduler::conflicts::{all_occurrences, conflicts};
use hearth_core::scheduler::ops::{self, Scope};
use hearth_core::scheduler::rhythms::{self, RhythmInput};
use hearth_core::scheduler::{shift, totals};
use hearth_core::time::{parse_date, parse_iso};
use hearth_core::{CoreError, CoreResult, students};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RangeReq {
    from: String,
    to: String,
    student_ids: Option<Vec<String>>,
}

async fn list_range(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: RangeReq = parse(v)?;
    let (from, to) = (parse_iso(&r.from)?, parse_iso(&r.to)?);
    let mut occ = all_occurrences(ctx.pool(), &actor.household_id, from, to).await?;
    if actor.is_student() {
        // A student sees their own lanes and the together lane, nothing of a sibling's.
        let me = actor.student_id.clone().unwrap_or_default();
        occ.retain(|o| o.together || o.student_ids.contains(&me));
        for o in occ.iter_mut() {
            o.student_ids.retain(|s| *s == me);
        }
    } else if let Some(ids) = r.student_ids {
        occ.retain(|o| o.together || o.student_ids.iter().any(|s| ids.contains(s)));
    }
    ok(occ)
}

async fn create_block(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(blocks::create(ctx.pool(), &actor, parse::<NewBlock>(v)?).await?)
}

/// `schedule.logDone`: something already done, logged as a one-off block marked done (voice
/// logging's unplanned activities, S348, ADR-148; usable by hand). Guardians only.
async fn log_done(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(ops::log_done(ctx.pool(), &actor, parse::<NewBlock>(v)?).await?)
}

#[derive(Deserialize)]
struct UpdateReq {
    id: String,
    #[serde(flatten)]
    patch: BlockPatch,
}

async fn update_block(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: UpdateReq = parse(v)?;
    ok(blocks::update(ctx.pool(), &actor, &r.id, r.patch).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MoveReq {
    block_id: String,
    occurrence_start: String,
    new_start: String,
    new_duration: Option<i64>,
    #[serde(default = "this_scope")]
    scope: Scope,
}

fn this_scope() -> Scope {
    Scope::This
}

async fn move_occurrence(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: MoveReq = parse(v)?;
    ok(ops::move_occurrence(
        ctx.pool(),
        &actor,
        &r.block_id,
        &r.occurrence_start,
        &r.new_start,
        r.new_duration,
        r.scope,
    )
    .await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StatusReq {
    block_id: String,
    occurrence_start: String,
    status: String,
}

async fn set_status(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: StatusReq = parse(v)?;
    if actor.is_student() {
        let me = actor.student_id.clone().unwrap_or_default();
        let student = students::get(ctx.pool(), &me).await?;
        if !student.can_self_mark {
            return Err(CoreError::forbidden("Ask a grown-up to mark this done"));
        }
        let b = blocks::get(ctx.pool(), &actor.household_id, &r.block_id).await?;
        if b.together || !b.student_ids.contains(&me) {
            return Err(CoreError::forbidden("students can only mark their own blocks"));
        }
    } else {
        actor.require_adult()?;
    }
    ops::set_status(ctx.pool(), &actor, &r.block_id, &r.occurrence_start, &r.status).await?;
    ok(json!({ "ok": true }))
}

#[derive(Deserialize)]
struct DeleteReq {
    id: String,
    /// The toast's Undo of a block just added (and a batch draft's undo steps): removed outright,
    /// even when it is marked done, instead of kept as a tombstone for D1 (ADR-170).
    #[serde(default)]
    undo: bool,
}

async fn delete_block(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: DeleteReq = parse(v)?;
    if r.undo {
        blocks::purge(ctx.pool(), &actor, &r.id).await?;
    } else {
        blocks::delete(ctx.pool(), &actor, &r.id).await?;
    }
    ok(json!({ "ok": true }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ShiftReq {
    course_id: Option<String>,
    student_id: Option<String>,
    from_date: String,
}

async fn shift_forward(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: ShiftReq = parse(v)?;
    let moves = shift::shift_forward(
        ctx.pool(),
        &actor,
        r.course_id.as_deref(),
        r.student_id.as_deref(),
        parse_date(&r.from_date)?,
    )
    .await?;
    ok(json!({ "moves": moves }))
}

#[derive(Deserialize)]
struct SpanReq {
    from: String,
    to: String,
}

async fn conflicts_cmd(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: SpanReq = parse(v)?;
    ok(conflicts(ctx.pool(), &ctx.actor()?.household_id, parse_iso(&r.from)?, parse_iso(&r.to)?).await?)
}

async fn totals_cmd(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: SpanReq = parse(v)?;
    ok(totals::totals(ctx.pool(), &ctx.actor()?.household_id, parse_iso(&r.from)?, parse_iso(&r.to)?).await?)
}

async fn unscheduled(ctx: Ctx, _v: Value) -> CoreResult<Value> {
    let hid = ctx.actor()?.household_id.clone();
    let tz = hearth_core::household::get(ctx.pool(), &hid).await?.tz();
    ok(hearth_core::scheduler::tray::unscheduled(ctx.pool(), &hid, hearth_core::time::today(tz)).await?)
}

async fn rhythm_list(ctx: Ctx, _v: Value) -> CoreResult<Value> {
    ok(rhythms::list(ctx.pool(), &ctx.actor()?.household_id).await?)
}

async fn rhythm_create(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(rhythms::create(ctx.pool(), &actor, parse::<RhythmInput>(v)?).await?)
}

#[derive(Deserialize)]
struct RhythmUpdateReq {
    id: String,
    #[serde(flatten)]
    rhythm: RhythmInput,
}

async fn rhythm_update(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: RhythmUpdateReq = parse(v)?;
    ok(rhythms::update(ctx.pool(), &actor, &r.id, r.rhythm).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApplyReq {
    rhythm_id: String,
    dates: Vec<String>,
    student_ids: Option<Vec<String>>,
}

async fn rhythm_apply(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: ApplyReq = parse(v)?;
    let ids = rhythms::apply(ctx.pool(), &actor, &r.rhythm_id, &r.dates, r.student_ids.as_deref()).await?;
    // The new blocks' ids let the planner undo the apply (`schedule.deleteBlock` each).
    ok(json!({ "created": ids.len(), "blockIds": ids }))
}

pub fn register(r: &mut Registry) {
    r.add("schedule.listRange", MinRole::Member, list_range);
    r.add("schedule.createBlock", MinRole::Guardian, create_block);
    r.add("schedule.updateBlock", MinRole::Guardian, update_block);
    r.add("schedule.moveOccurrence", MinRole::Guardian, move_occurrence);
    r.add("schedule.setStatus", MinRole::Member, set_status);
    r.add("schedule.logDone", MinRole::Guardian, log_done);
    r.add("schedule.deleteBlock", MinRole::Guardian, delete_block);
    r.add("schedule.shiftForward", MinRole::Guardian, shift_forward);
    r.add("schedule.conflicts", MinRole::Adult, conflicts_cmd);
    r.add("schedule.totals", MinRole::Adult, totals_cmd);
    r.add("schedule.unscheduled", MinRole::Guardian, unscheduled);
    r.add("rhythm.list", MinRole::Guardian, rhythm_list);
    r.add("rhythm.create", MinRole::Guardian, rhythm_create);
    r.add("rhythm.update", MinRole::Guardian, rhythm_update);
    r.add("rhythm.apply", MinRole::Guardian, rhythm_apply);
}

#[cfg(test)]
mod tests {
    use crate::testkit::Kit;
    use serde_json::json;

    #[tokio::test]
    async fn student_sees_own_and_together_lanes_only() {
        let k = Kit::new().await;
        let range = json!({ "from": "2026-11-09T00:00:00Z", "to": "2026-11-14T00:00:00Z" });
        let all = k.guardian("schedule.listRange", range.clone()).await.unwrap();
        assert_eq!(all.as_array().unwrap().len(), 3);
        let june = k.as_student(&k.june, "schedule.listRange", range.clone()).await.unwrap();
        let titles: Vec<_> = june.as_array().unwrap().iter().map(|o| o["title"].as_str().unwrap()).collect();
        assert_eq!(titles, vec!["Read-aloud", "Phonics"]);
        assert!(june.as_array().unwrap().iter().all(|o| !o["studentIds"].to_string().contains(&k.eli)));
    }

    /// `rhythm.apply` returns the new blocks' ids so the planner can undo it: deleting them takes
    /// the week back, and a student can neither apply a rhythm nor delete a block.
    #[tokio::test]
    async fn rhythm_apply_returns_block_ids_the_guardian_can_undo() {
        let k = Kit::new().await;
        let hid = k.guardian.household_id.clone();
        let cat = hearth_core::categories::by_key(&k.app.pool, &hid, "together").await.unwrap().id;
        let r = k
            .guardian(
                "rhythm.create",
                json!({ "name": "Quiet day", "blocks": [
                    { "title": "Read-aloud", "categoryId": cat, "startTime": "09:00", "durationMin": 30, "lanes": ["together"] },
                    { "title": "Walk", "categoryId": cat, "startTime": "10:00", "durationMin": 30, "lanes": ["together"] },
                ] }),
            )
            .await
            .unwrap();
        let count = || async {
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM schedule_block WHERE household_id=?")
                .bind(&hid)
                .fetch_one(&k.app.pool)
                .await
                .unwrap()
        };
        let before = count().await;
        let apply = json!({ "rhythmId": r["id"], "dates": ["2026-11-10", "2026-11-11"] });
        assert!(k.as_student(&k.eli, "rhythm.apply", apply.clone()).await.is_err());
        let res = k.guardian("rhythm.apply", apply).await.unwrap();
        assert_eq!(res["created"], 4);
        let ids = res["blockIds"].as_array().unwrap();
        assert_eq!(ids.len(), 4);
        assert_eq!(count().await, before + 4);
        assert!(k.as_student(&k.eli, "schedule.deleteBlock", json!({ "id": ids[0] })).await.is_err());
        for id in ids {
            k.guardian("schedule.deleteBlock", json!({ "id": id })).await.unwrap();
        }
        assert_eq!(count().await, before);
    }

    /// ADR-170: a deleted block that was marked done is kept for the Progress charts but is gone from
    /// the guardian's week, the student's portal and the conflict check, and can no longer be changed.
    #[tokio::test]
    async fn a_deleted_done_block_is_hidden_from_every_schedule_view() {
        let k = Kit::new().await;
        let range = json!({ "from": "2026-11-09T00:00:00Z", "to": "2026-11-14T00:00:00Z" });
        // A spelling block that overlaps Eli's Math (15:00–15:45), so Math is in the conflicts.
        let cat = hearth_core::categories::by_key(
            &k.app.pool,
            &k.guardian.household_id,
            &hearth_core::categories::student_key(&k.eli),
        )
        .await
        .unwrap()
        .id;
        let clash = json!({ "title": "Spelling", "categoryId": cat, "startAt": "2026-11-10T15:15:00Z", "durationMin": 30,
                            "studentIds": [k.eli] });
        k.guardian("schedule.createBlock", clash).await.unwrap();
        let mark = json!({ "blockId": k.eli_block, "occurrenceStart": "2026-11-10T15:00:00Z", "status": "done" });
        k.guardian("schedule.setStatus", mark.clone()).await.unwrap();
        let shows = |v: serde_json::Value| v.to_string().contains(&k.eli_block);
        let views = || async {
            [
                shows(k.guardian("schedule.listRange", range.clone()).await.unwrap()),
                shows(k.as_student(&k.eli, "schedule.listRange", range.clone()).await.unwrap()),
                shows(k.guardian("schedule.conflicts", range.clone()).await.unwrap()),
            ]
        };
        assert_eq!(views().await, [true; 3], "before the delete, every view has Math");
        k.guardian("schedule.deleteBlock", json!({ "id": k.eli_block })).await.unwrap();
        assert_eq!(views().await, [false; 3], "after it, none has");
        assert!(k.guardian("schedule.setStatus", mark).await.is_err());
        assert!(k.guardian("schedule.updateBlock", json!({ "id": k.eli_block, "title": "Back" })).await.is_err());
        let kept: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM schedule_block WHERE id=? AND deleted_at IS NOT NULL")
            .bind(&k.eli_block)
            .fetch_one(&k.app.pool)
            .await
            .unwrap();
        assert_eq!(kept, 1);
    }
}
