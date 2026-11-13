//! ai.run.* commands: follow and stop an AI answer that is being written (AI_INTEGRATION §4.2).
//! Only the person who started a run sees it; anyone else gets "not found".

use std::time::Duration;

use hearth_core::CoreResult;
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

pub fn register(r: &mut Registry) {
    r.add("ai.run.poll", MinRole::Member, poll);
    r.add("ai.run.cancel", MinRole::Member, cancel);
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
}
