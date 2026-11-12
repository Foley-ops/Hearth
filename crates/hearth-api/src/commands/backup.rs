//! backup.* commands (guardian).

use std::path::PathBuf;

use chrono::Utc;
use hearth_core::{CoreResult, backup};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

async fn current(ctx: &Ctx) -> CoreResult<backup::Settings> {
    backup::settings(ctx.pool(), &ctx.app.config).await
}

async fn now(ctx: Ctx, _: Value) -> CoreResult<Value> {
    ctx.actor()?.require_guardian()?;
    let s = current(&ctx).await?;
    let dir = PathBuf::from(&s.dir);
    let info = backup::now(ctx.pool(), &ctx.app.blobs, &dir, "manual", Utc::now()).await?;
    backup::prune(&dir, s.keep_daily)?;
    ok(info)
}

async fn list(ctx: Ctx, _: Value) -> CoreResult<Value> {
    ctx.actor()?.require_guardian()?;
    let s = current(&ctx).await?;
    let backups = backup::list(&PathBuf::from(&s.dir))?;
    ok(json!({ "dir": s.dir, "keepDaily": s.keep_daily, "last": backups.first(), "backups": backups }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConfigureReq {
    dir: Option<String>,
    keep_daily: Option<u32>,
}

async fn configure(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: ConfigureReq = parse(v)?;
    ok(backup::configure(ctx.pool(), &actor, r.dir, r.keep_daily, &ctx.app.config).await?)
}

#[derive(Deserialize)]
struct IdReq {
    id: String,
}

async fn preview(ctx: Ctx, v: Value) -> CoreResult<Value> {
    ctx.actor()?.require_guardian()?;
    let dir = PathBuf::from(current(&ctx).await?.dir);
    ok(backup::restore_preview(ctx.pool(), &dir, &parse::<IdReq>(v)?.id).await?)
}

async fn restore(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    actor.require_guardian()?;
    let id = parse::<IdReq>(v)?.id;
    let dir = PathBuf::from(current(&ctx).await?.dir);
    let safety = backup::restore(ctx.pool(), &ctx.app.blobs, &dir, &id, Utc::now()).await?;
    hearth_core::audit::record(ctx.pool(), Some(&actor), "backup.restore", &id, json!({ "safety": safety.id })).await?;
    ok(json!({ "ok": true, "safetyBackup": safety }))
}

pub fn register(r: &mut Registry) {
    r.add("backup.now", MinRole::Guardian, now);
    r.add("backup.list", MinRole::Guardian, list);
    r.add("backup.configure", MinRole::Guardian, configure);
    r.add("backup.restorePreview", MinRole::Guardian, preview);
    r.add("backup.restore", MinRole::Guardian, restore);
}
