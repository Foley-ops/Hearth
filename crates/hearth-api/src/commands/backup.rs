//! backup.* commands (guardian).

use chrono::Utc;
use hearth_core::{CoreResult, backup};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

async fn now(ctx: Ctx, _: Value) -> CoreResult<Value> {
    ctx.actor()?.require_guardian()?;
    let dir = ctx.app.backup_dir();
    let info = backup::now(ctx.pool(), &ctx.app.blobs, &dir, "manual", Utc::now()).await?;
    backup::prune(&dir, ctx.app.config.backup.keep_daily.max(1))?;
    ok(info)
}

async fn list(ctx: Ctx, _: Value) -> CoreResult<Value> {
    ctx.actor()?.require_guardian()?;
    let dir = ctx.app.backup_dir();
    ok(json!({
        "dir": dir.display().to_string(),
        "keepDaily": ctx.app.config.backup.keep_daily,
        "backups": backup::list(&dir)?,
    }))
}

#[derive(Deserialize)]
struct IdReq {
    id: String,
}

async fn preview(ctx: Ctx, v: Value) -> CoreResult<Value> {
    ctx.actor()?.require_guardian()?;
    ok(backup::restore_preview(ctx.pool(), &ctx.app.backup_dir(), &parse::<IdReq>(v)?.id).await?)
}

async fn restore(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    actor.require_guardian()?;
    let id = parse::<IdReq>(v)?.id;
    let safety = backup::restore(ctx.pool(), &ctx.app.blobs, &ctx.app.backup_dir(), &id, Utc::now()).await?;
    hearth_core::audit::record(ctx.pool(), Some(&actor), "backup.restore", &id, json!({ "safety": safety.id })).await?;
    ok(json!({ "ok": true, "safetyBackup": safety }))
}

pub fn register(r: &mut Registry) {
    r.add("backup.now", MinRole::Guardian, now);
    r.add("backup.list", MinRole::Guardian, list);
    r.add("backup.restorePreview", MinRole::Guardian, preview);
    r.add("backup.restore", MinRole::Guardian, restore);
}
