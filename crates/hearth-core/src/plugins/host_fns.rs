//! Host function bodies (Plugin API v1 §6). Each takes the plugin's JSON input and returns JSON,
//! or refuses. Capability checks happen here, before any work.

use serde_json::{Value, json};

use super::host::{HostCtx, HostError};

/// `{ entity, filter, fields, limit }` → `{ rows }`, with `read:<entity>`.
pub fn query(ctx: &HostCtx, input: Value) -> Result<Value, HostError> {
    let entity = input["entity"].as_str().unwrap_or("");
    ctx.require(&format!("read:{entity}"))?;
    // A plugin view run by a co-teacher reads only what a co-teacher may see.
    if super::query::GUARDIAN_ONLY.contains(&entity) && !ctx.actor.is_guardian() {
        return Err(HostError::Denied(format!("capability denied: read:{entity} (guardians only)")));
    }
    Ok(ctx.rt.block_on(super::query::run(&ctx.pool, &ctx.actor.household_id, &input))?)
}

/// What a plugin may propose (`draft:<entity>`, §6).
pub const DRAFTABLE: [&str; 5] = ["schedule", "assignments", "lessons", "portfolio", "messages"];

/// `{ entity, op: create|update, data }` → `{ draft_id }`, with `draft:<entity>`. The change lands in
/// the guardian's drafts inbox; nothing is written until a guardian accepts it.
pub fn draft(ctx: &HostCtx, input: Value) -> Result<Value, HostError> {
    let ai = ctx.last_ai.lock().unwrap().clone();
    let id = ctx.rt.block_on(propose(
        &ctx.pool,
        &ctx.actor.household_id,
        &ctx.plugin_id,
        &ctx.granted,
        &input,
        ai.as_ref(),
        ctx.ai_app.as_deref(),
    ))?;
    ctx.drafted.lock().unwrap().push(id.clone());
    Ok(json!({ "draft_id": id }))
}

/// Check a proposed change (`{ entity, op, data }`) against the plugin's grants and store it as a
/// pending draft. Shared by `hearth_draft` and the `drafts` an export returns.
pub async fn propose(
    pool: &crate::db::Pool,
    household_id: &str,
    plugin_id: &str,
    granted: &[String],
    input: &Value,
    provenance: Option<&crate::ai::gateway::Provenance>,
    mcp_app_id: Option<&str>,
) -> Result<String, HostError> {
    let entity = input["entity"].as_str().unwrap_or("");
    let cap = format!("draft:{entity}");
    if !granted.contains(&cap) {
        return Err(HostError::Denied(format!("capability denied: {cap}")));
    }
    if !DRAFTABLE.contains(&entity) {
        return Err(HostError::Failed(format!("{entity} cannot be drafted")));
    }
    let op = input["op"].as_str().unwrap_or("");
    let data = &input["data"];
    if !data.is_object() {
        return Err(HostError::Failed("data is an object".into()));
    }
    let target_id = match op {
        "create" => None,
        "update" => {
            Some(data["id"].as_str().ok_or_else(|| HostError::Failed("an update names data.id".into()))?.to_string())
        }
        _ => return Err(HostError::Failed("op is create or update".into())),
    };
    let d = crate::drafts::NewDraft {
        source: crate::drafts::Source::Plugin,
        feature_key: plugin_id.to_string(),
        plugin_id: Some(plugin_id.to_string()),
        target_type: entity.to_string(),
        target_id,
        payload: json!({ "op": op, "data": data }),
        provenance: provenance.cloned(),
        mcp_app_id: mcp_app_id.map(str::to_string),
    };
    Ok(crate::drafts::create(pool, household_id, d).await?)
}

/// Plugin-private storage per plugin per household (§6).
pub const KV_QUOTA: i64 = 10 * 1024 * 1024;
const KV_MAX_KEY: usize = 256;
/// Request and response bodies for `hearth_http` (§6).
pub const HTTP_MAX_BODY: usize = 5 * 1024 * 1024;
const HTTP_TIMEOUT_SECS: u64 = 10;

