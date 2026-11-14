//! tutor.* commands: the student helpers (AI_INTEGRATION §5.7, ADR-149). Registered with `r.add`,
//! never `add_mcp`: a connected AI app never reaches a student's helper or her conversations.
//!
//! - Students, own work: `tutor.status`, `tutor.ask`, `tutor.end`.
//! - `tutor.session`: the guardian (with what Hearth withheld) or the session's own student.
//! - Guardians: `tutor.sessions`, `tutor.setOff`, `tutor.offList`.
//!
//! The core checks every role and scope; the minimum roles here are only the first door.

use hearth_core::CoreResult;
use hearth_core::tutor::{self, AskInput, ListFilter, limits};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

#[cfg(test)]
mod tests;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AssignmentReq {
    assignment_id: String,
}

async fn status(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: AssignmentReq = parse(v)?;
    ok(tutor::status(ctx.pool(), &ctx.app.ai, &actor, &r.assignment_id, chrono::Utc::now()).await?)
}

async fn ask(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: AskInput = parse(v)?;
    ok(tutor::ask(ctx.pool(), &ctx.app.ai, &actor, r, chrono::Utc::now()).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SessionReq {
    session_id: String,
}

async fn end(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: SessionReq = parse(v)?;
    ok(tutor::end(ctx.pool(), &ctx.app.ai, &actor, &r.session_id, chrono::Utc::now()).await?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdReq {
    id: String,
}

async fn session(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: IdReq = parse(v)?;
    tutor::read(ctx.pool(), &actor, &r.id, chrono::Utc::now()).await
}

async fn sessions(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let f: ListFilter = parse(v)?;
    ok(tutor::list(ctx.pool(), &actor, &f).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OffReq {
    target_type: String,
    target_id: String,
    off: bool,
}

async fn set_off(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: OffReq = parse(v)?;
    limits::set_off(ctx.pool(), &actor, &r.target_type, &r.target_id, r.off).await?;
    ok(json!({ "ok": true }))
}

async fn off_list(ctx: Ctx, _v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(limits::off_list(ctx.pool(), &actor).await?)
}

pub fn register(r: &mut Registry) {
    r.add("tutor.status", MinRole::Member, status);
    r.add("tutor.ask", MinRole::Member, ask);
    r.add("tutor.end", MinRole::Member, end);
    r.add("tutor.session", MinRole::Member, session);
    r.add("tutor.sessions", MinRole::Guardian, sessions);
    r.add("tutor.setOff", MinRole::Guardian, set_off);
    r.add("tutor.offList", MinRole::Guardian, off_list);
}
