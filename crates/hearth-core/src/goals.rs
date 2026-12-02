//! A child's own goals (COLLEGE_PREP §5, R32): the colleges she's hoping for and what she'd like
//! to do after school, in her own words. Only the child writes her row (`set_mine`, `mine`); the
//! guardian reads it (`get`). Nothing else in Hearth reads it: not the gap view, not AI features,
//! not reports, not the record export, not a connected AI app. Both texts are optional; each holds
//! at most 1,000 characters.

use serde::{Deserialize, Serialize};

use crate::auth::Actor;
use crate::db::Pool;
use crate::time::now_iso;
use crate::{CoreError, CoreResult, audit, students};

/// The most characters either text may hold.
pub const MAX_CHARS: usize = 1000;

/// A child's goals as she wrote them, and when she last saved them.
#[derive(Debug, Clone, Serialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Goal {
    pub student_id: String,
    pub colleges: String,
    pub after_school: String,
    pub updated_at: String,
}

/// `goals.setMine`'s input: both texts optional, empty when left out.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalInput {
    #[serde(default)]
    pub colleges: String,
    #[serde(default)]
    pub after_school: String,
}

/// Portable SQL (ADR-178).
pub(crate) const GET_SQL: &str =
    "SELECT student_id, colleges, after_school, updated_at FROM student_goal WHERE student_id=$1 AND household_id=$2";
pub(crate) const SET_SQL: &str =
    "INSERT INTO student_goal (student_id, household_id, colleges, after_school, updated_at)
     VALUES ($1,$2,$3,$4,$5)
     ON CONFLICT (student_id) DO UPDATE SET colleges=excluded.colleges, after_school=excluded.after_school,
     updated_at=excluded.updated_at";

/// The signed-in student's own id; adults (and a student with no student id) are refused.
fn own_id(actor: &Actor) -> CoreResult<&str> {
    match (actor.is_student(), actor.student_id.as_deref()) {
        (true, Some(id)) => Ok(id),
        _ => Err(CoreError::forbidden("only a student reads and writes her own goals")),
    }
}

async fn read(pool: &Pool, household_id: &str, student_id: &str) -> CoreResult<Option<Goal>> {
    Ok(sqlx::query_as(GET_SQL).bind(student_id).bind(household_id).fetch_optional(pool).await?)
}

/// The signed-in student's goals, or none before she first saves. Students only.
pub async fn mine(pool: &Pool, actor: &Actor) -> CoreResult<Option<Goal>> {
    let id = own_id(actor)?;
    students::get_in(pool, actor, id).await?;
    read(pool, &actor.household_id, id).await
}

/// Save the signed-in student's goals exactly as typed (empty is fine). Students only, and only
/// her own row: the row is keyed by the caller's own student id, never by anything in the input.
pub async fn set_mine(pool: &Pool, actor: &Actor, input: GoalInput) -> CoreResult<Goal> {
    let id = own_id(actor)?;
    students::get_in(pool, actor, id).await?;
    for (field, text) in [("colleges", &input.colleges), ("afterSchool", &input.after_school)] {
        if text.chars().count() > MAX_CHARS {
            return Err(CoreError::invalid(field, "Keep this to 1,000 characters or fewer."));
        }
    }
    sqlx::query(SET_SQL)
        .bind(id)
        .bind(&actor.household_id)
        .bind(&input.colleges)
        .bind(&input.after_school)
        .bind(now_iso())
        .execute(pool)
        .await?;
    // The audit row names who saved, never what was written.
    audit::record(pool, Some(actor), "goals.setMine", id, serde_json::json!({})).await?;
    read(pool, &actor.household_id, id).await?.ok_or_else(|| CoreError::not_found("goals"))
}

