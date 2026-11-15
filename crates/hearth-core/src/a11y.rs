//! Accessibility preferences (AI_INTEGRATION §5.8, ADR-155): how Hearth shows itself to one person.
//!
//! - **Display**: standard, or easier to read (bigger letters, more space, a soft background; CSS
//!   only, with the bundled Atkinson Hyperlegible font, ADR-169).
//! - **Read aloud**: show a "Read aloud" / "Hear it" button. Reading uses Kokoro on this Hearth or
//!   the device's own voice; it is not an AI feature and works with AI off.
//! - **Voice typing** (adults): a microphone on text boxes, once the guardian turned the
//!   `voice_typing` feature on. Speech-to-text runs on this machine.
//! - **Translate to** (adults): the language guardian pages are translated into by the `translate`
//!   feature. Students have no translation (only guardian pages are translated).
//!
//! Stored in `setting` under keys that hold the household id (`a11y:<household>:user:<id>`,
//! `a11y:<household>:student:<id>`), so export and household delete find them (`export/scope.rs`).
//! A student's preferences are hers (she may change the display and the button) and her
//! guardian's; another student never reads them.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::json;

use crate::auth::Actor;
use crate::db::Pool;
use crate::{CoreError, CoreResult, audit, settings, students};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Display {
    #[default]
    Standard,
    Easier,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Prefs {
    pub display: Display,
    /// Show a Read aloud (guardian sidebar) or Hear it (student portal) button.
    pub show_read_aloud: bool,
    /// Adults: a microphone on text boxes (needs the `voice_typing` feature on).
    pub voice_typing: bool,
    /// Adults: a code from [`LANGUAGES`], or none.
    pub translate_to: Option<String>,
}

/// A field that may be left out (`None`), set to null (`Some(None)`) or set (`Some(Some(v))`).
fn present<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}

/// What a change sets; a field left out is unchanged.
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PrefsPatch {
    #[serde(default)]
    pub display: Option<Display>,
    #[serde(default)]
    pub show_read_aloud: Option<bool>,
    #[serde(default)]
    pub voice_typing: Option<bool>,
    /// A code from [`LANGUAGES`], or null for "Don't translate".
    #[serde(default, deserialize_with = "present")]
    pub translate_to: Option<Option<String>>,
}

/// A language guardian pages can be translated into: its code, its English name (what the prompt
/// says), its own name (what the page shows) and whether it is written right to left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Language {
    pub code: &'static str,
    pub english: &'static str,
    pub endonym: &'static str,
    pub rtl: bool,
}

const fn lang(code: &'static str, english: &'static str, endonym: &'static str, rtl: bool) -> Language {
    Language { code, english, endonym, rtl }
}

/// The languages offered, most spoken in US homes after English first.
pub const LANGUAGES: &[Language] = &[
    lang("es", "Spanish", "Español", false),
    lang("vi", "Vietnamese", "Tiếng Việt", false),
    lang("zh-Hans", "Simplified Chinese", "中文（简体）", false),
    lang("ar", "Arabic", "العربية", true),
    lang("tl", "Tagalog", "Tagalog", false),
    lang("ko", "Korean", "한국어", false),
    lang("fr", "French", "Français", false),
    lang("pt", "Portuguese", "Português", false),
    lang("hi", "Hindi", "हिन्दी", false),
    lang("ur", "Urdu", "اردو", true),
    lang("ru", "Russian", "Русский", false),
    lang("de", "German", "Deutsch", false),
];

pub fn language(code: &str) -> Option<&'static Language> {
    LANGUAGES.iter().find(|l| l.code == code)
}

/// The setting key of an adult's preferences.
pub fn user_key(household_id: &str, user_id: &str) -> String {
    format!("a11y:{household_id}:user:{user_id}")
}

/// The setting key of a student's preferences.
pub fn student_key(household_id: &str, student_id: &str) -> String {
    format!("a11y:{household_id}:student:{student_id}")
}

/// A student's preferences before anyone set them: the Hear it button is on in younger-student
/// mode (the young layout always has it) and off otherwise.
fn student_default(simplified: bool) -> Prefs {
    Prefs { show_read_aloud: simplified, ..Prefs::default() }
}

async fn load_student(pool: &Pool, household_id: &str, student: &students::Student) -> CoreResult<Prefs> {
    Ok(settings::get::<Prefs>(pool, &student_key(household_id, &student.id))
        .await?
        .unwrap_or_else(|| student_default(student.simplified_mode)))
}

