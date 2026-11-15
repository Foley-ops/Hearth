//! pack.* commands: plugins (Plugin API v1 Â§4), guardian only.

use base64::Engine;
use hearth_core::{CoreError, CoreResult, plugins};
use serde::Deserialize;
use serde_json::Value;

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

async fn list(ctx: Ctx, _: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    actor.require_guardian()?;
    ok(plugins::list(ctx.pool(), &actor).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InstallReq {
    data_base64: String,
    #[serde(flatten)]
    options: plugins::InstallOptions,
}

/// Install a new plugin or update an installed one.
async fn install(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let mut r: InstallReq = parse(v)?;
    r.options.trusted = ctx.app.config.plugins.trusted_keys.clone();
    r.options.public_only = ctx.app.plugin_run_options().public_only;
    r.options.hosted = ctx.app.config.server.hosted;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(r.data_base64.trim())
        .map_err(|_| CoreError::invalid("file", "The file could not be read"))?;
    ok(plugins::install(ctx.pool(), &ctx.blobs()?, &actor, &bytes, &r.options).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PreviewReq {
    data_base64: String,
}

/// The install screen: what a package is and asks for, before anything is installed. On a
/// hosted Hearth a package a household may not install says so here (ADR-177).
async fn preview(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: PreviewReq = parse(v)?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(r.data_base64.trim())
        .map_err(|_| CoreError::invalid("file", "The file could not be read"))?;
    let p = plugins::preview(ctx.pool(), &actor, &bytes, &ctx.app.config.plugins.trusted_keys).await?;
    if ctx.app.config.server.hosted {
        plugins::hosted_refusal(&plugins::install::load(&bytes)?)?;
    }
    ok(p)
}

#[derive(Deserialize)]
struct EnabledReq {
    id: String,
    enabled: bool,
}

async fn set_enabled(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: EnabledReq = parse(v)?;
    let guard = ctx.app.plugin_run_options().public_only;
    let hosted = ctx.app.config.server.hosted;
    ok(plugins::set_enabled(ctx.pool(), &ctx.blobs()?, &actor, &r.id, r.enabled, guard.as_ref(), hosted).await?)
}

#[derive(Deserialize)]
struct IdReq {
    id: String,
}

/// Pause one code plugin (Settings → Plugins).
async fn pause(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let id = parse::<IdReq>(v)?.id;
    plugins::control::pause(ctx.pool(), &actor, &id).await?;
    ok(plugins::view(ctx.pool(), &actor, &id).await?)
}

/// Turn a plugin paused after failed event deliveries back on.
async fn resume(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let id = parse::<IdReq>(v)?.id;
    let guard = ctx.app.plugin_run_options().public_only;
    plugins::events::resume(ctx.pool(), &ctx.blobs()?, &actor, &id, guard.as_ref()).await?;
    ok(plugins::view(ctx.pool(), &actor, &id).await?)
}

/// What uninstalling would remove and keep (shown before the guardian confirms).
async fn uninstall_preview(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(plugins::uninstall_preview(ctx.pool(), &actor, &parse::<IdReq>(v)?.id).await?)
}

#[derive(Deserialize)]
struct UninstallReq {
    id: String,
    #[serde(default)]
    confirm: bool,
}

async fn uninstall(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: UninstallReq = parse(v)?;
    ok(plugins::uninstall(ctx.pool(), &actor, &r.id, r.confirm).await?)
}

#[derive(Deserialize)]
struct ApproveReq {
    id: String,
    #[serde(default)]
    approved: Vec<String>,
}

/// Approve the capabilities a pending update asks for; the update then activates.
async fn approve_update(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: ApproveReq = parse(v)?;
    let trusted = &ctx.app.config.plugins.trusted_keys;
    let guard = ctx.app.plugin_run_options().public_only;
    let hosted = ctx.app.config.server.hosted;
    ok(plugins::approve_update(ctx.pool(), &ctx.blobs()?, &actor, &r.id, &r.approved, trusted, guard.as_ref(), hosted)
        .await?)
}

pub fn register(r: &mut Registry) {
    r.add("pack.list", MinRole::Guardian, list);
    r.add("pack.install", MinRole::Guardian, install);
    r.add("pack.setEnabled", MinRole::Guardian, set_enabled);
    r.add("pack.uninstallPreview", MinRole::Guardian, uninstall_preview);
    r.add("pack.uninstall", MinRole::Guardian, uninstall);
    r.add("pack.approveUpdate", MinRole::Guardian, approve_update);
    r.add("pack.resume", MinRole::Guardian, resume);
    r.add("pack.pause", MinRole::Guardian, pause);
    r.add("pack.preview", MinRole::Guardian, preview);
}