/// A child's goals for the guardian to read, or none when she hasn't written any. Guardians only;
/// read-only (there is no guardian write).
pub async fn get(pool: &Pool, actor: &Actor, student_id: &str) -> CoreResult<Option<Goal>> {
    actor.require_guardian()?;
    students::get_in(pool, actor, student_id).await?;
    read(pool, &actor.household_id, student_id).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Role;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    fn student(actor: &Actor, id: &str) -> Actor {
        Actor { role: Role::Student, student_id: Some(id.into()), ..actor.clone() }
    }

    fn input(colleges: &str, after_school: &str) -> GoalInput {
        GoalInput { colleges: colleges.into(), after_school: after_school.into() }
    }

    /// COLLEGE_PREP §5 rules: a student reads and writes only her own row; siblings never see
    /// each other's; adults never write a goal (the guardian only reads, the co-teacher neither).
    #[tokio::test]
    async fn student_writes_only_her_own() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let (eli, june) = (student(&w.actor, &w.eli), student(&w.actor, &w.june));
        let co = Actor { role: Role::Coteacher, ..w.actor.clone() };

        assert_eq!(mine(&pool, &eli).await.unwrap(), None, "nothing before the first save");
        let saved =
            set_mine(&pool, &eli, input("Somewhere with a robotics team", "Fix cars like Grandpa")).await.unwrap();
        assert_eq!(
            (saved.student_id.as_str(), saved.colleges.as_str(), saved.after_school.as_str()),
            (w.eli.as_str(), "Somewhere with a robotics team", "Fix cars like Grandpa")
        );
        assert_eq!(mine(&pool, &eli).await.unwrap(), Some(saved.clone()));

        // June's save writes June's row; Eli's is untouched and she never reads it.
        assert_eq!(mine(&pool, &june).await.unwrap(), None, "June sees nothing of Eli's");
        set_mine(&pool, &june, input("", "Be a vet")).await.unwrap();
        let hers = mine(&pool, &june).await.unwrap().unwrap();
        assert_eq!((hers.student_id.as_str(), hers.after_school.as_str()), (w.june.as_str(), "Be a vet"));
        assert_eq!(mine(&pool, &eli).await.unwrap(), Some(saved.clone()), "Eli's row is his own");

        // Saving again replaces the texts (one row per child).
        let again = set_mine(&pool, &eli, input("Not sure yet", "")).await.unwrap();
        assert_eq!((again.colleges.as_str(), again.after_school.as_str()), ("Not sure yet", ""));
        let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM student_goal").fetch_one(&pool).await.unwrap();
        assert_eq!(rows, 2);

        // Adults never use the student commands; the guardian reads, read-only; a co-teacher can't.
        for adult in [&w.actor, &co] {
            assert!(matches!(mine(&pool, adult).await, Err(CoreError::Forbidden(_))));
            assert!(matches!(set_mine(&pool, adult, input("x", "y")).await, Err(CoreError::Forbidden(_))));
        }
        assert_eq!(get(&pool, &w.actor, &w.eli).await.unwrap(), Some(again));
        assert_eq!(get(&pool, &w.actor, &w.june).await.unwrap().unwrap().after_school, "Be a vet");
        assert!(matches!(get(&pool, &co, &w.eli).await, Err(CoreError::Forbidden(_))));
        for kid in [&eli, &june] {
            assert!(matches!(get(&pool, kid, &w.eli).await, Err(CoreError::Forbidden(_))));
            assert!(matches!(get(&pool, kid, &w.june).await, Err(CoreError::Forbidden(_))));
        }
        // A student whose id isn't in the actor's household writes nothing.
        let stranger = Actor { household_id: "elsewhere".into(), ..eli.clone() };
        assert!(set_mine(&pool, &stranger, input("x", "y")).await.is_err());
        assert!(get(&pool, &Actor { household_id: "elsewhere".into(), ..w.actor.clone() }, &w.eli).await.is_err());
        let after: Vec<String> =
            sqlx::query_scalar("SELECT colleges FROM student_goal ORDER BY colleges").fetch_all(&pool).await.unwrap();
        assert_eq!(after, ["", "Not sure yet"]);
    }

    /// Both texts optional (empty saves), each up to 1,000 characters (counted as characters, not
    /// bytes), stored exactly as typed.
    #[tokio::test]
    async fn limits_and_empty_ok() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let eli = student(&w.actor, &w.eli);

        let empty = set_mine(&pool, &eli, GoalInput::default()).await.unwrap();
        assert_eq!((empty.colleges.as_str(), empty.after_school.as_str()), ("", ""));
        assert!(!empty.updated_at.is_empty(), "the save is dated");
        let none: GoalInput = serde_json::from_value(serde_json::json!({})).unwrap();
        set_mine(&pool, &eli, none).await.unwrap();

        // Exactly 1,000 characters each, multi-byte ones included, is fine.
        let full = "é".repeat(MAX_CHARS);
        let saved = set_mine(&pool, &eli, input(&full, &"a".repeat(MAX_CHARS))).await.unwrap();
        assert_eq!(saved.colleges.chars().count(), 1000);
        assert_eq!(saved.after_school.len(), 1000);

        // 1,001 in either field is refused, and the stored row stays as it was.
        for (colleges, after, field) in
            [("a".repeat(1001), String::new(), "colleges"), (String::new(), "é".repeat(1001), "afterSchool")]
        {
            let r = set_mine(&pool, &eli, input(&colleges, &after)).await;
            assert!(matches!(&r, Err(CoreError::Invalid { field: f, .. }) if f == field), "{field}: {r:?}");
        }
        assert_eq!(mine(&pool, &eli).await.unwrap(), Some(saved));

        // Kept exactly as typed: spaces and line breaks included.
        let typed = set_mine(&pool, &eli, input("  A, B\nand C ", "\n")).await.unwrap();
        assert_eq!((typed.colleges.as_str(), typed.after_school.as_str()), ("  A, B\nand C ", "\n"));
    }
}
