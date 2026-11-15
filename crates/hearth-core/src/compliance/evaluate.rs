//! Evaluate a household against its jurisdiction pack: concrete compliance tasks (one-time per
//! student when triggered, annual/periodic per household) plus continuous rules and program windows.

use serde::Serialize;
use serde_json::Value;

use super::packs::Requirement;
use crate::auth::Actor;
use crate::db::Pool;
use crate::ids::new_id;
use crate::time::now_iso;
use crate::{CoreError, CoreResult, audit, students};

#[derive(Debug, Clone, Serialize, PartialEq, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub requirement_id: String,
    pub student_id: Option<String>,
    pub due_on: Option<String>,
    pub status: String,
    pub evidence_json: String,
    pub completed_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Evaluated {
    pub key: String,
    pub title: String,
    pub body: String,
    pub level: String,
    pub kind: String,
    pub sources: Vec<String>,
    pub last_verified: Option<String>,
    /// `done`, `open`, `ongoing` (continuous rules), `window` (dates from the program feed).
    pub state: String,
    pub tasks: Vec<Task>,
    pub subjects: Vec<String>,
    pub template: Option<String>,
    pub window_feed: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Jurisdiction {
    pub id: String,
    pub name: String,
    pub pack_version: String,
    pub last_verified: Option<String>,
    pub verified: bool,
    pub summary: Option<String>,
    pub sources: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub jurisdiction: Jurisdiction,
    pub requirements: Vec<Evaluated>,
    /// No required task is open.
    pub compliant: bool,
}

#[derive(sqlx::FromRow)]
struct ReqRow {
    id: String,
    key: String,
    level: String,
    kind: String,
    title: String,
    body: String,
    rule_json: String,
    sources_json: String,
    last_verified: Option<String>,
}

fn triggered_by_enrollment(r: &Requirement) -> bool {
    r.trigger
        .as_ref()
        .and_then(|t| t.get("student_previously_enrolled_in_public_school"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// Portable SQL (ADR-178): `IS NOT DISTINCT FROM` is the null-safe `=` both SQLite and Postgres read.
pub(crate) const TASK_EXISTS_SQL: &str =
    "SELECT id FROM compliance_task WHERE household_id=? AND requirement_id=? AND student_id IS NOT DISTINCT FROM ?";

async fn ensure_task(pool: &Pool, household_id: &str, req_id: &str, student_id: Option<&str>) -> CoreResult<()> {
    let exists: Option<String> = sqlx::query_scalar(TASK_EXISTS_SQL)
        .bind(household_id)
        .bind(req_id)
        .bind(student_id)
        .fetch_optional(pool)
        .await?;
    if exists.is_none() {
        sqlx::query("INSERT INTO compliance_task (id, household_id, requirement_id, student_id) VALUES (?,?,?,?)")
            .bind(new_id())
            .bind(household_id)
            .bind(req_id)
            .bind(student_id)
            .execute(pool)
            .await?;
    }
    Ok(())
}

/// Evaluate the household's jurisdiction, creating any task that is now due to exist.
pub async fn evaluate(pool: &Pool, household_id: &str) -> CoreResult<Status> {
    let hh = crate::household::get(pool, household_id).await?;
    let j: (String, String, String, Option<String>, bool, Option<String>, String) = sqlx::query_as(
        "SELECT id, name, pack_version, last_verified, verified, summary, sources_json FROM jurisdiction WHERE id=?",
    )
    .bind(&hh.jurisdiction_id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| CoreError::not_found("jurisdiction pack"))?;
    let rows: Vec<ReqRow> = sqlx::query_as(
        "SELECT id, key, level, kind, title, body, rule_json, sources_json, last_verified FROM requirement
         WHERE jurisdiction_id=? ORDER BY CASE level WHEN 'required' THEN 0 WHEN 'optional' THEN 1 ELSE 2 END, key",
    )
    .bind(&hh.jurisdiction_id)
    .fetch_all(pool)
    .await?;
    let kids: Vec<_> = students::list(pool, household_id, false).await?;
    let mut out = Vec::new();
    for row in rows {
        let r: Requirement = serde_json::from_str(&row.rule_json).map_err(CoreError::internal)?;
        let window_feed = r.window.as_ref().and_then(|w| w.get("feed")).and_then(Value::as_str).map(str::to_string);
        let state = if window_feed.is_some() {
            "window"
        } else if row.kind == "continuous" {
            "ongoing"
        } else if row.kind == "one_time" && triggered_by_enrollment(&r) {
            for k in kids.iter().filter(|k| k.previously_enrolled) {
                ensure_task(pool, household_id, &row.id, Some(&k.id)).await?;
            }
            ""
        } else {
            ensure_task(pool, household_id, &row.id, None).await?;
            ""
        };
        let mut tasks: Vec<Task> =
            sqlx::query_as("SELECT * FROM compliance_task WHERE household_id=? AND requirement_id=? ORDER BY id")
                .bind(household_id)
                .bind(&row.id)
                .fetch_all(pool)
                .await?;
        // A student who is no longer marked as previously enrolled has no withdrawal task.
        if triggered_by_enrollment(&r) {
            tasks.retain(|t| {
                t.student_id.as_ref().is_some_and(|s| kids.iter().any(|k| &k.id == s && k.previously_enrolled))
            });
        }
        let state = if !state.is_empty() {
            state.to_string()
        } else if tasks.iter().all(|t| t.status != "open") {
            "done".to_string()
        } else {
            "open".to_string()
        };
        out.push(Evaluated {
            key: row.key,
            title: row.title,
            body: row.body,
            level: row.level,
            kind: row.kind,
            sources: serde_json::from_str(&row.sources_json).unwrap_or_default(),
            last_verified: row.last_verified,
            state,
            tasks,
            subjects: r.subjects.clone(),
            template: r.template.clone(),
            window_feed,
        });
    }
    let compliant = out.iter().filter(|e| e.level == "required").all(|e| e.state != "open");
    Ok(Status {
        jurisdiction: Jurisdiction {
            id: j.0,
            name: j.1,
            pack_version: j.2,
            last_verified: j.3,
            verified: j.4,
            summary: j.5,
            sources: serde_json::from_str(&j.6).unwrap_or_default(),
        },
        requirements: out,
        compliant,
    })
}

/// Mark a task done with its evidence (e.g. `["copy_of_letter", {"attachmentId": "…"}]`).
pub async fn complete_task(pool: &Pool, actor: &Actor, id: &str, evidence: Vec<Value>) -> CoreResult<Task> {
    actor.require_guardian()?;
    let n = sqlx::query(
        "UPDATE compliance_task SET status='done', evidence_json=?, completed_at=? WHERE id=? AND household_id=?",
    )
    .bind(serde_json::to_string(&evidence).map_err(CoreError::internal)?)
    .bind(now_iso())
    .bind(id)
    .bind(&actor.household_id)
    .execute(pool)
    .await?
    .rows_affected();
    if n == 0 {
        return Err(CoreError::not_found("task"));
    }
    audit::record(pool, Some(actor), "compliance.completeTask", id, serde_json::json!({})).await?;
    Ok(sqlx::query_as("SELECT * FROM compliance_task WHERE id=?").bind(id).fetch_one(pool).await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;
    use crate::students::StudentPatch;

    #[tokio::test]
    async fn two_students_texas() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        sqlx::query("UPDATE household SET jurisdiction_id='US-TX'").execute(&pool).await.unwrap();
        // Eli left public school; June never attended.
        let patch = StudentPatch {
            previously_enrolled: Some(true),
            homeschool_start: Some(Some("2026-08-17".into())),
            ..Default::default()
        };
        students::update(&pool, &w.actor, &w.eli, patch).await.unwrap();

        let s = evaluate(&pool, &w.actor.household_id).await.unwrap();
        assert_eq!(s.jurisdiction.name, "Texas");
        let by = |k: &str| s.requirements.iter().find(|r| r.key == k).unwrap().clone();
        let letter = by("tx-withdrawal-letter");
        assert_eq!((letter.level.as_str(), letter.state.as_str()), ("required", "open"));
        assert_eq!(letter.tasks.len(), 1, "one task, for Eli only");
        assert_eq!(letter.tasks[0].student_id.as_deref(), Some(w.eli.as_str()));
        assert_eq!(by("tx-bona-fide-curriculum").state, "ongoing");
        assert_eq!(by("tx-tefa-application").state, "window");
        assert_eq!(by("tx-tefa-application").window_feed.as_deref(), Some("us-tx/tefa"));
        let rec = by("rec-attendance-log");
        assert_eq!((rec.level.as_str(), rec.state.as_str()), ("recommended", "ongoing"));
        assert!(!s.compliant);
        // Required first, recommended last.
        assert_eq!(s.requirements.last().unwrap().level, "recommended");

        // Evaluating again does not duplicate tasks; completing the letter makes the household compliant.
        let again = evaluate(&pool, &w.actor.household_id).await.unwrap();
        let t = &again.requirements.iter().find(|r| r.key == "tx-withdrawal-letter").unwrap().tasks;
        assert_eq!(t.len(), 1);
        let eli =
            crate::auth::Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        assert!(complete_task(&pool, &eli, &t[0].id, vec![]).await.is_err());
        let done = complete_task(&pool, &w.actor, &t[0].id, vec![serde_json::json!("copy_of_letter")]).await.unwrap();
        assert_eq!(done.status, "done");
        let s = evaluate(&pool, &w.actor.household_id).await.unwrap();
        assert!(s.compliant);
        assert_eq!(s.requirements.iter().find(|r| r.key == "tx-withdrawal-letter").unwrap().state, "done");

        // If June is later marked as previously enrolled, she gets her own open task.
        let june = StudentPatch { previously_enrolled: Some(true), ..Default::default() };
        students::update(&pool, &w.actor, &w.june, june).await.unwrap();
        let s = evaluate(&pool, &w.actor.household_id).await.unwrap();
        let letter = s.requirements.iter().find(|r| r.key == "tx-withdrawal-letter").unwrap();
        assert_eq!(letter.tasks.len(), 2);
        assert_eq!(letter.state, "open");
        assert!(!s.compliant);
    }
}
