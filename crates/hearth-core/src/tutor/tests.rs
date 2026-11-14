//! S349: the tutor session model, without a model. The gate, limits, sessions and transcripts are
//! tested against an in-memory database; the gateway has a probed local model and test templates
//! for the hint tutor and the writing coach (no template ships until S350/S351), and the switches
//! are written with SQL where `set_student` would refuse an unshipped helper.

use std::sync::Arc;

use chrono::{Duration, TimeZone, Utc};
use serde_json::json;

use super::gate::{Refusal, Target};
use super::*;
use crate::ai::policy::{FeatureSetting, save_setting};
use crate::ai::prompts::{self, PromptLibrary};
use crate::ai::providers::{self, NewProvider, ProviderKind};
use crate::ai::secrets::MemorySecrets;
use crate::ai::settings::{StudentHelper, set_student, set_student_with};
use crate::ai::types::Caps;
use crate::assignments::{AssignmentInput, ItemInput};
use crate::auth::Role;
use crate::db::open_in_memory;
use crate::scheduler::testkit::week;
use crate::time::format_iso;

/// Monday 2026-11-16, noon in Chicago (the household's time zone).
fn now() -> UtcTime {
    Utc.with_ymd_and_hms(2026, 11, 16, 18, 0, 0).unwrap()
}

/// The builtin templates plus test ones for the two helpers that answer through `tutor.ask`.
fn test_library() -> PromptLibrary {
    let mut lib = PromptLibrary::builtin().unwrap();
    let schema = |_: &str| Some(r#"{"type":"object","properties":{"message":{"type":"string"}}}"#.to_string());
    for f in ["hint_tutor", "writing_coach"] {
        let text = format!(
            "---\nfeature: {f}\nversion: 1\ntier: small\ndata_class: D2\ninput_schema: schemas/{f}.input.json\n---\nHelp: {{{{message}}}}\n"
        );
        lib.insert(prompts::parse(&format!("{f}.md"), &text, &schema).unwrap());
    }
    lib
}

struct T {
    pool: Pool,
    gw: Gateway,
    g: Actor,
    eli: String,
    june: String,
    course: String,
    /// Eli's answer assignment with items 1.1.1–1.1.3.
    answers: assignments::Assignment,
    /// Eli's typed (writing) assignment.
    typed: assignments::Assignment,
}

impl T {
    fn student(&self, id: &str) -> Actor {
        Actor {
            user_id: format!("user-{id}"),
            role: Role::Student,
            household_id: self.g.household_id.clone(),
            student_id: Some(id.to_string()),
        }
    }

    fn eli_actor(&self) -> Actor {
        self.student(&self.eli)
    }

    async fn household(&self, key: &str, on: bool) {
        sqlx::query(
            "INSERT INTO ai_feature_setting (feature_key, household_id, enabled) VALUES (?,?,?)
             ON CONFLICT (feature_key, household_id) DO UPDATE SET enabled=excluded.enabled",
        )
        .bind(key)
        .bind(&self.g.household_id)
        .bind(on)
        .execute(&self.pool)
        .await
        .unwrap();
    }

    async fn student_switch(&self, student: &str, key: &str, on: bool) {
        sqlx::query(
            "INSERT INTO ai_student_setting (student_id, feature_key, enabled) VALUES (?,?,?)
             ON CONFLICT (student_id, feature_key) DO UPDATE SET enabled=excluded.enabled",
        )
        .bind(student)
        .bind(key)
        .bind(on)
        .execute(&self.pool)
        .await
        .unwrap();
    }

    /// Both switches on.
    async fn on(&self, student: &str, key: &str) {
        self.household(key, true).await;
        self.student_switch(student, key, true).await;
    }

    async fn assignment(&self, student: &str, mode: &str, category: Option<&str>) -> assignments::Assignment {
        assignments::create(
            &self.pool,
            &self.g,
            AssignmentInput {
                course_id: self.course.clone(),
                student_id: student.to_string(),
                title: format!("Work in {mode}"),
                answer_mode: Some(mode.into()),
                category: category.map(String::from),
                items: (1..=3).map(|n| ItemInput { label: format!("1.1.{n}"), ..Default::default() }).collect(),
                ..Default::default()
            },
        )
        .await
        .unwrap()
    }

    async fn gate(&self, actor: &Actor, key: &str, a: &assignments::Assignment) -> Result<gate::Gate, Refusal> {
        gate::check(&self.pool, &self.gw, actor, key, Target::Assignment(a), now()).await.unwrap()
    }

    async fn refused(&self, key: &str, a: &assignments::Assignment) -> Option<Refusal> {
        self.gate(&self.eli_actor(), key, a).await.err()
    }

    async fn status(&self, a: &assignments::Assignment) -> Status {
        status(&self.pool, &self.gw, &self.eli_actor(), &a.row.id, now()).await.unwrap()
    }

    async fn outcomes(&self) -> Vec<String> {
        sqlx::query_scalar("SELECT outcome FROM ai_call_log ORDER BY rowid").fetch_all(&self.pool).await.unwrap()
    }

    /// A model of this household; `caps` None leaves it unprobed.
    async fn model(&self, url: &str, caps: Option<Caps>) {
        let p = providers::add(
            &self.pool,
            &MemorySecrets::default(),
            &self.g,
            NewProvider { kind: ProviderKind::OpenaiCompat, label: url.into(), base_url: url.into(), api_key: None },
            false,
        )
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO ai_model (id, provider_id, name, tier, caps_json, probed_at) VALUES (?,?,'m','small',?,?)",
        )
        .bind(crate::ids::new_id())
        .bind(&p.id)
        .bind(serde_json::to_string(&caps.clone().unwrap_or_default()).unwrap())
        .bind(caps.map(|_| "2026-11-13T00:00:00Z"))
        .execute(&self.pool)
        .await
        .unwrap();
    }

    async fn session_count(&self) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM tutor_session").fetch_one(&self.pool).await.unwrap()
    }
}

fn probed() -> Caps {
    Caps { tools: true, json_schema: true, images: true, probe_version: 1, ..Default::default() }
}

