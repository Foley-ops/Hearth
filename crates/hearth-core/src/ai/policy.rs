//! Who may send what to which model (AI_INTEGRATION §2). [`decide`] is a pure function, checked for
//! every candidate model before anything is sent:
//!
//! 1. **On.** The feature is off until a guardian turns it on (no setting row means off).
//! 2. **Audience.** Students reach only student features, only when turned on for them, and only
//!    about their own work. Guardian features need a guardian. Plugin calls come from adults.
//! 3. **D3 never goes to a cloud model**, whatever a setting says.
//! 4. **Cloud is chosen, never by accident.** D1 and D2 go to a cloud model only when the feature's
//!    `allow_cloud_class` covers the class. D0 also goes when the guardian picked that cloud model.
//! 5. **Hosted mode** sends no student work (D2) to a cloud model until a separate parental-consent
//!    flow exists (§6, COPPA).
//! 6. **Capabilities.** An unprobed model, or one lacking what the feature needs, is not used.

use serde::{Deserialize, Serialize};

use super::features::{Audience, FeatureSpec};
use super::types::Caps;
use super::{Cap, DataClass, Locality};
use crate::auth::Actor;
use crate::db::Pool;
use crate::{CoreError, CoreResult, audit};

/// A feature's household setting (`ai_feature_setting`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeatureSetting {
    pub enabled: bool,
    pub model_id: Option<String>,
    /// The highest class this feature may send to a cloud model; `None` means local only.
    pub allow_cloud: Option<DataClass>,
    pub monthly_budget_cents: Option<i64>,
}

/// enabled, model_id, allow_cloud_class, monthly_budget_cents
type SettingRow = (bool, Option<String>, Option<String>, Option<i64>);

/// The setting, or "off" when there is none.
pub async fn load_setting(pool: &Pool, household_id: &str, key: &str) -> CoreResult<FeatureSetting> {
    let row: Option<SettingRow> = sqlx::query_as(
        "SELECT enabled, model_id, allow_cloud_class, monthly_budget_cents FROM ai_feature_setting WHERE feature_key=? AND household_id=?",
    )
    .bind(key)
    .bind(household_id)
    .fetch_optional(pool)
    .await?;
    Ok(row
        .map(|(enabled, model_id, allow, budget)| FeatureSetting {
            enabled,
            model_id,
            allow_cloud: DataClass::parse_allowance(allow.as_deref()),
            monthly_budget_cents: budget,
        })
        .unwrap_or_default())
}

/// Save a feature's setting (guardians only). D3 can never be allowed to the cloud.
pub async fn save_setting(pool: &Pool, actor: &Actor, key: &str, s: &FeatureSetting) -> CoreResult<()> {
    actor.require_guardian()?;
    if s.allow_cloud == Some(DataClass::D3) {
        return Err(CoreError::invalid("allowCloud", "Sensitive notes (D3) never go to a cloud model"));
    }
    if s.monthly_budget_cents.is_some_and(|b| b < 0) {
        return Err(CoreError::invalid("monthlyBudgetCents", "A budget cannot be negative"));
    }
    // A feature from the list, or "plugin:<id>" for an installed plugin granted ai:complete.
    match key.strip_prefix("plugin:") {
        Some(id) => {
            let granted: Option<String> =
                sqlx::query_scalar("SELECT granted_json FROM plugin_install WHERE household_id=? AND plugin_id=?")
                    .bind(&actor.household_id)
                    .bind(id)
                    .fetch_optional(pool)
                    .await?;
            let ok = granted
                .and_then(|g| serde_json::from_str::<Vec<String>>(&g).ok())
                .is_some_and(|g| g.iter().any(|c| c == "ai:complete"));
            if id.is_empty() || !ok {
                return Err(CoreError::invalid("feature", "That plugin is not installed with permission to use AI"));
            }
        }
        None => {
            let listed = super::features::FEATURES.iter().any(|f| f.key == key);
            #[cfg(test)]
            let listed = listed || super::features::TEST_FEATURES.iter().any(|f| f.key == key);
            if !listed {
                return Err(CoreError::invalid("feature", "Unknown AI feature"));
            }
        }
    }
    // A chosen model must be one of this household's.
    if let Some(m) = &s.model_id {
        let mine: Option<String> = sqlx::query_scalar(
            "SELECT m.id FROM ai_model m JOIN ai_provider p ON p.id = m.provider_id WHERE m.id=? AND p.household_id=?",
        )
        .bind(m)
        .bind(&actor.household_id)
        .fetch_optional(pool)
        .await?;
        if mine.is_none() {
            return Err(CoreError::invalid("modelId", "Choose one of your own AI models"));
        }
    }
    sqlx::query(
        "INSERT INTO ai_feature_setting (feature_key, household_id, enabled, model_id, allow_cloud_class, monthly_budget_cents)
         VALUES (?,?,?,?,?,?)
         ON CONFLICT (feature_key, household_id) DO UPDATE SET enabled=excluded.enabled, model_id=excluded.model_id,
           allow_cloud_class=excluded.allow_cloud_class, monthly_budget_cents=excluded.monthly_budget_cents",
    )
    .bind(key)
    .bind(&actor.household_id)
    .bind(s.enabled)
    .bind(&s.model_id)
    .bind(s.allow_cloud.map(DataClass::as_str))
    .bind(s.monthly_budget_cents)
    .execute(pool)
    .await?;
    audit::record(
        pool,
        Some(actor),
        "ai.feature.set",
        key,
        serde_json::json!({ "enabled": s.enabled, "allowCloud": s.allow_cloud.map(DataClass::as_str) }),
    )
    .await
}