fn kv_key(ctx: &HostCtx, input: &Value) -> Result<String, HostError> {
    ctx.require("storage")?;
    let key = input["key"].as_str().unwrap_or("");
    if key.is_empty() || key.len() > KV_MAX_KEY {
        return Err(HostError::Failed(format!("key is 1 to {KV_MAX_KEY} characters")));
    }
    Ok(key.to_string())
}

/// `{ key }` → `{ value }` (`null` when unset), with `storage`.
pub fn kv_get(ctx: &HostCtx, input: Value) -> Result<Value, HostError> {
    let key = kv_key(ctx, &input)?;
    let v: Option<String> = ctx
        .rt
        .block_on(
            sqlx::query_scalar("SELECT value_json FROM plugin_kv WHERE household_id=? AND plugin_id=? AND key=?")
                .bind(&ctx.actor.household_id)
                .bind(&ctx.plugin_id)
                .bind(&key)
                .fetch_optional(&ctx.pool),
        )
        .map_err(|e| HostError::Failed(e.to_string()))?;
    Ok(json!({ "value": v.and_then(|s| serde_json::from_str::<Value>(&s).ok()) }))
}

/// `{ key, value }` → `{ ok }`, with `storage`; refuses past the 10 MB quota.
pub fn kv_set(ctx: &HostCtx, input: Value) -> Result<Value, HostError> {
    let key = kv_key(ctx, &input)?;
    let value = input["value"].to_string();
    let size = (key.len() + value.len()) as i64;
    if size > KV_QUOTA {
        return Err(HostError::Failed("storage is full (10 MB per plugin)".into()));
    }
    // The quota check and the write are one statement, so runs at the same time cannot both fit.
    let written = ctx
        .rt
        .block_on(
            sqlx::query(
                "INSERT INTO plugin_kv (household_id, plugin_id, key, value_json, size, updated_at)
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6
                 WHERE (SELECT COALESCE(SUM(size), 0) FROM plugin_kv WHERE household_id=?1 AND plugin_id=?2 AND key<>?3) + ?5 <= ?7
                 ON CONFLICT (household_id, plugin_id, key) DO UPDATE SET value_json=excluded.value_json,
                 size=excluded.size, updated_at=excluded.updated_at",
            )
            .bind(&ctx.actor.household_id)
            .bind(&ctx.plugin_id)
            .bind(&key)
            .bind(&value)
            .bind(size)
            .bind(crate::time::now_iso())
            .bind(KV_QUOTA)
            .execute(&ctx.pool),
        )
        .map_err(|e| HostError::Failed(e.to_string()))?
        .rows_affected();
    if written == 0 {
        return Err(HostError::Failed("storage is full (10 MB per plugin)".into()));
    }
    Ok(json!({ "ok": true }))
}

/// `{ key }` → `{ ok, deleted }`, with `storage`.
pub fn kv_delete(ctx: &HostCtx, input: Value) -> Result<Value, HostError> {
    let key = kv_key(ctx, &input)?;
    let n = ctx
        .rt
        .block_on(
            sqlx::query("DELETE FROM plugin_kv WHERE household_id=? AND plugin_id=? AND key=?")
                .bind(&ctx.actor.household_id)
                .bind(&ctx.plugin_id)
                .bind(&key)
                .execute(&ctx.pool),
        )
        .map_err(|e| HostError::Failed(e.to_string()))?
        .rows_affected();
    Ok(json!({ "ok": true, "deleted": n > 0 }))
}

/// The host a `hearth_http` URL reaches, lower case: what `net:<host>` is checked against (and logged as).
pub fn net_host(raw: &str) -> Option<String> {
    reqwest::Url::parse(raw).ok()?.host_str().map(str::to_ascii_lowercase)
}

/// Headers a plugin may not set: they would change where the request goes or how it is framed, so
/// the host on the wire is always the checked URL host.
const FORBIDDEN_HEADERS: [&str; 9] = [
    "host",
    "connection",
    "content-length",
    "transfer-encoding",
    "te",
    "upgrade",
    "keep-alive",
    "proxy-authorization",
    "proxy-connection",
];