/// A household with Eli and June, a course, two assignments for Eli, the test templates and no
/// model.
async fn setup_without_model() -> T {
    let pool = open_in_memory().await.unwrap();
    let w = week(&pool).await;
    let gw = Gateway::new(pool.clone(), Arc::new(MemorySecrets::default()), false);
    gw.set_prompts(test_library());
    let course = crate::courses::create(
        &pool,
        &w.actor,
        crate::courses::CourseInput {
            title: "Math 5".into(),
            grading_scheme: "points".into(),
            student_ids: vec![w.eli.clone(), w.june.clone()],
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .row
    .id;
    let mut t =
        T { pool, gw, g: w.actor, eli: w.eli, june: w.june, course, answers: placeholder(), typed: placeholder() };
    t.answers = t.assignment(&t.eli.clone(), "answer", None).await;
    t.typed = t.assignment(&t.eli.clone(), "typed", None).await;
    t
}

fn placeholder() -> assignments::Assignment {
    assignments::Assignment {
        row: assignments::AssignmentRow {
            id: String::new(),
            course_id: String::new(),
            student_id: String::new(),
            lesson_id: None,
            template_key: None,
            structure_node_id: None,
            title: String::new(),
            steps_json: "[]".into(),
            range_json: None,
            answer_mode: "none".into(),
            grading_mode: "parent".into(),
            category: None,
            points_possible: None,
            due_date: None,
            status: "todo".into(),
            created_at: String::new(),
            updated_at: String::new(),
            rubric_id: None,
        },
        steps: json!([]),
        items: vec![],
        course_title: String::new(),
    }
}

/// The same with a probed local model.
async fn setup() -> T {
    let t = setup_without_model().await;
    t.model("http://localhost:11434/v1", Some(probed())).await;
    t
}

/// (1) With no rows, both helpers are hidden and the limits are the defaults.
#[tokio::test]
async fn helpers_are_off_by_default() {
    let t = setup().await;
    let s = t.status(&t.answers).await;
    assert_eq!((s.hint_tutor, s.writing_coach), (None, None));
    assert!(s.sessions.is_empty());
    let l = limits::limits(&t.pool, &t.eli, "hint_tutor").await.unwrap();
    assert_eq!((l.enabled, l.daily_minutes, l.hints_per_problem), (false, 20, 3));
    assert!(t.outcomes().await.is_empty(), "status logs nothing");
    let asked = AskInput {
        assignment_id: t.answers.row.id.clone(),
        feature: "hint_tutor".into(),
        item_id: None,
        message: Some("help".into()),
    };
    let e = ask(&t.pool, &t.gw, &t.eli_actor(), asked, now()).await.unwrap_err();
    assert!(matches!(&e, CoreError::Unavailable(m) if m == gate::NOT_ON), "{e:?}");
    assert_eq!(t.outcomes().await, ["denied_feature_off"]);
    assert_eq!(t.session_count().await, 0, "a refusal stores nothing");
}

/// (2) A helper needs the household switch and the student's; the log says which was off, the
/// student's words don't.
#[tokio::test]
async fn both_switches_needed() {
    let t = setup().await;
    t.student_switch(&t.eli, "hint_tutor", true).await;
    assert_eq!(t.status(&t.answers).await.hint_tutor, None);
    assert_eq!(t.refused("hint_tutor", &t.answers).await, Some(Refusal::FeatureOff));
    t.household("hint_tutor", true).await;
    t.student_switch(&t.eli, "hint_tutor", false).await;
    assert_eq!(t.status(&t.answers).await.hint_tutor, None);
    assert_eq!(t.refused("hint_tutor", &t.answers).await, Some(Refusal::StudentOff));
    assert_eq!(Refusal::FeatureOff.message(), Refusal::StudentOff.message());
    t.student_switch(&t.eli, "hint_tutor", true).await;
    let s = t.status(&t.answers).await;
    let h = s.hint_tutor.expect("on");
    assert_eq!((h.offer.on, h.offer.why, h.offer.minutes_left, h.hints_per_problem), (true, None, 20, 3));
    assert_eq!(
        h.items.iter().map(|i| (i.label.as_str(), i.hints_left)).collect::<Vec<_>>(),
        [("1.1.1", 3), ("1.1.2", 3), ("1.1.3", 3)]
    );
    assert_eq!(s.writing_coach, None, "only the hint tutor is on");
    assert_eq!(t.outcomes().await, ["denied_feature_off", "denied_student_off"]);
    // Each refusal row: the helper, its class, Eli as the actor, no provider.
    let rows: Vec<(String, String, String, Option<String>)> =
        sqlx::query_as("SELECT feature_key, data_class, actor, provider_id FROM ai_call_log")
            .fetch_all(&t.pool)
            .await
            .unwrap();
    assert!(
        rows.iter()
            .all(|r| r.0 == "hint_tutor" && r.1 == "D2" && r.2 == format!("user:user-{}", t.eli) && r.3.is_none())
    );
}

/// (3) Younger-student mode gets voice and read-aloud only, even with both switches on.
#[tokio::test]
async fn younger_students_get_neither() {
    let t = setup().await;
    sqlx::query("UPDATE student SET simplified_mode=1 WHERE id=?").bind(&t.june).execute(&t.pool).await.unwrap();
    let mine = t.assignment(&t.june.clone(), "answer", None).await;
    t.on(&t.june, "hint_tutor").await;
    let june = t.student(&t.june);
    let s = status(&t.pool, &t.gw, &june, &mine.row.id, now()).await.unwrap();
    assert_eq!(s.hint_tutor, None);
    assert_eq!(t.gate(&june, "hint_tutor", &mine).await.err(), Some(Refusal::Younger));
    assert_eq!(t.outcomes().await, ["denied_younger"]);
    assert_eq!(Refusal::Younger.message(), gate::NOT_ON);
    // set_student refuses with the younger-student words, checked before availability.
    let on = StudentHelper { enabled: true, ..Default::default() };
    for key in ["hint_tutor", "writing_coach", "practice_quiz"] {
        let e = set_student(&t.pool, &t.g, &t.june, key, &on).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { message, .. } if message.contains("Younger-student mode")), "{e:?}");
    }
    // Read-aloud (word help) and dictation are allowed for a younger student (S352 ships both).
    set_student(&t.pool, &t.g, &t.june, "word_help", &on).await.unwrap();
    set_student(&t.pool, &t.g, &t.june, "dictation", &on).await.unwrap();
}

