//! Reusable rubrics (PROJECT.md: "Rubrics are reusable and attach to assignments"; S330).
//!
//! A rubric belongs to one household. Each criterion has 2 to 5 levels, best first, with points
//! strictly descending, so a level's points never depend on anything but the rubric itself. An
//! assignment points at the one rubric attached to it (`assignment.rubric_id`), and one rubric may
//! be attached to any number of the household's assignments. Saving or attaching a rubric never
//! touches a grade: scoring with a rubric is the guardian's own act.

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::auth::Actor;
use crate::db::Pool;
use crate::ids::new_id;
use crate::time::now_iso;
use crate::{CoreError, CoreResult, assignments, audit};

pub const TITLE_MAX: usize = 120;
pub const MAX_CRITERIA: usize = 10;
pub const MIN_LEVELS: usize = 2;
pub const MAX_LEVELS: usize = 5;
pub const LABEL_MAX: usize = 80;
pub const DESCRIPTOR_MAX: usize = 400;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Level {
    pub label: String,
    pub points: i64,
    #[serde(default)]
    pub descriptor: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Criterion {
    pub label: String,
    pub levels: Vec<Level>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Rubric {
    pub id: String,
    pub title: String,
    pub criteria: Vec<Criterion>,
    pub created_at: String,
    pub updated_at: String,
}

/// `rubric.save`: a new rubric (no `id`) or a change to one of the household's; with
/// `assignment_id`, it is also attached to that assignment.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RubricInput {
    #[serde(default)]
    pub id: Option<String>,
    pub title: String,
    pub criteria: Vec<Criterion>,
    #[serde(default)]
    pub assignment_id: Option<String>,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: String,
    title: String,
    criteria_json: String,
    created_at: String,
    updated_at: String,
}

impl Row {
    fn into_rubric(self) -> Rubric {
        Rubric {
            id: self.id,
            title: self.title,
            criteria: serde_json::from_str(&self.criteria_json).unwrap_or_default(),
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

fn text(field: &str, s: &str, max: usize, required: bool) -> CoreResult<()> {
    let n = s.trim().chars().count();
    if required && n == 0 {
        return Err(CoreError::invalid(field, "This can't be blank"));
    }
    if n > max {
        return Err(CoreError::invalid(field, format!("Keep this to {max} characters")));
    }
    Ok(())
}

/// The shape every rubric has: a title of 1 to 120 characters; 1 to 10 criteria, each with a label
/// of 1 to 80 characters and 2 to 5 levels; each level a label of 1 to 80 characters, a
/// descriptor of up to 400 and points of 0 or more, strictly descending from the best level.
pub fn validate(r: &RubricInput) -> CoreResult<()> {
    text("title", &r.title, TITLE_MAX, true)?;
    if r.criteria.is_empty() || r.criteria.len() > MAX_CRITERIA {
        return Err(CoreError::invalid("criteria", format!("A rubric has 1 to {MAX_CRITERIA} criteria")));
    }
    for (i, c) in r.criteria.iter().enumerate() {
        text(&format!("criteria[{i}].label"), &c.label, LABEL_MAX, true)?;
        if c.levels.len() < MIN_LEVELS || c.levels.len() > MAX_LEVELS {
            return Err(CoreError::invalid(
                format!("criteria[{i}].levels"),
                format!("Each criterion has {MIN_LEVELS} to {MAX_LEVELS} levels"),
            ));
        }
        for (j, l) in c.levels.iter().enumerate() {
            let at = format!("criteria[{i}].levels[{j}]");
            text(&format!("{at}.label"), &l.label, LABEL_MAX, true)?;
            text(&format!("{at}.descriptor"), &l.descriptor, DESCRIPTOR_MAX, false)?;
            if l.points < 0 {
                return Err(CoreError::invalid(format!("{at}.points"), "Points can't be negative"));
            }
            if j > 0 && l.points >= c.levels[j - 1].points {
                return Err(CoreError::invalid(
                    format!("{at}.points"),
                    "List the levels best first, each worth fewer points than the one before",
                ));
            }
        }
    }
    Ok(())
}

/// What `save` checks before writing, except the role: the shape (`validate`), the rubric being
/// changed (one of the household's) and the assignment it attaches to (one of the household's).
/// AI drafts run it when they are proposed (ADR-106), so a rubric draft in the inbox is one
/// `rubric.save` will take.
pub async fn check(pool: &Pool, household_id: &str, r: &RubricInput) -> CoreResult<()> {
    validate(r)?;
    if let Some(id) = &r.id {
        get(pool, household_id, id).await?;
    }
    if let Some(a) = &r.assignment_id {
        assignments::get(pool, household_id, a).await?;
    }
    Ok(())
}

fn trimmed(criteria: &[Criterion]) -> Vec<Criterion> {
    criteria
        .iter()
        .map(|c| Criterion {
            label: c.label.trim().to_string(),
            levels: c
                .levels
                .iter()
                .map(|l| Level {
                    label: l.label.trim().to_string(),
                    points: l.points,
                    descriptor: l.descriptor.trim().to_string(),
                })
                .collect(),
        })
        .collect()
}

/// Guardian. Insert a rubric (no `id`) or update one of the household's, then, with
/// `assignment_id`, attach it to that assignment. Everything is checked before anything is written.
pub async fn save(pool: &Pool, actor: &Actor, r: RubricInput) -> CoreResult<Rubric> {
    actor.require_guardian()?;
    check(pool, &actor.household_id, &r).await?;
    let criteria = json!(trimmed(&r.criteria)).to_string();
    let now = now_iso();
    let mut tx = pool.begin().await?;
    let id = match &r.id {
        Some(id) => {
            sqlx::query("UPDATE rubric SET title=?, criteria_json=?, updated_at=? WHERE id=? AND household_id=?")
                .bind(r.title.trim())
                .bind(&criteria)
                .bind(&now)
                .bind(id)
                .bind(&actor.household_id)
                .execute(&mut *tx)
                .await?;
            id.clone()
        }
        None => {
            let id = new_id();
            sqlx::query(
                "INSERT INTO rubric (id,household_id,title,criteria_json,created_at,updated_at) VALUES (?,?,?,?,?,?)",
            )
            .bind(&id)
            .bind(&actor.household_id)
            .bind(r.title.trim())
            .bind(&criteria)
            .bind(&now)
            .bind(&now)
            .execute(&mut *tx)
            .await?;
            id
        }
    };
    if let Some(a) = &r.assignment_id {
        sqlx::query("UPDATE assignment SET rubric_id=?, updated_at=? WHERE id=?")
            .bind(&id)
            .bind(&now)
            .bind(a)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    let detail = json!({ "title": r.title.trim(), "assignmentId": r.assignment_id });
    audit::record(pool, Some(actor), "rubric.save", &id, detail).await?;
    get(pool, &actor.household_id, &id).await
}

/// Guardian. Attach one of the household's rubrics to one of its assignments, or detach it
/// (`None`). The assignment's work and grades are untouched.
pub async fn attach(pool: &Pool, actor: &Actor, assignment_id: &str, rubric_id: Option<&str>) -> CoreResult<()> {
    actor.require_guardian()?;
    assignments::get(pool, &actor.household_id, assignment_id).await?;
    if let Some(id) = rubric_id {
        get(pool, &actor.household_id, id).await?;
    }
    sqlx::query("UPDATE assignment SET rubric_id=?, updated_at=? WHERE id=?")
        .bind(rubric_id)
        .bind(now_iso())
        .bind(assignment_id)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "rubric.attach", assignment_id, json!({ "rubricId": rubric_id })).await
}

/// One of the household's rubrics (another household's is NotFound).
pub async fn get(pool: &Pool, household_id: &str, id: &str) -> CoreResult<Rubric> {
    let row: Row =
        sqlx::query_as("SELECT id,title,criteria_json,created_at,updated_at FROM rubric WHERE id=? AND household_id=?")
            .bind(id)
            .bind(household_id)
            .fetch_optional(pool)
            .await?
            .ok_or_else(|| CoreError::not_found("rubric"))?;
    Ok(row.into_rubric())
}

/// The household's rubrics, by title.
pub async fn list(pool: &Pool, household_id: &str) -> CoreResult<Vec<Rubric>> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id,title,criteria_json,created_at,updated_at FROM rubric WHERE household_id=? ORDER BY title, created_at, id",
    )
    .bind(household_id)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(Row::into_rubric).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Role;
    use crate::courses::{CourseInput, create as create_course};
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    fn level(label: &str, points: i64) -> Level {
        Level { label: label.into(), points, descriptor: format!("{label} work") }
    }

    fn essay(assignment_id: Option<String>) -> RubricInput {
        RubricInput {
            id: None,
            title: "Essay".into(),
            criteria: vec![
                Criterion { label: "Ideas".into(), levels: vec![level("Strong", 2), level("Weak", 1)] },
                Criterion {
                    label: "Organization".into(),
                    levels: vec![level("Clear", 3), level("Some", 1), level("None", 0)],
                },
            ],
            assignment_id,
        }
    }

    async fn assignment(pool: &Pool, actor: &Actor, student: &str) -> String {
        let c = create_course(
            pool,
            actor,
            CourseInput { title: "Writing".into(), grading_scheme: "points".into(), ..Default::default() },
        )
        .await
        .unwrap();
        assignments::create(
            pool,
            actor,
            assignments::AssignmentInput {
                course_id: c.row.id,
                student_id: student.into(),
                title: "My summer".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .row
        .id
    }

    #[test]
    fn validate_checks_bounds_and_descending_points() {
        assert!(validate(&essay(None)).is_ok());
        let field = |r: RubricInput| match validate(&r) {
            Err(CoreError::Invalid { field, .. }) => field,
            other => panic!("{other:?}"),
        };
        let with = |f: &dyn Fn(&mut RubricInput)| {
            let mut r = essay(None);
            f(&mut r);
            r
        };
        assert_eq!(field(with(&|r| r.title = "  ".into())), "title");
        assert_eq!(field(with(&|r| r.title = "x".repeat(121))), "title");
        assert_eq!(field(with(&|r| r.criteria.clear())), "criteria");
        assert_eq!(field(with(&|r| r.criteria = vec![r.criteria[0].clone(); 11])), "criteria");
        assert_eq!(field(with(&|r| r.criteria[1].label = String::new())), "criteria[1].label");
        assert_eq!(field(with(&|r| r.criteria[0].levels.truncate(1))), "criteria[0].levels");
        assert_eq!(
            field(with(&|r| r.criteria[0].levels = (0..6).rev().map(|p| level("L", p)).collect())),
            "criteria[0].levels"
        );
        assert_eq!(field(with(&|r| r.criteria[0].levels[1].points = 2)), "criteria[0].levels[1].points", "equal");
        assert_eq!(field(with(&|r| r.criteria[1].levels[2].points = 2)), "criteria[1].levels[2].points", "rising");
        assert_eq!(field(with(&|r| r.criteria[1].levels[2].points = -1)), "criteria[1].levels[2].points");
        assert_eq!(field(with(&|r| r.criteria[0].levels[0].label = " ".into())), "criteria[0].levels[0].label");
        assert_eq!(
            field(with(&|r| r.criteria[0].levels[0].descriptor = "x".repeat(401))),
            "criteria[0].levels[0].descriptor"
        );
        // Unknown fields are refused, so a client can't slip anything else in.
        let raw = json!({ "title": "T", "criteria": [], "score": 4 });
        assert!(serde_json::from_value::<RubricInput>(raw).is_err());
    }

    /// Saved, attached, reused on a second assignment, changed in place and detached; the
    /// assignment's other fields and its grades are untouched, and a co-teacher can't save.
    #[tokio::test]
    async fn save_attach_and_reuse() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let first = assignment(&pool, &w.actor, &w.eli).await;
        let second = assignment(&pool, &w.actor, &w.june).await;
        let before = assignments::get(&pool, &w.actor.household_id, &first).await.unwrap();
        assert_eq!(before.row.rubric_id, None, "an old assignment has no rubric");

        let r = save(&pool, &w.actor, essay(Some(first.clone()))).await.unwrap();
        assert_eq!(r.criteria[1].levels.iter().map(|l| l.points).collect::<Vec<_>>(), [3, 1, 0]);
        let a = assignments::get(&pool, &w.actor.household_id, &first).await.unwrap();
        assert_eq!(a.row.rubric_id.as_deref(), Some(r.id.as_str()));
        assert_eq!((a.row.title, a.items), (before.row.title, before.items));

        attach(&pool, &w.actor, &second, Some(&r.id)).await.unwrap();
        let b = assignments::get(&pool, &w.actor.household_id, &second).await.unwrap();
        assert_eq!(b.row.rubric_id.as_deref(), Some(r.id.as_str()), "one rubric, reused");
        assert_eq!(list(&pool, &w.actor.household_id).await.unwrap().len(), 1);

        let changed =
            save(&pool, &w.actor, RubricInput { id: Some(r.id.clone()), title: " Essay v2 ".into(), ..essay(None) })
                .await
                .unwrap();
        assert_eq!((changed.id.as_str(), changed.title.as_str()), (r.id.as_str(), "Essay v2"));
        assert_eq!(list(&pool, &w.actor.household_id).await.unwrap().len(), 1);

        attach(&pool, &w.actor, &second, None).await.unwrap();
        assert_eq!(assignments::get(&pool, &w.actor.household_id, &second).await.unwrap().row.rubric_id, None);
        let grades: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM grade").fetch_one(&pool).await.unwrap();
        assert_eq!(grades, 0, "no grade is touched");

        let co = Actor { role: Role::Coteacher, user_id: "co".into(), ..w.actor.clone() };
        assert!(matches!(save(&pool, &co, essay(None)).await, Err(CoreError::Forbidden(_))));
        assert!(matches!(attach(&pool, &co, &first, None).await, Err(CoreError::Forbidden(_))));
        // A bad rubric writes nothing.
        let mut bad = essay(Some(second.clone()));
        bad.criteria[0].levels[1].points = 9;
        assert!(save(&pool, &w.actor, bad).await.is_err());
        assert_eq!(list(&pool, &w.actor.household_id).await.unwrap().len(), 1);
        assert_eq!(assignments::get(&pool, &w.actor.household_id, &second).await.unwrap().row.rubric_id, None);
    }

    /// Another household can neither save onto, attach to, nor read this household's records.
    #[tokio::test]
    async fn another_household_gets_not_found() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let mine = assignment(&pool, &w.actor, &w.eli).await;
        let r = save(&pool, &w.actor, essay(None)).await.unwrap();
        let (_, other) = crate::testutil::guardian(&pool).await;
        let other = Actor { user_id: "other".into(), ..other };
        assert!(matches!(save(&pool, &other, essay(Some(mine.clone()))).await, Err(CoreError::NotFound(_))));
        let edit = RubricInput { id: Some(r.id.clone()), ..essay(None) };
        assert!(matches!(save(&pool, &other, edit).await, Err(CoreError::NotFound(_))));
        assert!(matches!(attach(&pool, &other, &mine, None).await, Err(CoreError::NotFound(_))));
        let theirs = assignment(&pool, &other, &other_student(&pool, &other).await).await;
        assert!(matches!(attach(&pool, &other, &theirs, Some(&r.id)).await, Err(CoreError::NotFound(_))));
        assert!(list(&pool, &other.household_id).await.unwrap().is_empty());
        assert!(matches!(get(&pool, &other.household_id, &r.id).await, Err(CoreError::NotFound(_))));
        assert_eq!(list(&pool, &w.actor.household_id).await.unwrap().len(), 1, "nothing of B's was written");
        assert_eq!(assignments::get(&pool, &w.actor.household_id, &mine).await.unwrap().row.rubric_id, None);
    }

    async fn other_student(pool: &Pool, actor: &Actor) -> String {
        crate::students::create(
            pool,
            actor,
            crate::students::NewStudent {
                display_name: "Zed".into(),
                birthdate: "2016-04-01".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .id
    }
}