/// `{ method, url, headers, body }` → `{ status, headers, body }`, with `net:<host>` for the URL's
/// host. HTTPS only (tests may reach http://127.0.0.1), no redirects (a redirect could leave the
/// listed host), 5 MB each way. On a hosted Hearth, public internet addresses only (ADR-160).
pub fn http(ctx: &HostCtx, input: Value) -> Result<Value, HostError> {
    let raw = input["url"].as_str().unwrap_or("");
    let url = reqwest::Url::parse(raw).map_err(|_| HostError::Failed("url is not a valid URL".into()))?;
    let host = net_host(raw).unwrap_or_default();
    ctx.require(&format!("net:{host}"))?;
    if ctx.public_only && !crate::egress::public_url(&url) {
        return Err(HostError::Failed("on a hosted Hearth, plugins can reach public internet addresses only".into()));
    }
    let local = matches!(host.as_str(), "127.0.0.1" | "localhost");
    match url.scheme() {
        "https" => {}
        "http" if ctx.allow_local_http && local => {}
        _ => return Err(HostError::Failed("only https URLs can be reached".into())),
    }
    let method = input["method"].as_str().unwrap_or("GET").to_ascii_uppercase();
    let method = match method.as_str() {
        "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" => reqwest::Method::from_bytes(method.as_bytes()).unwrap(),
        _ => return Err(HostError::Failed("method is GET, POST, PUT, PATCH, DELETE or HEAD".into())),
    };
    let body = match &input["body"] {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    if body.len() > HTTP_MAX_BODY {
        return Err(HostError::Failed("the request body is over 5 MB".into()));
    }
    let mut req = ctx.http.request(method, url);
    if let Some(h) = input["headers"].as_object() {
        for (k, v) in h {
            let name = k.to_ascii_lowercase();
            if FORBIDDEN_HEADERS.contains(&name.as_str()) || name.starts_with(':') {
                return Err(HostError::Failed(format!("the {k} header cannot be set")));
            }
            let v = v.as_str().ok_or_else(|| HostError::Failed("header values are strings".into()))?;
            req = req.header(k.as_str(), v);
        }
    }
    if !body.is_empty() {
        req = req.body(body);
    }
    // The wait counts against the plugin's own time limit, never more than HTTP_TIMEOUT_SECS.
    let wait =
        ctx.remaining().unwrap_or(std::time::Duration::MAX).min(std::time::Duration::from_secs(HTTP_TIMEOUT_SECS));
    if wait.is_zero() {
        return Err(HostError::Failed("its time ran out before the request".into()));
    }
    req = req.timeout(wait);
    ctx.rt.block_on(async {
        let mut res = req.send().await.map_err(send_failed)?;
        let status = res.status().as_u16();
        let headers: serde_json::Map<String, Value> = res
            .headers()
            .iter()
            .filter_map(|(k, v)| v.to_str().ok().map(|v| (k.as_str().to_string(), json!(v))))
            .collect();
        let mut buf = Vec::new();
        while let Some(chunk) = res.chunk().await.map_err(|e| HostError::Failed(format!("the response failed: {e}")))? {
            buf.extend_from_slice(&chunk);
            if buf.len() > HTTP_MAX_BODY {
                return Err(HostError::Failed("the response is over 5 MB".into()));
            }
        }
        Ok(json!({ "status": status, "headers": headers, "body": String::from_utf8_lossy(&buf) }))
    })
}

/// A failed `hearth_http` request in words; a host with no public address on a hosted Hearth says so.
fn send_failed(e: reqwest::Error) -> HostError {
    if crate::egress::is_not_public(&e) {
        return HostError::Failed(format!("the request failed: {}", crate::egress::NotPublic));
    }
    HostError::Failed(format!("the request failed: {e}"))
}

/// The client `hearth_http` uses: no redirects, a bounded wait.
pub fn http_client() -> reqwest::Client {
    builder().build().unwrap_or_default()
}

fn builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(HTTP_TIMEOUT_SECS))
}

