//! calendar.* commands: ICS feed URLs (v0.1) and two-way sync with Google, Microsoft and CalDAV (v0.2).

use hearth_core::calendar::accounts;
use hearth_core::calendar::ics::{self, Scope};
use hearth_core::calendar::sync::{self, LinkConfig};
use hearth_core::{CoreError, CoreResult};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

fn feed(token: String) -> Value {
    json!({ "path": format!("/ics/{token}.ics"), "token": token })
}

async fn ics_url(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(feed(ics::ensure_token(ctx.pool(), &actor, &parse::<Scope>(v)?).await?))
}

async fn rotate(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(feed(ics::rotate(ctx.pool(), &actor, &parse::<Scope>(v)?).await?))
}

async fn providers(ctx: Ctx, _: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    actor.require_guardian()?;
    ok(accounts::states(ctx.pool(), &ctx.app.config, &ctx.app.calendar_env(), &actor.household_id).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConnectReq {
    provider: String,
    url: Option<String>,
    user: Option<String>,
    password: Option<String>,
}

async fn connect(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: ConnectReq = parse(v)?;
    let env = ctx.app.calendar_env();
    if r.provider == "caldav" {
        let cals = accounts::connect_caldav(
            ctx.pool(),
            &env,
            &actor,
            r.url.as_deref().unwrap_or_default(),
            r.user.as_deref().unwrap_or_default(),
            r.password.as_deref().unwrap_or_default(),
        )
        .await?;
        return ok(
            json!({ "connected": true, "calendars": cals.into_iter().map(|(id, name)| json!({ "id": id, "name": name })).collect::<Vec<_>>() }),
        );
    }
    let url = accounts::begin_oauth(ctx.pool(), &ctx.app.config, &env, &actor, &r.provider).await?;
    ok(json!({ "authUrl": url }))
}

#[derive(Deserialize)]
struct ProviderReq {
    provider: String,
}

async fn remote_calendars(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    actor.require_guardian()?;
    let p = parse::<ProviderReq>(v)?.provider;
    let env = ctx.app.calendar_env();
    let cals = accounts::remote_calendars(ctx.pool(), &ctx.app.config, &env, &actor.household_id, &p).await?;
    ok(cals.into_iter().map(|(id, name)| json!({ "id": id, "name": name })).collect::<Vec<_>>())
}

async fn links(ctx: Ctx, _: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    actor.require_guardian()?;
    let rows = accounts::links(ctx.pool(), &actor.household_id).await?;
    ok(rows
        .iter()
        .map(|l| {
            let c = accounts::config_of(l);
            json!({ "id": l.id, "provider": l.provider, "calendarId": c.calendar_id, "calendarName": c.calendar_name,
                    "studentId": c.student_id, "push": c.push, "lastSyncedAt": l.last_synced_at })
        })
        .collect::<Vec<_>>())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddLinkReq {
    provider: String,
    calendar_id: String,
    calendar_name: Option<String>,
    student_id: Option<String>,
    #[serde(default)]
    push: bool,
}

async fn add_link(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: AddLinkReq = parse(v)?;
    let cfg = LinkConfig {
        calendar_id: r.calendar_id,
        calendar_name: r.calendar_name,
        student_id: r.student_id,
        push: r.push,
        ..Default::default()
    };
    let hosted = ctx.app.config.server.hosted;
    ok(json!({ "id": sync::create_link(ctx.pool(), &actor, &r.provider, &cfg, hosted).await? }))
}

#[derive(Deserialize)]
struct IdReq {
    id: String,
}

async fn remove_link(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    accounts::remove_link(ctx.pool(), &actor, &parse::<IdReq>(v)?.id).await?;
    ok(json!({ "ok": true }))
}

async fn disconnect(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    accounts::disconnect(ctx.pool(), &ctx.app.calendar_env(), &actor, &parse::<ProviderReq>(v)?.provider).await?;
    ok(json!({ "ok": true }))
}

async fn sync_now(ctx: Ctx, _: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    actor.require_guardian()?;
    let env = ctx.app.calendar_env();
    let results = accounts::sync_all(ctx.pool(), &ctx.app.config, &env, &actor.household_id).await?;
    ok(results
        .into_iter()
        .map(|(id, r)| match r {
            Ok(rep) => json!({ "linkId": id, "report": rep }),
            Err(e) => json!({ "linkId": id, "error": e }),
        })
        .collect::<Vec<_>>())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AdoptReq {
    external_event_id: String,
    category_id: String,
}

async fn adopt(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: AdoptReq = parse(v)?;
    let id = r.external_event_id.strip_prefix("ext:").unwrap_or(&r.external_event_id).to_string();
    if id.is_empty() {
        return Err(CoreError::invalid("externalEventId", "Which event?"));
    }
    ok(json!({ "blockId": sync::adopt(ctx.pool(), &actor, &id, &r.category_id).await? }))
}

pub fn register(r: &mut Registry) {
    r.add("calendar.icsUrl", MinRole::Guardian, ics_url);
    r.add("calendar.rotateIcsToken", MinRole::Guardian, rotate);
    r.add("calendar.providers", MinRole::Guardian, providers);
    r.add("calendar.connect", MinRole::Guardian, connect);
    r.add("calendar.remoteCalendars", MinRole::Guardian, remote_calendars);
    r.add("calendar.links", MinRole::Guardian, links);
    r.add("calendar.addLink", MinRole::Guardian, add_link);
    r.add("calendar.removeLink", MinRole::Guardian, remove_link);
    r.add("calendar.disconnect", MinRole::Guardian, disconnect);
    r.add("calendar.sync", MinRole::Guardian, sync_now);
    r.add("calendar.adoptEvent", MinRole::Guardian, adopt);
}
