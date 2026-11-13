//! result.* (external assessment results) and assessment.* commands.

use hearth_core::CoreResult;
use hearth_core::assessment::{engine, external};
use serde_json::Value;

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct StudentReq {
    student_id: String,
}

#[derive(serde::Deserialize)]
struct IdReq {
    id: String,
}

async fn result_create(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(external::create(ctx.pool(), &actor, parse(v)?).await?)
}

async fn result_list(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: StudentReq = parse(v)?;
    ok(external::list(ctx.pool(), &actor, &r.student_id).await?)
}

async fn result_delete(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: IdReq = parse(v)?;
    external::delete(ctx.pool(), &actor, &r.id).await?;
    ok(serde_json::json!({ "ok": true }))
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct AssignReq {
    assessment_id: String,
    student_id: String,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct AttemptsReq {
    student_id: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct AttemptReq {
    attempt_id: String,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct RespondReq {
    attempt_id: String,
    item_id: String,
    #[serde(default)]
    response: Value,
}

async fn list(ctx: Ctx, _: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(engine::list(ctx.pool(), &actor).await?)
}

async fn assign(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: AssignReq = parse(v)?;
    ok(engine::assign(ctx.pool(), &actor, &r.assessment_id, &r.student_id).await?)
}

async fn attempts(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: AttemptsReq = parse(v)?;
    ok(engine::attempts(ctx.pool(), &actor, r.student_id.as_deref()).await?)
}

async fn current(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: AttemptReq = parse(v)?;
    ok(engine::current(ctx.pool(), &actor, &r.attempt_id).await?)
}

async fn respond(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: RespondReq = parse(v)?;
    ok(engine::respond(ctx.pool(), &actor, &r.attempt_id, &r.item_id, r.response).await?)
}

async fn score(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(engine::score(ctx.pool(), &actor, parse(v)?).await?)
}

async fn report(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: AttemptReq = parse(v)?;
    ok(hearth_core::assessment::report::report(ctx.pool(), &actor, &r.attempt_id).await?)
}

pub fn register(r: &mut Registry) {
    r.add("assessment.report", MinRole::Adult, report);
    r.add("assessment.list", MinRole::Adult, list);
    r.add("assessment.assign", MinRole::Adult, assign);
    r.add("assessment.attempts", MinRole::Member, attempts);
    r.add("assessment.current", MinRole::Member, current);
    r.add("assessment.respond", MinRole::Member, respond);
    r.add("assessment.score", MinRole::Adult, score);
    r.add("result.create", MinRole::Adult, result_create);
    r.add("result.list", MinRole::Adult, result_list);
    r.add("result.delete", MinRole::Guardian, result_delete);
}
