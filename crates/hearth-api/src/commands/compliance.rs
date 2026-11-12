//! compliance.* and program.* commands (guardian only).

use chrono::Utc;
use hearth_core::compliance::{coverage, documents, evaluate};
use hearth_core::programs::{client, follow, window};
use hearth_core::time::today;
use hearth_core::{CoreError, CoreResult, household};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

async fn jurisdiction(ctx: &Ctx) -> CoreResult<String> {
    Ok(household::get(ctx.pool(), &ctx.actor()?.household_id).await?.jurisdiction_id)
}

async fn status(ctx: Ctx, _: Value) -> CoreResult<Value> {
    ok(evaluate::evaluate(ctx.pool(), &ctx.actor()?.household_id).await?)
}

async fn tasks(ctx: Ctx, _: Value) -> CoreResult<Value> {
    let s = evaluate::evaluate(ctx.pool(), &ctx.actor()?.household_id).await?;
    let list: Vec<Value> = s
        .requirements
        .iter()
        .flat_map(|r| {
            r.tasks.iter().map(move |t| {
                json!({ "task": t, "requirementKey": r.key, "title": r.title, "level": r.level, "kind": r.kind })
            })
        })
        .collect();
    ok(list)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CompleteReq {
    id: String,
    #[serde(default)]
    evidence: Vec<Value>,
}

async fn complete_task(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: CompleteReq = parse(v)?;
    ok(evaluate::complete_task(ctx.pool(), &actor, &r.id, r.evidence).await?)
}

async fn cover(ctx: Ctx, _: Value) -> CoreResult<Value> {
    ok(coverage::coverage(ctx.pool(), &ctx.actor()?.household_id).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DocReq {
    requirement_key: String,
    student_id: Option<String>,
    /// `pdf` adds the file, base64-encoded.
    format: Option<String>,
}

async fn generate_document(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: DocReq = parse(v)?;
    let hh = household::get(ctx.pool(), &actor.household_id).await?;
    match r.requirement_key.as_str() {
        "tx-withdrawal-letter" => {
            let doc = documents::withdrawal_letter(ctx.pool(), &actor, r.student_id.as_deref(), today(hh.tz())).await?;
            let mut v = serde_json::to_value(&doc).map_err(CoreError::internal)?;
            if r.format.as_deref() == Some("pdf") {
                use base64::Engine;
                v["fileName"] = json!("withdrawal-letter.pdf");
                v["mime"] = json!("application/pdf");
                v["dataBase64"] = json!(base64::engine::general_purpose::STANDARD.encode(documents::letter_pdf(&doc)));
            }
            Ok(v)
        }
        other => Err(CoreError::not_found(format!("document for {other}"))),
    }
}

/// Windows for the household's jurisdiction, with follow state and the feed's sync status.
async fn windows_value(ctx: &Ctx) -> CoreResult<Value> {
    let actor = ctx.actor()?;
    let j = jurisdiction(ctx).await?;
    let mut out = Vec::new();
    for w in window::list(ctx.pool(), &j, Utc::now()).await? {
        let following = follow::is_following(ctx.pool(), &actor.household_id, &w.id).await?;
        let mut v = serde_json::to_value(&w).map_err(CoreError::internal)?;
        v["following"] = json!(following);
        out.push(v);
    }
    let feed = client::status(ctx.pool(), &j).await?;
    Ok(json!({ "jurisdiction": j, "windows": out, "feed": feed }))
}

async fn windows(ctx: Ctx, _: Value) -> CoreResult<Value> {
    windows_value(&ctx).await
}

async fn sync_now(ctx: Ctx, _: Value) -> CoreResult<Value> {
    ctx.app.programs.sync_now(Utc::now()).await?;
    windows_value(&ctx).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WindowReq {
    window_id: String,
}

async fn follow_window(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: WindowReq = parse(v)?;
    ok(follow::follow(ctx.pool(), &actor, &r.window_id, Utc::now()).await?)
}

async fn unfollow_window(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: WindowReq = parse(v)?;
    ok(follow::unfollow(ctx.pool(), &actor, &r.window_id).await?)
}

pub fn register(r: &mut Registry) {
    r.add("compliance.status", MinRole::Guardian, status);
    r.add("compliance.tasks", MinRole::Guardian, tasks);
    r.add("compliance.completeTask", MinRole::Guardian, complete_task);
    r.add("compliance.coverage", MinRole::Guardian, cover);
    r.add("compliance.generateDocument", MinRole::Guardian, generate_document);
    r.add("program.windows", MinRole::Guardian, windows);
    r.add("program.syncNow", MinRole::Guardian, sync_now);
    r.add("program.follow", MinRole::Guardian, follow_window);
    r.add("program.unfollow", MinRole::Guardian, unfollow_window);
}
