//! Block categories: what kind of time a schedule block is. Each household starts with one
//! academic category per student plus Together, Life skills & outdoor, Meals, Appointment and
//! Co-op. Categories map to compliance subjects only where the guardian says so.

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::auth::Actor;
use crate::db::Pool;
use crate::ids::new_id;
use crate::students::Student;
use crate::{CoreError, CoreResult, audit};

pub const KINDS: [&str; 9] =
    ["academic", "together", "life", "physical", "meal", "outdoor", "enrichment", "coop", "appointment"];

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BlockCategory {
    pub id: String,
    pub household_id: String,
    pub key: String,
    pub label: String,
    pub kind: String,
    pub student_id: Option<String>,
    pub color_bg: String,
    pub color_fg: String,
    pub compliance_subjects_json: String,
}

impl BlockCategory {
    pub fn compliance_subjects(&self) -> Vec<String> {
        serde_json::from_str(&self.compliance_subjects_json).unwrap_or_default()
    }
}

/// Student palette tint and ink (design tokens), used for each student's academic category.
pub fn student_tint(color: &str) -> (&'static str, &'static str) {
    match color {
        "amber" => ("#FCEBD2", "#7A4106"),
        "plum" => ("#F6E6F5", "#6A2667"),
        "teal" => ("#DDF1F4", "#155866"),
        _ => ("#E3EAFB", "#1B3A94"),
    }
}

/// (key, label, kind, bg, fg) of the shared defaults.
const DEFAULTS: [(&str, &str, &str, &str, &str); 5] = [
    ("together", "Together", "together", "#E9ECF1", "#263042"),
    ("life", "Life skills & outdoor", "life", "#DDF0E4", "#1C5432"),
    ("meal", "Meals", "meal", "#F1EEE8", "#4A4337"),
    ("appointment", "Appointment", "appointment", "#FCEBD2", "#7A4106"),
    ("coop", "Co-op", "coop", "#F1EEE8", "#4A4337"),
];

#[allow(clippy::too_many_arguments)]
async fn insert(
    pool: &Pool,
    household_id: &str,
    key: &str,
    label: &str,
    kind: &str,
    student_id: Option<&str>,
    bg: &str,
    fg: &str,
) -> CoreResult<()> {
    sqlx::query(
        "INSERT INTO block_category (id,household_id,key,label,kind,student_id,color_bg,color_fg) VALUES (?,?,?,?,?,?,?,?)
         ON CONFLICT(household_id, key) DO NOTHING",
    )
    .bind(new_id())
    .bind(household_id)
    .bind(key)
    .bind(label)
    .bind(kind)
    .bind(student_id)
    .bind(bg)
    .bind(fg)
    .execute(pool)
    .await?;
    Ok(())
}

/// Shared default categories for a new household (idempotent).
pub async fn seed_defaults(pool: &Pool, household_id: &str) -> CoreResult<()> {
    for (key, label, kind, bg, fg) in DEFAULTS {
        insert(pool, household_id, key, label, kind, None, bg, fg).await?;
    }
    Ok(())
}

pub fn student_key(student_id: &str) -> String {
    format!("student-{student_id}")
}

/// The student's own academic category, created with the student (idempotent).
pub async fn ensure_student_category(pool: &Pool, s: &Student) -> CoreResult<BlockCategory> {
    let (bg, fg) = student_tint(&s.color);
    insert(pool, &s.household_id, &student_key(&s.id), &s.display_name, "academic", Some(&s.id), bg, fg).await?;
    by_key(pool, &s.household_id, &student_key(&s.id)).await
}

/// Keep a student's category label and colors in step with the student.
pub async fn sync_student_category(pool: &Pool, s: &Student) -> CoreResult<()> {
    let (bg, fg) = student_tint(&s.color);
    sqlx::query("UPDATE block_category SET label=?, color_bg=?, color_fg=? WHERE household_id=? AND key=?")
        .bind(&s.display_name)
        .bind(bg)
        .bind(fg)
        .bind(&s.household_id)
        .bind(student_key(&s.id))
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn by_key(pool: &Pool, household_id: &str, key: &str) -> CoreResult<BlockCategory> {
    sqlx::query_as("SELECT * FROM block_category WHERE household_id=? AND key=?")
        .bind(household_id)
        .bind(key)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("category"))
}

pub async fn get(pool: &Pool, household_id: &str, id: &str) -> CoreResult<BlockCategory> {
    sqlx::query_as("SELECT * FROM block_category WHERE household_id=? AND id=?")
        .bind(household_id)
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("category"))
}