/// Whether a student feature is on for this student (off by default).
pub async fn student_enabled(pool: &Pool, student_id: &str, key: &str) -> CoreResult<bool> {
    let on: Option<bool> =
        sqlx::query_scalar("SELECT enabled FROM ai_student_setting WHERE student_id=? AND feature_key=?")
            .bind(student_id)
            .bind(key)
            .fetch_optional(pool)
            .await?;
    Ok(on.unwrap_or(false))
}

/// Who is asking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Requester {
    User(Actor),
    Plugin { actor: Actor, plugin_id: String },
}

impl Requester {
    pub fn actor(&self) -> &Actor {
        match self {
            Requester::User(a) | Requester::Plugin { actor: a, .. } => a,
        }
    }

    /// `ai_call_log.actor`.
    pub fn log_actor(&self) -> String {
        match self {
            Requester::User(a) => format!("user:{}", a.user_id),
            Requester::Plugin { plugin_id, .. } => format!("plugin:{plugin_id}"),
        }
    }
}

/// A model the router might use.
#[derive(Debug, Clone, Copy)]
pub struct Candidate<'a> {
    pub model_id: &'a str,
    pub locality: Locality,
    /// `None` until probed.
    pub caps: Option<&'a Caps>,
    /// The model the guardian picked for this feature.
    pub chosen: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct PolicyInput<'a> {
    pub spec: &'a FeatureSpec,
    /// The class of this call's data (raised to the feature's class).
    pub class: DataClass,
    pub setting: &'a FeatureSetting,
    pub requester: &'a Requester,
    pub student_enabled: bool,
    /// The students whose data is in the request.
    pub subjects: &'a [String],
    pub hosted: bool,
    /// For a plugin's call, the plugin whose switch this is.
    pub feature_plugin: Option<&'a str>,
    pub candidate: Candidate<'a>,
}

/// Why a model may not be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Denial {
    FeatureOff,
    WrongAudience,
    StudentOff,
    NotOwnWork,
    D3NeverCloud,
    CloudNotAllowed { class: DataClass },
    HostedConsentRequired,
    MissingCaps(Vec<Cap>),
    Unprobed,
}

impl Denial {
    /// `ai_call_log.outcome`.
    pub fn outcome(&self) -> &'static str {
        match self {
            Denial::FeatureOff => "denied_feature_off",
            Denial::WrongAudience => "denied_wrong_audience",
            Denial::StudentOff => "denied_student_off",
            Denial::NotOwnWork => "denied_not_own_work",
            Denial::D3NeverCloud => "denied_d3_never_cloud",
            Denial::CloudNotAllowed { .. } => "denied_cloud_not_allowed",
            Denial::HostedConsentRequired => "denied_hosted_consent",
            Denial::MissingCaps(_) => "denied_missing_caps",
            Denial::Unprobed => "denied_unprobed",
        }
    }

    /// In plain words, for the person who asked. `label` names the feature.
    pub fn message(&self, label: &str) -> String {
        match self {
            Denial::FeatureOff => format!("{label} is turned off. A guardian can turn it on in Settings → AI."),
            Denial::WrongAudience => format!("{label} isn't available to you."),
            Denial::StudentOff => format!("{label} isn't turned on for you."),
            Denial::NotOwnWork => "You can only use this with your own work.".into(),
            Denial::D3NeverCloud => "Sensitive notes never go to a cloud model. Set up a local model to use this.".into(),
            Denial::CloudNotAllowed { class } => format!(
                "{label} would send {} to a cloud model, which isn't allowed. Use a local model, or allow it in Settings → AI.",
                match class {
                    DataClass::D0 => "a request",
                    DataClass::D1 => "household planning data",
                    _ => "student work",
                }
            ),
            Denial::HostedConsentRequired => {
                "On a hosted Hearth, student work can't go to a cloud model yet; that needs a separate parental consent.".into()
            }
            Denial::MissingCaps(c) => format!("No configured model can do what {label} needs ({c:?})."),
            Denial::Unprobed => "The model hasn't been checked yet. Check it in Settings → AI.".into(),
        }
    }

    /// As a `CoreError`: forbidden for who-may-ask denials, unavailable for the rest.
    pub fn into_core(self, label: &str) -> CoreError {
        let m = self.message(label);
        match self {
            Denial::WrongAudience | Denial::StudentOff | Denial::NotOwnWork => CoreError::Forbidden(m),
            _ => CoreError::Unavailable(m),
        }
    }
}

