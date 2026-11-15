//! privacy.* commands: consent records and deleting the household.

use hearth_core::CoreResult;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::commands::auth::LOGOUT_KEY;
use crate::registry::{Ctx, MinRole, Registry, ok, parse};

async fn consents(ctx: Ctx, _: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(hearth_core::privacy::consents(ctx.pool(), &actor).await?)
}

#[derive(Deserialize)]
struct DeleteReq {
    /// The household's name, typed by the guardian.
    confirm: String,
}

/// Delete the whole household (every row and file) and sign out.
async fn delete_household(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: DeleteReq = parse(v)?;
    let hosted = ctx.app.config.server.hosted;
    // AI keys live outside the database. Once the deletion is confirmed, delete them first (every
    // one is attempted; a failure is logged, never a reason to keep the household), then the rest.
    actor.require_guardian()?;
    let name = hearth_core::household::get(ctx.pool(), &actor.household_id).await?.name;
    if r.confirm.trim() == name.trim() {
        let refs = hearth_core::ai::providers::secret_refs(ctx.pool(), &actor.household_id).await?;
        if let Err(e) =
            hearth_core::ai::providers::forget_keys(ctx.app.secrets.as_ref(), &actor.household_id, &refs).await
        {
            tracing::warn!("some AI keys could not be deleted with the household: {e}");
        }
        // Calendar tokens and app passwords live in the same store (ADR-177).
        let calendar = hearth_core::calendar::accounts::secret_refs();
        if let Err(e) = ctx.app.secrets.delete_household(&actor.household_id, &calendar).await {
            tracing::warn!("some calendar sign-ins could not be deleted with the household: {e}");
        }
    }
    let mut out = hearth_core::privacy::delete_household(ctx.pool(), &ctx.blobs()?, &actor, &r.confirm, hosted).await?;
    out[LOGOUT_KEY] = json!(true);
    ok(out)
}

pub fn register(r: &mut Registry) {
    r.add("privacy.consents", MinRole::Guardian, consents);
    r.add("privacy.deleteHousehold", MinRole::Guardian, delete_household);
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::testkit::Kit;

    /// S291: deleting the household also deletes its AI keys, which live outside the database.
    #[tokio::test]
    async fn deleting_the_household_forgets_its_ai_keys() {
        let k = Kit::new().await;
        let p = hearth_core::ai::providers::add(
            &k.app.pool,
            k.app.secrets.as_ref(),
            &k.guardian,
            hearth_core::ai::NewProvider {
                kind: hearth_core::ai::ProviderKind::Anthropic,
                label: "Anthropic".into(),
                base_url: "https://api.anthropic.com".into(),
                api_key: Some(hearth_core::ai::ApiKey::new("sk-ant-test-1234567").unwrap()),
            },
            false,
        )
        .await
        .unwrap();
        let r = p.secret_ref.unwrap();
        let h = k.guardian.household_id.clone();
        assert!(k.app.secrets.get(&h, &r).await.unwrap().is_some());
        // A wrong confirmation deletes nothing, keys included.
        assert!(k.guardian("privacy.deleteHousehold", json!({ "confirm": "nope" })).await.is_err());
        assert!(k.app.secrets.get(&h, &r).await.unwrap().is_some());
        k.guardian("privacy.deleteHousehold", json!({ "confirm": "Demo Homeschool" })).await.unwrap();
        assert!(k.app.secrets.get(&h, &r).await.unwrap().is_none());
    }
}