/// (4) Limits are checked and default to 20 minutes and 3 hints.
#[tokio::test]
async fn limits_validated() {
    let t = setup().await;
    let lib = test_library();
    let set = |key: &'static str, m: Option<i64>, n: Option<i64>| {
        let (pool, g, eli, lib) = (t.pool.clone(), t.g.clone(), t.eli.clone(), lib.clone());
        async move {
            let h = StudentHelper { enabled: false, daily_minutes: m, hints_per_problem: n };
            set_student_with(&pool, &g, &eli, key, &h, &lib).await
        }
    };
    let field = |r: CoreResult<()>| match r {
        Err(CoreError::Invalid { field, .. }) => field,
        other => panic!("{other:?}"),
    };
    assert_eq!(field(set("hint_tutor", Some(0), None).await), "dailyMinutes");
    assert_eq!(field(set("hint_tutor", Some(601), None).await), "dailyMinutes");
    assert_eq!(field(set("hint_tutor", None, Some(0)).await), "hintsPerProblem");
    assert_eq!(field(set("hint_tutor", None, Some(11)).await), "hintsPerProblem");
    assert_eq!(field(set("writing_coach", None, Some(2)).await), "hintsPerProblem");
    assert_eq!(field(set("word_help", Some(10), None).await), "dailyMinutes", "word help counts uses");
    set("hint_tutor", Some(15), Some(5)).await.unwrap();
    let l = limits::limits(&t.pool, &t.eli, "hint_tutor").await.unwrap();
    assert_eq!((l.daily_minutes, l.hints_per_problem), (15, 5));
    set("writing_coach", Some(600), None).await.unwrap();
    let l = limits::limits(&t.pool, &t.eli, "writing_coach").await.unwrap();
    assert_eq!((l.daily_minutes, l.hints_per_problem), (600, 3));
    // Co-teachers and students can't set them; another household's student is NotFound.
    let co = Actor { role: Role::Coteacher, ..t.g.clone() };
    let h = StudentHelper::default();
    assert!(matches!(set_student(&t.pool, &co, &t.eli, "hint_tutor", &h).await, Err(CoreError::Forbidden(_))));
    let (_, other) = crate::testutil::guardian(&t.pool).await;
    assert!(matches!(set_student(&t.pool, &other, &t.eli, "hint_tutor", &h).await, Err(CoreError::NotFound(_))));
}

/// (5) The first switch-on makes the household switch, on and local only, and audits it; an
/// existing one (even off) is never changed. The switch keeps the limits it is sent.
#[tokio::test]
async fn first_switch_on_creates_a_local_household_switch() {
    let t = setup().await;
    let lib = test_library();
    let h = StudentHelper { enabled: true, daily_minutes: Some(25), hints_per_problem: Some(2) };
    set_student_with(&t.pool, &t.g, &t.eli, "hint_tutor", &h, &lib).await.unwrap();
    let row: (bool, Option<String>) = sqlx::query_as(
        "SELECT enabled, allow_cloud_class FROM ai_feature_setting WHERE feature_key='hint_tutor' AND household_id=?",
    )
    .bind(&t.g.household_id)
    .fetch_one(&t.pool)
    .await
    .unwrap();
    assert_eq!(row, (true, None));
    let audits: Vec<(String, String)> = sqlx::query_as(
        "SELECT action, detail_json FROM audit_log WHERE action IN ('ai.feature.set','ai.student.set') ORDER BY rowid",
    )
    .fetch_all(&t.pool)
    .await
    .unwrap();
    assert_eq!(audits.len(), 2, "{audits:?}");
    let via: serde_json::Value = serde_json::from_str(&audits[1].1).unwrap();
    assert_eq!(audits[1].0, "ai.feature.set");
    assert_eq!(via, json!({ "enabled": true, "allowCloud": null, "via": "ai.student.set" }));
    // Turning June's on too changes nothing of the household's.
    set_student_with(
        &t.pool,
        &t.g,
        &t.june,
        "hint_tutor",
        &StudentHelper { enabled: true, ..Default::default() },
        &lib,
    )
    .await
    .unwrap();
    // An existing switch the guardian turned off stays off.
    save_setting(&t.pool, &t.g, "writing_coach", &FeatureSetting::default()).await.unwrap();
    set_student_with(
        &t.pool,
        &t.g,
        &t.eli,
        "writing_coach",
        &StudentHelper { enabled: true, ..Default::default() },
        &lib,
    )
    .await
    .unwrap();
    assert!(!crate::ai::policy::load_setting(&t.pool, &t.g.household_id, "writing_coach").await.unwrap().enabled);
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM audit_log WHERE action='ai.feature.set'")
        .fetch_one(&t.pool)
        .await
        .unwrap();
    assert_eq!(n, 2, "the hint tutor's creation and the guardian's own writing coach save");
    // Switching off with the limits sent keeps them.
    let off = StudentHelper { enabled: false, ..h };
    set_student_with(&t.pool, &t.g, &t.eli, "hint_tutor", &off, &lib).await.unwrap();
    let l = limits::limits(&t.pool, &t.eli, "hint_tutor").await.unwrap();
    assert_eq!((l.enabled, l.daily_minutes, l.hints_per_problem), (false, 25, 2));
}

/// (6) Time counts the gaps between turns, each at most five minutes.
#[test]
fn time_counts_gaps_up_to_five_minutes() {
    let t0 = now();
    for (gap, want) in [(0, 0), (90, 90), (299, 299), (300, 300), (301, 300), (3600, 300), (-5, 0)] {
        assert_eq!(limits::add_seconds(t0, t0 + Duration::seconds(gap)), want, "{gap}");
    }
}

async fn insert_session(
    t: &T,
    key: &str,
    assignment: Option<&str>,
    on_date: &str,
    seconds: i64,
    ended: bool,
) -> String {
    let id = crate::ids::new_id();
    sqlx::query(
        "INSERT INTO tutor_session (id, student_id, assignment_id, feature_key, started_at, ended_at, on_date, last_at, active_seconds)
         VALUES (?,?,?,?,?,?,?,?,?)",
    )
    .bind(&id)
    .bind(&t.eli)
    .bind(assignment)
    .bind(key)
    .bind(format!("{on_date}T15:00:00Z"))
    .bind(ended.then(|| format!("{on_date}T16:00:00Z")))
    .bind(on_date)
    .bind(format!("{on_date}T15:30:00Z"))
    .bind(seconds)
    .execute(&t.pool)
    .await
    .unwrap();
    id
}

