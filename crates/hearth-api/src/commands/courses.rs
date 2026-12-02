//! course.*, subject.*, unit.*, lesson.*, assignment.* (manual), rubric.*, grade.set, gradebook.course.

use hearth_core::assignments::{self, AssignmentInput, ListFilter};
use hearth_core::auth::Actor;
use hearth_core::courses::{self, CourseInput, SubjectInput};
use hearth_core::grading::rubrics::{self, RubricInput};
use hearth_core::grading::store::{self, GradeInput};
use hearth_core::lessons::{self, LessonInput, LessonPatch};
use hearth_core::{CoreError, CoreResult, students};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::registry::{Ctx, MinRole, Registry, ok, parse};

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct StudentFilter {
    student_id: Option<String>,
    course_id: Option<String>,
}

/// Students are always pinned to their own id; adults may filter.
fn own_student(actor: &Actor, requested: Option<String>) -> CoreResult<Option<String>> {
    if actor.is_student() {
        if let Some(r) = &requested {
            actor.require_student_scope(r)?;
        }
        return Ok(actor.student_id.clone());
    }
    Ok(requested)
}

async fn course_list(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let f: StudentFilter = parse(v)?;
    let sid = own_student(&actor, f.student_id)?;
    let mut list = courses::list(ctx.pool(), &actor.household_id, sid.as_deref()).await?;
    if actor.is_student() {
        // A shared course must not reveal who else is enrolled, or a sibling's textbook.
        let me = actor.student_id.clone().unwrap_or_default();
        for c in &mut list {
            c.student_ids.retain(|s| *s == me);
            if let Some(tb) = c.row.textbook_id.clone() {
                let owner: Option<String> = sqlx::query_scalar("SELECT student_id FROM textbook WHERE id=?")
                    .bind(&tb)
                    .fetch_optional(ctx.pool())
                    .await?;
                if owner.as_deref() != Some(me.as_str()) {
                    c.row.textbook_id = None;
                }
            }
        }
    }
    ok(list)
}

async fn course_create(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(courses::create(ctx.pool(), &actor, parse::<CourseInput>(v)?).await?)
}

/// A course with its description, syllabus and materials, for the course dialog (guardians only).
async fn course_get(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: IdReq = parse(v)?;
    ok(courses::get(ctx.pool(), &actor, &r.id).await?)
}

#[derive(Deserialize)]
struct CourseUpdate {
    id: String,
    #[serde(flatten)]
    course: CourseInput,
}

