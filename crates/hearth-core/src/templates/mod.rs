//! Assignment templates: reusable recipes that turn a slice of a textbook into an assignment.
//! Built-ins ship in `packs/templates/*.json` (embedded in the binary); packs may add more.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::db::Pool;
use crate::ids::new_id;
use crate::{CoreError, CoreResult};

pub mod commit;
pub mod generate;
pub mod pacing;
pub mod place;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Step {
    pub id: String,
    pub label: String,
    #[serde(default = "yes")]
    pub default: bool,
    #[serde(default)]
    pub generates_items: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RangeDef {
    /// `problem_numbers`, `pages` or `chapters`.
    #[serde(rename = "type")]
    pub kind: String,
    pub label_pattern: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Template {
    pub key: String,
    pub name: String,
    pub applies_to: Vec<String>,
    pub steps: Vec<Step>,
    pub range: Option<RangeDef>,
    pub answer_modes: Vec<String>,
    /// Defaults to the first answer mode.
    #[serde(default)]
    pub default_answer_mode: String,
    /// Defaults to parent grading.
    #[serde(default)]
    pub default_grading_mode: String,
}

pub const BUILTIN: [(&str, &str); 7] = [
    ("aops-section", include_str!("../../../../packs/templates/aops-section.json")),
    ("aops-chapter-review", include_str!("../../../../packs/templates/aops-chapter-review.json")),
    ("beast-academy-lesson", include_str!("../../../../packs/templates/beast-academy-lesson.json")),
    ("workbook-pages", include_str!("../../../../packs/templates/workbook-pages.json")),
    ("read-narrate", include_str!("../../../../packs/templates/read-narrate.json")),
    ("writing-draft-revise", include_str!("../../../../packs/templates/writing-draft-revise.json")),
    ("custom", include_str!("../../../../packs/templates/custom.json")),
];

/// Parse and validate a template document.
pub fn parse(text: &str) -> CoreResult<Template> {
    let mut t: Template = serde_json::from_str(text).map_err(|e| CoreError::invalid("template", e.to_string()))?;
    if t.default_answer_mode.is_empty() {
        t.default_answer_mode = t.answer_modes.first().cloned().unwrap_or_default();
    }
    if t.default_grading_mode.is_empty() {
        t.default_grading_mode = "parent".into();
    }
    validate(&t)?;
    Ok(t)
}

pub fn validate(t: &Template) -> CoreResult<()> {
    let bad = |m: &str| Err(CoreError::invalid("template", format!("{}: {m}", t.key)));
    if t.key.trim().is_empty() || t.name.trim().is_empty() {
        return bad("key and name are required");
    }
    if t.steps.is_empty() {
        return bad("needs at least one step");
    }
    if t.answer_modes.is_empty()
        || !t.answer_modes.iter().all(|m| crate::assignments::ANSWER_MODES.contains(&m.as_str()))
    {
        return bad("unknown answer mode");
    }
    if !t.answer_modes.contains(&t.default_answer_mode) {
        return bad("default answer mode must be one of answer_modes");
    }
    if !crate::assignments::GRADING_MODES.contains(&t.default_grading_mode.as_str()) {
        return bad("unknown grading mode");
    }
    if let Some(r) = &t.range
        && !["problem_numbers", "pages", "chapters"].contains(&r.kind.as_str())
    {
        return bad("unknown range type");
    }
    if t.applies_to.iter().any(|k| !crate::books::structure::KINDS.contains(&k.as_str())) {
        return bad("unknown structure kind in applies_to");
    }
    Ok(())
}

/// Insert or replace a template: a built-in one (`owner` None, shared by every household) or a
/// pack's, in the installing household's catalog (ADR-177). A row of another household, or a
/// built-in, is never replaced by a pack.
pub async fn upsert(pool: &Pool, t: &Template, owner: Option<&crate::plugins::Owner<'_>>) -> CoreResult<()> {
    validate(t)?;
    let n = sqlx::query(
        "INSERT INTO assignment_template (id,key,name,definition_json,source_pack_id,household_id) VALUES (?,?,?,?,?,?)
         ON CONFLICT(key) DO UPDATE SET name=excluded.name, definition_json=excluded.definition_json,
           source_pack_id=excluded.source_pack_id, household_id=excluded.household_id
         WHERE assignment_template.household_id IS NOT DISTINCT FROM excluded.household_id
           OR (assignment_template.household_id IS NULL AND assignment_template.source_pack_id IS NOT NULL)",
    )
    // Built-in templates get a stable id so every install (and every export) agrees on it.
    .bind(if owner.is_none() { format!("builtin:{}", t.key) } else { new_id() })
    .bind(&t.key)
    .bind(&t.name)
    .bind(serde_json::to_string(t).map_err(CoreError::internal)?)
    .bind(owner.map(|o| o.plugin))
    .bind(owner.map(|o| o.household))
    .execute(pool)
    .await?
    .rows_affected();
    if n == 0 {
        return Err(CoreError::Conflict(format!("The template {} is already in use", t.key)));
    }
    Ok(())
}

/// Load the seven built-in templates (idempotent; run at startup).
pub async fn ensure_builtin(pool: &Pool) -> CoreResult<()> {
    for (_, text) in BUILTIN {
        upsert(pool, &parse(text)?, None).await?;
    }
    Ok(())
}

/// The templates a household sees (ADR-177): the built-ins, and its own packs' while it has them
/// enabled. Another household's templates never show.
const VISIBLE: &str = "(household_id IS NULL OR household_id = ?1)
    AND (source_pack_id IS NULL OR source_pack_id IN (SELECT plugin_id FROM active_install WHERE household_id = ?1))";

pub async fn list(pool: &Pool, household_id: &str) -> CoreResult<Vec<Template>> {
    let rows: Vec<(String,)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT definition_json FROM assignment_template WHERE {VISIBLE} ORDER BY rowid"
    )))
    .bind(household_id)
    .fetch_all(pool)
    .await?;
    rows.into_iter().map(|(j,)| serde_json::from_str(&j).map_err(CoreError::internal)).collect()
}

