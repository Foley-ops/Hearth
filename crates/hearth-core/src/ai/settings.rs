//! Settings → AI (AI_INTEGRATION §7): providers and their models, features, student helpers and the
//! words to keep private. Guardians only. AI is off until a guardian turns a feature on.
//!
//! A feature is *available* once Hearth ships its prompt (Phase 24 adds them; Phase 25 the student
//! helpers). Until then it is listed but cannot be turned on, so nothing claims to work that doesn't.

use serde::{Deserialize, Serialize};

use super::features::{Audience, FEATURES, FeatureSpec, STUDENT_HELPERS, YOUNG_HELPERS};
use super::gateway::{self, Gateway};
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
    /// What a model must be able to do (`images`: the feature sends photos as they are, S335).
    pub needs: Vec<super::Cap>,
    pub available: bool,
    /// A speech feature: `listen` (speech-to-text) or `speak` (text-to-speech), S347.
    pub speech: Option<&'static str>,
    /// Only a speech engine answers it (no chat model): no model or cloud choice, and nothing
    /// leaves the machine.
    pub engine_only: bool,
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
    /// The Students tab's name ([`student_label`]: "Read-aloud" for word help).
    pub label: String,
    pub available: bool,
    /// Something on this Hearth can serve it for this student now: a probed model the policy lets
    /// answer her (`tutor::limits::servable`), or, for dictation, speech-to-text. False shows "Not
    /// set up yet: student helpers use a model on this computer".
    pub ready: bool,
    pub enabled: bool,
    /// `None` means the default (20 minutes); only the minute-capped helpers have one.
    pub daily_minutes: Option<i64>,
    /// The hint tutor's hints per problem; `None` means the default (3).
    pub hints_per_problem: Option<i64>,
    /// The household switch (`ai_feature_setting.enabled`): a helper needs it and the student's.
    pub household_on: bool,
    /// Younger-student mode keeps this helper off (it isn't in `YOUNG_HELPERS`).
    pub young_blocked: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StudentRow {
    pub id: String,
    pub name: String,
    /// Younger-student mode: voice and read-aloud helpers only (`YOUNG_HELPERS`).
    pub younger: bool,
    /// Helper conversations the guardian can read, and how many of them had a blocked reply.
    pub conversations: i64,
    pub blocked: i64,
    pub features: Vec<StudentFeature>,
    /// What the student is into (S333), for interest-based word problems.
    pub interests: Vec<String>,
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
    super::features::shipped(lib, key)
}

/// A student helper's name in the Students tab: word help is the mockup's "Read-aloud" (its switch
/// also turns on the natural voice); every other key keeps the AI log's label.
pub fn student_label(key: &str) -> String {
    match key {
        "word_help" => "Read-aloud".to_string(),
        k => super::features::lookup(k)
            .map(|s| gateway::label(&super::features::FeatureRef::Spec(s)))
            .unwrap_or_else(|| k.to_string()),
    }
}

/// Whether something here could serve a helper for this student if it were on: speech-to-text for
/// dictation, else a probed model the policy lets answer her (no probe is started).
async fn helper_ready(
    pool: &Pool,
    gw: &Gateway,
    household_id: &str,
    spec: &FeatureSpec,
    student_id: &str,
) -> CoreResult<bool> {
    if spec.key == "dictation" {
        return Ok(gw.speech().stt_for(pool, household_id).await.is_some());
    }
    let student = Actor {
        user_id: String::new(),
        role: crate::auth::Role::Student,
        household_id: household_id.to_string(),
        student_id: Some(student_id.to_string()),
    };
    crate::tutor::limits::servable(pool, gw, &student, spec, student_id).await
}

/// `listen` for a speech-to-text feature, `speak` for a text-to-speech one.
fn speech_kind(key: &str) -> Option<&'static str> {
    if super::features::LISTENS.contains(&key) {
        Some("listen")
    } else if super::features::SPEAKS.contains(&key) {
        Some("speak")
    } else {
        None
    }
}

type ModelRow = (String, String, String, Option<String>, String, Option<String>, Option<i64>, Option<i64>);