async fn course_update(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: CourseUpdate = parse(v)?;
    ok(courses::update(ctx.pool(), &actor, &r.id, r.course).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EnrollReq {
    id: String,
    student_ids: Vec<String>,
}

async fn course_enroll(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: EnrollReq = parse(v)?;
    ok(courses::enroll(ctx.pool(), &actor, &r.id, &r.student_ids).await?)
}

async fn subject_list(ctx: Ctx, _v: Value) -> CoreResult<Value> {
    ok(courses::list_subjects(ctx.pool(), &ctx.actor()?.household_id).await?)
}

async fn subject_create(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(courses::create_subject(ctx.pool(), &actor, parse::<SubjectInput>(v)?).await?)
}

#[derive(Deserialize)]
struct SubjectUpdate {
    id: String,
    #[serde(flatten)]
    subject: SubjectInput,
}

async fn subject_update(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: SubjectUpdate = parse(v)?;
    ok(courses::update_subject(ctx.pool(), &actor, &r.id, r.subject).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UnitReq {
    course_id: String,
    title: Option<String>,
}

async fn unit_list(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: UnitReq = parse(v)?;
    ok(lessons::list_units(ctx.pool(), &ctx.actor()?.household_id, &r.course_id).await?)
}

async fn unit_create(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: UnitReq = parse(v)?;
    ok(lessons::create_unit(ctx.pool(), &actor, &r.course_id, r.title.as_deref().unwrap_or("")).await?)
}

async fn lesson_list(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let f: StudentFilter = parse(v)?;
    let sid = own_student(&actor, f.student_id)?;
    ok(lessons::list(ctx.pool(), &actor.household_id, sid.as_deref(), f.course_id.as_deref()).await?)
}

async fn lesson_create(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(lessons::create(ctx.pool(), &actor, parse::<LessonInput>(v)?).await?)
}

#[derive(Deserialize)]
struct LessonUpdate {
    id: String,
    #[serde(flatten)]
    patch: LessonPatch,
}

async fn lesson_update(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: LessonUpdate = parse(v)?;
    ok(lessons::update(ctx.pool(), &actor, &r.id, r.patch).await?)
}

#[derive(Deserialize)]
struct StatusReq {
    id: String,
    status: String,
}

async fn lesson_set_status(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: StatusReq = parse(v)?;
    ok(lessons::set_status(ctx.pool(), &actor, &r.id, &r.status).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BoardReq {
    student_id: String,
    course_id: Option<String>,
}

async fn lesson_board(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: BoardReq = parse(v)?;
    actor.require_student_scope(&r.student_id)?;
    ok(lessons::board(ctx.pool(), &actor.household_id, &r.student_id, r.course_id.as_deref()).await?)
}

async fn assignment_list(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let mut f: ListFilter = parse(v)?;
    f.student_id = own_student(&actor, f.student_id)?;
    ok(assignments::list(ctx.pool(), &actor.household_id, &f).await?)
}

#[derive(Deserialize)]
struct IdReq {
    id: String,
}

async fn assignment_get(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: IdReq = parse(v)?;
    let a = assignments::get(ctx.pool(), &actor.household_id, &r.id).await?;
    actor.require_student_scope(&a.row.student_id)?;
    ok(a)
}

async fn assignment_create(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(assignments::create(ctx.pool(), &actor, parse::<AssignmentInput>(v)?).await?)
}

#[derive(Deserialize)]
struct AssignmentUpdate {
    id: String,
    #[serde(flatten)]
    a: AssignmentInput,
}

async fn assignment_update(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: AssignmentUpdate = parse(v)?;
    ok(assignments::update(ctx.pool(), &actor, &r.id, r.a).await?)
}

async fn assignment_delete(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: IdReq = parse(v)?;
    assignments::delete(ctx.pool(), &actor, &r.id).await?;
    ok(json!({ "ok": true }))
}

async fn grade_set(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(store::set(ctx.pool(), &actor, parse::<GradeInput>(v)?).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GradebookReq {
    course_id: String,
    student_id: String,
}

async fn gradebook_course(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: GradebookReq = parse(v)?;
    actor.require_student_scope(&r.student_id)?;
    if actor.is_student() && !students::get(ctx.pool(), &r.student_id).await?.can_see_grades {
        return Err(CoreError::forbidden("Grades are hidden for now"));
    }
    ok(store::gradebook(ctx.pool(), &actor.household_id, &r.course_id, &r.student_id).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReportCardReq {
    student_id: String,
    term_id: Option<String>,
}

/// A report card PDF for one student and term, base64-encoded.
async fn report_card(ctx: Ctx, v: Value) -> CoreResult<Value> {
    use base64::Engine;
    let actor = ctx.actor()?.clone();
    let r: ReportCardReq = parse(v)?;
    let hh = hearth_core::household::get(ctx.pool(), &actor.household_id).await?;
    let today = hearth_core::time::today(hh.tz());
    let bytes =
        hearth_core::grading::report_card::build(ctx.pool(), &actor, &r.student_id, r.term_id.as_deref(), today)
            .await?;
    let s = students::get(ctx.pool(), &r.student_id).await?;
    ok(serde_json::json!({
        "fileName": format!("{}-report-card.pdf", s.display_name.to_lowercase().replace(' ', "-")),
        "mime": "application/pdf",
        "dataBase64": base64::engine::general_purpose::STANDARD.encode(bytes),
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AttendanceReq {
    student_id: String,
    from: Option<String>,
    to: Option<String>,
}

/// Days and hours from done blocks; defaults to the current term up to today.
async fn attendance_summary(ctx: Ctx, v: Value) -> CoreResult<Value> {
    use hearth_core::time::parse_date;
    let actor = ctx.actor()?.clone();
    let r: AttendanceReq = parse(v)?;
    students::get_in(ctx.pool(), &actor, &r.student_id).await?;
    let hh = hearth_core::household::get(ctx.pool(), &actor.household_id).await?;
    let today = hearth_core::time::today(hh.tz());
    let terms = hearth_core::terms::list(ctx.pool(), &actor.household_id).await?;
    let current = terms.iter().find(|t| {
        t.term.start_date.as_str() <= today.to_string().as_str()
            && t.term.end_date.as_str() >= today.to_string().as_str()
    });
    let from = match &r.from {
        Some(d) => parse_date(d)?,
        None => {
            current.map(|t| parse_date(&t.term.start_date)).transpose()?.unwrap_or(today - chrono::Duration::days(120))
        }
    };
    let to = match &r.to {
        Some(d) => parse_date(d)?,
        None => today,
    };
    ok(hearth_core::attendance::summary(ctx.pool(), &actor.household_id, hh.tz(), &r.student_id, from, to).await?)
}

// ---- Rubrics (S330): reusable, attached to assignments; never a grade ----

/// The household's rubrics (adults: a co-teacher grades with them too).
async fn rubric_list(ctx: Ctx, _v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(rubrics::list(ctx.pool(), &actor.household_id).await?)
}

async fn rubric_save(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    ok(rubrics::save(ctx.pool(), &actor, parse::<RubricInput>(v)?).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AttachReq {
    assignment_id: String,
    rubric_id: Option<String>,
}

async fn rubric_attach(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let r: AttachReq = parse(v)?;
    rubrics::attach(ctx.pool(), &actor, &r.assignment_id, r.rubric_id.as_deref()).await?;
    ok(assignments::get(ctx.pool(), &actor.household_id, &r.assignment_id).await?)
}

pub fn register(r: &mut Registry) {
    r.add("attendance.summary", MinRole::Adult, attendance_summary);
    r.add("grade.reportCard", MinRole::Adult, report_card);
    r.add("course.list", MinRole::Member, course_list);
    r.add("course.get", MinRole::Guardian, course_get);
    r.add("course.create", MinRole::Guardian, course_create);
    r.add("course.update", MinRole::Guardian, course_update);
    r.add("course.enroll", MinRole::Guardian, course_enroll);
    r.add("subject.list", MinRole::Adult, subject_list);
    r.add("subject.create", MinRole::Guardian, subject_create);
    r.add("subject.update", MinRole::Guardian, subject_update);
    r.add("unit.list", MinRole::Adult, unit_list);
    r.add("unit.create", MinRole::Guardian, unit_create);
    r.add("lesson.list", MinRole::Member, lesson_list);
    r.add("lesson.create", MinRole::Guardian, lesson_create);
    r.add("lesson.update", MinRole::Guardian, lesson_update);
    r.add("lesson.setStatus", MinRole::Adult, lesson_set_status);
    r.add("lesson.board", MinRole::Member, lesson_board);
    r.add("assignment.list", MinRole::Member, assignment_list);
    r.add("assignment.get", MinRole::Member, assignment_get);
    r.add("assignment.create", MinRole::Guardian, assignment_create);
    r.add("assignment.update", MinRole::Guardian, assignment_update);
    r.add("assignment.delete", MinRole::Guardian, assignment_delete);
    r.add("rubric.list", MinRole::Adult, rubric_list);
    r.add("rubric.save", MinRole::Guardian, rubric_save);
    r.add("rubric.attach", MinRole::Guardian, rubric_attach);
    r.add("grade.set", MinRole::Adult, grade_set);
    r.add("gradebook.course", MinRole::Member, gradebook_course);
}