/// One template the household sees; another household's is "not found".
pub async fn get(pool: &Pool, household_id: &str, key: &str) -> CoreResult<Template> {
    let j: String = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT definition_json FROM assignment_template WHERE {VISIBLE} AND key=?2"
    )))
    .bind(household_id)
    .bind(key)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| CoreError::not_found("template"))?;
    serde_json::from_str(&j).map_err(CoreError::internal)
}

/// Fill `{{node.number}}`, `{{range.from}}`, `{{range.to}}`, `{{n}}` placeholders.
pub fn fill(pattern: &str, vars: &[(&str, &str)]) -> String {
    let mut s = pattern.to_string();
    for (k, v) in vars {
        s = s.replace(&format!("{{{{{k}}}}}"), v);
    }
    s
}

/// Plain JSON form used by generated assignments.
pub fn step_json(id: &str, label: &str) -> Value {
    serde_json::json!({ "id": id, "label": label })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn loads_all_seven() {
        let pool = crate::db::open_in_memory().await.unwrap();
        let all = list(&pool, "h").await.unwrap();
        let keys: Vec<_> = all.iter().map(|t| t.key.as_str()).collect();
        assert_eq!(
            keys,
            vec![
                "aops-section",
                "aops-chapter-review",
                "beast-academy-lesson",
                "workbook-pages",
                "read-narrate",
                "writing-draft-revise",
                "custom"
            ]
        );
        let s = get(&pool, "h", "aops-section").await.unwrap();
        assert_eq!(s.steps[0].label, "Try the section’s opening problems before reading the solutions");
        assert_eq!((s.default_answer_mode.as_str(), s.default_grading_mode.as_str()), ("answer_photo", "auto"));
        let ba = get(&pool, "h", "beast-academy-lesson").await.unwrap();
        assert_eq!(ba.range.as_ref().unwrap().kind, "pages");
        assert_eq!(fill("Read section {{node.number}}", &[("node.number", "4.3")]), "Read section 4.3");
        assert!(parse(r#"{"key":"x","name":"X","applies_to":["section"],"steps":[],"range":null,"answer_modes":["answer"],"default_answer_mode":"answer","default_grading_mode":"auto"}"#).is_err());
    }

    /// The upsert's null-safe owner test (`IS NOT DISTINCT FROM`, ADR-178): built-ins replace
    /// built-ins, a household replaces its own pack's template, and nothing else is replaced.
    #[tokio::test]
    async fn upsert_replaces_only_the_same_owner() {
        let pool = crate::db::open_in_memory().await.unwrap();
        ensure_builtin(&pool).await.unwrap();
        let a = crate::household::create(&pool, "A", "US-TX", "America/Chicago").await.unwrap();
        let b = crate::household::create(&pool, "B", "US-TX", "America/Chicago").await.unwrap();
        fn owner(household: &str) -> crate::plugins::Owner<'_> {
            crate::plugins::Owner { plugin: "pack.x", household, qualified: true }
        }
        let (a_id, b_id) = (a.id.as_str(), b.id.as_str());
        let mut t = get(&pool, "h", "custom").await.unwrap();
        t.key = "pack.x/template/t".into();
        upsert(&pool, &t, Some(&owner(a_id))).await.unwrap();
        t.name = "Renamed".into();
        upsert(&pool, &t, Some(&owner(a_id))).await.unwrap();
        let row = || async {
            sqlx::query_as::<_, (String, Option<String>)>(
                "SELECT name, household_id FROM assignment_template WHERE key='pack.x/template/t'",
            )
            .fetch_one(&pool)
            .await
            .unwrap()
        };
        assert_eq!(row().await, ("Renamed".to_string(), Some(a.id.clone())));
        assert!(matches!(upsert(&pool, &t, Some(&owner(b_id))).await, Err(CoreError::Conflict(_))));
        assert_eq!(row().await.1, Some(a.id.clone()));
        let mut builtin = get(&pool, "h", "custom").await.unwrap();
        assert!(matches!(upsert(&pool, &builtin, Some(&owner(a_id))).await, Err(CoreError::Conflict(_))));
        builtin.name = "Custom again".into();
        upsert(&pool, &builtin, None).await.unwrap();
        assert_eq!(get(&pool, "h", "custom").await.unwrap().name, "Custom again");
    }
}
