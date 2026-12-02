//! Test harness: a set-up household with two students (Eli, June) and helpers to call any
//! command as the guardian, a co-teacher, or a student.

use std::sync::Arc;

use hearth_core::auth::{Actor, Role};
use hearth_core::{CoreResult, students};
use serde_json::Value;

use crate::{App, Ctx, Registry};

/// The syllabus text on the Kit's Math 5 (a guardian-only record text, COLLEGE_PREP §3.2).
pub const MATH5_SYLLABUS: &str = "Kit syllabus for Math 5: ratios, rates and percent";

/// Eli's own goals (COLLEGE_PREP §5), saved by Eli: student-written text that only he and the
/// guardian may read.
pub const ELI_GOAL_COLLEGES: &str = "Kit goal: a college with a robotics team";
pub const ELI_GOAL_AFTER_SCHOOL: &str = "Kit goal: fix cars like Grandpa";

/// The Kit's college target for Eli: its name and where the guardian found it.
pub const KIT_TARGET_NAME: &str = "Sample State University";
pub const KIT_TARGET_SOURCE: &str = "https://admissions.example.edu/homeschool";

pub struct Kit {
    pub app: Arc<App>,
    pub registry: Registry,
    pub guardian: Actor,
    pub coteacher: Actor,
    pub eli: String,
    pub june: String,
    pub student_users: Vec<(String, String)>,
    /// Fixture blocks on Tue 2026-11-10: Eli's Math, June's Phonics, a together Read-aloud.
    pub eli_block: String,
    pub june_block: String,
    /// Math 5 (Eli and June enrolled), one unit, a lesson and an assignment for Eli.
    pub course: String,
    pub unit: String,
    pub eli_lesson: String,
    pub eli_assignment: String,
    /// Eli's textbook (with a quick-entry structure) and a reading-log entry.
    pub eli_textbook: String,
    pub eli_node: String,
    pub eli_reading: String,
    pub book: String,
    /// Eli's draft submission for `eli_assignment`.
    pub eli_submission: String,
    /// A photo on Eli's submission.
    pub eli_attachment: String,
    /// Eli's high-school transcript line (Algebra I, a past course) and `tiny.pdf` attached to it.
    pub eli_line: String,
    pub eli_line_file: String,
    /// Eli's college target (an area row, a course row and a test row), its Math area row
    /// (`eli_req`, which his line counts toward) and Math 5 linked to its course row.
    pub eli_target: String,
    pub eli_req: String,
    /// A narration check on Eli's reading entry.
    pub eli_check: String,
    /// An assessment attempt (fixture pack) assigned to Eli.
    pub eli_attempt: String,
    /// The first item (4.3.1) of `eli_assignment`.
    pub eli_item1: String,
    /// A hint-tutor session of Eli's on `eli_assignment` today, and one of June's (no assignment):
    /// a student turn and Hearth's safe hint in place of a blocked reply ("The answer is 3/4.",
    /// withheld for the guardian).
    pub eli_tutor: String,
    pub june_tutor: String,
}

/// A helper session made directly (the Kit's `eli_tutor` / `june_tutor`).
async fn tutor_session(
    pool: &hearth_core::db::Pool,
    household_id: &str,
    student_id: &str,
    assignment_id: Option<&str>,
    item: Option<(&str, &str)>,
) -> String {
    let now = chrono::Utc::now();
    let tz = hearth_core::household::get(pool, household_id).await.unwrap().tz();
    let at = hearth_core::time::format_iso(now);
    let mut asked = serde_json::json!({ "n": 1, "who": "student", "text": "Is it 3/4?", "at": at });
    let mut reply = serde_json::json!({ "n": 2, "who": "helper", "text": "Let's slow down. What is the problem asking you to find?",
        "at": at, "source": "hearth", "flag": "answer" });
    if let Some((id, label)) = item {
        for t in [&mut asked, &mut reply] {
            t["itemId"] = serde_json::json!(id);
            t["itemLabel"] = serde_json::json!(label);
        }
    }
    let id = hearth_core::ids::new_id();
    sqlx::query(
        "INSERT INTO tutor_session (id, student_id, assignment_id, feature_key, started_at, on_date, last_at, transcript_json,
           withheld_json, blocked) VALUES (?,?,?,'hint_tutor',?,?,?,?,?,1)",
    )
    .bind(&id)
    .bind(student_id)
    .bind(assignment_id)
    .bind(&at)
    .bind(hearth_core::time::format_date(hearth_core::time::local_date(now, tz)))
    .bind(&at)
    .bind(serde_json::json!([asked, reply]).to_string())
    .bind(serde_json::json!([{ "n": 2, "reason": "answer", "text": "The answer is 3/4." }]).to_string())
    .execute(pool)
    .await
    .unwrap();
    id
}

