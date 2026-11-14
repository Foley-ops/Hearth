//! Student work on an assignment: a draft (typed text, step check-offs, per-problem answers,
//! attached photos) that is turned in. Auto-check compares final answers with the guardian's
//! key; anything wrong or unkeyed goes to the guardian.

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::answers::{keys, normalize};
use crate::assignments::{self, Assignment};
use crate::auth::Actor;
use crate::db::Pool;
use crate::grading::store::{self as grades, GradeInput};
use crate::ids::new_id;
use crate::time::now_iso;
use crate::{CoreError, CoreResult, audit};

pub mod selfcheck;

/// `item_attempt.assisted` as SQL (S354, ADR-154): 1 when the hint tutor showed this student a
/// hint for the problem (a model hint or Hearth's safe hint, `tutor_hint`) at or before the
/// attempt, else 0. Hints are kept by assignment and problem label, because editing an
/// assignment gives its items new ids. The writing coach and the other helpers add no
/// `tutor_hint` rows, so they never make an attempt assisted. A CASE keeps it an integer on
/// Postgres. The arguments are the SQL for the item id, the student id and the attempt's time.
macro_rules! assisted_sql {
    ($item:literal, $student:literal, $at:literal) => {
        concat!(
            "CASE WHEN EXISTS (SELECT 1 FROM tutor_hint h JOIN assignment_item hi ON hi.id=",
            $item,
            " WHERE h.student_id=",
            $student,
            " AND h.assignment_id=hi.assignment_id AND h.problem_label=hi.label AND h.at <= ",
            $at,
            ") THEN 1 ELSE 0 END"
        )
    };
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Submission {
    pub id: String,
    pub assignment_id: String,
    pub student_id: String,
    pub text_body: Option<String>,
    pub steps_done_json: String,
    pub status: String,
    pub submitted_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    /// Self-check stage: none, `checking` (student compares with their solutions), `done`.
    pub self_check: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    pub id: String,
    pub submission_id: String,
    pub assignment_item_id: String,
    pub value: Option<String>,
    pub auto_result: String,
    /// Marked fixed by the student during self-check.
    pub fixed: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Detail {
    #[serde(flatten)]
    pub submission: Submission,
    pub steps_done: Vec<String>,
    pub answers: Vec<Answer>,
    pub assignment: Assignment,
}

pub async fn get(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<Detail> {
    let s: Submission = sqlx::query_as(
        "SELECT s.* FROM submission s JOIN student st ON st.id=s.student_id WHERE s.id=? AND st.household_id=?",
    )
    .bind(id)
    .bind(&actor.household_id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| CoreError::not_found("submission"))?;
    actor.require_student_scope(&s.student_id)?;
    let answers =
        sqlx::query_as("SELECT * FROM submission_answer WHERE submission_id=?").bind(id).fetch_all(pool).await?;
    let assignment = assignments::get(pool, &actor.household_id, &s.assignment_id).await?;
    let steps_done = serde_json::from_str(&s.steps_done_json).unwrap_or_default();
    Ok(Detail { submission: s, steps_done, answers, assignment })
}

/// The student's current submission for an assignment, created as a draft if needed.
pub async fn get_or_create_draft(pool: &Pool, actor: &Actor, assignment_id: &str) -> CoreResult<Detail> {
    let a = assignments::get(pool, &actor.household_id, assignment_id).await?;
    actor.require_student_scope(&a.row.student_id)?;
    let existing: Option<String> =
        sqlx::query_scalar("SELECT id FROM submission WHERE assignment_id=? ORDER BY created_at DESC LIMIT 1")
            .bind(assignment_id)
            .fetch_optional(pool)
            .await?;
    let id = match existing {
        Some(id) => id,
        None => {
            let id = new_id();
            let now = now_iso();
            sqlx::query(
                "INSERT INTO submission (id,assignment_id,student_id,created_at,updated_at) VALUES (?,?,?,?,?)",
            )
            .bind(&id)
            .bind(assignment_id)
            .bind(&a.row.student_id)
            .bind(&now)
            .bind(&now)
            .execute(pool)
            .await?;
            if a.row.status == "todo" {
                assignments::set_status(pool, assignment_id, "in_progress").await?;
            }
            id
        }
    };
    if actor.is_student() {
        assignments::events::record(pool, assignment_id, &a.row.student_id, assignments::events::Kind::Opened).await?;
    }
    get(pool, actor, &id).await
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerInput {
    pub item_id: String,
    pub value: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftInput {
    pub id: String,
    pub text_body: Option<String>,
    pub steps_done: Option<Vec<String>>,
    #[serde(default)]
    pub answers: Vec<AnswerInput>,
}

fn editable(s: &Submission) -> CoreResult<()> {
    if s.status == "draft" || s.status == "returned" {
        Ok(())
    } else {
        Err(CoreError::Conflict("This work is already turned in".into()))
    }
}

/// Keep only safe formatting tags from the rich-text editor.
pub fn sanitize_html(html: &str) -> String {
    ammonia::Builder::default()
        .tags(["b", "strong", "i", "em", "ol", "ul", "li", "p", "br", "div", "span"].into_iter().collect())
        .clean(html)
        .to_string()
}

pub async fn save_draft(pool: &Pool, actor: &Actor, d: DraftInput) -> CoreResult<Detail> {
    let cur = get(pool, actor, &d.id).await?;
    editable(&cur.submission)?;
    // The first input the student makes is when they started (PROGRESS_ANALYTICS §2).
    let input = d.text_body.as_deref().is_some_and(|t| !t.trim().is_empty())
        || d.steps_done.as_ref().is_some_and(|s| !s.is_empty())
        || d.answers.iter().any(|a| a.value.as_deref().is_some_and(|v| !v.trim().is_empty()));
    if actor.is_student() && input {
        let (a, s) = (&cur.assignment.row.id, &cur.assignment.row.student_id);
        assignments::events::record(pool, a, s, assignments::events::Kind::Started).await?;
    }
    let text = d.text_body.map(|t| sanitize_html(&t)).or(cur.submission.text_body.clone());
    let steps = d.steps_done.map(|s| json!(s).to_string()).unwrap_or(cur.submission.steps_done_json.clone());
    sqlx::query("UPDATE submission SET text_body=?, steps_done_json=?, updated_at=? WHERE id=?")
        .bind(&text)
        .bind(&steps)
        .bind(now_iso())
        .bind(&d.id)
        .execute(pool)
        .await?;
    for a in &d.answers {
        if !cur.assignment.items.iter().any(|i| i.id == a.item_id) {
            return Err(CoreError::invalid("answers", "That problem isn't in this assignment"));
        }
        sqlx::query("DELETE FROM submission_answer WHERE submission_id=? AND assignment_item_id=?")
            .bind(&d.id)
            .bind(&a.item_id)
            .execute(pool)
            .await?;
        sqlx::query("INSERT INTO submission_answer (id,submission_id,assignment_item_id,value) VALUES (?,?,?,?)")
            .bind(new_id())
            .bind(&d.id)
            .bind(&a.item_id)
            .bind(a.value.as_deref().map(str::trim))
            .execute(pool)
            .await?;
    }
    get(pool, actor, &d.id).await
}

/// Typed work as plain text. The student's editor saves each line as `<div>…</div>` (and the
/// first line may be bare text before the first `<div>`), which `strip_html` would run together,
/// so a `<div>` or `</div>` ends a line as `</p>` does (grading C3). Blank lines are dropped.
/// Writing feedback (S334), the records (S338) and the writing coach (S351) read typed work so.
pub fn plain_work(html: &str) -> String {
    let text = crate::portfolio::pdf::strip_html(&html.replace("<div>", "</p>").replace("</div>", "</p>"));
    text.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join("\n")
}

/// The textbook an assignment was generated from, if any (to find its answer key).
pub(crate) async fn textbook_of(pool: &Pool, a: &Assignment) -> CoreResult<Option<String>> {
    let Some(node) = &a.row.structure_node_id else { return Ok(None) };
    Ok(sqlx::query_scalar("SELECT textbook_id FROM structure_node WHERE id=?").bind(node).fetch_optional(pool).await?)
}

/// One final answer against the guardian's key: `correct`, `incorrect`, or `unchecked` (no
/// answer, or no key for the problem). Shared by auto-check and answers recorded from photos.
async fn check_value(
    pool: &Pool,
    tb: Option<&str>,
    item: &assignments::Item,
    value: Option<&str>,
) -> CoreResult<&'static str> {
    let key = match tb {
        Some(t) => keys::lookup(pool, t, &item.label).await?,
        None => None,
    };
    Ok(match (value, key) {
        (Some(v), Some(k)) if !v.is_empty() => {
            if normalize::matches(v, &k.answer, k.require_lowest_terms) {
                "correct"
            } else {
                "incorrect"
            }
        }
        _ => "unchecked",
    })
}

/// Auto-check final answers. Returns (correct, needing review).
pub async fn auto_check(pool: &Pool, d: &Detail) -> CoreResult<(usize, usize)> {
    let tb = textbook_of(pool, &d.assignment).await?;
    let (mut correct, mut review) = (0, 0);
    for item in &d.assignment.items {
        let answer = d.answers.iter().find(|a| a.assignment_item_id == item.id);
        let result = check_value(pool, tb.as_deref(), item, answer.and_then(|a| a.value.as_deref())).await?;
        if result == "correct" {
            correct += 1;
        } else {
            review += 1;
        }
        // Each check is an attempt; attempt 1 is first-try correctness (PROGRESS_ANALYTICS §2).
        sqlx::query(concat!(
            "INSERT INTO item_attempt (id, assignment_item_id, student_id, attempt_no, result, assisted, at)
             SELECT ?1, ?2, ?3, COALESCE(MAX(attempt_no), 0) + 1, ?4, ",
            assisted_sql!("?2", "?3", "?5"),
            ", ?5 FROM item_attempt WHERE assignment_item_id=?2 AND student_id=?3"
        ))
        .bind(new_id())
        .bind(&item.id)
        .bind(&d.assignment.row.student_id)
        .bind(result)
        .bind(now_iso())
        .execute(pool)
        .await?;
        match answer {
            Some(a) => {
                sqlx::query("UPDATE submission_answer SET auto_result=? WHERE id=?")
                    .bind(result)
                    .bind(&a.id)
                    .execute(pool)
                    .await?;
            }
            None => {
                sqlx::query("INSERT INTO submission_answer (id,submission_id,assignment_item_id,value,auto_result) VALUES (?,?,?,NULL,?)")
                    .bind(new_id())
                    .bind(&d.submission.id)
                    .bind(&item.id)
                    .bind(result)
                    .execute(pool)
                    .await?;
            }
        }
    }
    Ok((correct, review))
}

/// Turn in. Auto-graded work with every answer correct is graded on the spot; anything else
/// waits in the guardian's grading queue.
pub async fn submit(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<Detail> {
    let d = get(pool, actor, id).await?;
    editable(&d.submission)?;
    if d.assignment.row.grading_mode == "self" && selfcheck::first_pass(pool, actor, &d).await? {
        return get(pool, actor, id).await;
    }
    let now = now_iso();
    sqlx::query("UPDATE submission SET status='submitted', submitted_at=?, updated_at=? WHERE id=?")
        .bind(&now)
        .bind(&now)
        .bind(id)
        .execute(pool)
        .await?;
    assignments::set_status(pool, &d.assignment.row.id, "submitted").await?;
    audit::record(pool, Some(actor), "submission.submit", id, json!({})).await?;
    let (a, s) = (&d.assignment.row.id, &d.assignment.row.student_id);
    assignments::events::record(pool, a, s, assignments::events::Kind::Submitted).await?;
    let ev =
        json!({ "assignment_id": d.assignment.row.id, "student_id": d.assignment.row.student_id, "submitted_at": now });
    crate::plugins::events::emit(pool, &actor.household_id, "assignment.submitted", ev).await;
    if d.assignment.row.grading_mode == "auto" && !d.assignment.items.is_empty() {
        let fresh = get(pool, actor, id).await?;
        let (correct, review) = auto_check(pool, &fresh).await?;
        if review == 0 {
            let total = correct as f64;
            let max = d.assignment.row.points_possible.unwrap_or(total);
            let system = Actor { role: crate::auth::Role::Guardian, ..actor.clone() };
            grades::set(
                pool,
                &system,
                GradeInput {
                    assignment_id: d.assignment.row.id.clone(),
                    score: Some(max),
                    max_score: Some(max),
                    feedback: Some("Every answer matched the key.".into()),
                    ..Default::default()
                },
            )
            .await?;
        }
    }
    get(pool, actor, id).await
}

/// The longest final answer that can be recorded on turned-in work.
pub const RECORDED_MAX: usize = 40;

/// Record final answers on turned-in work that has none for those problems: the answers the
/// student wrote on paper, read from photos by AI and accepted by the guardian
/// (`submission.recordAnswers`, S335). Guardian only. Never overwrites an answer, never sets a
/// grade. For auto-checked work each answer is checked against the key, and the paper answer
/// counts as the first try (attempt 1 written at turn-in is updated, not a new attempt).
pub async fn record_answers(pool: &Pool, actor: &Actor, id: &str, answers: &[AnswerInput]) -> CoreResult<Detail> {
    actor.require_guardian()?;
    let d = get(pool, actor, id).await?;
    if d.submission.status != "submitted" {
        return Err(CoreError::Conflict("This work isn't waiting for grading".into()));
    }
    if answers.is_empty() {
        return Err(CoreError::invalid("answers", "There are no answers to record"));
    }
    // Everything is checked before anything is written.
    let mut rows: Vec<(&assignments::Item, String)> = Vec::with_capacity(answers.len());
    for (i, a) in answers.iter().enumerate() {
        let field = format!("answers[{i}]");
        let item =
            d.assignment.items.iter().find(|it| it.id == a.item_id).ok_or_else(|| {
                CoreError::invalid(format!("{field}.itemId"), "That problem isn't in this assignment")
            })?;
        if rows.iter().any(|(it, _)| it.id == item.id) {
            return Err(CoreError::invalid(format!("{field}.itemId"), "That problem is listed twice"));
        }
        let value = a.value.as_deref().unwrap_or_default().trim().to_string();
        if value.is_empty() || value.chars().count() > RECORDED_MAX {
            return Err(CoreError::invalid(
                format!("{field}.value"),
                format!("An answer is 1 to {RECORDED_MAX} characters"),
            ));
        }
        let current = d.answers.iter().find(|x| x.assignment_item_id == item.id);
        if current.and_then(|x| x.value.as_deref()).is_some_and(|v| !v.trim().is_empty()) {
            return Err(CoreError::Conflict(format!("Problem {} already has an answer", item.label)));
        }
        rows.push((item, value));
    }
    // Checked against the key only when the work is auto-checked, as turning it in does.
    let auto = d.assignment.row.grading_mode == "auto";
    let tb = if auto { textbook_of(pool, &d.assignment).await? } else { None };
    let mut results = Vec::with_capacity(rows.len());
    for (item, value) in &rows {
        results.push(if auto { check_value(pool, tb.as_deref(), item, Some(value)).await? } else { "unchecked" });
    }
    let mut tx = pool.begin().await?;
    for ((item, value), result) in rows.iter().zip(results) {
        match d.answers.iter().find(|x| x.assignment_item_id == item.id) {
            Some(x) => {
                // Guarded again at the write: an answer that arrived meanwhile is never replaced.
                let n = sqlx::query(
                    "UPDATE submission_answer SET value=?, auto_result=? WHERE id=? AND TRIM(COALESCE(value,''))=''",
                )
                .bind(value)
                .bind(if auto { result } else { x.auto_result.as_str() })
                .bind(&x.id)
                .execute(&mut *tx)
                .await?
                .rows_affected();
                if n == 0 {
                    return Err(CoreError::Conflict(format!("Problem {} already has an answer", item.label)));
                }
            }
            None => {
                sqlx::query(
                    "INSERT INTO submission_answer (id,submission_id,assignment_item_id,value,auto_result) VALUES (?,?,?,?,?)",
                )
                .bind(new_id())
                .bind(id)
                .bind(&item.id)
                .bind(value)
                .bind(result)
                .execute(&mut *tx)
                .await?;
            }
        }
        if !auto {
            continue;
        }
        // The answer on paper was the first try: attempt 1 (unchecked at turn-in) gets its result,
        // keeping when it was made; it is assisted only by hints shown before that turn-in.
        let updated = sqlx::query(concat!(
            "UPDATE item_attempt SET result=?, assisted=",
            assisted_sql!("item_attempt.assignment_item_id", "item_attempt.student_id", "item_attempt.at"),
            " WHERE assignment_item_id=? AND student_id=? AND attempt_no=1 AND result='unchecked'"
        ))
        .bind(result)
        .bind(&item.id)
        .bind(&d.assignment.row.student_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if updated == 0 {
            sqlx::query(concat!(
                "INSERT INTO item_attempt (id, assignment_item_id, student_id, attempt_no, result, assisted, at)
                 SELECT ?1, ?2, ?3, COALESCE(MAX(attempt_no), 0) + 1, ?4, ",
                assisted_sql!("?2", "?3", "?5"),
                ", ?5 FROM item_attempt WHERE assignment_item_id=?2 AND student_id=?3"
            ))
            .bind(new_id())
            .bind(&item.id)
            .bind(&d.assignment.row.student_id)
            .bind(result)
            .bind(now_iso())
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    audit::record(pool, Some(actor), "submission.recordAnswers", id, json!({ "items": rows.len() })).await?;
    get(pool, actor, id).await
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub id: String,
    pub assignment_id: String,
    pub assignment_title: String,
    pub course_title: String,
    pub student_id: String,
    pub submitted_at: Option<String>,
    pub status: String,
    pub needs_review: i64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListFilter {
    pub status: Option<String>,
    pub student_id: Option<String>,
}

pub async fn list(pool: &Pool, actor: &Actor, f: &ListFilter) -> CoreResult<Vec<Summary>> {
    let student = if actor.is_student() { actor.student_id.clone() } else { f.student_id.clone() };
    Ok(sqlx::query_as(
        "SELECT s.id, s.assignment_id, a.title AS assignment_title, c.title AS course_title, s.student_id, s.submitted_at, s.status,
                (SELECT COUNT(*) FROM submission_answer x WHERE x.submission_id=s.id AND x.auto_result!='correct') AS needs_review
         FROM submission s JOIN assignment a ON a.id=s.assignment_id JOIN course c ON c.id=a.course_id
         WHERE c.household_id=?1 AND (?2 IS NULL OR s.status=?2) AND (?3 IS NULL OR s.student_id=?3)
         ORDER BY s.submitted_at DESC, s.updated_at DESC",
    )
    .bind(&actor.household_id)
    .bind(&f.status)
    .bind(&student)
    .fetch_all(pool)
    .await?)
}

/// Send work back with feedback; the student can edit and turn it in again.
pub async fn return_for_revision(pool: &Pool, actor: &Actor, id: &str, feedback: &str) -> CoreResult<Detail> {
    actor.require_adult()?;
    let d = get(pool, actor, id).await?;
    sqlx::query("UPDATE submission SET status='returned', updated_at=? WHERE id=?")
        .bind(now_iso())
        .bind(id)
        .execute(pool)
        .await?;
    assignments::set_status(pool, &d.assignment.row.id, "returned").await?;
    if !feedback.trim().is_empty() {
        sqlx::query("INSERT INTO comment (id,target_type,target_id,author_id,body,created_at) VALUES (?, 'submission', ?, ?, ?, ?)")
            .bind(new_id())
            .bind(id)
            .bind(&actor.user_id)
            .bind(feedback.trim())
            .bind(now_iso())
            .execute(pool)
            .await
            .ok();
    }
    audit::record(pool, Some(actor), "submission.return", id, json!({})).await?;
    let (a, s) = (&d.assignment.row.id, &d.assignment.row.student_id);
    assignments::events::record(pool, a, s, assignments::events::Kind::Returned).await?;
    get(pool, actor, id).await
}

/// One wrong final answer: the problem's **label** (structure, never its text), what the student
/// wrote, and when the work was turned in.
#[derive(Debug, Clone, PartialEq)]
pub struct WrongAnswer {
    pub problem: String,
    pub given: String,
    pub on: Option<String>,
}

/// A student's checked answers in one textbook section: the section's label ("1.2 Fractions"),
/// how many final answers matched the key, and the ones that didn't (newest work first).
#[derive(Debug, Clone, PartialEq)]
pub struct SectionWork {
    pub label: String,
    pub correct: i64,
    pub wrong: Vec<WrongAnswer>,
}

/// A student's auto-checked final answers on the work made from one textbook section (the
/// misconception finder, S337): at most `limit` answers that are wrong, newest turned-in work
/// first, and only a **count** of the right ones. A right answer's value equals the guardian's
/// key, so it is never returned; nor is the key itself, or any problem's text (Hearth stores
/// none). Each answer the auto-check marked is checked again against the key as it is **now**
/// (the guardian may have fixed a key after the work was turned in), so an answer that now
/// matches the key is counted as right and never returned, and one whose key was removed is left
/// out. Drafts are left out. Household-scoped (another household's section is NotFound) and
/// student-scoped (a student only their own).
pub async fn wrong_in_section(
    pool: &Pool,
    actor: &Actor,
    student_id: &str,
    node_id: &str,
    limit: i64,
) -> CoreResult<SectionWork> {
    actor.require_student_scope(student_id)?;
    let (label, textbook): (String, String) = sqlx::query_as(
        "SELECT trim(coalesce(n.number, '') || ' ' || coalesce(n.title, '')), n.textbook_id FROM structure_node n
         JOIN textbook t ON t.id = n.textbook_id JOIN student s ON s.id = t.student_id
         WHERE n.id = ? AND s.household_id = ?",
    )
    .bind(node_id)
    .bind(&actor.household_id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| CoreError::not_found("section"))?;
    let rows: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT i.label, x.value, s.submitted_at FROM submission_answer x
         JOIN submission s ON s.id = x.submission_id JOIN assignment_item i ON i.id = x.assignment_item_id
         JOIN assignment a ON a.id = s.assignment_id JOIN student st ON st.id = s.student_id
         WHERE st.household_id = ?1 AND s.student_id = ?2 AND a.structure_node_id = ?3 AND s.status != 'draft'
           AND x.auto_result IN ('correct', 'incorrect') AND trim(coalesce(x.value, '')) != ''
         ORDER BY s.submitted_at DESC, s.id, i.position",
    )
    .bind(&actor.household_id)
    .bind(student_id)
    .bind(node_id)
    .fetch_all(pool)
    .await?;
    let limit = usize::try_from(limit).unwrap_or(0);
    let mut key: std::collections::HashMap<String, Option<keys::KeyEntry>> = Default::default();
    let (mut correct, mut wrong) = (0_i64, vec![]);
    for (problem, given, on) in rows {
        if !key.contains_key(&problem) {
            key.insert(problem.clone(), keys::lookup(pool, &textbook, &problem).await?);
        }
        let Some(k) = &key[&problem] else { continue };
        if normalize::matches(&given, &k.answer, k.require_lowest_terms) {
            correct += 1;
        } else if wrong.len() < limit {
            wrong.push(WrongAnswer { problem, given, on });
        }
    }
    Ok(SectionWork { label, correct, wrong })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::assignments::{AssignmentInput, ItemInput};
    use crate::auth::Role;
    use crate::books::structure::{QuickEntry, quick_entry, tests::sample_textbook};
    use crate::courses::{CourseInput, create as create_course};
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::{Week, week};

    /// Typed work as the editor saves it, read as lines (moved from writing feedback in S351).
    #[test]
    fn plain_work_keeps_the_lines() {
        assert_eq!(plain_work("<div>a.</div><div>b</div>"), "a.\nb");
        // Chrome leaves the first line bare before the first <div>; empty lines are dropped.
        assert_eq!(plain_work("a.<div>b</div><div><br></div><div>c</div>"), "a.\nb\nc");
        assert_eq!(plain_work("<p>a.</p><p>b</p>"), "a.\nb");
        assert_eq!(plain_work("The storm came.<div>We &amp; the dog hid.</div>"), "The storm came.\nWe & the dog hid.");
    }

    pub struct Fx {
        pub w: Week,
        pub eli: Actor,
        pub assignment: Assignment,
        pub textbook: String,
    }

    pub async fn fixture(pool: &Pool, grading: &str) -> Fx {
        let w = week(pool).await;
        let textbook = sample_textbook(pool, &w).await;
        let tree = quick_entry(
            pool,
            &w.actor,
            QuickEntry {
                textbook_id: textbook.clone(),
                chapters: 4,
                sections_per_chapter: vec![3],
                exercises_per_section: vec![3],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let course = create_course(
            pool,
            &w.actor,
            CourseInput { title: "Math 5".into(), grading_scheme: "points".into(), ..Default::default() },
        )
        .await
        .unwrap();
        let assignment = crate::assignments::create(
            pool,
            &w.actor,
            AssignmentInput {
                course_id: course.row.id,
                student_id: w.eli.clone(),
                structure_node_id: Some(tree[3].children[2].node.id.clone()),
                title: "Prealgebra 4.3".into(),
                answer_mode: Some("answer_photo".into()),
                grading_mode: Some(grading.into()),
                points_possible: Some(3.0),
                items: (1..=3).map(|n| ItemInput { label: format!("4.3.{n}"), ..Default::default() }).collect(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let eli = Actor {
            user_id: "eli-user".into(),
            role: Role::Student,
            household_id: w.actor.household_id.clone(),
            student_id: Some(w.eli.clone()),
        };
        Fx { w, eli, assignment, textbook }
    }

    async fn answer(pool: &Pool, fx: &Fx, values: [&str; 3]) -> Detail {
        let d = get_or_create_draft(pool, &fx.eli, &fx.assignment.row.id).await.unwrap();
        let answers = fx
            .assignment
            .items
            .iter()
            .zip(values)
            .map(|(i, v)| AnswerInput { item_id: i.id.clone(), value: Some(v.into()) })
            .collect();
        save_draft(pool, &fx.eli, DraftInput { id: d.submission.id.clone(), answers, ..Default::default() })
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn auto_check_marks_and_queues() {
        let pool = open_in_memory().await.unwrap();
        let fx = fixture(&pool, "auto").await;
        let e = |l: &str, a: &str| keys::KeyEntry {
            problem_label: l.into(),
            answer: a.into(),
            require_lowest_terms: false,
        };
        keys::set(&pool, &fx.w.actor, &fx.textbook, &[e("4.3.1", "1/2"), e("4.3.2", "12")]).await.unwrap();
        let d = answer(&pool, &fx, ["0.5", "13", "7"]).await;
        let done = submit(&pool, &fx.eli, &d.submission.id).await.unwrap();
        assert_eq!(done.submission.status, "submitted");
        let result = |label: &str| {
            let item = done.assignment.items.iter().find(|i| i.label == label).unwrap();
            done.answers.iter().find(|a| a.assignment_item_id == item.id).unwrap().auto_result.clone()
        };
        assert_eq!(
            (result("4.3.1"), result("4.3.2"), result("4.3.3")),
            ("correct".into(), "incorrect".into(), "unchecked".into())
        );
        let queue = list(&pool, &fx.w.actor, &ListFilter { status: Some("submitted".into()), ..Default::default() })
            .await
            .unwrap();
        assert_eq!((queue.len(), queue[0].needs_review), (1, 2));
        // A sibling can't read it; a turned-in submission can't be edited.
        let june = Actor { student_id: Some(fx.w.june.clone()), ..fx.eli.clone() };
        assert!(matches!(get(&pool, &june, &d.submission.id).await, Err(CoreError::Forbidden(_))));
        assert!(
            save_draft(
                &pool,
                &fx.eli,
                DraftInput { id: d.submission.id.clone(), text_body: Some("x".into()), ..Default::default() }
            )
            .await
            .is_err()
        );
    }

    #[tokio::test]
    async fn all_correct_is_graded_automatically() {
        let pool = open_in_memory().await.unwrap();
        let fx = fixture(&pool, "auto").await;
        let e = |l: &str, a: &str| keys::KeyEntry {
            problem_label: l.into(),
            answer: a.into(),
            require_lowest_terms: false,
        };
        keys::set(&pool, &fx.w.actor, &fx.textbook, &[e("4.3.1", "1/2"), e("4.3.2", "12"), e("4.3.3", "-3")])
            .await
            .unwrap();
        let d = answer(&pool, &fx, ["2/4", "12.0", "−3"]).await;
        let done = submit(&pool, &fx.eli, &d.submission.id).await.unwrap();
        assert_eq!(done.submission.status, "graded");
        assert_eq!(grades::get(&pool, &fx.assignment.row.id).await.unwrap().unwrap().score, Some(3.0));
        assert_eq!(sanitize_html("<b>ok</b><script>alert(1)</script>"), "<b>ok</b>");
    }

    /// Item ids by label.
    fn item(fx: &Fx, label: &str) -> String {
        fx.assignment.items.iter().find(|i| i.label == label).unwrap().id.clone()
    }

    fn rec(fx: &Fx, label: &str, value: &str) -> AnswerInput {
        AnswerInput { item_id: item(fx, label), value: Some(value.into()) }
    }

    async fn attempts(pool: &Pool, fx: &Fx) -> Vec<(String, i64, String)> {
        sqlx::query_as(
            "SELECT i.label, a.attempt_no, a.result FROM item_attempt a JOIN assignment_item i ON i.id=a.assignment_item_id
             WHERE a.student_id=? ORDER BY i.label, a.attempt_no",
        )
        .bind(&fx.w.eli)
        .fetch_all(pool)
        .await
        .unwrap()
    }

    /// S335: answers read from photos are recorded on turned-in work: guardian only, only while it
    /// waits for grading, only for problems without an answer; checked against the key, the paper
    /// answer is the first try, and no grade is set.
    #[tokio::test]
    async fn record_answers_rules() {
        let pool = open_in_memory().await.unwrap();
        let fx = fixture(&pool, "auto").await;
        let e = |l: &str, a: &str| keys::KeyEntry {
            problem_label: l.into(),
            answer: a.into(),
            require_lowest_terms: false,
        };
        keys::set(&pool, &fx.w.actor, &fx.textbook, &[e("4.3.1", "1/2"), e("4.3.2", "12"), e("4.3.3", "5")])
            .await
            .unwrap();
        // Eli typed only 4.3.3 (wrong) and photographed the rest.
        let d = answer(&pool, &fx, ["", "", "4"]).await;
        let id = d.submission.id.clone();
        let g = &fx.w.actor;
        // Not turned in yet.
        let r = record_answers(&pool, g, &id, &[rec(&fx, "4.3.1", "2/4")]).await;
        assert!(matches!(r, Err(CoreError::Conflict(_))), "{r:?}");
        submit(&pool, &fx.eli, &id).await.unwrap();
        assert_eq!(
            attempts(&pool, &fx).await,
            [
                ("4.3.1".into(), 1, "unchecked".into()),
                ("4.3.2".into(), 1, "unchecked".into()),
                ("4.3.3".into(), 1, "incorrect".into())
            ]
        );

        // Guardians only.
        let co = Actor { role: Role::Coteacher, ..g.clone() };
        assert!(matches!(
            record_answers(&pool, &co, &id, &[rec(&fx, "4.3.1", "1/2")]).await,
            Err(CoreError::Forbidden(_))
        ));
        assert!(matches!(
            record_answers(&pool, &fx.eli, &id, &[rec(&fx, "4.3.1", "1/2")]).await,
            Err(CoreError::Forbidden(_))
        ));
        // Nothing to record, an unknown problem, a blank or too-long answer, a problem twice.
        assert!(matches!(record_answers(&pool, g, &id, &[]).await, Err(CoreError::Invalid { .. })));
        let unknown = AnswerInput { item_id: "nope".into(), value: Some("1".into()) };
        let r = record_answers(&pool, g, &id, &[rec(&fx, "4.3.1", "1/2"), unknown]).await;
        assert!(matches!(&r, Err(CoreError::Invalid { field, .. }) if field == "answers[1].itemId"), "{r:?}");
        let r = record_answers(&pool, g, &id, &[rec(&fx, "4.3.1", "  ")]).await;
        assert!(matches!(&r, Err(CoreError::Invalid { field, .. }) if field == "answers[0].value"), "{r:?}");
        let r = record_answers(&pool, g, &id, &[rec(&fx, "4.3.1", &"9".repeat(41))]).await;
        assert!(matches!(r, Err(CoreError::Invalid { .. })), "{r:?}");
        let r = record_answers(&pool, g, &id, &[rec(&fx, "4.3.1", "1"), rec(&fx, "4.3.1", "2")]).await;
        assert!(matches!(r, Err(CoreError::Invalid { .. })), "{r:?}");
        // Never overwrites, and nothing is written when one answer is refused.
        let r = record_answers(&pool, g, &id, &[rec(&fx, "4.3.1", "1/2"), rec(&fx, "4.3.3", "5")]).await;
        assert!(matches!(&r, Err(CoreError::Conflict(m)) if m.contains("4.3.3")), "{r:?}");
        let now = get(&pool, g, &id).await.unwrap();
        assert!(
            now.answers
                .iter()
                .filter(|a| a.assignment_item_id == item(&fx, "4.3.1"))
                .all(|a| a.value.as_deref() == Some(""))
        );

        let done = record_answers(&pool, g, &id, &[rec(&fx, "4.3.1", " 2/4 "), rec(&fx, "4.3.2", "13")]).await.unwrap();
        let got = |label: &str| {
            let a = done.answers.iter().find(|a| a.assignment_item_id == item(&fx, label)).unwrap();
            (a.value.clone().unwrap_or_default(), a.auto_result.clone())
        };
        assert_eq!(got("4.3.1"), ("2/4".into(), "correct".into()));
        assert_eq!(got("4.3.2"), ("13".into(), "incorrect".into()));
        assert_eq!(got("4.3.3"), ("4".into(), "incorrect".into()));
        // Attempt 1 is updated in place: no second attempt.
        assert_eq!(
            attempts(&pool, &fx).await,
            [
                ("4.3.1".into(), 1, "correct".into()),
                ("4.3.2".into(), 1, "incorrect".into()),
                ("4.3.3".into(), 1, "incorrect".into())
            ]
        );
        // Still waiting for the guardian's grade, even though nothing is left unchecked.
        assert_eq!(done.submission.status, "submitted");
        assert!(grades::get(&pool, &fx.assignment.row.id).await.unwrap().is_none());
        // Recorded answers can't be recorded again.
        let r = record_answers(&pool, g, &id, &[rec(&fx, "4.3.1", "1/2")]).await;
        assert!(matches!(r, Err(CoreError::Conflict(_))), "{r:?}");
        // Another household's guardian can't reach it.
        let other = Actor { household_id: "other".into(), ..g.clone() };
        assert!(matches!(
            record_answers(&pool, &other, &id, &[rec(&fx, "4.3.1", "1/2")]).await,
            Err(CoreError::NotFound(_))
        ));
    }

    /// Work the parent grades is not checked against the key: the values are stored and the
    /// results and attempts stay as they were.
    #[tokio::test]
    async fn record_answers_in_parent_mode_only_stores_values() {
        let pool = open_in_memory().await.unwrap();
        let fx = fixture(&pool, "parent").await;
        let e = |l: &str, a: &str| keys::KeyEntry {
            problem_label: l.into(),
            answer: a.into(),
            require_lowest_terms: false,
        };
        keys::set(&pool, &fx.w.actor, &fx.textbook, &[e("4.3.1", "1/2")]).await.unwrap();
        let d = get_or_create_draft(&pool, &fx.eli, &fx.assignment.row.id).await.unwrap();
        submit(&pool, &fx.eli, &d.submission.id).await.unwrap();
        let done = record_answers(&pool, &fx.w.actor, &d.submission.id, &[rec(&fx, "4.3.1", "1/2")]).await.unwrap();
        let a = done.answers.iter().find(|a| a.assignment_item_id == item(&fx, "4.3.1")).unwrap();
        assert_eq!((a.value.as_deref(), a.auto_result.as_str()), (Some("1/2"), "unchecked"));
        assert!(attempts(&pool, &fx).await.is_empty(), "no attempts for work the parent grades");
        assert!(grades::get(&pool, &fx.assignment.row.id).await.unwrap().is_none());
    }

    /// S261: every auto-check is an attempt per problem; attempt 1 is first-try correctness.
    #[tokio::test]
    async fn auto_check_records_attempts_per_problem() {
        let pool = open_in_memory().await.unwrap();
        let fx = fixture(&pool, "auto").await;
        let e = |l: &str, a: &str| keys::KeyEntry {
            problem_label: l.into(),
            answer: a.into(),
            require_lowest_terms: false,
        };
        keys::set(&pool, &fx.w.actor, &fx.textbook, &[e("4.3.1", "1/2"), e("4.3.2", "12")]).await.unwrap();
        let d = answer(&pool, &fx, ["0.5", "13", "7"]).await;
        submit(&pool, &fx.eli, &d.submission.id).await.unwrap();
        return_for_revision(&pool, &fx.w.actor, &d.submission.id, "Look at 4.3.2 again").await.unwrap();
        answer(&pool, &fx, ["0.5", "12", "7"]).await;
        submit(&pool, &fx.eli, &d.submission.id).await.unwrap();
        let rows: Vec<(String, i64, String, bool)> = sqlx::query_as(
            "SELECT i.label, a.attempt_no, a.result, a.assisted FROM item_attempt a JOIN assignment_item i ON i.id=a.assignment_item_id
             WHERE a.student_id=? ORDER BY i.label, a.attempt_no",
        )
        .bind(&fx.w.eli)
        .fetch_all(&pool)
        .await
        .unwrap();
        let rows: Vec<(&str, i64, &str, bool)> =
            rows.iter().map(|(l, n, r, s)| (l.as_str(), *n, r.as_str(), *s)).collect();
        assert_eq!(
            rows,
            [
                ("4.3.1", 1, "correct", false),
                ("4.3.1", 2, "correct", false),
                ("4.3.2", 1, "incorrect", false),
                ("4.3.2", 2, "correct", false),
                ("4.3.3", 1, "unchecked", false),
                ("4.3.3", 2, "unchecked", false),
            ]
        );
    }

    /// A hint the hint tutor showed `student` for problem `label` of the fixture's assignment at
    /// `at` (each in its own session, as the tutor keeps them).
    async fn hint(pool: &Pool, fx: &Fx, student: &str, label: &str, at: &str) {
        let session = new_id();
        sqlx::query(
            "INSERT INTO tutor_session (id, student_id, assignment_id, feature_key, started_at) VALUES (?,?,?,'hint_tutor',?)",
        )
        .bind(&session)
        .bind(student)
        .bind(&fx.assignment.row.id)
        .bind(at)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO tutor_hint (id, session_id, student_id, assignment_id, problem_label, assignment_item_id, at)
             VALUES (?,?,?,?,?,?,?)",
        )
        .bind(new_id())
        .bind(&session)
        .bind(student)
        .bind(&fx.assignment.row.id)
        .bind(label)
        .bind(item(fx, label))
        .bind(at)
        .execute(pool)
        .await
        .unwrap();
    }

    /// (label, attempt, assisted) for Eli.
    async fn assisted_rows(pool: &Pool, fx: &Fx) -> Vec<(String, i64, bool)> {
        sqlx::query_as(
            "SELECT i.label, a.attempt_no, a.assisted FROM item_attempt a JOIN assignment_item i ON i.id=a.assignment_item_id
             WHERE a.student_id=? ORDER BY i.label, a.attempt_no",
        )
        .bind(&fx.w.eli)
        .fetch_all(pool)
        .await
        .unwrap()
    }

    fn ago(minutes: i64) -> String {
        crate::time::format_iso(crate::time::now_utc() - chrono::Duration::minutes(minutes))
    }

    fn key_entries(entries: &[(&str, &str)]) -> Vec<keys::KeyEntry> {
        entries
            .iter()
            .map(|(l, a)| keys::KeyEntry {
                problem_label: (*l).into(),
                answer: (*a).into(),
                require_lowest_terms: false,
            })
            .collect()
    }

    /// S354: an attempt is assisted when a hint for that problem was shown to that student before
    /// it; a problem without hints, or with only a sibling's hint, is not.
    #[tokio::test]
    async fn attempt_after_a_hint_is_assisted() {
        let pool = open_in_memory().await.unwrap();
        let fx = fixture(&pool, "auto").await;
        keys::set(&pool, &fx.w.actor, &fx.textbook, &key_entries(&[("4.3.1", "1/2"), ("4.3.2", "12")])).await.unwrap();
        hint(&pool, &fx, &fx.w.eli, "4.3.1", &ago(10)).await;
        hint(&pool, &fx, &fx.w.june, "4.3.2", &ago(10)).await;
        let d = answer(&pool, &fx, ["1/2", "12", "7"]).await;
        submit(&pool, &fx.eli, &d.submission.id).await.unwrap();
        assert_eq!(
            assisted_rows(&pool, &fx).await,
            [("4.3.1".into(), 1, true), ("4.3.2".into(), 1, false), ("4.3.3".into(), 1, false)]
        );
    }

    /// Eli's attempts so far are moved an hour back (as if turned in then).
    async fn turned_in_an_hour_ago(pool: &Pool, fx: &Fx) {
        sqlx::query("UPDATE item_attempt SET at=? WHERE student_id=?")
            .bind(ago(60))
            .bind(&fx.w.eli)
            .execute(pool)
            .await
            .unwrap();
    }

    /// S354: a hint shown after an attempt doesn't make that attempt assisted, only a later one;
    /// recording a paper answer for attempt 1 ignores a hint made after the turn-in.
    #[tokio::test]
    async fn hint_after_the_attempt_does_not_count() {
        let pool = open_in_memory().await.unwrap();
        let fx = fixture(&pool, "auto").await;
        keys::set(&pool, &fx.w.actor, &fx.textbook, &key_entries(&[("4.3.1", "1/2"), ("4.3.2", "12"), ("4.3.3", "5")]))
            .await
            .unwrap();
        // Turned in an hour ago (4.3.1 left blank, on paper); hints for 4.3.1 and 4.3.2 came after.
        let d = answer(&pool, &fx, ["", "13", "4"]).await;
        let id = d.submission.id.clone();
        submit(&pool, &fx.eli, &id).await.unwrap();
        turned_in_an_hour_ago(&pool, &fx).await;
        hint(&pool, &fx, &fx.w.eli, "4.3.1", &ago(30)).await;
        hint(&pool, &fx, &fx.w.eli, "4.3.2", &ago(30)).await;
        record_answers(&pool, &fx.w.actor, &id, &[rec(&fx, "4.3.1", "1/2")]).await.unwrap();
        assert_eq!(
            assisted_rows(&pool, &fx).await,
            [("4.3.1".into(), 1, false), ("4.3.2".into(), 1, false), ("4.3.3".into(), 1, false)]
        );
        // Returned and done again now: the second attempts after those hints are assisted.
        return_for_revision(&pool, &fx.w.actor, &id, "Try 4.3.2 again").await.unwrap();
        answer(&pool, &fx, ["1/2", "12", "5"]).await;
        submit(&pool, &fx.eli, &id).await.unwrap();
        assert_eq!(
            assisted_rows(&pool, &fx).await,
            [
                ("4.3.1".into(), 1, false),
                ("4.3.1".into(), 2, true),
                ("4.3.2".into(), 1, false),
                ("4.3.2".into(), 2, true),
                ("4.3.3".into(), 1, false),
                ("4.3.3".into(), 2, false),
            ]
        );
    }

    /// S354: recording a paper answer for attempt 1 counts a hint shown before the turn-in.
    #[tokio::test]
    async fn recorded_paper_answer_counts_an_earlier_hint() {
        let pool = open_in_memory().await.unwrap();
        let fx = fixture(&pool, "auto").await;
        keys::set(&pool, &fx.w.actor, &fx.textbook, &key_entries(&[("4.3.1", "1/2"), ("4.3.2", "12")])).await.unwrap();
        let d = answer(&pool, &fx, ["", "", "4"]).await;
        submit(&pool, &fx.eli, &d.submission.id).await.unwrap();
        turned_in_an_hour_ago(&pool, &fx).await;
        // A hint dated before the turn-in, and one after.
        hint(&pool, &fx, &fx.w.eli, "4.3.1", &ago(90)).await;
        hint(&pool, &fx, &fx.w.eli, "4.3.2", &ago(30)).await;
        record_answers(&pool, &fx.w.actor, &d.submission.id, &[rec(&fx, "4.3.1", "1/2"), rec(&fx, "4.3.2", "12")])
            .await
            .unwrap();
        assert_eq!(
            assisted_rows(&pool, &fx).await,
            [("4.3.1".into(), 1, true), ("4.3.2".into(), 1, false), ("4.3.3".into(), 1, false)]
        );
    }

    /// S337: the wrong answers in a section are the student's own incorrect values (labels, never
    /// problem text), newest first; correct answers are only counted (their values are the key);
    /// drafts don't count; scoped to the household and the student.
    #[tokio::test]
    async fn wrong_in_section_returns_wrong_values_and_counts_right_ones() {
        let pool = open_in_memory().await.unwrap();
        let fx = fixture(&pool, "auto").await;
        let node = fx.assignment.row.structure_node_id.clone().unwrap();
        let e = |l: &str, a: &str| keys::KeyEntry {
            problem_label: l.into(),
            answer: a.into(),
            require_lowest_terms: false,
        };
        keys::set(&pool, &fx.w.actor, &fx.textbook, &[e("4.3.1", "1/2"), e("4.3.2", "12"), e("4.3.3", "3")])
            .await
            .unwrap();
        let d = answer(&pool, &fx, ["0.5", "13", "4"]).await;
        let none = wrong_in_section(&pool, &fx.w.actor, &fx.w.eli, &node, 30).await.unwrap();
        assert_eq!((none.label.as_str(), none.correct, none.wrong.len()), ("4.3", 0, 0), "a draft doesn't count");

        submit(&pool, &fx.eli, &d.submission.id).await.unwrap();
        let w = wrong_in_section(&pool, &fx.w.actor, &fx.w.eli, &node, 30).await.unwrap();
        assert_eq!((w.label.as_str(), w.correct), ("4.3", 1));
        let got: Vec<(&str, &str)> = w.wrong.iter().map(|x| (x.problem.as_str(), x.given.as_str())).collect();
        assert_eq!(got, [("4.3.2", "13"), ("4.3.3", "4")]);
        assert!(w.wrong.iter().all(|x| x.on.is_some()));
        assert_eq!(wrong_in_section(&pool, &fx.w.actor, &fx.w.eli, &node, 1).await.unwrap().wrong.len(), 1);
        // The student sees their own; a sibling can't; another household's section is NotFound.
        assert_eq!(wrong_in_section(&pool, &fx.eli, &fx.w.eli, &node, 30).await.unwrap(), w);
        let june = Actor { student_id: Some(fx.w.june.clone()), ..fx.eli.clone() };
        assert!(matches!(wrong_in_section(&pool, &june, &fx.w.eli, &node, 30).await, Err(CoreError::Forbidden(_))));
        let other = Actor { household_id: "elsewhere".into(), ..fx.w.actor.clone() };
        assert!(matches!(wrong_in_section(&pool, &other, &fx.w.eli, &node, 30).await, Err(CoreError::NotFound(_))));
        // Another student's section reads as no work.
        let june_work = wrong_in_section(&pool, &fx.w.actor, &fx.w.june, &node, 30).await.unwrap();
        assert_eq!((june_work.correct, june_work.wrong.len()), (0, 0));

        // The guardian fixes 4.3.2's key to "13" after the work was turned in and removes 4.3.3's:
        // "13" now equals the key, so it is counted as right and never returned (it is the key's
        // value), and 4.3.3's answer can no longer be called wrong, so it is left out.
        keys::set(&pool, &fx.w.actor, &fx.textbook, &[e("4.3.2", "13"), e("4.3.3", "")]).await.unwrap();
        let now = wrong_in_section(&pool, &fx.w.actor, &fx.w.eli, &node, 30).await.unwrap();
        assert_eq!((now.correct, now.wrong), (2, vec![]));
    }
}