/// [`http_client`] on a hosted Hearth: every name is looked up through `resolver` on each
/// connection and only public answers are used (ADR-160).
pub fn public_http_client(resolver: std::sync::Arc<dyn crate::egress::Resolve>) -> reqwest::Client {
    crate::egress::public_only(builder(), resolver).build().unwrap_or_default()
}

/// `{ prompt_template, input? } | { messages }, schema?, data_class` → `{ output }`, with
/// `ai:complete` (PLUGIN_API §6). The request goes through the model gateway like any feature's:
/// the guardian's switch for this plugin (`plugin:<id>`, off by default), the data-class policy,
/// pseudonymization, the call log and the plugin's own time limit. Real names come back only to a
/// plugin that may read students. The answer is the plugin's to use: anything it proposes is still
/// a draft for the guardian.
pub fn ai_complete(ctx: &HostCtx, input: Value) -> Result<Value, HostError> {
    use crate::ai::features::FeatureRef;
    use crate::ai::gateway::{AiCall, OutputSpec};
    use crate::ai::policy::Requester;
    use crate::ai::validate::Fallback;
    ctx.require("ai:complete")?;
    let Some(gw) = &ctx.ai else { return Err(HostError::Failed("AI is not set up in this Hearth".into())) };
    let p = match crate::ai::plugin::parse_input(&input) {
        Ok(p) => p,
        Err(e @ crate::CoreError::Forbidden(_)) => {
            // Asking to send sensitive notes is refused, and shown in the AI log (gate 22).
            let who = format!("plugin:{}", ctx.plugin_id);
            let logged = ctx.rt.block_on(gw.record_refusal(
                &ctx.actor.household_id,
                who.clone(),
                &who,
                crate::ai::DataClass::D3,
                "denied_d3_plugin",
            ));
            if let Err(l) = logged {
                tracing::warn!("could not log a refused AI request: {l}");
            }
            return Err(e.into());
        }
        Err(e) => return Err(e.into()),
    };
    let class = p.declared.max(crate::ai::plugin::floor_class(&ctx.granted));
    let call = AiCall {
        requester: Requester::Plugin { actor: ctx.actor.clone(), plugin_id: ctx.plugin_id.clone() },
        feature: FeatureRef::Plugin { plugin_id: ctx.plugin_id.clone() },
        class,
        subjects: vec![],
        prompt: p.prompt,
        output: match p.schema {
            Some(schema) => OutputSpec::Json { schema, fallback: Fallback::Fail },
            None => OutputSpec::Text,
        },
        tools: vec![],
        max_tokens: 2048,
        // The plugin's own time limit bounds the model call; plugins never probe a model first.
        deadline: ctx.remaining().map(|r| std::time::Instant::now() + r),
        allow_probe: false,
        stream: false,
        restore: ctx.has("read:students"),
    };
    let r = ctx.rt.block_on(gw.call(call, None))?;
    *ctx.last_ai.lock().unwrap() = Some(r.provenance.clone());
    Ok(json!({ "output": r.output }))
}

/// `{ level, message }` → `{ ok }`. Kept with the call log; no capability needed.
pub fn log(_ctx: &HostCtx, input: Value) -> Result<Value, HostError> {
    let level = input["level"].as_str().unwrap_or("info");
    if !["debug", "info", "warn", "error"].contains(&level) {
        return Err(HostError::Failed("level is debug, info, warn or error".into()));
    }
    Ok(json!({ "ok": true }))
}

/// `{}` → `{ utc, household_tz, local_date }`. No capability needed. `local_date` (the household's
/// own date, YYYY-MM-DD) is an addition to §6: modules carry no time-zone database.
pub fn now(ctx: &HostCtx, _input: Value) -> Result<Value, HostError> {
    let hh = ctx.rt.block_on(crate::household::get(&ctx.pool, &ctx.actor.household_id)).ok();
    let now = ctx.now();
    let (tz, local) = match &hh {
        Some(h) => (h.timezone.clone(), crate::time::local_date(now, h.tz())),
        None => ("UTC".to_string(), now.date_naive()),
    };
    Ok(json!({
        "utc": now.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        "household_tz": tz,
        "local_date": local.format("%Y-%m-%d").to_string(),
    }))
}
