//! Settings → AI (AI_INTEGRATION §7): providers and their models, features, student helpers and the
//! words to keep private. Guardians only. AI is off until a guardian turns a feature on.
//!
//! A feature is *available* once Hearth ships its prompt (Phase 24 adds them; Phase 25 the student
//! helpers). Until then it is listed but cannot be turned on, so nothing claims to work that doesn't.

use serde::{Deserialize, Serialize};

use super::features::{Audience, FEATURES, FeatureSpec};
use super::gateway;
use super::ledger;
use super::policy::{self, FeatureSetting};
use super::prompts::PromptLibrary;
use super::providers::{self, ProviderView};
use super::pseudo;
use super::types::Caps;
use super::{DataClass, Tier};
use crate::auth::Actor;
use crate::db::Pool;
use crate::{CoreError, CoreResult, audit, household, settings};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelView {
    pub id: String,
    pub name: String,
    pub tier: Option<Tier>,
    /// `None` until probed.
    pub caps: Option<Caps>,
    pub probed_at: Option<String>,
    pub price_in_cents_per_mtok: Option<i64>,
    pub price_out_cents_per_mtok: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderSummary {
    #[serde(flatten)]
    pub provider: ProviderView,
    pub monthly_budget_cents: Option<i64>,
    /// Spent this month (household time zone), rounded up to cents.
    pub spent_cents: i64,
    pub models: Vec<ModelView>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeatureRow {
    pub key: String,
    pub label: String,
    pub class: DataClass,
    pub tier: Tier,
    /// guardian, adult, student
    pub audience: &'static str,
    pub available: bool,
    pub setting: FeatureSetting,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginRow {
    pub plugin_id: String,
    pub name: String,
    pub setting: FeatureSetting,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StudentFeature {
    pub key: String,
    pub label: String,
    pub available: bool,
    pub enabled: bool,
    pub daily_minutes: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StudentRow {
    pub id: String,
    pub name: String,
    pub features: Vec<StudentFeature>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    /// Where keys are kept: keychain, encrypted_file or memory.
    pub secrets: String,
    pub hosted: bool,
    pub providers: Vec<ProviderSummary>,
    pub features: Vec<FeatureRow>,
    pub plugins: Vec<PluginRow>,
    pub students: Vec<StudentRow>,
    pub private_terms: Vec<String>,
}

fn audience(s: &FeatureSpec) -> &'static str {
    match s.audience {
        Audience::Guardian => "guardian",
        Audience::Adult => "adult",
        Audience::Student => "student",
        Audience::Plugin => "plugin",
    }
}

fn available(lib: &PromptLibrary, key: &str) -> bool {
    lib.get(key).is_some()
}

type ModelRow = (String, String, String, Option<String>, String, Option<String>, Option<i64>, Option<i64>);

/// Everything Settings → AI shows.
pub async fn overview(
    pool: &Pool,
    actor: &Actor,
    secrets_kind: &str,
    hosted: bool,
    now: chrono::DateTime<chrono::Utc>,
) -> CoreResult<Overview> {
    actor.require_guardian()?;
    let h = &actor.household_id;
    let tz = household::get(pool, h).await?.tz();
    let (month_start, _) = ledger::month_start_utc(now, tz);
    let lib = PromptLibrary::builtin().unwrap_or_default();

    let models: Vec<ModelRow> = sqlx::query_as(
        "SELECT m.id, m.provider_id, m.name, m.tier, m.caps_json, m.probed_at, m.price_in_cents_per_mtok, m.price_out_cents_per_mtok
         FROM ai_model m JOIN ai_provider p ON p.id = m.provider_id WHERE p.household_id=? ORDER BY m.name, m.id",
    )
    .bind(h)
    .fetch_all(pool)
    .await?;
    let mut list = vec![];
    for v in providers::list(pool, actor).await? {
        let budget: Option<i64> = sqlx::query_scalar("SELECT monthly_budget_cents FROM ai_provider WHERE id=?")
            .bind(&v.id)
            .fetch_one(pool)
            .await?;
        let spent: i64 = sqlx::query_scalar(
            "SELECT COALESCE(SUM(cost_microcents), 0) FROM ai_call_log WHERE household_id=? AND provider_id=? AND at >= ?",
        )
        .bind(h)
        .bind(&v.id)
        .bind(&month_start)
        .fetch_one(pool)
        .await?;
        let mine = models
            .iter()
            .filter(|m| m.1 == v.id)
            .map(|m| ModelView {
                id: m.0.clone(),
                name: m.2.clone(),
                tier: m.3.as_ref().and_then(|t| serde_json::from_value(serde_json::Value::String(t.clone())).ok()),
                caps: m.5.as_ref().and_then(|_| serde_json::from_str(&m.4).ok()),
                probed_at: m.5.clone(),
                price_in_cents_per_mtok: m.6,
                price_out_cents_per_mtok: m.7,
            })
            .collect();
        list.push(ProviderSummary {
            provider: v,
            monthly_budget_cents: budget,
            spent_cents: (spent + 999_999) / 1_000_000,
            models: mine,
        });
    }

    let mut features = vec![];
    for s in FEATURES.iter().filter(|s| s.audience != Audience::Student) {
        features.push(FeatureRow {
            key: s.key.to_string(),
            label: gateway::label(&super::features::FeatureRef::Spec(s)),
            class: s.class,
            tier: s.tier,
            audience: audience(s),
            available: available(&lib, s.key),
            setting: policy::load_setting(pool, h, s.key).await?,
        });
    }

    // Installed plugins allowed to ask a model.
    let installed: Vec<(String, String, String)> =
        sqlx::query_as("SELECT plugin_id, name, granted_json FROM plugin_install WHERE household_id=? ORDER BY name")
            .bind(h)
            .fetch_all(pool)
            .await?;
    let mut plugins = vec![];
    for (id, name, granted) in installed {
        let g: Vec<String> = serde_json::from_str(&granted).unwrap_or_default();
        if g.iter().any(|c| c == "ai:complete") {
            let setting = policy::load_setting(pool, h, &format!("plugin:{id}")).await?;
            plugins.push(PluginRow { plugin_id: id, name, setting });
        }
    }

    let studs: Vec<(String, String)> =
        sqlx::query_as("SELECT id, display_name FROM student WHERE household_id=? AND archived=0 ORDER BY rowid")
            .bind(h)
            .fetch_all(pool)
            .await?;
    let mut students = vec![];
    for (id, name) in studs {
        let mut fs = vec![];
        for s in FEATURES.iter().filter(|s| s.audience == Audience::Student) {
            let row: Option<(bool, Option<i64>)> = sqlx::query_as(
                "SELECT enabled, daily_minutes FROM ai_student_setting WHERE student_id=? AND feature_key=?",
            )
            .bind(&id)
            .bind(s.key)
            .fetch_optional(pool)
            .await?;
            fs.push(StudentFeature {
                key: s.key.to_string(),
                label: gateway::label(&super::features::FeatureRef::Spec(s)),
                available: available(&lib, s.key),
                enabled: row.is_some_and(|r| r.0),
                daily_minutes: row.and_then(|r| r.1),
            });
        }
        students.push(StudentRow { id, name, features: fs });
    }

    let private_terms = settings::get::<Vec<String>>(pool, &pseudo::private_terms_key(h)).await?.unwrap_or_default();
    Ok(Overview {
        secrets: secrets_kind.to_string(),
        hosted,
        providers: list,
        features,
        plugins,
        students,
        private_terms,
    })
}

/// Turn a feature (or a plugin's AI) on or off, with its model, cloud allowance and budget. A
/// listed feature can be turned on only once Hearth ships it.
pub async fn set_feature(pool: &Pool, actor: &Actor, key: &str, s: &FeatureSetting) -> CoreResult<()> {
    if s.enabled && !key.starts_with("plugin:") && !available(&PromptLibrary::builtin().unwrap_or_default(), key) {
        return Err(CoreError::invalid("feature", "This AI feature isn't available yet"));
    }
    policy::save_setting(pool, actor, key, s).await
}

/// A provider's monthly budget (cloud only), in cents; `None` for none.
pub async fn set_provider_budget(pool: &Pool, actor: &Actor, id: &str, cents: Option<i64>) -> CoreResult<()> {
    actor.require_guardian()?;
    if cents.is_some_and(|c| c < 0) {
        return Err(CoreError::invalid("monthlyBudgetCents", "A budget cannot be negative"));
    }
    let p = providers::get(pool, &actor.household_id, id).await?;
    sqlx::query("UPDATE ai_provider SET monthly_budget_cents=? WHERE id=?")
        .bind(cents)
        .bind(&p.id)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "ai.provider.budget", &p.id, serde_json::json!({ "monthlyBudgetCents": cents }))
        .await
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelUpdate {
    pub tier: Option<Tier>,
    pub price_in_cents_per_mtok: Option<i64>,
    pub price_out_cents_per_mtok: Option<i64>,
}

/// A model's tier and the prices the guardian enters (cents per million tokens).
pub async fn update_model(pool: &Pool, actor: &Actor, id: &str, u: &ModelUpdate) -> CoreResult<()> {
    actor.require_guardian()?;
    if [u.price_in_cents_per_mtok, u.price_out_cents_per_mtok].iter().flatten().any(|p| *p < 0) {
        return Err(CoreError::invalid("price", "A price cannot be negative"));
    }
    let mine: Option<String> = sqlx::query_scalar(
        "SELECT m.id FROM ai_model m JOIN ai_provider p ON p.id = m.provider_id WHERE m.id=? AND p.household_id=?",
    )
    .bind(id)
    .bind(&actor.household_id)
    .fetch_optional(pool)
    .await?;
    let id = mine.ok_or_else(|| CoreError::not_found("AI model"))?;
    let tier = u.tier.and_then(|t| serde_json::to_value(t).ok()).and_then(|v| v.as_str().map(String::from));
    sqlx::query("UPDATE ai_model SET tier=?, price_in_cents_per_mtok=?, price_out_cents_per_mtok=? WHERE id=?")
        .bind(tier)
        .bind(u.price_in_cents_per_mtok)
        .bind(u.price_out_cents_per_mtok)
        .bind(&id)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "ai.model.update", &id, serde_json::json!({})).await
}

/// A student helper for one student (off by default), with a daily limit in minutes.
pub async fn set_student(
    pool: &Pool,
    actor: &Actor,
    student_id: &str,
    key: &str,
    enabled: bool,
    daily_minutes: Option<i64>,
) -> CoreResult<()> {
    actor.require_guardian()?;
    let spec = FEATURES
        .iter()
        .find(|s| s.key == key && s.audience == Audience::Student)
        .ok_or_else(|| CoreError::invalid("feature", "Not a student AI helper"))?;
    if enabled && !available(&PromptLibrary::builtin().unwrap_or_default(), spec.key) {
        return Err(CoreError::invalid("feature", "This AI helper isn't available yet"));
    }
    if daily_minutes.is_some_and(|m| !(1..=600).contains(&m)) {
        return Err(CoreError::invalid("dailyMinutes", "Choose 1 to 600 minutes a day"));
    }
    let mine: Option<String> = sqlx::query_scalar("SELECT id FROM student WHERE id=? AND household_id=?")
        .bind(student_id)
        .bind(&actor.household_id)
        .fetch_optional(pool)
        .await?;
    let sid = mine.ok_or_else(|| CoreError::not_found("student"))?;
    sqlx::query(
        "INSERT INTO ai_student_setting (student_id, feature_key, enabled, daily_minutes) VALUES (?,?,?,?)
         ON CONFLICT (student_id, feature_key) DO UPDATE SET enabled=excluded.enabled, daily_minutes=excluded.daily_minutes",
    )
    .bind(&sid)
    .bind(key)
    .bind(enabled)
    .bind(daily_minutes)
    .execute(pool)
    .await?;
    audit::record(pool, Some(actor), "ai.student.set", &sid, serde_json::json!({ "feature": key, "enabled": enabled }))
        .await
}

/// Words never to send to a model (an address, a town, a church), at most 100 of up to 100 characters.
pub async fn set_private_terms(pool: &Pool, actor: &Actor, terms: &[String]) -> CoreResult<Vec<String>> {
    actor.require_guardian()?;
    let mut clean: Vec<String> =
        terms.iter().map(|t| t.trim().to_string()).filter(|t| t.chars().count() >= 2).collect();
    clean.sort();
    clean.dedup();
    if clean.len() > 100 || clean.iter().any(|t| t.chars().count() > 100) {
        return Err(CoreError::invalid("terms", "Up to 100 words or phrases of up to 100 characters"));
    }
    settings::set(pool, &pseudo::private_terms_key(&actor.household_id), &clean).await?;
    audit::record(
        pool,
        Some(actor),
        "ai.privateTerms",
        &actor.household_id,
        serde_json::json!({ "count": clean.len() }),
    )
    .await?;
    Ok(clean)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::providers::{NewProvider, ProviderKind};
    use crate::ai::secrets::MemorySecrets;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    #[tokio::test]
    async fn overview_lists_everything_off_by_default() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let p = providers::add(
            &pool,
            &MemorySecrets::default(),
            &w.actor,
            NewProvider {
                kind: ProviderKind::Anthropic,
                label: "Anthropic API".into(),
                base_url: "https://api.anthropic.com".into(),
                api_key: None,
            },
            false,
        )
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO ai_model (id, provider_id, name, caps_json) VALUES ('m1', ?, 'claude-haiku-5-5', '{}')",
        )
        .bind(&p.id)
        .execute(&pool)
        .await
        .unwrap();
        set_provider_budget(&pool, &w.actor, &p.id, Some(500)).await.unwrap();
        update_model(
            &pool,
            &w.actor,
            "m1",
            &ModelUpdate {
                tier: Some(Tier::Small),
                price_in_cents_per_mtok: Some(10),
                price_out_cents_per_mtok: Some(50),
            },
        )
        .await
        .unwrap();
        sqlx::query("INSERT INTO ai_call_log (id, at, household_id, actor, data_class, provider_id, cost_microcents, outcome) VALUES ('c', ?, ?, 'user:x', 'D1', ?, 4200000, 'ok')")
            .bind(crate::time::now_iso())
            .bind(&w.actor.household_id)
            .bind(&p.id)
            .execute(&pool)
            .await
            .unwrap();
        let o = overview(&pool, &w.actor, "memory", false, chrono::Utc::now()).await.unwrap();
        assert_eq!(o.providers.len(), 1);
        let pr = &o.providers[0];
        assert_eq!((pr.monthly_budget_cents, pr.spent_cents), (Some(500), 5));
        assert_eq!(pr.models[0].tier, Some(Tier::Small));
        assert!(pr.models[0].caps.is_none(), "unprobed");
        assert!(o.features.iter().all(|f| !f.setting.enabled), "nothing is on by default");
        assert!(o.features.iter().any(|f| f.key == "weekly_digest" && f.available), "the digest ships (S317)");
        assert_eq!(o.students.len(), 2);
        assert!(o.students[0].features.iter().all(|f| !f.enabled));
        let co = Actor { role: crate::auth::Role::Coteacher, ..w.actor.clone() };
        assert!(matches!(
            overview(&pool, &co, "memory", false, chrono::Utc::now()).await,
            Err(CoreError::Forbidden(_))
        ));
    }

    #[tokio::test]
    async fn settings_are_checked() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        assert!(set_student(&pool, &w.actor, &w.eli, "hint_tutor", true, None).await.is_err(), "not available yet");
        set_student(&pool, &w.actor, &w.eli, "hint_tutor", false, Some(20)).await.unwrap();
        assert!(
            set_student(&pool, &w.actor, &w.eli, "weekly_digest", false, None).await.is_err(),
            "not a student helper"
        );
        assert!(set_student(&pool, &w.actor, "someone-else", "hint_tutor", false, None).await.is_err());
        assert!(set_student(&pool, &w.actor, &w.eli, "hint_tutor", false, Some(0)).await.is_err());
        let terms = set_private_terms(&pool, &w.actor, &["12 Oak Lane".into(), " 12 Oak Lane ".into(), "x".into()])
            .await
            .unwrap();
        assert_eq!(terms, ["12 Oak Lane"]);
        assert!(update_model(&pool, &w.actor, "nope", &ModelUpdate::default()).await.is_err());
        assert!(set_provider_budget(&pool, &w.actor, "nope", Some(1)).await.is_err());
    }
}
