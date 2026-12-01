//! Portfolio (PROJECT §8.14): dated work samples starred per student, by term and subject, with a
//! monthly nudge when a subject is thin. PDFs are built in `portfolio::pdf`.

use chrono::{Datelike, NaiveDate};

pub mod pdf;
use serde::{Deserialize, Serialize};

use crate::auth::Actor;
use crate::db::Pool;
use crate::ids::new_id;
use crate::time::{format_date, now_iso, parse_date};
use crate::{CoreError, CoreResult, audit};

#[derive(Debug, Clone, Serialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    pub student_id: String,
    pub term_id: Option<String>,
    pub subject_id: Option<String>,
    pub subject_name: Option<String>,
    pub on_date: String,
    pub source_type: String,
    pub source_id: String,
    pub caption: Option<String>,
    /// For attachment samples: the attachment's type, so photos can be shown inline.
    pub mime: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Filter {
    pub term_id: Option<String>,
    pub subject_id: Option<String>,
}

/// Starred items for one student, newest first. Students may only list their own.
pub async fn list(pool: &Pool, actor: &Actor, student_id: &str, f: &Filter) -> CoreResult<Vec<Item>> {
    actor.require_student_scope(student_id)?;
    Ok(sqlx::query_as(
        "SELECT p.id, p.student_id, p.term_id, p.subject_id, s.name AS subject_name, p.on_date, p.source_type,
                p.source_id, p.caption, a.mime
         FROM portfolio_item p
         JOIN student st ON st.id = p.student_id
         LEFT JOIN subject s ON s.id = p.subject_id AND s.household_id = st.household_id
         LEFT JOIN attachment a ON p.source_type = 'attachment' AND a.id = p.source_id
         WHERE p.student_id = ?1 AND st.household_id = ?2 AND (?3 IS NULL OR p.term_id = ?3)
           AND (?4 IS NULL OR p.subject_id = ?4)
         ORDER BY p.on_date DESC, p.created_at DESC",
    )
    .bind(student_id)
    .bind(&actor.household_id)
    .bind(&f.term_id)
    .bind(&f.subject_id)
    .fetch_all(pool)
    .await?)
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StarInput {
    pub student_id: String,
    /// `submission`, `attachment` or `note`.
    pub source_type: String,
    /// For notes, may be omitted (the note lives in the caption).
    pub source_id: Option<String>,
    pub subject_id: Option<String>,
    pub on_date: Option<String>,
    pub caption: Option<String>,
}

/// The student a source belongs to, and its subject and date when they can be worked out.
async fn source_facts(
    pool: &Pool,
    household_id: &str,
    kind: &str,
    id: &str,
) -> CoreResult<(String, Option<String>, Option<String>)> {
    let row: Option<(String, Option<String>, Option<String>)> = match kind {
        "submission" => {
            sqlx::query_as(
                "SELECT s.student_id, c.subject_id, substr(COALESCE(s.submitted_at, s.updated_at), 1, 10)
                 FROM submission s JOIN assignment a ON a.id = s.assignment_id JOIN course c ON c.id = a.course_id
                 WHERE s.id = ? AND c.household_id = ?",
            )
            .bind(id)
            .bind(household_id)
            .fetch_optional(pool)
            .await?
        }
        "attachment" => {
            sqlx::query_as(
                "SELECT COALESCE(sub.student_id, r.student_id, n.student_id), COALESCE(c.subject_id, n.subject_id),
                        COALESCE(n.on_date, substr(at.created_at, 1, 10))
                 FROM attachment at
                 LEFT JOIN submission sub ON at.owner_type = 'submission' AND sub.id = at.owner_id
                 LEFT JOIN assignment a ON a.id = sub.assignment_id
                 LEFT JOIN course c ON c.id = a.course_id
                 LEFT JOIN reading_entry r ON at.owner_type = 'reading_entry' AND r.id = at.owner_id
                 LEFT JOIN note n ON at.owner_type = 'note' AND n.id = at.owner_id
                 WHERE at.id = ? AND at.household_id = ?",
            )
            .bind(id)
            .bind(household_id)
            .fetch_optional(pool)
            .await?
        }
        _ => return Err(CoreError::invalid("sourceType", "Star a submission, a photo or file, or a note")),
    };
    match row {
        Some((owner, subject, date)) if !owner.is_empty() => Ok((owner, subject, date)),
        _ => Err(CoreError::not_found(kind)),
    }
}

/// The term containing `on`, if any.
async fn term_on(pool: &Pool, household_id: &str, on: &str) -> CoreResult<Option<String>> {
    Ok(sqlx::query_scalar("SELECT id FROM term WHERE household_id=? AND start_date<=? AND end_date>=? LIMIT 1")
        .bind(household_id)
        .bind(on)
        .bind(on)
        .fetch_optional(pool)
        .await?)
}

/// Star a sample into a student's portfolio. Starring the same source twice returns the first star
/// (and fills its caption if it had none: a caption already there is never replaced, so the
/// guardian's own words always win; S339, a caption draft is accepted this way).
pub async fn star(pool: &Pool, actor: &Actor, s: StarInput, today: NaiveDate) -> CoreResult<Item> {
    actor.require_adult()?;
    crate::students::get_in(pool, actor, &s.student_id).await?;
    let (source_id, mut subject, mut date) = if s.source_type == "note" {
        if s.caption.as_deref().is_none_or(|c| c.trim().is_empty()) {
            return Err(CoreError::invalid("caption", "Write the note"));
        }
        (s.source_id.clone().unwrap_or_else(new_id), None, None)
    } else {
        let id = s.source_id.clone().ok_or_else(|| CoreError::invalid("sourceId", "Which item?"))?;
        let (owner, subject, date) = source_facts(pool, &actor.household_id, &s.source_type, &id).await?;
        if owner != s.student_id {
            return Err(CoreError::invalid("sourceId", "That work belongs to another student"));
        }
        (id, subject, date)
    };
    let caption = s.caption.as_deref().map(str::trim).filter(|c| !c.is_empty());
    if let Some((existing, had)) = sqlx::query_as::<_, (String, Option<String>)>(
        "SELECT id, caption FROM portfolio_item WHERE student_id=? AND source_type=? AND source_id=?",
    )
    .bind(&s.student_id)
    .bind(&s.source_type)
    .bind(&source_id)
    .fetch_optional(pool)
    .await?
    {
        if let (Some(c), true) = (caption, had.as_deref().is_none_or(|h| h.trim().is_empty())) {
            // Only while it is still empty, so a caption written meanwhile is never replaced.
            let filled =
                sqlx::query("UPDATE portfolio_item SET caption=? WHERE id=? AND (caption IS NULL OR trim(caption)='')")
                    .bind(c)
                    .bind(&existing)
                    .execute(pool)
                    .await?
                    .rows_affected();
            if filled > 0 {
                audit::record(pool, Some(actor), "portfolio.star", &existing, serde_json::json!({ "caption": true }))
                    .await?;
            }
        }
        return get(pool, actor, &existing).await;
    }
    if let Some(sj) = &s.subject_id {
        // Same check as `notes::create`: the subject must be this household's (an edited draft's data
        // or a direct call must never store another household's subject; G24 q12a).
        let ok: Option<String> = sqlx::query_scalar("SELECT id FROM subject WHERE id=? AND household_id=?")
            .bind(sj)
            .bind(&actor.household_id)
            .fetch_optional(pool)
            .await?;
        ok.ok_or_else(|| CoreError::invalid("subjectId", "Unknown subject"))?;
        subject = Some(sj.clone());
    }
    if let Some(d) = &s.on_date {
        parse_date(d).map_err(|_| CoreError::invalid("onDate", "Use a date like 2026-11-12"))?;
        date = Some(d.clone());
    }
    let on = date.unwrap_or_else(|| format_date(today));
    let term = term_on(pool, &actor.household_id, &on).await?;
    let id = new_id();
    sqlx::query(
        "INSERT INTO portfolio_item (id, student_id, term_id, subject_id, on_date, source_type, source_id, caption, created_at)
         VALUES (?,?,?,?,?,?,?,?,?)",
    )
    .bind(&id)
    .bind(&s.student_id)
    .bind(&term)
    .bind(&subject)
    .bind(&on)
    .bind(&s.source_type)
    .bind(&source_id)
    .bind(caption)
    .bind(now_iso())
    .execute(pool)
    .await?;
    audit::record(pool, Some(actor), "portfolio.star", &id, serde_json::json!({ "sourceType": s.source_type })).await?;
    get(pool, actor, &id).await
}

pub async fn get(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<Item> {
    let student: String = sqlx::query_scalar(
        "SELECT p.student_id FROM portfolio_item p JOIN student s ON s.id=p.student_id WHERE p.id=? AND s.household_id=?",
    )
    .bind(id)
    .bind(&actor.household_id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| CoreError::not_found("portfolio item"))?;
    list(pool, actor, &student, &Filter::default())
        .await?
        .into_iter()
        .find(|i| i.id == id)
        .ok_or_else(|| CoreError::not_found("portfolio item"))
}

pub async fn unstar(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<()> {
    actor.require_adult()?;
    get(pool, actor, id).await?;
    sqlx::query("DELETE FROM portfolio_item WHERE id=?").bind(id).execute(pool).await?;
    audit::record(pool, Some(actor), "portfolio.unstar", id, serde_json::json!({})).await
}

/// "Math has only 1 sample in November: add two or three."
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Nudge {
    pub student_id: String,
    pub subject_id: String,
    pub subject_name: String,
    pub month: String,
    pub count: i64,
    pub suggest: i64,
}

/// Subjects a student takes that have fewer than two samples in the month containing `on`.
pub async fn nudges(pool: &Pool, actor: &Actor, on: NaiveDate) -> CoreResult<Vec<Nudge>> {
    actor.require_adult()?;
    let month = format!("{:04}-{:02}", on.year(), on.month());
    let rows: Vec<(String, String, String, i64)> = sqlx::query_as(
        "SELECT st.id, sb.id, sb.name,
                (SELECT COUNT(*) FROM portfolio_item p WHERE p.student_id = st.id AND p.subject_id = sb.id
                   AND substr(p.on_date, 1, 7) = ?2)
         FROM student st
         JOIN enrollment e ON e.student_id = st.id
         JOIN course c ON c.id = e.course_id
         JOIN subject sb ON sb.id = c.subject_id
         WHERE st.household_id = ?1 AND st.archived = 0
         GROUP BY st.id, sb.id
         ORDER BY st.birthdate, sb.name",
    )
    .bind(&actor.household_id)
    .bind(&month)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .filter(|r| r.3 < 2)
        .map(|(student_id, subject_id, subject_name, count)| Nudge {
            student_id,
            subject_id,
            subject_name,
            month: month.clone(),
            count,
            suggest: (3 - count).max(2),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::courses::{self, CourseInput, SubjectInput};
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;
    use crate::time::now_iso;

    #[tokio::test]
    async fn lists_own_items_only() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        for (id, sid, date) in
            [("p1", &w.eli, "2026-11-02"), ("p2", &w.eli, "2026-11-09"), ("p3", &w.june, "2026-11-03")]
        {
            sqlx::query(
                "INSERT INTO portfolio_item (id, student_id, on_date, source_type, source_id, caption, created_at)
                 VALUES (?1, ?2, ?3, 'note', 'n', 'Sample', ?4)",
            )
            .bind(id)
            .bind(sid)
            .bind(date)
            .bind(now_iso())
            .execute(&pool)
            .await
            .unwrap();
        }
        let ids: Vec<_> =
            list(&pool, &w.actor, &w.eli, &Filter::default()).await.unwrap().into_iter().map(|i| i.id).collect();
        assert_eq!(ids, ["p2", "p1"]);
        let eli = Actor {
            user_id: "u".into(),
            role: crate::auth::Role::Student,
            household_id: w.actor.household_id.clone(),
            student_id: Some(w.eli.clone()),
        };
        assert_eq!(list(&pool, &eli, &w.eli, &Filter::default()).await.unwrap().len(), 2);
        assert!(matches!(list(&pool, &eli, &w.june, &Filter::default()).await, Err(crate::CoreError::Forbidden(_))));
    }

    #[tokio::test]
    async fn star_unstar_filter_and_nudge() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let today = NaiveDate::from_ymd_opt(2026, 11, 12).unwrap();
        let math = courses::create_subject(
            &pool,
            &w.actor,
            SubjectInput { name: "Mathematics".into(), compliance_subjects: vec!["mathematics".into()], area: None },
        )
        .await
        .unwrap();
        let writing = courses::create_subject(
            &pool,
            &w.actor,
            SubjectInput { name: "Writing".into(), compliance_subjects: vec![], area: None },
        )
        .await
        .unwrap();
        for (title, subject) in [("Math 5", &math.id), ("Writing 5", &writing.id)] {
            courses::create(
                &pool,
                &w.actor,
                CourseInput {
                    title: title.into(),
                    subject_id: Some(subject.clone()),
                    grading_scheme: "complete".into(),
                    student_ids: vec![w.eli.clone()],
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        }
        let note = |caption: &str, subject: &str| StarInput {
            student_id: w.eli.clone(),
            source_type: "note".into(),
            subject_id: Some(subject.into()),
            on_date: Some("2026-11-05".into()),
            caption: Some(caption.into()),
            ..Default::default()
        };
        let a = star(&pool, &w.actor, note("Long division, work shown", &math.id), today).await.unwrap();
        star(&pool, &w.actor, note("Fractions on a number line", &math.id), today).await.unwrap();
        star(&pool, &w.actor, note("Narration: Treasure Island ch. 3", &writing.id), today).await.unwrap();
        assert_eq!(a.subject_name.as_deref(), Some("Mathematics"));
        assert!(
            star(&pool, &w.actor, StarInput { caption: Some(" ".into()), ..note("", &math.id) }, today).await.is_err()
        );
        // Students cannot star.
        let eli = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        assert!(star(&pool, &eli, note("x", &math.id), today).await.is_err());

        let math_only = Filter { subject_id: Some(math.id.clone()), ..Default::default() };
        assert_eq!(list(&pool, &w.actor, &w.eli, &math_only).await.unwrap().len(), 2);

        // November: Writing has one sample (nudge), Math has two (fine).
        let n = nudges(&pool, &w.actor, today).await.unwrap();
        assert_eq!(n.len(), 1);
        assert_eq!((n[0].subject_name.as_str(), n[0].count, n[0].month.as_str()), ("Writing", 1, "2026-11"));
        // December: both thin.
        assert_eq!(nudges(&pool, &w.actor, NaiveDate::from_ymd_opt(2026, 12, 3).unwrap()).await.unwrap().len(), 2);

        unstar(&pool, &w.actor, &a.id).await.unwrap();
        assert_eq!(list(&pool, &w.actor, &w.eli, &math_only).await.unwrap().len(), 1);
        assert_eq!(nudges(&pool, &w.actor, today).await.unwrap().len(), 2);
    }

    /// G24 q12a: a subject from another household is refused, and nothing is stored.
    #[tokio::test]
    async fn star_refuses_another_households_subject() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let today = NaiveDate::from_ymd_opt(2026, 11, 12).unwrap();
        let (_, other) = crate::testutil::guardian(&pool).await;
        let theirs = courses::create_subject(
            &pool,
            &other,
            SubjectInput { name: "Their Latin".into(), compliance_subjects: vec![], area: None },
        )
        .await
        .unwrap();
        let input = StarInput {
            student_id: w.eli.clone(),
            source_type: "note".into(),
            subject_id: Some(theirs.id.clone()),
            caption: Some("Museum visit".into()),
            ..Default::default()
        };
        let r = star(&pool, &w.actor, input, today).await;
        assert!(matches!(&r, Err(CoreError::Invalid { field, .. }) if field == "subjectId"), "{r:?}");
        assert!(list(&pool, &w.actor, &w.eli, &Filter::default()).await.unwrap().is_empty(), "no row inserted");
    }

    /// Starring a sample again with a caption fills an empty caption, and never replaces one (S339:
    /// accepting an AI caption draft stars the sample again).
    #[tokio::test]
    async fn star_fills_an_empty_caption_only() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let today = NaiveDate::from_ymd_opt(2026, 11, 12).unwrap();
        let c = courses::create(
            &pool,
            &w.actor,
            CourseInput {
                title: "Math 5".into(),
                grading_scheme: "complete".into(),
                student_ids: vec![w.eli.clone()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let work = crate::assignments::create(
            &pool,
            &w.actor,
            crate::assignments::AssignmentInput {
                course_id: c.row.id.clone(),
                student_id: w.eli.clone(),
                title: "Long division".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let sub = crate::submissions::get_or_create_draft(&pool, &w.actor, &work.row.id).await.unwrap().submission.id;
        let input = |caption: Option<&str>| StarInput {
            student_id: w.eli.clone(),
            source_type: "submission".into(),
            source_id: Some(sub.clone()),
            caption: caption.map(str::to_string),
            ..Default::default()
        };
        let first = star(&pool, &w.actor, input(None), today).await.unwrap();
        assert_eq!(first.caption, None);
        let again = star(&pool, &w.actor, input(Some(" ")), today).await.unwrap();
        assert_eq!(
            (again.id.as_str(), again.caption.as_deref()),
            (first.id.as_str(), None),
            "a blank caption fills nothing"
        );
        let filled = star(&pool, &w.actor, input(Some(" Every step shown ")), today).await.unwrap();
        assert_eq!((filled.id.as_str(), filled.caption.as_deref()), (first.id.as_str(), Some("Every step shown")));
        let kept = star(&pool, &w.actor, input(Some("Something else")), today).await.unwrap();
        assert_eq!(kept.caption.as_deref(), Some("Every step shown"), "a caption already there is never replaced");
        assert_eq!(list(&pool, &w.actor, &w.eli, &Filter::default()).await.unwrap().len(), 1);
        let audited: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM audit_log WHERE action='portfolio.star' AND target=? AND detail_json LIKE '%caption%'",
        )
        .bind(&first.id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(audited, 1);
    }
}