/// Everything Settings → AI shows. The gateway answers whether each student helper could be served.
pub async fn overview(
    pool: &Pool,
    gw: &Gateway,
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
            needs: s.needs.to_vec(),
            available: available(&lib, s.key),
            speech: speech_kind(s.key),
            engine_only: super::features::ENGINE_ONLY.contains(&s.key),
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

    let studs: Vec<(String, String, bool)> = sqlx::query_as(
        "SELECT id, display_name, simplified_mode FROM student WHERE household_id=? AND archived=0 ORDER BY rowid",
    )
    .bind(h)
    .fetch_all(pool)
    .await?;
    let all_interests = interests_of(pool, h).await?;
    let mut household_on = std::collections::BTreeMap::new();
    let helpers: Vec<&FeatureSpec> =
        STUDENT_HELPERS.iter().filter_map(|k| FEATURES.iter().find(|s| s.key == *k)).collect();
    for s in &helpers {
        household_on.insert(s.key, policy::load_setting(pool, h, s.key).await?.enabled);
    }
    let mut students = vec![];
    for (id, name, younger) in studs {
        let mut fs = vec![];
        for s in helpers.iter().copied() {
            let row: Option<(bool, Option<i64>, Option<i64>)> = sqlx::query_as(
                "SELECT enabled, daily_minutes, hints_per_problem FROM ai_student_setting WHERE student_id=? AND feature_key=?",
            )
            .bind(&id)
            .bind(s.key)
            .fetch_optional(pool)
            .await?;
            let shipped = available(&lib, s.key);
            fs.push(StudentFeature {
                key: s.key.to_string(),
                label: student_label(s.key),
                available: shipped,
                ready: shipped && helper_ready(pool, gw, h, s, &id).await?,
                enabled: row.is_some_and(|r| r.0),
                daily_minutes: row.and_then(|r| r.1),
                hints_per_problem: row.and_then(|r| r.2),
                household_on: household_on.get(s.key).copied().unwrap_or(false),
                young_blocked: younger && !YOUNG_HELPERS.contains(&s.key),
            });
        }
        // Counted like the conversation list: sessions with at least one turn.
        let (conversations, blocked): (i64, i64) = sqlx::query_as(
            "SELECT COUNT(*), COALESCE(SUM(CASE WHEN blocked > 0 THEN 1 ELSE 0 END), 0) FROM tutor_session
             WHERE student_id=? AND transcript_json <> '[]'",
        )
        .bind(&id)
        .fetch_one(pool)
        .await?;
        let interests = all_interests.get(&id).cloned().unwrap_or_default();
        students.push(StudentRow { id, name, younger, conversations, blocked, features: fs, interests });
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
    // A feature only a speech engine answers never sends anything off the machine, so it keeps no
    // cloud allowance (the summary would otherwise count it as one that may).
    if super::features::ENGINE_ONLY.contains(&key) && s.allow_cloud.is_some() {
        let local = FeatureSetting { allow_cloud: None, ..s.clone() };
        return policy::save_setting(pool, actor, key, &local).await;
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

/// A student helper's switch and limits for one student (`ai.student.set`). Every control sends all
/// three, because the row is overwritten with the values given.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudentHelper {
    pub enabled: bool,
    /// Minutes a day (1–600); `None` means 20. Only the minute-capped helpers.
    pub daily_minutes: Option<i64>,
    /// The hint tutor's hints per problem (1–10); `None` means 3.
    pub hints_per_problem: Option<i64>,
}

/// Turn a student helper on or off for one student (off by default), with its limits (ADR-149).
pub async fn set_student(pool: &Pool, actor: &Actor, student_id: &str, key: &str, h: &StudentHelper) -> CoreResult<()> {
    set_student_with(pool, actor, student_id, key, h, &PromptLibrary::builtin().unwrap_or_default()).await
}

/// `set_student` with the prompt library that says which helpers ship (tests pass their own).
///
/// Checked in this order: guardian; a student helper; the household's student (else NotFound);
/// younger-student mode, before availability, so its words are what a guardian sees; shipped, to
/// turn one on; then the limits. The first switch-on creates the household switch, on and local
/// only; one that exists (even one the guardian turned off) is never changed.
pub(crate) async fn set_student_with(
    pool: &Pool,
    actor: &Actor,
    student_id: &str,
    key: &str,
    h: &StudentHelper,
    lib: &PromptLibrary,
) -> CoreResult<()> {
    actor.require_guardian()?;
    let spec = FEATURES
        .iter()
        .find(|s| s.key == key && s.audience == Audience::Student)
        .ok_or_else(|| CoreError::invalid("feature", "Not a student AI helper"))?;
    let mine: Option<(String, bool)> =
        sqlx::query_as("SELECT id, simplified_mode FROM student WHERE id=? AND household_id=?")
            .bind(student_id)
            .bind(&actor.household_id)
            .fetch_optional(pool)
            .await?;
    let (sid, younger) = mine.ok_or_else(|| CoreError::not_found("student"))?;
    if h.enabled && younger && !YOUNG_HELPERS.contains(&spec.key) {
        return Err(CoreError::invalid("feature", "Younger-student mode uses voice and read-aloud only"));
    }
    if h.enabled && !available(lib, spec.key) {
        return Err(CoreError::invalid("feature", "This AI helper isn't available yet"));
    }
    if let Some(m) = h.daily_minutes {
        if !crate::tutor::limits::MINUTE_HELPERS.contains(&spec.key) {
            return Err(CoreError::invalid("dailyMinutes", "This helper has no daily time limit"));
        }
        if !(1..=600).contains(&m) {
            return Err(CoreError::invalid("dailyMinutes", "Choose 1 to 600 minutes a day"));
        }
    }
    if let Some(n) = h.hints_per_problem {
        if spec.key != "hint_tutor" {
            return Err(CoreError::invalid("hintsPerProblem", "Only the hint tutor has a hint limit"));
        }
        if !(1..=crate::tutor::MAX_HINTS_PER_PROBLEM).contains(&n) {
            return Err(CoreError::invalid("hintsPerProblem", "Choose 1 to 10 hints per problem"));
        }
    }
    sqlx::query(
        "INSERT INTO ai_student_setting (student_id, feature_key, enabled, daily_minutes, hints_per_problem) VALUES (?,?,?,?,?)
         ON CONFLICT (student_id, feature_key) DO UPDATE SET enabled=excluded.enabled, daily_minutes=excluded.daily_minutes,
           hints_per_problem=excluded.hints_per_problem",
    )
    .bind(&sid)
    .bind(spec.key)
    .bind(h.enabled)
    .bind(h.daily_minutes)
    .bind(h.hints_per_problem)
    .execute(pool)
    .await?;
    audit::record(
        pool,
        Some(actor),
        "ai.student.set",
        &sid,
        serde_json::json!({
            "feature": spec.key,
            "enabled": h.enabled,
            "dailyMinutes": h.daily_minutes,
            "hintsPerProblem": h.hints_per_problem,
        }),
    )
    .await?;
    if h.enabled {
        // Student helpers are local only in Settings → AI (ADR-149): the household switch made
        // here allows no cloud model.
        let created = sqlx::query(
            "INSERT INTO ai_feature_setting (feature_key, household_id, enabled, allow_cloud_class) VALUES (?,?,1,NULL)
             ON CONFLICT (feature_key, household_id) DO NOTHING",
        )
        .bind(spec.key)
        .bind(&actor.household_id)
        .execute(pool)
        .await?
        .rows_affected();
        if created > 0 {
            audit::record(
                pool,
                Some(actor),
                "ai.feature.set",
                spec.key,
                serde_json::json!({ "enabled": true, "allowCloud": null, "via": "ai.student.set" }),
            )
            .await?;
        }
    }
    Ok(())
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

/// The most interests a student may have, and their length (S333).
pub const MAX_INTERESTS: usize = 10;
const INTEREST_CHARS: std::ops::RangeInclusive<usize> = 2..=40;

/// Where a household's student interests are kept: one setting per household, keyed by its id, so
/// the household's export and deletion pick it up (materials C3). Its value maps student id → list.
pub fn interests_key(household_id: &str) -> String {
    format!("ai:interests:{household_id}")
}

async fn interests_of(pool: &Pool, household_id: &str) -> CoreResult<std::collections::BTreeMap<String, Vec<String>>> {
    Ok(settings::get(pool, &interests_key(household_id)).await?.unwrap_or_default())
}

/// A student's interests (empty when none are set). Callers check the student is in the household.
pub async fn interests(pool: &Pool, household_id: &str, student_id: &str) -> CoreResult<Vec<String>> {
    Ok(interests_of(pool, household_id).await?.remove(student_id).unwrap_or_default())
}

/// Set what a student is into, for interest-based word problems (guardian only): trimmed, blanks
/// dropped, repeats (ignoring case) dropped, at most 10 of 2 to 40 characters. An empty list
/// clears them. Another household's student is NotFound.
pub async fn set_interests(pool: &Pool, actor: &Actor, student_id: &str, list: &[String]) -> CoreResult<Vec<String>> {
    actor.require_guardian()?;
    let student = crate::students::get_in(pool, actor, student_id).await?;
    let mut clean: Vec<String> = vec![];
    for i in list.iter().map(|i| i.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|i| !i.is_empty()) {
        if !clean.iter().any(|c| c.to_lowercase() == i.to_lowercase()) {
            clean.push(i);
        }
    }
    if clean.len() > MAX_INTERESTS || clean.iter().any(|i| !INTEREST_CHARS.contains(&i.chars().count())) {
        return Err(CoreError::invalid(
            "interests",
            format!("Up to {MAX_INTERESTS} interests of 2 to 40 characters each"),
        ));
    }
    let h = &actor.household_id;
    let mut all = interests_of(pool, h).await?;
    if clean.is_empty() {
        all.remove(&student.id);
    } else {
        all.insert(student.id.clone(), clean.clone());
    }
    settings::set(pool, &interests_key(h), &all).await?;
    audit::record(pool, Some(actor), "ai.student.interests", &student.id, serde_json::json!({ "count": clean.len() }))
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

    fn gw(pool: &Pool) -> Gateway {
        Gateway::new(pool.clone(), std::sync::Arc::new(MemorySecrets::default()), false)
    }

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
        let o = overview(&pool, &gw(&pool), &w.actor, "memory", false, chrono::Utc::now()).await.unwrap();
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
            overview(&pool, &gw(&pool), &co, "memory", false, chrono::Utc::now()).await,
            Err(CoreError::Forbidden(_))
        ));
    }

    #[tokio::test]
    async fn settings_are_checked() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let on = StudentHelper { enabled: true, ..Default::default() };
        let minutes = |m| StudentHelper { daily_minutes: Some(m), ..Default::default() };
        // A helper whose template doesn't ship can't be turned on (every helper ships from S352).
        let none = PromptLibrary::default();
        let e = set_student_with(&pool, &w.actor, &w.eli, "practice_quiz", &on, &none).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { message, .. } if message.contains("isn't available yet")), "{e:?}");
        set_student(&pool, &w.actor, &w.eli, "practice_quiz", &on).await.unwrap();
        set_student(&pool, &w.actor, &w.eli, "practice_quiz", &minutes(15)).await.unwrap();
        set_student(&pool, &w.actor, &w.eli, "hint_tutor", &on).await.unwrap();
        set_student(&pool, &w.actor, &w.eli, "hint_tutor", &minutes(20)).await.unwrap();
        let off = StudentHelper::default();
        assert!(set_student(&pool, &w.actor, &w.eli, "weekly_digest", &off).await.is_err(), "not a student helper");
        assert!(set_student(&pool, &w.actor, "someone-else", "hint_tutor", &off).await.is_err());
        assert!(set_student(&pool, &w.actor, &w.eli, "hint_tutor", &minutes(0)).await.is_err());
        let terms = set_private_terms(&pool, &w.actor, &["12 Oak Lane".into(), " 12 Oak Lane ".into(), "x".into()])
            .await
            .unwrap();
        assert_eq!(terms, ["12 Oak Lane"]);
        assert!(update_model(&pool, &w.actor, "nope", &ModelUpdate::default()).await.is_err());
        assert!(set_provider_budget(&pool, &w.actor, "nope", Some(1)).await.is_err());
    }

    /// S347: read-aloud is engine-only. It ships with no template, can be turned on, keeps no cloud
    /// allowance whatever the request says, and its Features row says it is spoken by an engine.
    #[tokio::test]
    async fn engine_only_features_never_allow_the_cloud() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let s = FeatureSetting { enabled: true, allow_cloud: Some(DataClass::D2), ..Default::default() };
        set_feature(&pool, &w.actor, "read_aloud", &s).await.unwrap();
        let stored = policy::load_setting(&pool, &w.actor.household_id, "read_aloud").await.unwrap();
        assert!(stored.enabled && stored.allow_cloud.is_none(), "{stored:?}");
        let o = overview(&pool, &gw(&pool), &w.actor, "memory", false, chrono::Utc::now()).await.unwrap();
        let row = o.features.iter().find(|f| f.key == "read_aloud").unwrap();
        assert_eq!(
            (row.available, row.engine_only, row.speech, row.class, row.audience),
            (true, true, Some("speak"), DataClass::D2, "adult")
        );
        let digest = o.features.iter().find(|f| f.key == "weekly_digest").unwrap();
        assert_eq!((digest.engine_only, digest.speech), (false, None));
        let narration = o.features.iter().find(|f| f.key == "narration_transcription").unwrap();
        assert_eq!(narration.speech, Some("listen"));
        assert!(o.students[0].features.iter().all(|f| f.key != "read_aloud"), "an adult feature");
    }

    /// S333: interests are guardian-only, trimmed and deduped (ignoring case), at most 10 of 2 to
    /// 40 characters; another household's student is NotFound; the overview shows them.
    #[tokio::test]
    async fn set_interests_rules() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let got = set_interests(&pool, &w.actor, &w.eli, &s(&["  horses ", "Horses", "", "baking  bread", "   "]))
            .await
            .unwrap();
        assert_eq!(got, ["horses", "baking bread"]);
        assert_eq!(interests(&pool, &w.actor.household_id, &w.eli).await.unwrap(), ["horses", "baking bread"]);
        assert!(interests(&pool, &w.actor.household_id, &w.june).await.unwrap().is_empty());

        let invalid =
            |r: CoreResult<Vec<String>>| matches!(r, Err(CoreError::Invalid { ref field, .. }) if field == "interests");
        let eleven: Vec<String> = (0..11).map(|i| format!("topic {i}")).collect();
        assert!(invalid(set_interests(&pool, &w.actor, &w.eli, &eleven).await));
        assert!(invalid(set_interests(&pool, &w.actor, &w.eli, &s(&["x"])).await));
        assert!(invalid(set_interests(&pool, &w.actor, &w.eli, &["y".repeat(41)]).await));
        let co = Actor { role: crate::auth::Role::Coteacher, ..w.actor.clone() };
        assert!(matches!(set_interests(&pool, &co, &w.eli, &s(&["chess"])).await, Err(CoreError::Forbidden(_))));
        let student = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        assert!(matches!(set_interests(&pool, &student, &w.eli, &s(&["chess"])).await, Err(CoreError::Forbidden(_))));
        assert_eq!(interests(&pool, &w.actor.household_id, &w.eli).await.unwrap().len(), 2, "unchanged");

        // A sibling household's guardian can't see or set them.
        let (_, other) = crate::testutil::guardian(&pool).await;
        assert!(matches!(set_interests(&pool, &other, &w.eli, &s(&["chess"])).await, Err(CoreError::NotFound(_))));
        assert!(interests(&pool, &other.household_id, &w.eli).await.unwrap().is_empty());

        let o = overview(&pool, &gw(&pool), &w.actor, "memory", false, chrono::Utc::now()).await.unwrap();
        let eli = o.students.iter().find(|r| r.id == w.eli).unwrap();
        assert_eq!(eli.interests, ["horses", "baking bread"]);
        assert!(o.students.iter().find(|r| r.id == w.june).unwrap().interests.is_empty());

        // An empty list clears them.
        assert!(set_interests(&pool, &w.actor, &w.eli, &[]).await.unwrap().is_empty());
        assert!(interests(&pool, &w.actor.household_id, &w.eli).await.unwrap().is_empty());
    }

    /// Materials C3: on a server with two households, the interests setting carries the
    /// household's id, so its export holds it (and the other's doesn't) and deleting the household
    /// removes it.
    #[tokio::test]
    async fn interests_follow_the_household_into_export_and_deletion() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let (_, b) = crate::testutil::guardian(&pool).await;
        let b_kid = crate::students::create(
            &pool,
            &b,
            crate::students::NewStudent {
                display_name: "Ana".into(),
                birthdate: "2016-01-01".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .id;
        set_interests(&pool, &w.actor, &w.eli, &["horses".into()]).await.unwrap();
        set_interests(&pool, &b, &b_kid, &["volcanoes".into()]).await.unwrap();

        let mine =
            serde_json::to_string(&crate::export::snapshot_household(&pool, &w.actor.household_id).await.unwrap())
                .unwrap();
        assert!(mine.contains(&interests_key(&w.actor.household_id)) && mine.contains("horses"), "exported");
        assert!(!mine.contains("volcanoes"), "never the other household's");

        let dir = std::env::temp_dir().join(format!("hearth-interests-{}", crate::ids::new_id()));
        let blobs = crate::blobs::BlobStore::new(&dir);
        let name = crate::household::get(&pool, &w.actor.household_id).await.unwrap().name;
        crate::privacy::delete_household(&pool, &blobs, &w.actor, &name, true).await.unwrap();
        assert!(settings::get_value(&pool, &interests_key(&w.actor.household_id)).await.unwrap().is_none());
        assert_eq!(interests(&pool, &b.household_id, &b_kid).await.unwrap(), ["volcanoes"], "B's stay");
        let _ = std::fs::remove_dir_all(dir);
    }
}