/// (7) The minute cap counts today's sessions on the household's day.
#[tokio::test]
async fn daily_minutes_cap_and_next_day() {
    let t = setup().await;
    t.on(&t.eli, "hint_tutor").await;
    let a = t.answers.row.id.clone();
    insert_session(&t, "hint_tutor", Some(&a), "2026-11-15", 3000, true).await;
    insert_session(&t, "hint_tutor", Some(&a), "2026-11-16", 600, true).await;
    assert!(t.refused("hint_tutor", &t.answers).await.is_none(), "yesterday doesn't count; 10 of 20 used");
    assert_eq!(t.status(&t.answers).await.hint_tutor.unwrap().offer.minutes_left, 10);
    insert_session(&t, "hint_tutor", Some(&a), "2026-11-16", 600, false).await;
    assert_eq!(t.refused("hint_tutor", &t.answers).await, Some(Refusal::Minutes { minutes: 20 }));
    let off = t.status(&t.answers).await.hint_tutor.unwrap().offer;
    assert_eq!((off.on, off.why, off.minutes_left), (false, Some("limit"), 0));
    assert_eq!(t.outcomes().await, ["denied_daily_minutes"]);
    assert!(Refusal::Minutes { minutes: 20 }.message().contains("20 minutes"));
    // Each helper has its own minutes.
    t.on(&t.eli, "writing_coach").await;
    assert!(t.refused("writing_coach", &t.typed).await.is_none());
    // 03:00 UTC on the 17th is still the 16th in Chicago: the cap holds; the 17th's day is fresh.
    let late = Utc.with_ymd_and_hms(2026, 11, 17, 3, 0, 0).unwrap();
    let g =
        gate::check(&t.pool, &t.gw, &t.eli_actor(), "hint_tutor", Target::Assignment(&t.answers), late).await.unwrap();
    assert!(matches!(g, Err(Refusal::Minutes { .. })));
    let next = Utc.with_ymd_and_hms(2026, 11, 17, 12, 0, 0).unwrap();
    let g =
        gate::check(&t.pool, &t.gw, &t.eli_actor(), "hint_tutor", Target::Assignment(&t.answers), next).await.unwrap();
    assert!(g.is_ok());
}

/// (8) No content helper on a test or quiz, or while the student is taking an assessment; an
/// assessment only assigned doesn't count.
#[tokio::test]
async fn no_helper_on_tests_or_during_an_assessment() {
    let t = setup().await;
    t.on(&t.eli, "hint_tutor").await;
    let quiz = t.assignment(&t.eli.clone(), "answer", Some("Quiz")).await;
    assert_eq!(t.refused("hint_tutor", &quiz).await, Some(Refusal::TestOrQuiz));
    assert_eq!(t.status(&quiz).await.hint_tutor.unwrap().offer.why, Some("test"));
    let pack = crate::assessment::pack::load_dir(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/assessment/math-sample"),
    )
    .unwrap();
    let asm = crate::assessment::engine::install(&t.pool, &t.g, &pack, None).await.unwrap();
    let attempt = crate::assessment::engine::assign(&t.pool, &t.g, &asm.id, &t.eli).await.unwrap().id;
    assert!(t.refused("hint_tutor", &t.answers).await.is_none(), "assigned, not started");
    let respond = |minutes_ago: i64, item: &'static str| {
        let (pool, attempt) = (t.pool.clone(), attempt.clone());
        async move {
            sqlx::query(
                "INSERT INTO assessment_response (id, attempt_id, section_id, item_id, response_json, created_at) VALUES (?,?,'s',?,'{}',?)",
            )
            .bind(crate::ids::new_id())
            .bind(&attempt)
            .bind(item)
            .bind(format_iso(now() - Duration::minutes(minutes_ago)))
            .execute(&pool)
            .await
            .unwrap();
        }
    };
    respond(31, "i1").await;
    assert!(t.refused("hint_tutor", &t.answers).await.is_none(), "31 minutes ago");
    respond(10, "i2").await;
    assert_eq!(t.refused("hint_tutor", &t.answers).await, Some(Refusal::Assessment));
    assert_eq!(t.status(&t.answers).await.hint_tutor.unwrap().offer.why, Some("assessment"));
    assert!(limits::assessment_active(&t.pool, &t.eli, now()).await.unwrap());
    assert!(!limits::assessment_active(&t.pool, &t.june, now()).await.unwrap(), "only Eli's");
    // Dictation is a medium helper: it stays during an assessment (here it waits only for a
    // speech-to-text engine).
    t.on(&t.eli, "dictation").await;
    assert_eq!(t.refused("dictation", &t.answers).await, Some(Refusal::NoSpeech));
    let stt = Arc::new(crate::ai::speech::mock::FakeStt::new());
    t.gw.set_speech(Arc::new(crate::ai::speech::SpeechEngines::fake(Some(stt), None)));
    assert!(t.refused("dictation", &t.answers).await.is_none(), "dictation stays during an assessment");
    sqlx::query("UPDATE assessment_attempt SET status='complete'").execute(&t.pool).await.unwrap();
    assert!(t.refused("hint_tutor", &t.answers).await.is_none(), "finished");
}

/// (9) The guardian turns helpers off for a course or an assignment.
#[tokio::test]
async fn off_for_course_and_assignment() {
    let t = setup().await;
    t.on(&t.eli, "hint_tutor").await;
    limits::set_off(&t.pool, &t.g, "course", &t.course, true).await.unwrap();
    limits::set_off(&t.pool, &t.g, "course", &t.course, true).await.unwrap();
    assert_eq!(t.refused("hint_tutor", &t.answers).await, Some(Refusal::HelperOff));
    assert_eq!(t.status(&t.answers).await.hint_tutor.unwrap().offer.why, Some("offHere"));
    limits::set_off(&t.pool, &t.g, "course", &t.course, false).await.unwrap();
    assert!(t.refused("hint_tutor", &t.answers).await.is_none());
    limits::set_off(&t.pool, &t.g, "assignment", &t.answers.row.id, true).await.unwrap();
    assert_eq!(t.refused("hint_tutor", &t.answers).await, Some(Refusal::HelperOff));
    assert_eq!(t.outcomes().await, ["denied_helper_off", "denied_helper_off"]);
    let list = limits::off_list(&t.pool, &t.g).await.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(
        (list[0].target_type.as_str(), list[0].title.as_str(), list[0].student_id.as_deref()),
        ("assignment", "Work in answer", Some(t.eli.as_str()))
    );
    // Another household can't touch them: NotFound before any write.
    let (_, other) = crate::testutil::guardian(&t.pool).await;
    for (ty, id) in [("course", &t.course), ("assignment", &t.typed.row.id)] {
        assert!(matches!(limits::set_off(&t.pool, &other, ty, id, true).await, Err(CoreError::NotFound(_))));
        assert!(matches!(limits::set_off(&t.pool, &other, ty, id, false).await, Err(CoreError::NotFound(_))));
    }
    assert!(limits::off_list(&t.pool, &other).await.unwrap().is_empty());
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tutor_off").fetch_one(&t.pool).await.unwrap();
    assert_eq!(n, 1);
    let co = Actor { role: Role::Coteacher, ..t.g.clone() };
    for who in [co, t.eli_actor()] {
        assert!(matches!(
            limits::set_off(&t.pool, &who, "course", &t.course, true).await,
            Err(CoreError::Forbidden(_))
        ));
        assert!(matches!(limits::off_list(&t.pool, &who).await, Err(CoreError::Forbidden(_))));
    }
    assert!(matches!(limits::set_off(&t.pool, &t.g, "unit", &t.course, true).await, Err(CoreError::Invalid { .. })));
}

