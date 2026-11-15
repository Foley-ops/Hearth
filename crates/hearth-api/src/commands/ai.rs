//! ai.* commands: follow and stop an AI answer that is being written (AI_INTEGRATION §4.2; only
//! the person who started a run sees it), and Settings → AI (§7; guardians only).

use std::collections::BTreeSet;
use std::time::Duration;

use hearth_core::ai::policy::FeatureSetting;
use hearth_core::ai::settings::{self, ModelUpdate};
use hearth_core::ai::{ApiKey, NewProvider, ProviderKind, probe, providers, sensitive};
use hearth_core::{CoreError, CoreResult};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PollReq {
    run_id: String,
    #[serde(default)]
    after: u64,
    #[serde(default)]
    wait_ms: u64,
}

/// `{runId, after, waitMs}` → `{text, seq, done, result, error}`: the whole text so far (names put
/// back) once it has moved past `after`, waiting up to two seconds.
async fn poll(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: PollReq = parse(v)?;
    ok(ctx.app.ai.runs.poll(&actor, &r.run_id, r.after, Duration::from_millis(r.wait_ms)).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RunReq {
    run_id: String,
}

async fn cancel(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: RunReq = parse(v)?;
    ctx.app.ai.runs.cancel(&actor, &r.run_id).await?;
    ok(json!({ "ok": true }))
}

// ---- AI features (Phase 24): adults only; each feature's audience is checked inside

/// `{}` → `{features: [{key, label}], inbox}`: the AI features this person may run right now. Every
/// AI entry point in the UI is hidden unless its feature is listed here.
async fn features_on(ctx: Ctx, _v: Value) -> CoreResult<Value> {
    crate::ai_features::run::available(&ctx).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FeatureRunReq {
    feature: String,
    #[serde(default)]
    input: Value,
}

/// `{feature, input}` → `{runId}`: run an AI feature in the background (follow it with
/// `ai.run.poll`). Its answer becomes pending drafts in the guardian's inbox; nothing changes until
/// a guardian accepts one.
async fn run_feature(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: FeatureRunReq = parse(v)?;
    ok(json!({ "runId": crate::ai_features::run::start(ctx, &r.feature, r.input).await? }))
}

// ---- Settings → AI (guardians only)

fn key_of(v: Option<String>) -> CoreResult<Option<ApiKey>> {
    v.filter(|k| !k.trim().is_empty()).map(ApiKey::new).transpose()
}

/// Everything Settings → AI shows: providers with their models and this month's spend, features,
/// plugins allowed to use AI, student helpers, the private words, and where keys are kept.
async fn settings_get(ctx: Ctx, _v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let hosted = ctx.app.config.server.hosted;
    ok(settings::overview(ctx.pool(), &ctx.app.ai, &actor, ctx.app.secrets.kind(), hosted, chrono::Utc::now()).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddReq {
    kind: String,
    label: String,
    base_url: String,
    #[serde(default)]
    api_key: Option<String>,
}

async fn provider_add(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: AddReq = parse(v)?;
    let p = NewProvider {
        kind: ProviderKind::parse(&r.kind)?,
        label: r.label,
        base_url: r.base_url,
        api_key: key_of(r.api_key)?,
    };
    let row = providers::add(ctx.pool(), ctx.app.secrets.as_ref(), &actor, p, ctx.app.config.server.hosted).await?;
    // Fetch its models right away; a provider that is not running yet can be re-checked later.
    let factory = ctx.app.ai.factory();
    let models = probe::refresh_models(ctx.pool(), ctx.app.secrets.as_ref(), factory.as_ref(), &actor, &row.id).await;
    ok(json!({ "id": row.id, "models": models.as_ref().map(|m| m.len()).unwrap_or(0), "reachable": models.is_ok() }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KeyReq {
    id: String,
    #[serde(default)]
    api_key: Option<String>,
}

async fn provider_set_key(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: KeyReq = parse(v)?;
    providers::set_key(ctx.pool(), ctx.app.secrets.as_ref(), &actor, &r.id, key_of(r.api_key)?).await?;
    ok(json!({ "ok": true }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UpdateReq {
    id: String,
    label: String,
    base_url: String,
}

/// `{id, label, baseUrl}` → `{id, urlChanged, reachable, models, probed}`: a local provider's new
/// name and address (ADR-164). A new address lists the models again and checks again those that
/// had been checked; like `ai.provider.add`, it is saved even when it cannot be reached yet.
async fn provider_update(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: UpdateReq = parse(v)?;
    let change = providers::ProviderChange { label: r.label, base_url: r.base_url };
    let factory = ctx.app.ai.factory();
    let hosted = ctx.app.config.server.hosted;
    ok(providers::update(ctx.pool(), ctx.app.secrets.as_ref(), factory.as_ref(), &actor, &r.id, change, hosted).await?)
}

#[derive(Deserialize)]
struct IdReq {
    id: String,
}

async fn provider_remove(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: IdReq = parse(v)?;
    providers::remove(ctx.pool(), ctx.app.secrets.as_ref(), &actor, &r.id).await?;
    ok(json!({ "ok": true }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BudgetReq {
    id: String,
    #[serde(default)]
    monthly_budget_cents: Option<i64>,
}

async fn provider_set_budget(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: BudgetReq = parse(v)?;
    settings::set_provider_budget(ctx.pool(), &actor, &r.id, r.monthly_budget_cents).await?;
    ok(json!({ "ok": true }))
}

async fn provider_refresh(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: IdReq = parse(v)?;
    let factory = ctx.app.ai.factory();
    let names = probe::refresh_models(ctx.pool(), ctx.app.secrets.as_ref(), factory.as_ref(), &actor, &r.id).await?;
    ok(json!({ "models": names }))
}

async fn model_probe(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: IdReq = parse(v)?;
    let factory = ctx.app.ai.factory();
    ok(probe::probe_model(ctx.pool(), ctx.app.secrets.as_ref(), factory.as_ref(), &actor, &r.id).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModelReq {
    id: String,
    #[serde(flatten)]
    update: ModelUpdate,
}

async fn model_update(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: ModelReq = parse(v)?;
    settings::update_model(ctx.pool(), &actor, &r.id, &r.update).await?;
    ok(json!({ "ok": true }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FeatureReq {
    key: String,
    #[serde(flatten)]
    setting: FeatureSetting,
}

async fn feature_set(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: FeatureReq = parse(v)?;
    settings::set_feature(ctx.pool(), &actor, &r.key, &r.setting).await?;
    ok(json!({ "ok": true }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StudentReq {
    student_id: String,
    key: String,
    enabled: bool,
    #[serde(default)]
    daily_minutes: Option<i64>,
    /// The hint tutor only (S349).
    #[serde(default)]
    hints_per_problem: Option<i64>,
}

async fn student_set(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: StudentReq = parse(v)?;
    let h = settings::StudentHelper {
        enabled: r.enabled,
        daily_minutes: r.daily_minutes,
        hints_per_problem: r.hints_per_problem,
    };
    settings::set_student(ctx.pool(), &actor, &r.student_id, &r.key, &h).await?;
    ok(json!({ "ok": true }))
}

#[derive(Deserialize)]
struct TermsReq {
    terms: Vec<String>,
}

async fn private_terms_set(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: TermsReq = parse(v)?;
    if r.terms.len() > 1000 {
        return Err(CoreError::invalid("terms", "Too many words"));
    }
    ok(json!({ "terms": settings::set_private_terms(ctx.pool(), &actor, &r.terms).await? }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct InterestsReq {
    student_id: String,
    interests: Vec<String>,
}

/// What a student is into, for interest-based word problems (S333, ADR-131).
async fn interests_set(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: InterestsReq = parse(v)?;
    if r.interests.len() > 100 {
        return Err(CoreError::invalid("interests", "Too many interests"));
    }
    ok(json!({ "interests": settings::set_interests(ctx.pool(), &actor, &r.student_id, &r.interests).await? }))
}

/// The AI log (§7): every model call and refusal, newest first, filtered; metadata only.
async fn log(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let f: hearth_core::ai::ledger::LogFilter = parse(v)?;
    ok(hearth_core::ai::ledger::list(ctx.pool(), &actor, &f).await?)
}

/// `{text}` → `{classes, categories}` (ADR-179): whether words an adult is typing for an AI
/// feature look like grades or behavior (`D2`) or health or learning details (`D3`), for the
/// warning under the field. Warn-only and local: it reads no records, writes nothing (no audit
/// row, no log, no cache) and never returns or echoes the text. Not MCP; students are refused.
async fn sensitive_check(ctx: Ctx, v: Value) -> CoreResult<Value> {
    ctx.actor()?;
    // Read by hand, not with serde: a parse error could quote the words back.
    let text = match &v {
        Value::Object(m) if m.len() == 1 => m.get("text").and_then(Value::as_str),
        _ => None,
    };
    let Some(text) = text else { return Err(CoreError::invalid("text", "Send {text}: the words to check")) };
    if text.chars().count() > sensitive::MAX_CHARS {
        return Err(CoreError::invalid("text", "Too long to check"));
    }
    let hits = sensitive::scan(text);
    let classes: BTreeSet<&str> = hits.iter().map(|h| h.class.as_str()).collect();
    let categories: Vec<&str> = hits.iter().map(|h| h.category).collect();
    ok(json!({ "classes": classes, "categories": categories }))
}

pub fn register(r: &mut Registry) {
    r.add("ai.run.poll", MinRole::Member, poll);
    r.add("ai.run.cancel", MinRole::Member, cancel);
    // Not MCP: a connected AI app proposes through its own draft tools and never spends the
    // household's models through Hearth.
    r.add("ai.features", MinRole::Adult, features_on);
    r.add("ai.run", MinRole::Adult, run_feature);
    r.add("ai.sensitiveCheck", MinRole::Adult, sensitive_check);
    r.add("ai.settings", MinRole::Guardian, settings_get);
    r.add("ai.log", MinRole::Guardian, log);
    r.add("ai.provider.add", MinRole::Guardian, provider_add);
    r.add("ai.provider.update", MinRole::Guardian, provider_update);
    r.add("ai.provider.setKey", MinRole::Guardian, provider_set_key);
    r.add("ai.provider.remove", MinRole::Guardian, provider_remove);
    r.add("ai.provider.setBudget", MinRole::Guardian, provider_set_budget);
    r.add("ai.provider.refreshModels", MinRole::Guardian, provider_refresh);
    r.add("ai.model.probe", MinRole::Guardian, model_probe);
    r.add("ai.model.update", MinRole::Guardian, model_update);
    r.add("ai.feature.set", MinRole::Guardian, feature_set);
    r.add("ai.student.set", MinRole::Guardian, student_set);
    r.add("ai.privateTerms.set", MinRole::Guardian, private_terms_set);
    r.add("ai.student.setInterests", MinRole::Guardian, interests_set);
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use hearth_core::CoreError;
    use hearth_core::ai::features::{FeatureRef, lookup};
    use hearth_core::ai::gateway::{AiCall, OutputSpec, PromptInput};
    use hearth_core::ai::mock::{MockFactory, MockProvider, MockReply};
    use hearth_core::ai::policy::{FeatureSetting, Requester, save_setting};
    use hearth_core::ai::providers::{self, NewProvider, ProviderKind};
    use hearth_core::ai::types::Message;
    use hearth_core::ai::{DataClass, Locality};
    use serde_json::json;

    use crate::testkit::Kit;

    /// A local mock provider with one probed model; turns `feature` on.
    async fn mock(k: &Kit, feature: &str, reply: MockReply) -> Arc<MockProvider> {
        let p = providers::add(
            &k.app.pool,
            k.app.secrets.as_ref(),
            &k.guardian,
            NewProvider {
                kind: ProviderKind::OpenaiCompat,
                label: "Ollama".into(),
                base_url: "http://localhost:11434/v1".into(),
                api_key: None,
            },
            false,
        )
        .await
        .unwrap();
        sqlx::query("INSERT INTO ai_model (id, provider_id, name, tier, caps_json, probed_at) VALUES ('m1', ?, 'mock-small', 'small', '{\"probeVersion\":1}', '2026-11-13T00:00:00Z')")
            .bind(&p.id)
            .execute(&k.app.pool)
            .await
            .unwrap();
        let s = FeatureSetting { enabled: true, ..Default::default() };
        save_setting(&k.app.pool, &k.guardian, feature, &s).await.unwrap();
        let m = Arc::new(MockProvider::new("mock", Locality::Local).on(&format!("{feature}@0"), [reply]));
        k.app.ai.set_factory(Arc::new(MockFactory::one(&p.id, m.clone())));
        m
    }

    fn call(k: &Kit, text: &str) -> AiCall {
        AiCall {
            requester: Requester::User(k.guardian.clone()),
            feature: FeatureRef::Spec(lookup("weekly_digest").unwrap()),
            class: DataClass::D2,
            subjects: vec![],
            prompt: PromptInput::Messages { system: None, messages: vec![Message::user(text)] },
            output: OutputSpec::Text,
            tools: vec![],
            max_tokens: 256,
            deadline: None,
            allow_probe: false,
            stream: true,
            restore: true,
        }
    }

    #[tokio::test]
    async fn poll_joins_restored_text_then_done() {
        let k = Kit::new().await;
        let pieces = ["Hel", "lo Stu", "dent A"].map(String::from).to_vec();
        mock(&k, "weekly_digest", MockReply::Stream(pieces)).await;
        let id =
            k.app.ai.start(call(&k, "Say hello to Eli"), |r| async move { Ok(json!({ "text": r.output })) }).unwrap();
        let mut after = 0;
        let mut seen = vec![];
        let done = loop {
            let s = k.guardian("ai.run.poll", json!({ "runId": id, "after": after, "waitMs": 2000 })).await.unwrap();
            after = s["seq"].as_u64().unwrap();
            seen.push(s["text"].as_str().unwrap().to_string());
            if s["done"] == json!(true) {
                break s;
            }
        };
        assert_eq!(done["result"], json!({ "text": "Hello Eli" }));
        assert!(seen.iter().all(|t| !t.contains("Stu")), "{seen:?}");
    }

    #[tokio::test]
    async fn other_adult_and_student_get_not_found() {
        let k = Kit::new().await;
        mock(&k, "weekly_digest", MockReply::Hang).await;
        let id = k.app.ai.start(call(&k, "x"), |r| async move { Ok(r.output) }).unwrap();
        let co = hearth_core::auth::Actor {
            user_id: "someone-else".into(),
            role: hearth_core::auth::Role::Coteacher,
            ..k.guardian.clone()
        };
        for r in [
            k.as_actor(&co, "ai.run.poll", json!({ "runId": id })).await,
            k.as_student(&k.eli, "ai.run.poll", json!({ "runId": id })).await,
            k.as_actor(&co, "ai.run.cancel", json!({ "runId": id })).await,
        ] {
            assert!(matches!(r, Err(CoreError::NotFound(_))), "{r:?}");
        }
        k.guardian("ai.run.cancel", json!({ "runId": id })).await.unwrap();
    }

    #[tokio::test]
    async fn cancel_stops_run_and_logs_cancelled() {
        let k = Kit::new().await;
        mock(&k, "weekly_digest", MockReply::Hang).await;
        let id = k.app.ai.start(call(&k, "x"), |r| async move { Ok(r.output) }).unwrap();
        // Wait until the call is in flight (its log row says started).
        for _ in 0..100 {
            let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_call_log WHERE outcome='started'")
                .fetch_one(&k.app.pool)
                .await
                .unwrap();
            if n == 1 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        k.guardian("ai.run.cancel", json!({ "runId": id })).await.unwrap();
        let s = k.guardian("ai.run.poll", json!({ "runId": id })).await.unwrap();
        assert_eq!((s["done"].clone(), s["error"]["message"].clone()), (json!(true), json!("Cancelled")));
        let outcomes: Vec<String> =
            sqlx::query_scalar("SELECT outcome FROM ai_call_log").fetch_all(&k.app.pool).await.unwrap();
        assert_eq!(outcomes, ["cancelled"]);
    }

    #[tokio::test]
    async fn live_run_cap() {
        let k = Kit::new().await;
        mock(&k, "weekly_digest", MockReply::Hang).await;
        let mut ids = vec![];
        for _ in 0..hearth_core::ai::runs::MAX_LIVE_PER_HOUSEHOLD {
            ids.push(k.app.ai.start(call(&k, "x"), |r| async move { Ok(r.output) }).unwrap());
        }
        assert!(matches!(k.app.ai.start(call(&k, "x"), |r| async move { Ok(r.output) }), Err(CoreError::Conflict(_))));
        k.guardian("ai.run.cancel", json!({ "runId": ids[0] })).await.unwrap();
        assert!(
            k.app.ai.start(call(&k, "x"), |r| async move { Ok(r.output) }).is_ok(),
            "a cancelled run frees a place"
        );
        for id in ids.iter().skip(1) {
            k.guardian("ai.run.cancel", json!({ "runId": id })).await.unwrap();
        }
    }

    /// S300: Settings → AI through the API; a key never comes back.
    #[tokio::test]
    async fn settings_round_trip_without_keys() {
        let k = Kit::new().await;
        let added = k
            .guardian("ai.provider.add", json!({ "kind": "anthropic", "label": "Anthropic API", "baseUrl": "https://api.anthropic.com", "apiKey": "sk-ant-SENTINEL-1234" }))
            .await
            .unwrap();
        let id = added["id"].as_str().unwrap().to_string();
        assert_eq!(added["reachable"], json!(false), "no real network in tests");
        k.guardian("ai.provider.setBudget", json!({ "id": id, "monthlyBudgetCents": 500 })).await.unwrap();
        k.guardian("ai.privateTerms.set", json!({ "terms": ["12 Oak Lane"] })).await.unwrap();
        k.guardian(
            "ai.student.set",
            json!({ "studentId": k.eli, "key": "hint_tutor", "enabled": false, "dailyMinutes": 20 }),
        )
        .await
        .unwrap();
        // Every feature ships its template from S352; an unknown key is still refused.
        let unknown = k.guardian("ai.feature.set", json!({ "key": "no_such_feature", "enabled": true })).await;
        assert!(matches!(unknown, Err(CoreError::Invalid { .. })), "{unknown:?}");
        k.guardian("ai.feature.set", json!({ "key": "rubric", "enabled": false })).await.unwrap();
        let s = k.guardian("ai.settings", json!({})).await.unwrap();
        assert_eq!(s["secrets"], json!("memory"));
        let p = &s["providers"][0];
        assert_eq!(
            (p["label"].clone(), p["hasKey"].clone(), p["monthlyBudgetCents"].clone(), p["locality"].clone()),
            (json!("Anthropic API"), json!(true), json!(500), json!("cloud"))
        );
        assert_eq!(s["privateTerms"], json!(["12 Oak Lane"]));
        assert!(!s.to_string().contains("SENTINEL"));
        k.guardian("ai.provider.setKey", json!({ "id": id })).await.unwrap();
        let s = k.guardian("ai.settings", json!({})).await.unwrap();
        assert_eq!(s["providers"][0]["hasKey"], json!(false));
        k.guardian("ai.provider.remove", json!({ "id": id })).await.unwrap();
        assert_eq!(k.guardian("ai.settings", json!({})).await.unwrap()["providers"], json!([]));
    }

    /// ADR-164: a local provider's Edit renames it and moves it; the new address lists its models
    /// again and checks again the one that had been checked. A cloud provider is refused, and only
    /// guardians may change a provider.
    #[tokio::test]
    async fn provider_update_renames_and_moves_a_local_provider() {
        let k = Kit::new().await;
        let m = mock(&k, "weekly_digest", MockReply::Text("hi".into())).await;
        let id: String =
            sqlx::query_scalar("SELECT provider_id FROM ai_model WHERE id='m1'").fetch_one(&k.app.pool).await.unwrap();
        // The mock lists mock-small (m1) and a model the old address did not have.
        let moved = Arc::new(
            MockProvider::new("mock", Locality::Local)
                .models(&["mock-small", "qwen2.5:7b"])
                .on("probe.tools", [MockReply::ToolCall { name: "add".into(), args: json!({ "a": 2, "b": 3 }) }])
                .on("probe.json", [MockReply::Json(json!({ "sum": 5 }))])
                .on("probe.image", [MockReply::Text("Red".into())]),
        );
        k.app.ai.set_factory(Arc::new(MockFactory::one(&id, moved.clone())));
        let renamed = k
            .guardian(
                "ai.provider.update",
                json!({ "id": id, "label": "Box upstairs", "baseUrl": "http://localhost:11434/v1" }),
            )
            .await
            .unwrap();
        assert_eq!(renamed, json!({ "id": id, "urlChanged": false, "reachable": null, "models": null, "probed": 0 }));
        assert!(moved.requests().is_empty() && m.requests().is_empty(), "a rename reaches no provider");
        let out = k
            .guardian(
                "ai.provider.update",
                json!({ "id": id, "label": "Box upstairs", "baseUrl": "http://192.168.1.20:11434/v1/" }),
            )
            .await
            .unwrap();
        assert_eq!(out, json!({ "id": id, "urlChanged": true, "reachable": true, "models": 2, "probed": 1 }));
        assert_eq!(moved.requests().len(), 3, "mock-small was checked again");
        let s = k.guardian("ai.settings", json!({})).await.unwrap();
        let p = &s["providers"][0];
        assert_eq!(
            (p["label"].clone(), p["baseUrl"].clone(), p["locality"].clone()),
            (json!("Box upstairs"), json!("http://192.168.1.20:11434/v1"), json!("local"))
        );
        let names: Vec<&str> = p["models"].as_array().unwrap().iter().map(|m| m["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["mock-small", "qwen2.5:7b"]);
        let audits: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM audit_log WHERE action='ai.provider.update'")
            .fetch_one(&k.app.pool)
            .await
            .unwrap();
        assert_eq!(audits, 2);

        // A cloud provider is changed through its key and budget, not here.
        let cloud = k
            .guardian(
                "ai.provider.add",
                json!({ "kind": "anthropic", "label": "Anthropic API", "baseUrl": "https://api.anthropic.com" }),
            )
            .await
            .unwrap();
        let r = k
            .guardian(
                "ai.provider.update",
                json!({ "id": cloud["id"], "label": "Mine", "baseUrl": "https://api.anthropic.com" }),
            )
            .await;
        assert!(matches!(r, Err(CoreError::Invalid { ref field, .. }) if field == "id"), "{r:?}");
        // A bad address is an error on its field.
        let r = k.guardian("ai.provider.update", json!({ "id": id, "label": "Box", "baseUrl": "ftp://box" })).await;
        assert!(matches!(r, Err(CoreError::Invalid { ref field, .. }) if field == "baseUrl"), "{r:?}");
        // Not a guardian: refused before anything is read.
        let co = hearth_core::auth::Actor { role: hearth_core::auth::Role::Coteacher, ..k.guardian.clone() };
        let payload = json!({ "id": id, "label": "Mine", "baseUrl": "http://localhost:11434/v1" });
        for r in [
            k.as_actor(&co, "ai.provider.update", payload.clone()).await,
            k.as_student(&k.eli, "ai.provider.update", payload.clone()).await,
        ] {
            assert!(matches!(r, Err(CoreError::Forbidden(_))), "{r:?}");
        }
        assert_eq!(k.guardian("ai.settings", json!({})).await.unwrap()["providers"][0]["label"], json!("Box upstairs"));
    }

    /// ADR-179: the check under an AI field. Adults get the classes (never the words back);
    /// students and anyone signed out are refused; nothing is stored, logged or audited, and a bad
    /// or over-long request's error never quotes the text.
    #[tokio::test]
    async fn sensitive_check_warns_stores_nothing_and_is_for_adults() {
        let k = Kit::new().await;
        let audit = |k: &Kit| {
            let pool = k.app.pool.clone();
            async move {
                let a: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM audit_log").fetch_one(&pool).await.unwrap();
                let c: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_call_log").fetch_one(&pool).await.unwrap();
                (a, c)
            }
        };
        let rows = crate::isolation::dump(&k.app.pool).await;
        let logged = audit(&k).await;

        let text = "Her grades dropped since the ADHD diagnosis";
        let r = k.guardian("ai.sensitiveCheck", json!({ "text": text })).await.unwrap();
        assert_eq!(r, json!({ "classes": ["D2", "D3"], "categories": ["grades", "learning_difference", "health"] }));
        let r = k.as_actor(&k.coteacher, "ai.sensitiveCheck", json!({ "text": "He has dyslexia" })).await.unwrap();
        assert_eq!(r["classes"], json!(["D3"]));
        let r = k.guardian("ai.sensitiveCheck", json!({ "text": "5th grade fractions" })).await.unwrap();
        assert_eq!(r, json!({ "classes": [], "categories": [] }));
        assert!(!r.to_string().contains("fractions"));

        for r in [
            k.as_student(&k.eli, "ai.sensitiveCheck", json!({ "text": text })).await,
            k.as_anon("ai.sensitiveCheck", json!({ "text": text })).await,
        ] {
            let e = r.unwrap_err();
            assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
            assert!(!e.to_string().contains("ADHD"), "{e}");
        }
        let secret = "He has ADHD and takes Ritalin";
        for bad in [
            json!(secret),
            json!({ "text": secret, "extra": 1 }),
            json!({ "words": secret }),
            json!({ "text": [secret] }),
            json!({ "text": format!("{secret} {}", "x".repeat(4000)) }),
        ] {
            let e = k.guardian("ai.sensitiveCheck", bad).await.unwrap_err();
            assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "text"), "{e:?}");
            let shown = format!("{e} {e:?}");
            assert!(!shown.contains("ADHD") && !shown.contains("Ritalin"), "{shown}");
        }

        assert_eq!(crate::isolation::dump(&k.app.pool).await, rows, "no row written or changed");
        assert_eq!(audit(&k).await, logged, "no audit row and no AI log row");
    }
}
