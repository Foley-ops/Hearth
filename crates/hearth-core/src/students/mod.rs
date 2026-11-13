//! Students. Age is always derived from the birthdate, never stored.

use chrono::{Datelike, NaiveDate};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};

use crate::audit;
use crate::auth::Actor;
use crate::db::Pool;
use crate::ids::new_id;
use crate::time::{now_iso, parse_date, today};
use crate::{CoreError, CoreResult};

/// Student palette names from the design tokens (differ in lightness as well as hue).
pub const PALETTE: [&str; 4] = ["blue", "amber", "plum", "teal"];

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Student {
    pub id: String,
    pub household_id: String,
    pub display_name: String,
    pub birthdate: String,
    pub grade_label: Option<String>,
    pub color: String,
    pub simplified_mode: bool,
    pub can_see_grades: bool,
    pub can_self_mark: bool,
    pub archived: bool,
    /// Enrolled in a public school before homeschooling (drives one-time withdrawal tasks).
    pub previously_enrolled: bool,
    pub homeschool_start: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewStudent {
    pub display_name: String,
    pub birthdate: String,
    pub grade_label: Option<String>,
    pub color: Option<String>,
    #[serde(default)]
    pub simplified_mode: bool,
    pub can_see_grades: Option<bool>,
    pub can_self_mark: Option<bool>,
    #[serde(default)]
    pub previously_enrolled: bool,
    pub homeschool_start: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudentPatch {
    pub display_name: Option<String>,
    pub birthdate: Option<String>,
    pub grade_label: Option<Option<String>>,
    pub color: Option<String>,
    pub simplified_mode: Option<bool>,
    pub can_see_grades: Option<bool>,
    pub can_self_mark: Option<bool>,
    pub previously_enrolled: Option<bool>,
    pub homeschool_start: Option<Option<String>>,
}

/// Whole years between `birthdate` and `on`.
pub fn age_on(birthdate: NaiveDate, on: NaiveDate) -> i32 {
    let mut age = on.year() - birthdate.year();
    if (on.month(), on.day()) < (birthdate.month(), birthdate.day()) {
        age -= 1;
    }
    age.max(0)
}

impl Student {
    pub fn age_today(&self, tz: Tz) -> i32 {
        parse_date(&self.birthdate).map(|b| age_on(b, today(tz))).unwrap_or(0)
    }
}

fn validate(name: &str, birthdate: &str, color: &str) -> CoreResult<()> {
    if name.trim().is_empty() {
        return Err(CoreError::invalid("displayName", "Name is required"));
    }
    parse_date(birthdate).map_err(|_| CoreError::invalid("birthdate", "Birthdate must be YYYY-MM-DD"))?;
    if !PALETTE.contains(&color) {
        return Err(CoreError::invalid("color", "Pick a color from the palette"));
    }
    Ok(())
}

/// Next palette color not used by an active student (wraps around).
async fn next_color(pool: &Pool, household_id: &str) -> CoreResult<String> {
    let used: Vec<String> = sqlx::query_scalar("SELECT color FROM student WHERE household_id=? AND archived=0")
        .bind(household_id)
        .fetch_all(pool)
        .await?;
    Ok(PALETTE
        .iter()
        .find(|c| !used.iter().any(|u| u == *c))
        .unwrap_or(&PALETTE[used.len() % PALETTE.len()])
        .to_string())
}

pub async fn create(pool: &Pool, actor: &Actor, s: NewStudent) -> CoreResult<Student> {
    actor.require_guardian()?;
    let household_id = actor.household_id.as_str();
    let color = match s.color {
        Some(c) => c,
        None => next_color(pool, household_id).await?,
    };
    validate(&s.display_name, &s.birthdate, &color)?;
    let id = new_id();
    let now = now_iso();
    sqlx::query(
        "INSERT INTO student (id,household_id,display_name,birthdate,grade_label,color,simplified_mode,can_see_grades,can_self_mark,previously_enrolled,homeschool_start,created_at,updated_at)
         VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?)",
    )
    .bind(&id)
    .bind(household_id)
    .bind(s.display_name.trim())
    .bind(&s.birthdate)
    .bind(s.grade_label.filter(|g| !g.trim().is_empty()))
    .bind(&color)
    .bind(s.simplified_mode)
    .bind(s.can_see_grades.unwrap_or(true))
    .bind(s.can_self_mark.unwrap_or(true))
    .bind(s.previously_enrolled)
    .bind(s.homeschool_start.filter(|d| parse_date(d).is_ok()))
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await?;
    audit::record(pool, Some(actor), "student.create", &id, serde_json::json!({ "name": s.display_name.trim() }))
        .await?;
    crate::privacy::record(
        pool,
        actor,
        "student_account",
        crate::privacy::PRIVACY_VERSION,
        Some(&id),
        serde_json::json!({}),
    )
    .await?;
    let created = get(pool, &id).await?;
    crate::categories::ensure_student_category(pool, &created).await?;
    Ok(created)
}

pub async fn get(pool: &Pool, id: &str) -> CoreResult<Student> {
    sqlx::query_as("SELECT * FROM student WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("student"))
}

/// A student in the actor's household (other households read as not found).
pub async fn get_in(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<Student> {
    let s = get(pool, id).await?;
    if s.household_id != actor.household_id {
        return Err(CoreError::not_found("student"));
    }
    Ok(s)
}

/// Students of a household, oldest first. Archived ones only when `include_archived`.
pub async fn list(pool: &Pool, household_id: &str, include_archived: bool) -> CoreResult<Vec<Student>> {
    let sql = if include_archived {
        "SELECT * FROM student WHERE household_id=? ORDER BY birthdate, display_name"
    } else {
        "SELECT * FROM student WHERE household_id=? AND archived=0 ORDER BY birthdate, display_name"
    };
    Ok(sqlx::query_as(sql).bind(household_id).fetch_all(pool).await?)
}

pub async fn update(pool: &Pool, actor: &Actor, id: &str, p: StudentPatch) -> CoreResult<Student> {
    let mut s = get_in(pool, actor, id).await?;
    if let Some(v) = p.display_name {
        s.display_name = v.trim().to_string();
    }
    if let Some(v) = p.birthdate {
        s.birthdate = v;
    }
    if let Some(v) = p.grade_label {
        s.grade_label = v.filter(|g| !g.trim().is_empty());
    }
    if let Some(v) = p.color {
        s.color = v;
    }
    if let Some(v) = p.simplified_mode {
        s.simplified_mode = v;
    }
    if let Some(v) = p.can_see_grades {
        s.can_see_grades = v;
    }
    if let Some(v) = p.can_self_mark {
        s.can_self_mark = v;
    }
    if let Some(v) = p.previously_enrolled {
        s.previously_enrolled = v;
    }
    if let Some(v) = p.homeschool_start {
        if let Some(d) = &v {
            crate::time::parse_date(d)
                .map_err(|_| CoreError::invalid("homeschoolStart", "Use a date like 2026-08-17"))?;
        }
        s.homeschool_start = v;
    }
    validate(&s.display_name, &s.birthdate, &s.color)?;
    sqlx::query(
        "UPDATE student SET display_name=?, birthdate=?, grade_label=?, color=?, simplified_mode=?, can_see_grades=?, can_self_mark=?, previously_enrolled=?, homeschool_start=?, updated_at=? WHERE id=?",
    )
    .bind(&s.display_name)
    .bind(&s.birthdate)
    .bind(&s.grade_label)
    .bind(&s.color)
    .bind(s.simplified_mode)
    .bind(s.can_see_grades)
    .bind(s.can_self_mark)
    .bind(s.previously_enrolled)
    .bind(&s.homeschool_start)
    .bind(now_iso())
    .bind(id)
    .execute(pool)
    .await?;
    audit::record(pool, Some(actor), "student.update", id, serde_json::json!({})).await?;
    let updated = get(pool, id).await?;
    crate::categories::sync_student_category(pool, &updated).await?;
    Ok(updated)
}

pub async fn archive(pool: &Pool, actor: &Actor, id: &str, archived: bool) -> CoreResult<Student> {
    get_in(pool, actor, id).await?;
    sqlx::query("UPDATE student SET archived=?, updated_at=? WHERE id=?")
        .bind(archived)
        .bind(now_iso())
        .bind(id)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "student.archive", id, serde_json::json!({ "archived": archived })).await?;
    get(pool, id).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::testutil;

    fn d(s: &str) -> NaiveDate {
        parse_date(s).unwrap()
    }

    fn new(name: &str, birthdate: &str) -> NewStudent {
        NewStudent { display_name: name.into(), birthdate: birthdate.into(), ..Default::default() }
    }

    #[test]
    fn age_around_birthday() {
        let b = d("2015-11-12");
        assert_eq!(age_on(b, d("2026-11-11")), 10);
        assert_eq!(age_on(b, d("2026-11-12")), 11);
        assert_eq!(age_on(b, d("2026-11-13")), 11);
        assert_eq!(age_on(d("2016-02-29"), d("2027-02-28")), 10);
        assert_eq!(age_on(d("2016-02-29"), d("2027-03-01")), 11);
    }

    #[tokio::test]
    async fn crud_and_archive() {
        let pool = open_in_memory().await.unwrap();
        let (h, a) = testutil::guardian(&pool).await;
        let eli = create(&pool, &a, new("Eli", "2015-09-01")).await.unwrap();
        let june = create(&pool, &a, new("June", "2020-03-01")).await.unwrap();
        assert_eq!(eli.color, "blue");
        assert_eq!(june.color, "amber");
        assert!(eli.can_see_grades && eli.can_self_mark);
        let u = update(&pool, &a, &june.id, StudentPatch { simplified_mode: Some(true), ..Default::default() })
            .await
            .unwrap();
        assert!(u.simplified_mode);
        archive(&pool, &a, &june.id, true).await.unwrap();
        let names: Vec<_> = list(&pool, &h.id, false).await.unwrap().into_iter().map(|s| s.display_name).collect();
        assert_eq!(names, vec!["Eli"]);
        assert_eq!(list(&pool, &h.id, true).await.unwrap().len(), 2);
        assert!(create(&pool, &a, new("X", "soon")).await.is_err());
    }
}