/// (10) Turned-in work gets no helper; work returned for revision does.
#[tokio::test]
async fn turned_in_work_gets_no_helper() {
    let t = setup().await;
    t.on(&t.eli, "hint_tutor").await;
    assert!(t.refused("hint_tutor", &t.answers).await.is_none(), "no submission yet");
    let set = |status: &'static str| {
        let (pool, a) = (t.pool.clone(), t.answers.row.id.clone());
        async move {
            sqlx::query("UPDATE submission SET status=? WHERE assignment_id=?")
                .bind(status)
                .bind(&a)
                .execute(&pool)
                .await
                .unwrap();
        }
    };
    crate::submissions::get_or_create_draft(&t.pool, &t.eli_actor(), &t.answers.row.id).await.unwrap();
    assert!(t.refused("hint_tutor", &t.answers).await.is_none(), "a draft");
    set("submitted").await;
    assert_eq!(t.refused("hint_tutor", &t.answers).await, Some(Refusal::TurnedIn));
    assert_eq!(t.status(&t.answers).await.hint_tutor.unwrap().offer.why, Some("turnedIn"));
    set("graded").await;
    assert_eq!(t.refused("hint_tutor", &t.answers).await, Some(Refusal::TurnedIn));
    set("returned").await;
    assert!(t.refused("hint_tutor", &t.answers).await.is_none(), "returned for revision");
    // No submission, but the assignment is marked turned in.
    let other = t.assignment(&t.eli.clone(), "answer", None).await;
    assignments::set_status(&t.pool, &other.row.id, "graded").await.unwrap();
    let other = assignments::get(&t.pool, &t.g.household_id, &other.row.id).await.unwrap();
    assert_eq!(t.refused("hint_tutor", &other).await, Some(Refusal::TurnedIn));
}

