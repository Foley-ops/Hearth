//! Self-check grading mode: the first turn-in opens a "Check with your solutions manual" step;
//! the student marks items fixed and turns in again; then the guardian reviews. Hearth stores
//! no solutions.

use serde_json::json;

use super::{Detail, get};
use crate::auth::Actor;
use crate::db::Pool;
use crate::time::now_iso;
use crate::{CoreError, CoreResult, audit};

/// Handle the first turn-in of a self-check assignment. Returns true when it was handled
/// (the submission stays editable, now in the checking stage).
pub async fn first_pass(pool: &Pool, actor: &Actor, d: &Detail) -> CoreResult<bool> {
    match d.submission.self_check.as_deref() {
        None => {
            sqlx::query("UPDATE submission SET self_check='checking', updated_at=? WHERE id=?")
                .bind(now_iso())
                .bind(&d.submission.id)
                .execute(pool)
                .await?;
            audit::record(pool, Some(actor), "submission.selfCheckStart", &d.submission.id, json!({})).await?;
            Ok(true)
        }
        Some("checking") => {
            sqlx::query("UPDATE submission SET self_check='done' WHERE id=?")
                .bind(&d.submission.id)
                .execute(pool)
                .await?;
            Ok(false)
        }
        _ => Ok(false),
    }
}

/// While checking, mark which problems the student fixed.
pub async fn mark_fixed(pool: &Pool, actor: &Actor, submission_id: &str, item_ids: &[String]) -> CoreResult<Detail> {
    let d = get(pool, actor, submission_id).await?;
    if d.submission.self_check.as_deref() != Some("checking") {
        return Err(CoreError::Conflict("Check with your solutions manual after you turn the work in".into()));
    }
    for item in &d.assignment.items {
        let fixed = item_ids.contains(&item.id);
        let updated =
            sqlx::query("UPDATE submission_answer SET fixed=? WHERE submission_id=? AND assignment_item_id=?")
                .bind(fixed)
                .bind(submission_id)
                .bind(&item.id)
                .execute(pool)
                .await?
                .rows_affected();
        if updated == 0 && fixed {
            sqlx::query("INSERT INTO submission_answer (id,submission_id,assignment_item_id,fixed) VALUES (?,?,?,1)")
                .bind(crate::ids::new_id())
                .bind(submission_id)
                .bind(&item.id)
                .execute(pool)
                .await?;
        }
    }
    get(pool, actor, submission_id).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::submissions::tests::fixture;
    use crate::submissions::{get_or_create_draft, submit};

    #[tokio::test]
    async fn submit_check_fix_resubmit_review() {
        let pool = open_in_memory().await.unwrap();
        let fx = fixture(&pool, "self").await;
        let d = get_or_create_draft(&pool, &fx.eli, &fx.assignment.row.id).await.unwrap();
        assert!(mark_fixed(&pool, &fx.eli, &d.submission.id, &[]).await.is_err(), "not before the first turn-in");
        let first = submit(&pool, &fx.eli, &d.submission.id).await.unwrap();
        assert_eq!(
            (first.submission.status.as_str(), first.submission.self_check.as_deref()),
            ("draft", Some("checking"))
        );
        let item = fx.assignment.items[1].id.clone();
        let fixed = mark_fixed(&pool, &fx.eli, &d.submission.id, std::slice::from_ref(&item)).await.unwrap();
        assert!(fixed.answers.iter().any(|a| a.assignment_item_id == item && a.fixed));
        let second = submit(&pool, &fx.eli, &d.submission.id).await.unwrap();
        assert_eq!(
            (second.submission.status.as_str(), second.submission.self_check.as_deref()),
            ("submitted", Some("done"))
        );
        assert_eq!(second.assignment.row.status, "submitted", "the guardian reviews it next");
    }
}
