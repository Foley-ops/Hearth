//! Which model answers (AI_INTEGRATION §4.2): local first, cloud only where allowed.
//!
//! Candidates are ordered: the model the guardian picked for the feature; then local models of
//! the feature's tier; other local models; cloud models of the tier; other cloud models (ties by
//! name). Each goes through the policy; the first three allowed are tried in order.

use super::policy::{Candidate, Denial, PolicyInput, decide};
use super::providers::{self, ProviderRow};
use super::types::Caps;
use super::{Locality, Tier};
use crate::CoreResult;
use crate::db::Pool;

/// The most models one call tries.
pub const MAX_TRIES: usize = 3;

/// A configured model with its provider.
#[derive(Debug, Clone)]
pub struct RouteRow {
    pub provider: ProviderRow,
    pub model_id: String,
    pub model: String,
    pub tier: Option<Tier>,
    /// `None` until probed.
    pub caps: Option<Caps>,
    /// Cents per million tokens, as the guardian entered them.
    pub price_in: Option<i64>,
    pub price_out: Option<i64>,
    pub provider_budget_cents: Option<i64>,
}

type ModelRow = (String, String, String, Option<String>, String, Option<String>, Option<i64>, Option<i64>, Option<i64>);

/// Every model of the household, with its provider.
pub async fn load_routes(pool: &Pool, household_id: &str) -> CoreResult<Vec<RouteRow>> {
    let providers = providers::rows(pool, household_id).await?;
    let models: Vec<ModelRow> = sqlx::query_as(
        "SELECT m.id, m.provider_id, m.name, m.tier, m.caps_json, m.probed_at, m.price_in_cents_per_mtok,
                m.price_out_cents_per_mtok, p.monthly_budget_cents FROM ai_model m
         JOIN ai_provider p ON p.id = m.provider_id WHERE p.household_id=? ORDER BY m.name, m.id",
    )
    .bind(household_id)
    .fetch_all(pool)
    .await?;
    Ok(models
        .into_iter()
        .filter_map(|(id, provider_id, name, tier, caps, probed, price_in, price_out, provider_budget_cents)| {
            let provider = providers.iter().find(|p| p.id == provider_id)?.clone();
            let tier = tier.and_then(|t| serde_json::from_value(serde_json::Value::String(t)).ok());
            let caps = probed.and_then(|_| serde_json::from_str::<Caps>(&caps).ok());
            Some(RouteRow {
                provider,
                model_id: id,
                model: name,
                tier,
                caps,
                price_in,
                price_out,
                provider_budget_cents,
            })
        })
        .collect())
}