/// (11) The hint tutor works on problems with answers, the coach on typed writing.
#[tokio::test]
async fn wrong_kind() {
    let t = setup().await;
    t.on(&t.eli, "hint_tutor").await;
    t.on(&t.eli, "writing_coach").await;
    assert_eq!(t.refused("hint_tutor", &t.typed).await, Some(Refusal::WrongKind));
    assert!(t.refused("writing_coach", &t.typed).await.is_none());
    assert!(t.refused("hint_tutor", &t.answers).await.is_none());
    assert_eq!(t.refused("writing_coach", &t.answers).await, Some(Refusal::WrongKind));
    // Status hides a helper that doesn't fit the work.
    let typed = t.status(&t.typed).await;
    assert!(typed.hint_tutor.is_none() && typed.writing_coach.is_some_and(|o| o.on));
    let answers = t.status(&t.answers).await;
    assert!(answers.writing_coach.is_none() && answers.hint_tutor.is_some());
    // A photo assignment with no problems has nothing to hint on.
    let none = assignments::create(
        &t.pool,
        &t.g,
        AssignmentInput {
            course_id: t.course.clone(),
            student_id: t.eli.clone(),
            title: "Photo".into(),
            answer_mode: Some("photo".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(t.refused("hint_tutor", &none).await, Some(Refusal::WrongKind));
    assert!(t.outcomes().await.iter().all(|o| o == "denied_wrong_kind"));
}

/// (12) One session per student, work, helper and household day; a new one the next day and
/// after 30 student turns. Portal-level sessions (no assignment) are one per day too.
#[tokio::test]
async fn session_per_day() {
    let t = setup().await;
    let a = t.answers.row.id.as_str();
    let s1 = session::open_today(&t.pool, &t.eli, "hint_tutor", Some(a), now()).await.unwrap();
    let again =
        session::open_today(&t.pool, &t.eli, "hint_tutor", Some(a), now() + Duration::minutes(5)).await.unwrap();
    assert_eq!(s1.id, again.id);
    assert_eq!((s1.on_date.as_deref(), s1.last_at.as_deref()), (Some("2026-11-16"), Some("2026-11-16T18:00:00Z")));
    let coach = session::open_today(&t.pool, &t.eli, "writing_coach", Some(a), now()).await.unwrap();
    assert_ne!(coach.id, s1.id, "one per helper");
    let tomorrow = now() + Duration::days(1);
    let s2 = session::open_today(&t.pool, &t.eli, "hint_tutor", Some(a), tomorrow).await.unwrap();
    assert_ne!(s1.id, s2.id);
    let old = session::get(&t.pool, &t.g.household_id, &s1.id).await.unwrap();
    assert_eq!(old.ended_at, old.last_at, "ended at its last activity");
    // Portal-level sessions share one row a day.
    let w1 = session::open_today(&t.pool, &t.eli, "word_help", None, now()).await.unwrap();
    let w2 = session::open_today(&t.pool, &t.eli, "word_help", None, now()).await.unwrap();
    assert_eq!(w1.id, w2.id);
    assert_eq!(w1.assignment_id, None);
    // 30 student turns fill a session.
    let turns: Vec<Turn> = (1..=MAX_STUDENT_TURNS as u32).map(|n| Turn::new(n, Who::Student, "hi", tomorrow)).collect();
    session::append(&t.pool, &s2, &turns, &[], tomorrow).await.unwrap();
    let s3 = session::open_today(&t.pool, &t.eli, "hint_tutor", Some(a), tomorrow).await.unwrap();
    assert_ne!(s3.id, s2.id);
    assert!(session::get(&t.pool, &t.g.household_id, &s2.id).await.unwrap().ended_at.is_some());
}

/// Two first uses of a day at once make one session.
#[tokio::test]
async fn concurrent_first_opens_make_one_session() {
    let t = setup().await;
    let a = t.answers.row.id.as_str();
    let (x, y) = tokio::join!(
        session::open_today(&t.pool, &t.eli, "hint_tutor", Some(a), now()),
        session::open_today(&t.pool, &t.eli, "hint_tutor", Some(a), now())
    );
    assert_eq!(x.unwrap().id, y.unwrap().id);
    assert_eq!(t.session_count().await, 1);
    // The index refuses a second open row outright.
    let dup = sqlx::query(
        "INSERT INTO tutor_session (id, student_id, assignment_id, feature_key, started_at, on_date) VALUES ('d', ?, ?, 'hint_tutor', 'x', '2026-11-16')",
    )
    .bind(&t.eli)
    .bind(a)
    .execute(&t.pool)
    .await;
    assert!(dup.is_err());
}

/// (13) A second use while one is answering is a Conflict; a stale lock is taken over.
#[tokio::test]
async fn busy_lock() {
    let t = setup().await;
    let s = session::open_today(&t.pool, &t.eli, "hint_tutor", Some(&t.answers.row.id), now()).await.unwrap();
    session::lock(&t.pool, &s.id, now()).await.unwrap();
    let e = session::lock(&t.pool, &s.id, now() + Duration::seconds(30)).await.unwrap_err();
    assert!(matches!(&e, CoreError::Conflict(m) if m == "The helper is still answering."), "{e:?}");
    session::lock(&t.pool, &s.id, now() + Duration::minutes(3)).await.unwrap();
    session::unlock(&t.pool, &s.id).await.unwrap();
    assert!(session::get(&t.pool, &t.g.household_id, &s.id).await.unwrap().busy_since.is_none());
    session::lock(&t.pool, &s.id, now() + Duration::minutes(3)).await.unwrap();
}

/// (14) A student's read never selects or shows what Hearth withheld; the guardian sees it.
#[tokio::test]
async fn student_cols_never_select_withheld() {
    assert!(!session::STUDENT_COLS.contains("withheld"));
    let t = setup().await;
    let item = &t.answers.items[0];
    let s = session::open_today(&t.pool, &t.eli, "hint_tutor", Some(&t.answers.row.id), now()).await.unwrap();
    let mut asked = Turn::new(s.next_n(), Who::Student, "I added the tops", now() + Duration::seconds(30));
    asked.item_id = Some(item.id.clone());
    asked.item_label = Some(item.label.clone());
    let mut reply = Turn::new(
        asked.n + 1,
        Who::Helper,
        "Let's slow down. What is the problem asking?",
        now() + Duration::seconds(40),
    );
    reply.source = Some(Source::Hearth);
    reply.flag = Some("answer".into());
    reply.item_id = Some(item.id.clone());
    let held = Withheld { n: reply.n, reason: "answer".into(), text: "The answer is SECRET-7/12.".into(), data: None };
    let s = session::append(&t.pool, &s, &[asked, reply], &[held], now() + Duration::seconds(40)).await.unwrap();
    assert_eq!((s.active_seconds, s.blocked, s.last_at.as_deref()), (40, 1, Some("2026-11-16T18:00:40Z")));
    // A later turn adds at most five minutes for the pause.
    let late = now() + Duration::hours(2);
    let s = session::append(&t.pool, &s, &[Turn::new(s.next_n(), Who::Student, "ok", late)], &[], late).await.unwrap();
    assert_eq!(s.active_seconds, 340);
    // Out-of-order turns and withheld entries that name no new turn are refused.
    let stale = Turn::new(1, Who::Student, "x", late);
    assert!(session::append(&t.pool, &s, &[stale], &[], late).await.is_err());

    let eli = t.eli_actor();
    let as_student = serde_json::to_string(&read(&t.pool, &eli, &s.id, now()).await.unwrap()).unwrap();
    for hidden in ["SECRET", "withheld", "flag", "source", "\"data\"", "hearth"] {
        assert!(!as_student.contains(hidden), "{hidden} in {as_student}");
    }
    assert!(as_student.contains("\"itemLabel\":\"1.1.1\""));
    let as_guardian = read(&t.pool, &t.g, &s.id, now()).await.unwrap();
    let turn = &as_guardian["turns"][1];
    assert_eq!((turn["flag"].clone(), turn["source"].clone()), (json!("answer"), json!("hearth")));
    assert_eq!(turn["withheld"]["text"], json!("The answer is SECRET-7/12."));
    assert_eq!(turn["itemLabel"], json!("1.1.1"), "resolved from the item when not stored");
    assert_eq!(
        (as_guardian["blocked"].clone(), as_guardian["messages"].clone(), as_guardian["minutes"].clone()),
        (json!(1), json!(3), json!(6))
    );
    // Co-teachers don't read conversations; a sibling can't; another household finds nothing.
    let co = Actor { role: Role::Coteacher, ..t.g.clone() };
    assert!(matches!(read(&t.pool, &co, &s.id, now()).await, Err(CoreError::Forbidden(_))));
    assert!(matches!(read(&t.pool, &t.student(&t.june), &s.id, now()).await, Err(CoreError::Forbidden(_))));
    let (_, other) = crate::testutil::guardian(&t.pool).await;
    assert!(matches!(read(&t.pool, &other, &s.id, now()).await, Err(CoreError::NotFound(_))));
}

/// The guardian's list: non-empty sessions newest first, with filters; nobody else lists.
#[tokio::test]
async fn guardian_lists_conversations() {
    let t = setup().await;
    let a = t.answers.row.id.clone();
    insert_session(&t, "hint_tutor", Some(&a), "2026-11-15", 0, true).await;
    let s = session::open_today(&t.pool, &t.eli, "hint_tutor", Some(&a), now()).await.unwrap();
    let reply = Turn::new(2, Who::Helper, "safe", now());
    let held = Withheld { n: 2, reason: "answer".into(), text: "x".into(), data: None };
    session::append(&t.pool, &s, &[Turn::new(1, Who::Student, "q", now()), reply], &[held], now()).await.unwrap();
    let w = session::open_today(&t.pool, &t.eli, "word_help", None, now() + Duration::minutes(1)).await.unwrap();
    let mut word = Turn::new(1, Who::Student, "fraction", now() + Duration::minutes(1));
    word.kind = Some("word".into());
    session::append(&t.pool, &w, &[word], &[], now() + Duration::minutes(1)).await.unwrap();
    let all = list(&t.pool, &t.g, &ListFilter::default()).await.unwrap();
    assert_eq!(
        all.iter().map(|s| s.feature.as_str()).collect::<Vec<_>>(),
        ["word_help", "hint_tutor"],
        "empty ones left out"
    );
    assert_eq!(all[1].assignment_title.as_deref(), Some("Work in answer"));
    assert_eq!(all[1].course_title.as_deref(), Some("Math 5"));
    assert_eq!((all[1].student_name.as_str(), all[1].messages, all[1].blocked), ("Eli", 2, 1));
    let blocked = list(&t.pool, &t.g, &ListFilter { blocked_only: true, ..Default::default() }).await.unwrap();
    assert_eq!(blocked.len(), 1);
    let by_work =
        list(&t.pool, &t.g, &ListFilter { assignment_id: Some(a.clone()), ..Default::default() }).await.unwrap();
    assert_eq!(by_work.len(), 1);
    let june =
        list(&t.pool, &t.g, &ListFilter { student_id: Some(t.june.clone()), ..Default::default() }).await.unwrap();
    assert!(june.is_empty());
    limits::set_off(&t.pool, &t.g, "assignment", &a, true).await.unwrap();
    assert!(
        list(&t.pool, &t.g, &ListFilter { assignment_id: Some(a), ..Default::default() }).await.unwrap()[0].helper_off
    );
    assert_eq!(limits::count_today(&t.pool, &t.eli, "word_help", Some("word"), now()).await.unwrap(), 1);
    assert_eq!(limits::count_today(&t.pool, &t.eli, "hint_tutor", None, now()).await.unwrap(), 1);
    let (_, other) = crate::testutil::guardian(&t.pool).await;
    let theirs = list(&t.pool, &other, &ListFilter { student_id: Some(t.eli.clone()), ..Default::default() }).await;
    assert!(theirs.unwrap().is_empty());
    let co = Actor { role: Role::Coteacher, ..t.g.clone() };
    for who in [co, t.eli_actor()] {
        assert!(matches!(list(&t.pool, &who, &ListFilter::default()).await, Err(CoreError::Forbidden(_))));
    }
    // The overview counts them for the Students tab.
    let o = crate::ai::settings::overview(&t.pool, &t.gw, &t.g, "memory", false, now()).await.unwrap();
    let eli = o.students.iter().find(|s| s.id == t.eli).unwrap();
    assert_eq!((eli.conversations, eli.blocked, eli.younger), (2, 1, false));
}

/// The student ends her own session (twice is fine); nobody else can.
#[tokio::test]
async fn ending_a_session() {
    let t = setup().await;
    let s = session::open_today(&t.pool, &t.eli, "hint_tutor", Some(&t.answers.row.id), now()).await.unwrap();
    let june = t.student(&t.june);
    assert!(matches!(end(&t.pool, &t.gw, &june, &s.id, now()).await, Err(CoreError::Forbidden(_))));
    assert!(matches!(end(&t.pool, &t.gw, &t.g, &s.id, now()).await, Err(CoreError::Forbidden(_))));
    assert_eq!(t.outcomes().await, ["denied_not_own_work"], "June's attempt is logged; the adult's isn't");
    let (_, other) = crate::testutil::guardian(&t.pool).await;
    let zed = Actor { role: Role::Student, student_id: Some("zed".into()), ..other };
    assert!(matches!(end(&t.pool, &t.gw, &zed, &s.id, now()).await, Err(CoreError::NotFound(_))));
    let done = end(&t.pool, &t.gw, &t.eli_actor(), &s.id, now() + Duration::minutes(1)).await.unwrap();
    assert!(done.ended);
    let again = end(&t.pool, &t.gw, &t.eli_actor(), &s.id, now() + Duration::minutes(9)).await.unwrap();
    assert!(again.ended);
    let row = session::get(&t.pool, &t.g.household_id, &s.id).await.unwrap();
    assert_eq!(row.ended_at.as_deref(), Some("2026-11-16T18:01:00Z"), "the first end stands");
    assert!(session::open_for(&t.pool, &t.eli, &t.answers.row.id, now()).await.unwrap().is_empty());
}

/// Only a student uses a helper, and only on her own work. A sibling's is refused and logged.
#[tokio::test]
async fn only_the_student_on_her_own_work() {
    let t = setup().await;
    t.on(&t.eli, "hint_tutor").await;
    let co = Actor { role: Role::Coteacher, ..t.g.clone() };
    for who in [t.g.clone(), co] {
        assert!(matches!(status(&t.pool, &t.gw, &who, &t.answers.row.id, now()).await, Err(CoreError::Forbidden(_))));
        assert!(matches!(
            gate::check(&t.pool, &t.gw, &who, "hint_tutor", Target::Assignment(&t.answers), now()).await,
            Err(CoreError::Forbidden(_))
        ));
    }
    let june = t.student(&t.june);
    assert!(matches!(status(&t.pool, &t.gw, &june, &t.answers.row.id, now()).await, Err(CoreError::Forbidden(_))));
    assert!(t.outcomes().await.is_empty(), "status logs nothing");
    assert!(matches!(
        gate::check(&t.pool, &t.gw, &june, "hint_tutor", Target::Assignment(&t.answers), now()).await,
        Err(CoreError::Forbidden(_))
    ));
    assert_eq!(t.outcomes().await, ["denied_not_own_work"]);
    let e = gate::check(&t.pool, &t.gw, &t.eli_actor(), "weekly_digest", Target::Assignment(&t.answers), now()).await;
    assert!(matches!(e, Err(CoreError::Invalid { .. })), "not a student helper");
    // A session target is scoped the same way.
    let s = session::open_today(&t.pool, &t.eli, "hint_tutor", Some(&t.answers.row.id), now()).await.unwrap();
    assert!(matches!(
        gate::check(&t.pool, &t.gw, &june, "hint_tutor", Target::Session(&s), now()).await,
        Err(CoreError::Forbidden(_))
    ));
    assert!(
        gate::check(&t.pool, &t.gw, &t.eli_actor(), "hint_tutor", Target::Session(&s), now()).await.unwrap().is_ok()
    );
    // Another household's assignment is NotFound before any setting is read.
    let (_, other) = crate::testutil::guardian(&t.pool).await;
    let zed = Actor { role: Role::Student, student_id: Some("zed".into()), ..other };
    assert!(matches!(status(&t.pool, &t.gw, &zed, &t.answers.row.id, now()).await, Err(CoreError::NotFound(_))));
    // Past the gate, a hint needs a message and a problem (S350); the coach a saved draft (S351).
    let asked = AskInput {
        assignment_id: t.answers.row.id.clone(),
        feature: "hint_tutor".into(),
        item_id: None,
        message: None,
    };
    let e = ask(&t.pool, &t.gw, &t.eli_actor(), asked.clone(), now()).await;
    assert!(matches!(e, Err(CoreError::Invalid { ref field, .. }) if field == "message"), "{e:?}");
    let e = ask(&t.pool, &t.gw, &t.eli_actor(), AskInput { message: Some("help".into()), ..asked }, now()).await;
    assert!(matches!(e, Err(CoreError::Invalid { ref field, .. }) if field == "itemId"), "{e:?}");
    t.on(&t.eli, "writing_coach").await;
    let coach = AskInput {
        assignment_id: t.typed.row.id.clone(),
        feature: "writing_coach".into(),
        item_id: None,
        message: None,
    };
    let e = ask(&t.pool, &t.gw, &t.eli_actor(), coach, now()).await;
    assert!(matches!(&e, Err(CoreError::Unavailable(m)) if m.starts_with("Write a little first")), "{e:?}");
    let bad =
        AskInput { assignment_id: t.answers.row.id.clone(), feature: "word_help".into(), item_id: None, message: None };
    assert!(matches!(ask(&t.pool, &t.gw, &t.eli_actor(), bad, now()).await, Err(CoreError::Invalid { .. })));
}

/// A helper is hidden unless a probed model the policy allows for the student can answer.
#[tokio::test]
async fn hidden_without_a_usable_model() {
    let t = setup_without_model().await;
    t.on(&t.eli, "hint_tutor").await;
    assert!(t.status(&t.answers).await.hint_tutor.is_none(), "no provider");
    assert_eq!(t.refused("hint_tutor", &t.answers).await, Some(Refusal::NotAvailable));
    t.model("http://localhost:11434/v1", None).await;
    assert!(t.status(&t.answers).await.hint_tutor.is_none(), "only an unprobed model");
    t.model("https://api.example.com/v1", Some(probed())).await;
    assert!(t.status(&t.answers).await.hint_tutor.is_none(), "a cloud model without the allowance");
    sqlx::query("UPDATE ai_feature_setting SET allow_cloud_class='D2' WHERE feature_key='hint_tutor'")
        .execute(&t.pool)
        .await
        .unwrap();
    assert!(t.status(&t.answers).await.hint_tutor.is_some_and(|h| h.offer.on), "cloud allowed for student work");
    sqlx::query("UPDATE ai_feature_setting SET allow_cloud_class=NULL WHERE feature_key='hint_tutor'")
        .execute(&t.pool)
        .await
        .unwrap();
    t.model("http://localhost:11435/v1", Some(probed())).await;
    assert!(t.status(&t.answers).await.hint_tutor.is_some_and(|h| h.offer.on), "a probed local model");
    // Not shipped: a library without the hint tutor's template.
    t.gw.set_prompts(PromptLibrary::default());
    assert!(t.status(&t.answers).await.hint_tutor.is_none());
    assert_eq!(t.refused("hint_tutor", &t.answers).await, Some(Refusal::NotAvailable));
}

/// (15) The tutor's code never reads notes, comments, birthdates or companions, and reads the
/// answer key only where S350 builds the hint context (`context.rs`) and S352 the key screen
/// (`keys.rs`).
#[test]
fn tutor_never_reads_sensitive_sources() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/tutor");
    let forbidden = [
        "FROM note",
        "notes::",
        ".notes",
        "comment.body",
        "comments::",
        "birthdate",
        "companions_json",
        "FROM answer_key",
        "keys::lookup",
    ];
    let mut checked = 0;
    for e in std::fs::read_dir(&dir).unwrap() {
        let path = e.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if !name.ends_with(".rs") || name == "tests.rs" {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        let end = (0..lines.len())
            .find(|&i| {
                lines[i].trim() == "#[cfg(test)]"
                    && lines.get(i + 1).is_some_and(|n| n.trim_start().starts_with("mod tests {"))
            })
            .unwrap_or(lines.len());
        for l in &lines[..end] {
            if l.trim_start().starts_with("//") {
                continue;
            }
            for t in forbidden {
                if t == "keys::lookup" && matches!(name.as_str(), "context.rs" | "keys.rs") {
                    continue;
                }
                assert!(!l.contains(t), "{name} reads {t}: {l}");
            }
        }
        checked += 1;
    }
    assert!(checked >= 4, "mod, gate, limits, session");
}

/// S352: two writers of the `word_help` day session (a word lookup and a read-aloud, which takes
/// no lock) both land, numbered in the transaction, each withheld entry still on its own turn.
#[tokio::test]
async fn append_next_numbers_turns_when_written() {
    let t = setup().await;
    let s = session::open_today(&t.pool, &t.eli, "word_help", None, now()).await.unwrap();
    // Both start from the same (stale) row.
    let spoken = Turn::new(s.next_n(), Who::Student, "Add the tops.", now());
    let (_, first) = session::append_next(&t.pool, &s, &[spoken], &[], now()).await.unwrap();
    assert_eq!(first, 1);
    let asked = Turn::new(s.next_n(), Who::Student, "fraction", now());
    let reply = Turn::new(s.next_n() + 1, Who::Helper, "I can't explain that word. Ask a grown-up.", now());
    let held = Withheld { n: reply.n, reason: "answer".into(), text: "It is 3/4.".into(), data: None };
    assert!(
        session::append(&t.pool, &s, &[asked.clone(), reply.clone()], std::slice::from_ref(&held), now())
            .await
            .is_err()
    );
    let (row, first) = session::append_next(&t.pool, &s, &[asked, reply], &[held], now()).await.unwrap();
    assert_eq!(first, 2);
    let ns: Vec<u32> = row.turns().iter().map(|t| t.n).collect();
    assert_eq!(ns, [1, 2, 3]);
    let g = read(&t.pool, &t.g, &row.id, now()).await.unwrap();
    assert_eq!(g["turns"][2]["withheld"]["text"], json!("It is 3/4."), "the withheld entry moved with its turn");
    assert!(g["turns"][1].get("withheld").is_none_or(|w| w.is_null()));
}