/// Whether this candidate model may be used for this call.
pub fn decide(i: &PolicyInput) -> Result<(), Denial> {
    // Who may ask comes first, so nobody learns whether a feature they cannot use is on.
    let actor = i.requester.actor();
    match (i.spec.audience, i.requester) {
        // A plugin runs only on its own switch.
        (Audience::Plugin, Requester::Plugin { actor, plugin_id })
            if !actor.is_student() && i.feature_plugin == Some(plugin_id.as_str()) => {}
        (Audience::Plugin, _) | (_, Requester::Plugin { .. }) => return Err(Denial::WrongAudience),
        (Audience::Student, Requester::User(a)) if a.is_student() => {
            if !i.student_enabled {
                return Err(Denial::StudentOff);
            }
            // A student feature names whose work it carries, and it must be the student's own.
            let Some(own) = a.student_id.as_deref() else { return Err(Denial::NotOwnWork) };
            if i.subjects.is_empty() || i.subjects.iter().any(|s| s != own) {
                return Err(Denial::NotOwnWork);
            }
        }
        (Audience::Student, _) => return Err(Denial::WrongAudience),
        (_, Requester::User(a)) if a.is_student() => return Err(Denial::WrongAudience),
        (Audience::Guardian, _) if !actor.is_guardian() => return Err(Denial::WrongAudience),
        _ => {}
    }
    // On.
    if !i.setting.enabled {
        return Err(Denial::FeatureOff);
    }
    // 3–5. Where the data may go.
    let class = i.class.max(i.spec.class);
    if i.candidate.locality == Locality::Cloud {
        if class == DataClass::D3 {
            return Err(Denial::D3NeverCloud);
        }
        let allowed =
            i.setting.allow_cloud.is_some_and(|a| a >= class) || (class == DataClass::D0 && i.candidate.chosen);
        if !allowed {
            return Err(Denial::CloudNotAllowed { class });
        }
        if i.hosted && class >= DataClass::D2 {
            return Err(Denial::HostedConsentRequired);
        }
    }
    // 6. Capabilities.
    let Some(caps) = i.candidate.caps else { return Err(Denial::Unprobed) };
    let missing = caps.missing(i.spec.needs);
    if !missing.is_empty() {
        return Err(Denial::MissingCaps(missing));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::features::lookup;
    use crate::auth::Role;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    fn actor(role: Role, student: Option<&str>) -> Actor {
        Actor { user_id: "u1".into(), role, household_id: "h1".into(), student_id: student.map(String::from) }
    }

    fn guardian() -> Requester {
        Requester::User(actor(Role::Guardian, None))
    }

    fn on(allow: Option<DataClass>) -> FeatureSetting {
        FeatureSetting { enabled: true, allow_cloud: allow, ..Default::default() }
    }

    struct Row {
        feature: &'static str,
        class: DataClass,
        requester: Requester,
        setting: FeatureSetting,
        student_on: bool,
        subjects: Vec<String>,
        hosted: bool,
        locality: Locality,
        caps: Option<Caps>,
        chosen: bool,
        plugin_switch: &'static str,
        want: Result<(), Denial>,
    }

    fn row(feature: &'static str, setting: FeatureSetting, locality: Locality, want: Result<(), Denial>) -> Row {
        Row {
            feature,
            class: DataClass::D0,
            requester: guardian(),
            setting,
            student_on: false,
            subjects: vec![],
            hosted: false,
            locality,
            caps: Some(Caps { tools: true, json_schema: true, images: true, ..Default::default() }),
            chosen: false,
            plugin_switch: "p",
            want,
        }
    }

    /// S293 check: the allow/deny table.
    #[test]
    fn decision_table() {
        use DataClass::*;
        use Locality::{Cloud, Local};
        let eli = || vec!["eli".to_string()];
        let student = |id: &str| Requester::User(actor(Role::Student, Some(id)));
        let co = Requester::User(actor(Role::Coteacher, None));
        let plugin = |role| Requester::Plugin { actor: actor(role, None), plugin_id: "p".into() };
        let rows = vec![
            // On / off
            Row { setting: FeatureSetting::default(), ..row("test_echo", on(None), Local, Err(Denial::FeatureOff)) },
            row("test_echo", on(None), Local, Ok(())),
            // D3
            row("test_d3", on(Some(D2)), Cloud, Err(Denial::D3NeverCloud)),
            row("test_d3", on(None), Local, Ok(())),
            Row { class: D3, ..row("test_echo", on(Some(D2)), Cloud, Err(Denial::D3NeverCloud)) },
            // A stored "D3" allowance reads as no cloud.
            row(
                "test_echo",
                on(DataClass::parse_allowance(Some("D3"))),
                Cloud,
                Err(Denial::CloudNotAllowed { class: D1 }),
            ),
            // Cloud allowances
            row("test_guardian", on(None), Cloud, Err(Denial::CloudNotAllowed { class: D2 })),
            row("test_guardian", on(Some(D2)), Cloud, Ok(())),
            row("test_guardian", on(Some(D1)), Cloud, Err(Denial::CloudNotAllowed { class: D2 })),
            row("test_echo", on(Some(D1)), Cloud, Ok(())),
            row("test_echo", on(Some(D0)), Cloud, Err(Denial::CloudNotAllowed { class: D1 })),
            // D0 to a cloud model the guardian picked needs no allowance; one not picked does.
            Row { chosen: true, ..row("test_d0", on(None), Cloud, Ok(())) },
            row("test_d0", on(None), Cloud, Err(Denial::CloudNotAllowed { class: D0 })),
            // Picking a cloud model does not unlock D1.
            Row { chosen: true, ..row("test_echo", on(None), Cloud, Err(Denial::CloudNotAllowed { class: D1 })) },
            // The call's class raises the feature's.
            Row { class: D2, ..row("test_echo", on(Some(D1)), Cloud, Err(Denial::CloudNotAllowed { class: D2 })) },
            Row { class: D2, ..row("test_echo", on(Some(D2)), Cloud, Ok(())) },
            // Students
            Row { requester: student("eli"), ..row("test_echo", on(None), Local, Err(Denial::WrongAudience)) },
            Row {
                requester: student("eli"),
                subjects: eli(),
                ..row("test_student", on(None), Local, Err(Denial::StudentOff))
            },
            Row {
                requester: student("eli"),
                student_on: true,
                subjects: vec!["june".into()],
                ..row("test_student", on(None), Local, Err(Denial::NotOwnWork))
            },
            Row {
                requester: student("eli"),
                student_on: true,
                subjects: eli(),
                ..row("test_student", on(None), Local, Ok(()))
            },
            Row { requester: guardian(), ..row("test_student", on(None), Local, Err(Denial::WrongAudience)) },
            // Adults
            Row { requester: co.clone(), ..row("test_guardian", on(None), Local, Err(Denial::WrongAudience)) },
            Row { requester: co, ..row("test_echo", on(None), Local, Ok(())) },
            // Plugins
            Row { requester: plugin(Role::Student), ..row("plugin", on(None), Local, Err(Denial::WrongAudience)) },
            Row { requester: plugin(Role::Coteacher), ..row("plugin", on(None), Local, Ok(())) },
            Row { requester: plugin(Role::Guardian), ..row("test_echo", on(None), Local, Err(Denial::WrongAudience)) },
            Row { requester: guardian(), ..row("plugin", on(None), Local, Err(Denial::WrongAudience)) },
            // Capabilities
            Row { caps: None, ..row("test_echo", on(None), Local, Err(Denial::Unprobed)) },
            Row {
                caps: Some(Caps::default()),
                ..row("test_json", on(None), Local, Err(Denial::MissingCaps(vec![Cap::JsonSchema])))
            },
            // A student feature must name whose work it carries.
            Row {
                requester: student("eli"),
                student_on: true,
                ..row("test_student", on(None), Local, Err(Denial::NotOwnWork))
            },
            Row {
                requester: Requester::User(actor(Role::Student, None)),
                student_on: true,
                subjects: eli(),
                ..row("test_student", on(None), Local, Err(Denial::NotOwnWork))
            },
            // A plugin runs only on its own switch.
            Row {
                requester: plugin(Role::Guardian),
                plugin_switch: "another",
                ..row("plugin", on(Some(D2)), Cloud, Err(Denial::WrongAudience))
            },
            // Who may ask is checked before whether the feature is on.
            Row {
                requester: student("eli"),
                setting: FeatureSetting::default(),
                ..row("test_guardian", on(None), Local, Err(Denial::WrongAudience))
            },
            // Hosted
            Row { hosted: true, ..row("test_guardian", on(Some(D2)), Cloud, Err(Denial::HostedConsentRequired)) },
            Row { hosted: true, ..row("test_echo", on(Some(D1)), Cloud, Ok(())) },
        ];
        assert!(rows.len() >= 28);
        for (n, r) in rows.iter().enumerate() {
            let spec = lookup(r.feature).unwrap();
            let got = decide(&PolicyInput {
                spec,
                class: r.class,
                setting: &r.setting,
                requester: &r.requester,
                student_enabled: r.student_on,
                subjects: &r.subjects,
                hosted: r.hosted,
                feature_plugin: (r.feature == "plugin").then_some(r.plugin_switch),
                candidate: Candidate { model_id: "m", locality: r.locality, caps: r.caps.as_ref(), chosen: r.chosen },
            });
            assert_eq!(got, r.want, "row {n}: {} {:?} {:?}", r.feature, r.locality, r.setting);
        }
    }

    #[test]
    fn denials_in_plain_words() {
        assert!(matches!(Denial::NotOwnWork.into_core("Hint tutor"), CoreError::Forbidden(_)));
        let CoreError::Unavailable(m) = Denial::FeatureOff.into_core("Weekly digest") else { panic!() };
        assert_eq!(m, "Weekly digest is turned off. A guardian can turn it on in Settings → AI.");
        assert_eq!(Denial::D3NeverCloud.outcome(), "denied_d3_never_cloud");
    }

    #[tokio::test]
    async fn save_setting_refuses_d3_and_non_guardian() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let h = w.actor.household_id.clone();
        assert_eq!(load_setting(&pool, &h, "rubric").await.unwrap(), FeatureSetting::default(), "off by default");
        let d3 = FeatureSetting { enabled: true, allow_cloud: Some(DataClass::D3), ..Default::default() };
        assert!(save_setting(&pool, &w.actor, "rubric", &d3).await.is_err());
        let co = Actor { role: Role::Coteacher, ..w.actor.clone() };
        let ok = FeatureSetting { enabled: true, allow_cloud: Some(DataClass::D1), ..Default::default() };
        assert!(matches!(save_setting(&pool, &co, "rubric", &ok).await, Err(CoreError::Forbidden(_))));
        for bad in ["no_such_feature", "plugin", "probe", "plugin:", "plugin:not.installed"] {
            assert!(save_setting(&pool, &w.actor, bad, &ok).await.is_err(), "{bad}");
        }
        let elsewhere = FeatureSetting { model_id: Some("someone-elses-model".into()), ..ok.clone() };
        assert!(save_setting(&pool, &w.actor, "rubric", &elsewhere).await.is_err());
        save_setting(&pool, &w.actor, "rubric", &ok).await.unwrap();
        // An installed plugin with ai:complete can be switched on.
        sqlx::query(
            "INSERT INTO plugin_install (household_id, plugin_id, api, kind, version, name, manifest_json, package_blob, granted_json, installed_at, updated_at)
             VALUES (?, 'org.example.x', '1', 'code', '1.0.0', 'X', '{}', 'blob', '[\"ai:complete\"]', 'now', 'now')",
        )
        .bind(&h)
        .execute(&pool)
        .await
        .unwrap();
        save_setting(&pool, &w.actor, "plugin:org.example.x", &ok).await.unwrap();
        assert_eq!(load_setting(&pool, &h, "rubric").await.unwrap(), ok);
        // A "D3" stored by hand still reads as local only.
        sqlx::query("UPDATE ai_feature_setting SET allow_cloud_class='D3' WHERE feature_key='rubric'")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(load_setting(&pool, &h, "rubric").await.unwrap().allow_cloud, None);
        assert!(!student_enabled(&pool, &w.eli, "hint_tutor").await.unwrap(), "student features are off by default");
    }
}