/// The allowed models in the order to try (at most [`MAX_TRIES`]), and, when no model is allowed,
/// the best-placed one with why it was refused.
pub fn candidates<'a>(
    rows: &'a [RouteRow],
    base: &PolicyInput<'_>,
) -> (Vec<&'a RouteRow>, Option<(Denial, &'a RouteRow)>) {
    let chosen = base.setting.model_id.as_deref();
    let rank = |r: &RouteRow| -> u8 {
        if Some(r.model_id.as_str()) == chosen {
            return 0;
        }
        let tier = r.tier == Some(base.spec.tier);
        match (r.provider.locality, tier) {
            (Locality::Local, true) => 1,
            (Locality::Local, false) => 2,
            (Locality::Cloud, true) => 3,
            (Locality::Cloud, false) => 4,
        }
    };
    let mut ordered: Vec<&RouteRow> = rows.iter().collect();
    ordered.sort_by(|a, b| (rank(a), &a.model, &a.model_id).cmp(&(rank(b), &b.model, &b.model_id)));
    let mut allowed = vec![];
    let mut first_denial = None;
    for r in ordered {
        let input = PolicyInput {
            candidate: Candidate {
                model_id: &r.model_id,
                locality: r.provider.locality,
                caps: r.caps.as_ref(),
                chosen: Some(r.model_id.as_str()) == chosen,
            },
            ..*base
        };
        match decide(&input) {
            Ok(()) => allowed.push(r),
            Err(d) => {
                if allowed.is_empty() && first_denial.is_none() {
                    first_denial = Some((d, r));
                }
            }
        }
        if allowed.len() == MAX_TRIES {
            break;
        }
    }
    if !allowed.is_empty() {
        first_denial = None;
    }
    (allowed, first_denial)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::ai::DataClass;
    use crate::ai::features::lookup;
    use crate::ai::policy::{FeatureSetting, Requester};
    use crate::ai::providers::ProviderKind;
    use crate::auth::{Actor, Role};

    fn route(id: &str, locality: Locality, tier: Option<Tier>, probed: bool) -> RouteRow {
        RouteRow {
            provider: ProviderRow {
                id: format!("p-{id}"),
                household_id: "h".into(),
                kind: ProviderKind::OpenaiCompat,
                label: id.into(),
                base_url: "http://localhost/v1".into(),
                locality,
                secret_ref: None,
            },
            model_id: id.into(),
            model: id.into(),
            tier,
            caps: probed.then(|| Caps { tools: true, json_schema: true, images: true, ..Default::default() }),
            price_in: None,
            price_out: None,
            provider_budget_cents: None,
        }
    }

    #[test]
    fn order_table() {
        let rows = vec![
            route("cloud-long", Locality::Cloud, Some(Tier::Long), true),
            route("cloud-small", Locality::Cloud, Some(Tier::Small), true),
            route("local-long", Locality::Local, Some(Tier::Long), true),
            route("local-small", Locality::Local, Some(Tier::Small), true),
            route("local-b", Locality::Local, None, true),
        ];
        let req = Requester::User(Actor {
            user_id: "u".into(),
            role: Role::Guardian,
            household_id: "h".into(),
            student_id: None,
        });
        let spec = lookup("test_echo").unwrap(); // small, D1
        let mut setting = FeatureSetting { enabled: true, allow_cloud: Some(DataClass::D1), ..Default::default() };
        let (got, _) = candidates(&rows, &base(spec, &setting, &req));
        assert_eq!(got.iter().map(|r| r.model.as_str()).collect::<Vec<_>>(), ["local-small", "local-b", "local-long"]);
        // The picked model goes first, even a cloud one (when its class is allowed).
        setting.model_id = Some("cloud-long".into());
        let (got, _) = candidates(&rows, &base(spec, &setting, &req));
        assert_eq!(got[0].model, "cloud-long");
        // Without a cloud allowance, cloud models drop out and the reason is kept.
        setting.allow_cloud = None;
        let only_cloud = vec![route("cloud-small", Locality::Cloud, Some(Tier::Small), true)];
        let (got, denial) = candidates(&only_cloud, &base(spec, &setting, &req));
        assert!(got.is_empty());
        assert_eq!(denial.map(|d| d.0), Some(Denial::CloudNotAllowed { class: DataClass::D1 }));
        // An unprobed best model is reported as such.
        let unprobed = vec![route("local-new", Locality::Local, Some(Tier::Small), false)];
        let (none, why) = candidates(&unprobed, &base(spec, &setting, &req));
        assert!(none.is_empty());
        assert_eq!(why.map(|(d, r)| (d, r.model.as_str())), Some((Denial::Unprobed, "local-new")));
    }

    fn base<'a>(
        spec: &'a crate::ai::features::FeatureSpec,
        setting: &'a FeatureSetting,
        requester: &'a Requester,
    ) -> PolicyInput<'a> {
        PolicyInput {
            spec,
            class: DataClass::D1,
            setting,
            requester,
            student_enabled: false,
            subjects: &[],
            hosted: false,
            feature_plugin: None,
            candidate: Candidate { model_id: "", locality: Locality::Local, caps: None, chosen: false },
        }
    }
}