pub async fn list(pool: &Pool, household_id: &str) -> CoreResult<Vec<BlockCategory>> {
    Ok(sqlx::query_as(
        "SELECT * FROM block_category WHERE household_id=? AND (source_pack_id IS NULL OR source_pack_id IN
           (SELECT plugin_id FROM active_install i WHERE i.household_id = block_category.household_id))
         ORDER BY CASE kind WHEN 'academic' THEN 0 ELSE 1 END, rowid",
    )
    .bind(household_id)
    .fetch_all(pool)
    .await?)
}

fn valid_color(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewCategory {
    pub label: String,
    pub kind: String,
    pub color_bg: String,
    pub color_fg: String,
    #[serde(default)]
    pub compliance_subjects: Vec<String>,
}

pub async fn create(pool: &Pool, actor: &Actor, c: NewCategory) -> CoreResult<BlockCategory> {
    if c.label.trim().is_empty() {
        return Err(CoreError::invalid("label", "Label is required"));
    }
    if !KINDS.contains(&c.kind.as_str()) {
        return Err(CoreError::invalid("kind", "Unknown kind"));
    }
    if !valid_color(&c.color_bg) || !valid_color(&c.color_fg) {
        return Err(CoreError::invalid("color", "Colors are #RRGGBB"));
    }
    let id = new_id();
    let key = format!("custom-{}", id.to_lowercase());
    sqlx::query("INSERT INTO block_category (id,household_id,key,label,kind,color_bg,color_fg,compliance_subjects_json) VALUES (?,?,?,?,?,?,?,?)")
        .bind(&id)
        .bind(&actor.household_id)
        .bind(&key)
        .bind(c.label.trim())
        .bind(&c.kind)
        .bind(&c.color_bg)
        .bind(&c.color_fg)
        .bind(json!(c.compliance_subjects).to_string())
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "category.create", &id, json!({})).await?;
    get(pool, &actor.household_id, &id).await
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryPatch {
    pub label: Option<String>,
    pub color_bg: Option<String>,
    pub color_fg: Option<String>,
    pub compliance_subjects: Option<Vec<String>>,
}

pub async fn update(pool: &Pool, actor: &Actor, id: &str, p: CategoryPatch) -> CoreResult<BlockCategory> {
    let mut c = get(pool, &actor.household_id, id).await?;
    if let Some(l) = p.label {
        if l.trim().is_empty() {
            return Err(CoreError::invalid("label", "Label is required"));
        }
        c.label = l.trim().to_string();
    }
    if let Some(b) = p.color_bg {
        c.color_bg = b;
    }
    if let Some(f) = p.color_fg {
        c.color_fg = f;
    }
    if !valid_color(&c.color_bg) || !valid_color(&c.color_fg) {
        return Err(CoreError::invalid("color", "Colors are #RRGGBB"));
    }
    if let Some(s) = p.compliance_subjects {
        c.compliance_subjects_json = json!(s).to_string();
    }
    sqlx::query("UPDATE block_category SET label=?, color_bg=?, color_fg=?, compliance_subjects_json=? WHERE id=?")
        .bind(&c.label)
        .bind(&c.color_bg)
        .bind(&c.color_fg)
        .bind(&c.compliance_subjects_json)
        .bind(id)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "category.update", id, json!({})).await?;
    get(pool, &actor.household_id, id).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::students::{self, NewStudent};
    use crate::testutil;

    #[tokio::test]
    async fn new_household_has_defaults_and_students_add_theirs() {
        let pool = open_in_memory().await.unwrap();
        let (h, a) = testutil::guardian(&pool).await;
        let keys: Vec<_> = list(&pool, &h.id).await.unwrap().into_iter().map(|c| c.key).collect();
        assert_eq!(keys, vec!["together", "life", "meal", "appointment", "coop"]);
        let eli = students::create(
            &pool,
            &a,
            NewStudent { display_name: "Eli".into(), birthdate: "2015-09-01".into(), ..Default::default() },
        )
        .await
        .unwrap();
        let cats = list(&pool, &h.id).await.unwrap();
        assert_eq!(cats.len(), 6);
        assert_eq!(cats[0].label, "Eli");
        assert_eq!(cats[0].kind, "academic");
        assert_eq!(cats[0].student_id.as_deref(), Some(eli.id.as_str()));
        assert_eq!(cats[0].color_bg, "#E3EAFB");
        students::update(
            &pool,
            &a,
            &eli.id,
            students::StudentPatch { color: Some("teal".into()), ..Default::default() },
        )
        .await
        .unwrap();
        assert_eq!(list(&pool, &h.id).await.unwrap()[0].color_bg, "#DDF1F4");
        let life = by_key(&pool, &h.id, "life").await.unwrap();
        let u = update(
            &pool,
            &a,
            &life.id,
            CategoryPatch { compliance_subjects: Some(vec!["physical_education".into()]), ..Default::default() },
        )
        .await
        .unwrap();
        assert_eq!(u.compliance_subjects(), vec!["physical_education"]);
    }
}