/// This person's own preferences (a student's are hers; an adult's are theirs).
pub async fn get(pool: &Pool, actor: &Actor) -> CoreResult<Prefs> {
    match (actor.is_student(), actor.student_id.as_deref()) {
        (true, Some(id)) => {
            let s = students::get_in(pool, actor, id).await?;
            load_student(pool, &actor.household_id, &s).await
        }
        (true, None) => Err(CoreError::forbidden("not a student")),
        (false, _) => {
            Ok(settings::get::<Prefs>(pool, &user_key(&actor.household_id, &actor.user_id)).await?.unwrap_or_default())
        }
    }
}

/// A student's preferences, for her guardian (another household's student is NotFound).
pub async fn get_student(pool: &Pool, actor: &Actor, student_id: &str) -> CoreResult<Prefs> {
    actor.require_guardian()?;
    let s = students::get_in(pool, actor, student_id).await?;
    load_student(pool, &actor.household_id, &s).await
}

fn apply(mut p: Prefs, patch: &PrefsPatch, student: bool) -> CoreResult<Prefs> {
    if student && patch.voice_typing.is_some() {
        return Err(CoreError::invalid("voiceTyping", "Voice typing is for adults"));
    }
    if student && patch.translate_to.is_some() {
        return Err(CoreError::invalid("translateTo", "Pages aren't translated in the student portal"));
    }
    if let Some(d) = patch.display {
        p.display = d;
    }
    if let Some(r) = patch.show_read_aloud {
        p.show_read_aloud = r;
    }
    if let Some(v) = patch.voice_typing {
        p.voice_typing = v;
    }
    if let Some(t) = &patch.translate_to {
        if let Some(code) = t
            && language(code).is_none()
        {
            return Err(CoreError::invalid("translateTo", "Choose one of the listed languages"));
        }
        p.translate_to = t.clone();
    }
    Ok(p)
}

/// Change this person's own preferences. A student may change only the display and the button.
/// Audited (`a11y.set`).
pub async fn set_own(pool: &Pool, actor: &Actor, patch: &PrefsPatch) -> CoreResult<Prefs> {
    let current = get(pool, actor).await?;
    let next = apply(current, patch, actor.is_student())?;
    let key = match (actor.is_student(), actor.student_id.as_deref()) {
        (true, Some(id)) => student_key(&actor.household_id, id),
        _ => user_key(&actor.household_id, &actor.user_id),
    };
    settings::set(pool, &key, &next).await?;
    audit::record(pool, Some(actor), "a11y.set", &key, json!(next)).await?;
    Ok(next)
}

/// A guardian changes a student's display or Hear it button (never voice typing or translation).
/// Audited (`a11y.setStudent`).
pub async fn set_student(pool: &Pool, actor: &Actor, student_id: &str, patch: &PrefsPatch) -> CoreResult<Prefs> {
    actor.require_guardian()?;
    let s = students::get_in(pool, actor, student_id).await?;
    let current = load_student(pool, &actor.household_id, &s).await?;
    let next = apply(current, patch, true)?;
    let key = student_key(&actor.household_id, &s.id);
    settings::set(pool, &key, &next).await?;
    audit::record(pool, Some(actor), "a11y.setStudent", &s.id, json!(next)).await?;
    Ok(next)
}

