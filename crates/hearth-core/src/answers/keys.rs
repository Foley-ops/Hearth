//! The guardian's private answer key for a textbook, typed from their own solutions manual.
//! Never readable by a student and never part of a structure pack.

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::auth::Actor;
use crate::books::textbooks;
use crate::db::Pool;
use crate::ids::new_id;
use crate::{CoreError, CoreResult, audit};

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct KeyEntry {
    pub problem_label: String,
    pub answer: String,
    pub require_lowest_terms: bool,
}

/// Set answers; an empty answer removes that problem's key. Guardians only.
pub async fn set(pool: &Pool, actor: &Actor, textbook_id: &str, entries: &[KeyEntry]) -> CoreResult<Vec<KeyEntry>> {
    actor.require_guardian()?;
    textbooks::get(pool, actor, textbook_id).await?;
    for e in entries {
        let label = e.problem_label.trim();
        if label.is_empty() {
            return Err(CoreError::invalid("problemLabel", "Every answer needs its problem number"));
        }
        if e.answer.trim().is_empty() {
            sqlx::query("DELETE FROM answer_key WHERE textbook_id=? AND problem_label=?")
                .bind(textbook_id)
                .bind(label)
                .execute(pool)
                .await?;
            continue;
        }
        sqlx::query(
            "INSERT INTO answer_key (id,household_id,textbook_id,problem_label,answer,require_lowest_terms) VALUES (?,?,?,?,?,?)
             ON CONFLICT(textbook_id, problem_label) DO UPDATE SET answer=excluded.answer, require_lowest_terms=excluded.require_lowest_terms",
        )
        .bind(new_id())
        .bind(&actor.household_id)
        .bind(textbook_id)
        .bind(label)
        .bind(e.answer.trim())
        .bind(e.require_lowest_terms)
        .execute(pool)
        .await?;
    }
    audit::record(pool, Some(actor), "answerKey.set", textbook_id, json!({ "count": entries.len() })).await?;
    list(pool, actor, textbook_id).await
}

/// The key for a textbook. Guardians only.
pub async fn list(pool: &Pool, actor: &Actor, textbook_id: &str) -> CoreResult<Vec<KeyEntry>> {
    actor.require_guardian()?;
    textbooks::get(pool, actor, textbook_id).await?;
    Ok(sqlx::query_as("SELECT problem_label, answer, require_lowest_terms FROM answer_key WHERE textbook_id=? AND household_id=? ORDER BY problem_label")
        .bind(textbook_id)
        .bind(&actor.household_id)
        .fetch_all(pool)
        .await?)
}

/// Internal: the key for one problem (used by auto-check; never exposed to students).
pub async fn lookup(pool: &Pool, textbook_id: &str, label: &str) -> CoreResult<Option<KeyEntry>> {
    Ok(sqlx::query_as(
        "SELECT problem_label, answer, require_lowest_terms FROM answer_key WHERE textbook_id=? AND problem_label=?",
    )
    .bind(textbook_id)
    .bind(label)
    .fetch_optional(pool)
    .await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Role;
    use crate::books::structure::tests::sample_textbook;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    #[tokio::test]
    async fn set_list_and_student_denied() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let tb = sample_textbook(&pool, &w).await;
        let e = |l: &str, a: &str, lt: bool| KeyEntry {
            problem_label: l.into(),
            answer: a.into(),
            require_lowest_terms: lt,
        };
        let keys = set(&pool, &w.actor, &tb, &[e("4.3.1", "1/2", true), e("4.3.2", "7", false)]).await.unwrap();
        assert_eq!(keys.len(), 2);
        let keys = set(&pool, &w.actor, &tb, &[e("4.3.2", "", false), e("4.3.1", "3/6", false)]).await.unwrap();
        assert_eq!(keys, vec![e("4.3.1", "3/6", false)]);
        let eli = Actor {
            user_id: "u".into(),
            role: Role::Student,
            household_id: w.actor.household_id.clone(),
            student_id: Some(w.eli.clone()),
        };
        assert!(matches!(list(&pool, &eli, &tb).await, Err(CoreError::Forbidden(_))));
        assert!(set(&pool, &eli, &tb, &[]).await.is_err());
        assert_eq!(lookup(&pool, &tb, "4.3.1").await.unwrap().unwrap().answer, "3/6");
    }
}