/// The Kit's college target for Eli (COLLEGE_PREP §7.2): an area row, a course row and a test row,
/// his line linked to the area row and Math 5 to the course row. Returns (target, area row).
async fn kit_target(
    pool: &hearth_core::db::Pool,
    guardian: &Actor,
    eli: &str,
    eli_line: &str,
    course: &str,
) -> (String, String) {
    use hearth_core::college::{self, LinkInput, RequirementInput, SaveInput, TargetInput};
    let tz = hearth_core::household::get(pool, &guardian.household_id).await.unwrap().tz();
    let today = hearth_core::time::today(tz);
    let row = |kind: &str, label: &str, policy: Option<&str>| RequirementInput {
        kind: kind.into(),
        label: label.into(),
        policy: policy.map(Into::into),
        ..Default::default()
    };
    let saved = college::save(
        pool,
        guardian,
        SaveInput {
            target: TargetInput {
                student_id: eli.into(),
                name: KIT_TARGET_NAME.into(),
                entry_term: "Fall 2033".into(),
                source_url: KIT_TARGET_SOURCE.into(),
                checked_on: hearth_core::time::format_date(today),
                ..Default::default()
            },
            requirements: vec![
                RequirementInput {
                    kind: "area".into(),
                    area: Some("mathematics".into()),
                    required_units: Some(4.0),
                    ..Default::default()
                },
                row("course", "Algebra I", Some("required")),
                row("test", "SAT or ACT", Some("required")),
            ],
        },
        today,
    )
    .await
    .unwrap();
    let (area, course_row) = (saved.requirements[0].id.clone(), saved.requirements[1].id.clone());
    let link = |requirement_id: String| LinkInput { requirement_id, ..Default::default() };
    college::link(pool, guardian, LinkInput { transcript_entry_id: Some(eli_line.into()), ..link(area.clone()) })
        .await
        .unwrap();
    college::link(pool, guardian, LinkInput { course_id: Some(course.into()), ..link(course_row) }).await.unwrap();
    (saved.target.id, area)
}

/// Call `command` on `registry` as `actor` (None = signed out).
pub async fn call(
    registry: &Registry,
    app: &Arc<App>,
    actor: Option<&Actor>,
    command: &str,
    payload: Value,
) -> CoreResult<Value> {
    registry.call(Ctx::new(app.clone(), actor.cloned(), None), command, payload).await
}

impl Kit {
    pub async fn new() -> Self {
        Self::with_config(|_| {}).await
    }