/// Forget a student's preferences (when the student is removed).
pub async fn delete_student(pool: &Pool, household_id: &str, student_id: &str) -> CoreResult<()> {
    sqlx::query("DELETE FROM setting WHERE key=?").bind(student_key(household_id, student_id)).execute(pool).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Role;
    use crate::db::open_in_memory;
    use crate::students::NewStudent;
    use crate::testutil;

    async fn student(pool: &Pool, g: &Actor, name: &str, simplified: bool) -> Actor {
        let s = students::create(
            pool,
            g,
            NewStudent {
                display_name: name.into(),
                birthdate: "2015-09-01".into(),
                grade_label: None,
                color: None,
                simplified_mode: simplified,
                can_see_grades: None,
                can_self_mark: None,
                previously_enrolled: false,
                homeschool_start: None,
            },
        )
        .await
        .unwrap();
        Actor {
            user_id: format!("u-{name}"),
            role: Role::Student,
            household_id: g.household_id.clone(),
            student_id: Some(s.id),
        }
    }

    fn patch(v: serde_json::Value) -> PrefsPatch {
        serde_json::from_value(v).unwrap()
    }

    #[tokio::test]
    async fn defaults_per_role_and_younger_mode() {
        let pool = open_in_memory().await.unwrap();
        let (_, g) = testutil::guardian(&pool).await;
        let eli = student(&pool, &g, "Eli", false).await;
        let june = student(&pool, &g, "June", true).await;
        assert_eq!(get(&pool, &g).await.unwrap(), Prefs::default());
        assert!(!get(&pool, &eli).await.unwrap().show_read_aloud);
        let j = get(&pool, &june).await.unwrap();
        assert!(j.show_read_aloud, "younger-student mode always reads aloud");
        assert_eq!(j.display, Display::Standard);
        // The guardian sees the same.
        assert_eq!(get_student(&pool, &g, june.student_id.as_deref().unwrap()).await.unwrap(), j);
    }

    #[tokio::test]
    async fn students_change_only_display_and_the_button() {
        let pool = open_in_memory().await.unwrap();
        let (_, g) = testutil::guardian(&pool).await;
        let eli = student(&pool, &g, "Eli", false).await;
        let p = set_own(&pool, &eli, &patch(json!({ "display": "easier", "showReadAloud": true }))).await.unwrap();
        assert_eq!((p.display, p.show_read_aloud), (Display::Easier, true));
        for bad in [json!({ "translateTo": "es" }), json!({ "voiceTyping": true }), json!({ "translateTo": null })] {
            let e = set_own(&pool, &eli, &patch(bad.clone())).await.unwrap_err();
            assert!(matches!(e, CoreError::Invalid { .. }), "{bad}: {e:?}");
        }
        // Adults may set everything; a language must be one of the list.
        let p = set_own(&pool, &g, &patch(json!({ "translateTo": "ar", "voiceTyping": true }))).await.unwrap();
        assert_eq!((p.translate_to.as_deref(), p.voice_typing), (Some("ar"), true));
        let e = set_own(&pool, &g, &patch(json!({ "translateTo": "xx" }))).await.unwrap_err();
        assert!(matches!(e, CoreError::Invalid { ref field, .. } if field == "translateTo"), "{e:?}");
        let p = set_own(&pool, &g, &patch(json!({ "translateTo": null }))).await.unwrap();
        assert_eq!(p.translate_to, None);
        assert!(p.voice_typing, "a field left out is unchanged");
        assert!(serde_json::from_value::<PrefsPatch>(json!({ "font": "x" })).is_err());
    }

    #[tokio::test]
    async fn guardian_sets_a_students_display_in_her_own_household_only() {
        let pool = open_in_memory().await.unwrap();
        let (_, g) = testutil::guardian(&pool).await;
        let eli = student(&pool, &g, "Eli", false).await;
        let id = eli.student_id.clone().unwrap();
        let p = set_student(&pool, &g, &id, &patch(json!({ "display": "easier" }))).await.unwrap();
        assert_eq!(p.display, Display::Easier);
        assert_eq!(get(&pool, &eli).await.unwrap().display, Display::Easier, "Eli sees what his guardian set");
        assert!(matches!(
            set_student(&pool, &g, &id, &patch(json!({ "translateTo": "es" }))).await,
            Err(CoreError::Invalid { .. })
        ));
        // A student can't set another's, and another household's student is not found.
        assert!(matches!(set_student(&pool, &eli, &id, &PrefsPatch::default()).await, Err(CoreError::Forbidden(_))));
        let h2 = crate::household::create(&pool, "Other", "US-TX", "America/Chicago").await.unwrap();
        let other = Actor { user_id: "g2".into(), role: Role::Guardian, household_id: h2.id.clone(), student_id: None };
        assert!(matches!(set_student(&pool, &other, &id, &PrefsPatch::default()).await, Err(CoreError::NotFound(_))));
        assert!(matches!(get_student(&pool, &other, &id).await, Err(CoreError::NotFound(_))));
        let audits: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM audit_log WHERE action='a11y.setStudent'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(audits, 1);
        delete_student(&pool, &g.household_id, &id).await.unwrap();
        assert_eq!(get(&pool, &eli).await.unwrap(), Prefs::default());
    }

    /// The keys hold the household id, so export and household delete pick them up
    /// (`export/scope.rs`: `instr(key, household) > 0`).
    #[tokio::test]
    async fn keys_hold_the_household_id() {
        let pool = open_in_memory().await.unwrap();
        let (h, g) = testutil::guardian(&pool).await;
        let eli = student(&pool, &g, "Eli", false).await;
        set_own(&pool, &g, &patch(json!({ "display": "easier" }))).await.unwrap();
        set_own(&pool, &eli, &patch(json!({ "display": "easier" }))).await.unwrap();
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM setting WHERE key LIKE 'a11y:%' AND instr(key, ?) > 0")
            .bind(&h.id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(n, 2);
        assert!(user_key(&h.id, "u").contains(&h.id) && student_key(&h.id, "s").contains(&h.id));
    }

    #[test]
    fn languages_are_unique_and_rtl_marked() {
        let mut codes: Vec<&str> = LANGUAGES.iter().map(|l| l.code).collect();
        codes.sort();
        codes.dedup();
        assert_eq!(codes.len(), LANGUAGES.len());
        let rtl: Vec<&str> = LANGUAGES.iter().filter(|l| l.rtl).map(|l| l.code).collect();
        assert_eq!(rtl, ["ar", "ur"]);
    }
}
