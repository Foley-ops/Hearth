//! "Generate and schedule": create the previewed assignments, pace their due dates over the
//! chosen school days, and place each on the week planner.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::generate::{PreviewRequest, preview};
use super::{pacing, place};
use crate::assignments::{self, Assignment, AssignmentInput};
use crate::auth::Actor;
use crate::books::textbooks;
use crate::db::Pool;
use crate::terms::{self, SchoolCalendar};
use crate::time::{format_date, parse_date, parse_weekday_code};
use crate::{CoreError, CoreResult, audit};

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitRequest {
    #[serde(flatten)]
    pub preview: PreviewRequest,
    /// School days to use, e.g. ["MO","TU","WE","TH"].
    pub days: Vec<String>,
    /// First possible due date (defaults to today).
    pub start_date: Option<String>,
    pub category: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Committed {
    pub assignments: Vec<Assignment>,
    pub block_ids: Vec<String>,
}

pub async fn commit(pool: &Pool, actor: &Actor, req: &CommitRequest, today: NaiveDate) -> CoreResult<Committed> {
    let tb = textbooks::get(pool, actor, &req.preview.textbook_id).await?;
    let course_id = tb
        .row
        .course_id
        .clone()
        .ok_or_else(|| CoreError::invalid("courseId", "Link this textbook to a course first"))?;
    let drafts = preview(pool, actor, &req.preview).await?;
    let weekdays = req.days.iter().map(|d| parse_weekday_code(d)).collect::<CoreResult<Vec<_>>>()?;
    let start = match &req.start_date {
        Some(d) => parse_date(d)?,
        None => today,
    };
    let terms = terms::list(pool, &actor.household_id).await?;
    let cal = SchoolCalendar::from_terms(&terms)?;
    let due = pacing::due_dates(&cal, !terms.is_empty(), start, &weekdays, drafts.len())?;
    let mut out = Committed { assignments: Vec::new(), block_ids: Vec::new() };
    for (d, date) in drafts.iter().zip(due) {
        let a = assignments::insert(
            pool,
            actor,
            &AssignmentInput {
                course_id: course_id.clone(),
                student_id: tb.row.student_id.clone(),
                template_key: Some(d.template_key.clone()),
                structure_node_id: Some(d.structure_node_id.clone()),
                title: d.title.clone(),
                steps: d.steps.clone(),
                range: d.range.map(|r| json!(r)),
                answer_mode: Some(d.answer_mode.clone()),
                grading_mode: Some(d.grading_mode.clone()),
                category: req.category.clone().or(Some("Practice".into())),
                points_possible: (d.items.len() > 1).then_some(d.items.len() as f64),
                due_date: Some(format_date(date)),
                items: d.items.clone(),
                ..Default::default()
            },
        )
        .await?;
        out.block_ids.push(place::place(pool, actor, &a, date).await?);
        let started = sqlx::query("UPDATE structure_node SET status='in_progress' WHERE id=? AND status='todo'")
            .bind(&d.structure_node_id)
            .execute(pool)
            .await?
            .rows_affected();
        if started > 0 {
            crate::books::structure::record_event(pool, &d.structure_node_id, "in_progress").await?;
        }
        out.assignments.push(a);
    }
    audit::record(
        pool,
        Some(actor),
        "assignment.generateCommit",
        &tb.row.id,
        json!({ "count": out.assignments.len() }),
    )
    .await?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::books::structure::{QuickEntry, quick_entry, tests::sample_textbook};
    use crate::courses::{self, CourseInput};
    use crate::db::open_in_memory;
    use crate::scheduler::expand::occurrences;
    use crate::scheduler::testkit::week;
    use crate::time::parse_iso;

    #[tokio::test]
    async fn three_sections_mon_to_thu_across_the_break() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let tb = sample_textbook(&pool, &w).await;
        let c = courses::create(
            &pool,
            &w.actor,
            CourseInput {
                title: "Math 5".into(),
                grading_scheme: "points".into(),
                student_ids: vec![w.eli.clone()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        textbooks::update(
            &pool,
            &w.actor,
            &tb,
            textbooks::TextbookPatch { course_id: Some(Some(c.row.id.clone())), ..Default::default() },
        )
        .await
        .unwrap();
        let tree = quick_entry(
            &pool,
            &w.actor,
            QuickEntry {
                textbook_id: tb.clone(),
                chapters: 1,
                sections_per_chapter: vec![3],
                exercises_per_section: vec![5],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let req = CommitRequest {
            preview: PreviewRequest {
                textbook_id: tb.clone(),
                node_ids: tree[0].children.iter().map(|s| s.node.id.clone()).collect(),
                template_key: "aops-section".into(),
                ..Default::default()
            },
            days: vec!["MO".into(), "TU".into(), "WE".into(), "TH".into()],
            start_date: Some("2026-11-19".into()),
            category: None,
        };
        let out = commit(&pool, &w.actor, &req, parse_date("2026-11-12").unwrap()).await.unwrap();
        let due: Vec<_> = out.assignments.iter().map(|a| a.row.due_date.clone().unwrap()).collect();
        // Thu Nov 19, then Thanksgiving week is skipped: Mon Nov 30, Tue Dec 1.
        assert_eq!(due, vec!["2026-11-19", "2026-11-30", "2026-12-01"]);
        assert_eq!(out.assignments[0].items.len(), 5);
        let occ = occurrences(
            &pool,
            &w.actor.household_id,
            parse_iso("2026-11-16T00:00:00Z").unwrap(),
            parse_iso("2026-12-05T00:00:00Z").unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(occ.iter().filter(|o| o.assignment_id.is_some()).count(), 3);
    }
}