    pub async fn with_config(edit: impl FnOnce(&mut hearth_core::config::Config)) -> Self {
        let app = App::in_memory_with(edit).await;
        let registry = crate::registry();
        let (h, g) = hearth_core::auth::users::setup_guardian(
            &app.pool,
            hearth_core::auth::users::SetupGuardian {
                guardian_name: "Nick".into(),
                login: "nick".into(),
                password: "a long password".into(),
                household_name: "Demo Homeschool".into(),
                jurisdiction_id: "US-TX".into(),
                timezone: "America/Chicago".into(),
            },
        )
        .await
        .unwrap();
        let guardian = g.actor().unwrap();
        let new = |n: &str, b: &str| students::NewStudent {
            display_name: n.into(),
            birthdate: b.into(),
            ..Default::default()
        };
        let eli = students::create(&app.pool, &guardian, new("Eli", "2015-09-01")).await.unwrap().id;
        let june = students::create(&app.pool, &guardian, new("June", "2020-03-01")).await.unwrap().id;
        for (sid, pin) in [(&eli, "1111"), (&june, "2222")] {
            hearth_core::auth::users::set_student_pin(&app.pool, &guardian, sid, pin).await.unwrap();
        }
        sqlx::query("INSERT INTO app_user (id,household_id,role,display_name,login,created_at,updated_at) VALUES ('coteacher',?,'coteacher','Co','co','x','x')")
            .bind(&h.id)
            .execute(&app.pool)
            .await
            .unwrap();
        let coteacher =
            Actor { user_id: "coteacher".into(), role: Role::Coteacher, household_id: h.id.clone(), student_id: None };
        let mut student_users = Vec::new();
        for sid in [&eli, &june] {
            let u = hearth_core::auth::users::student_user(&app.pool, sid).await.unwrap().unwrap();
            student_users.push((sid.clone(), u.id));
        }
        let block = |title: &str, cat: String, start: &str, lanes: Vec<String>, together: bool| {
            hearth_core::scheduler::blocks::NewBlock {
                title: title.into(),
                category_id: cat,
                start_at: start.into(),
                duration_min: 45,
                student_ids: lanes,
                together,
                ..Default::default()
            }
        };
        let cat = |key: String| {
            let pool = app.pool.clone();
            let hid = h.id.clone();
            async move { hearth_core::categories::by_key(&pool, &hid, &key).await.unwrap().id }
        };
        let c_eli = cat(hearth_core::categories::student_key(&eli)).await;
        let c_june = cat(hearth_core::categories::student_key(&june)).await;
        let c_tog = cat("together".into()).await;
        let mk = |b: hearth_core::scheduler::blocks::NewBlock| {
            let pool = app.pool.clone();
            let hid = h.id.clone();
            async move { hearth_core::scheduler::blocks::insert(&pool, &hid, &b).await }
        };
        let eli_block =
            mk(block("Math", c_eli, "2026-11-10T15:00:00Z", vec![eli.clone()], false)).await.unwrap().row.id;
        let june_block =
            mk(block("Phonics", c_june, "2026-11-10T16:00:00Z", vec![june.clone()], false)).await.unwrap().row.id;
        mk(block("Read-aloud", c_tog, "2026-11-10T14:00:00Z", vec![], true)).await.unwrap();
        let course = hearth_core::courses::create(
            &app.pool,
            &guardian,
            hearth_core::courses::CourseInput {
                title: "Math 5".into(),
                grading_scheme: "points".into(),
                student_ids: vec![eli.clone(), june.clone()],
                syllabus: Some(MATH5_SYLLABUS.into()),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .row
        .id;
        let unit = hearth_core::lessons::create_unit(&app.pool, &guardian, &course, "Ratios").await.unwrap().id;
        let eli_lesson = hearth_core::lessons::create(
            &app.pool,
            &guardian,
            hearth_core::lessons::LessonInput {
                unit_id: unit.clone(),
                title: "4.1".into(),
                student_id: Some(eli.clone()),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .id;
        let eli_assignment = hearth_core::assignments::create(
            &app.pool,
            &guardian,
            hearth_core::assignments::AssignmentInput {
                course_id: course.clone(),
                student_id: eli.clone(),
                title: "Section 4.3".into(),
                answer_mode: Some("answer".into()),
                points_possible: Some(6.0),
                items: (1..=6)
                    .map(|n| hearth_core::assignments::ItemInput { label: format!("4.3.{n}"), ..Default::default() })
                    .collect(),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .row
        .id;
        use hearth_core::books;
        let tb = books::textbooks::add(
            &app.pool,
            &guardian,
            books::textbooks::TextbookInput {
                book: Some(books::BookInput {
                    title: "Sample Math 5".into(),
                    kind: "textbook".into(),
                    ..Default::default()
                }),
                student_id: eli.clone(),
                course_id: Some(course.clone()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let eli_textbook = tb.row.id.clone();
        let tree = books::structure::quick_entry(
            &app.pool,
            &guardian,
            books::structure::QuickEntry {
                textbook_id: eli_textbook.clone(),
                chapters: 1,
                sections_per_chapter: vec![2],
                exercises_per_section: vec![6],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let eli_node = tree[0].children[0].node.id.clone();
        let book = books::create(
            &app.pool,
            &guardian,
            books::BookInput { title: "Treasure Island".into(), kind: "reading".into(), ..Default::default() },
        )
        .await
        .unwrap()
        .id;
        let eli_reading = books::reading::start(
            &app.pool,
            &guardian,
            books::reading::StartInput {
                student_id: eli.clone(),
                book_id: book.clone(),
                started_on: "2026-11-01".into(),
                read_together: false,
            },
        )
        .await
        .unwrap()
        .id;
        let eli_submission = hearth_core::submissions::get_or_create_draft(&app.pool, &guardian, &eli_assignment)
            .await
            .unwrap()
            .submission
            .id;
        let png = include_bytes!("../../../fixtures/uploads/tiny.png");
        let eli_attachment = hearth_core::attachments::create(
            &app.pool,
            &app.blobs,
            &guardian,
            "submission",
            &eli_submission,
            png,
            Some("image/png"),
            Some("page.png"),
        )
        .await
        .unwrap()
        .id;
        use hearth_core::grading::transcript;
        let eli_line = transcript::upsert(
            &app.pool,
            &guardian,
            transcript::EntryInput {
                student_id: eli.clone(),
                school_year: "2025–26".into(),
                title: "Algebra I".into(),
                final_grade: "A".into(),
                credits: 1.0,
                area: Some(Some("mathematics".into())),
                counts_for_hs: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .id;
        let eli_line_file = hearth_core::attachments::create(
            &app.pool,
            &app.blobs,
            &guardian,
            "transcript_entry",
            &eli_line,
            include_bytes!("../../../fixtures/uploads/tiny.pdf"),
            Some("application/pdf"),
            Some("algebra-syllabus.pdf"),
        )
        .await
        .unwrap()
        .id;
        let (eli_target, eli_req) = kit_target(&app.pool, &guardian, &eli, &eli_line, &course).await;
        // Eli's goals, saved by Eli himself (S383).
        let eli_user = student_users.iter().find(|(s, _)| s == &eli).map(|(_, u)| u.clone()).unwrap();
        hearth_core::goals::set_mine(
            &app.pool,
            &Actor {
                user_id: eli_user,
                role: Role::Student,
                household_id: h.id.clone(),
                student_id: Some(eli.clone()),
            },
            hearth_core::goals::GoalInput {
                colleges: ELI_GOAL_COLLEGES.into(),
                after_school: ELI_GOAL_AFTER_SCHOOL.into(),
            },
        )
        .await
        .unwrap();
        let eli_check = hearth_core::books::checks::add(
            &app.pool,
            &guardian,
            hearth_core::books::checks::CheckInput {
                entry_id: eli_reading.clone(),
                kind: "narration_text".into(),
                prompt: None,
                submission_id: None,
            },
        )
        .await
        .unwrap()
        .id;
        let pack = hearth_core::assessment::pack::load_dir(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/assessment/math-sample"),
        )
        .unwrap();
        let asm = hearth_core::assessment::engine::install(&app.pool, &guardian, &pack, None).await.unwrap();
        let eli_attempt =
            hearth_core::assessment::engine::assign(&app.pool, &guardian, &asm.id, &eli).await.unwrap().id;
        let eli_item1: String =
            sqlx::query_scalar("SELECT id FROM assignment_item WHERE assignment_id=? ORDER BY position LIMIT 1")
                .bind(&eli_assignment)
                .fetch_one(&app.pool)
                .await
                .unwrap();
        let eli_tutor = tutor_session(&app.pool, &h.id, &eli, Some(&eli_assignment), Some((&eli_item1, "4.3.1"))).await;
        let june_tutor = tutor_session(&app.pool, &h.id, &june, None, None).await;
        Self {
            eli_item1,
            eli_tutor,
            june_tutor,
            eli_attachment,
            eli_line,
            eli_line_file,
            eli_target,
            eli_req,
            eli_check,
            eli_attempt,
            eli_submission,
            app,
            registry,
            guardian,
            coteacher,
            eli,
            june,
            student_users,
            eli_block,
            june_block,
            course,
            unit,
            eli_lesson,
            eli_assignment,
            eli_textbook,
            eli_node,
            eli_reading,
            book,
        }
    }

    pub fn student_actor(&self, student_id: &str) -> Actor {
        Actor {
            user_id: self
                .student_users
                .iter()
                .find(|(s, _)| s == student_id)
                .map(|(_, u)| u.clone())
                .unwrap_or_default(),
            role: Role::Student,
            household_id: self.guardian.household_id.clone(),
            student_id: Some(student_id.to_string()),
        }
    }

    pub async fn guardian(&self, command: &str, payload: Value) -> CoreResult<Value> {
        call(&self.registry, &self.app, Some(&self.guardian), command, payload).await
    }

    pub async fn as_student(&self, student_id: &str, command: &str, payload: Value) -> CoreResult<Value> {
        call(&self.registry, &self.app, Some(&self.student_actor(student_id)), command, payload).await
    }

    pub async fn as_actor(&self, actor: &Actor, command: &str, payload: Value) -> CoreResult<Value> {
        call(&self.registry, &self.app, Some(actor), command, payload).await
    }

    /// Signed out.
    pub async fn as_anon(&self, command: &str, payload: Value) -> CoreResult<Value> {
        call(&self.registry, &self.app, None, command, payload).await
    }
}
