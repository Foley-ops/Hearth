//! The S316 Check: dummy features run end to end through the framework. Their answers land in the
//! drafts inbox, nothing changes before a guardian accepts, and every guardrail holds.

use chrono::{DateTime, NaiveDate, Utc};
use hearth_core::CoreError;
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{Audience, ENGINE_ONLY, FEATURES, LISTENS, OWN_COMMAND};
use hearth_core::ai::mock::MockReply;
use hearth_core::ai::prompts::{self, PromptLibrary, Template};
use hearth_core::ai::validate::{self, Fallback};
use serde_json::{Value, json};

use super::dummy::{self, ADULT, EVIDENCE, GUARDIAN, SCHEDULED, VISION};
use super::testing::{AiKit, MODEL, fixtures, seed_answer_key, turn_off, turn_on, wait_started};
use super::*;
use crate::commands::proposals::INBOX;

fn input(a: &AiKit) -> Value {
    json!({ "studentId": a.k.eli, "courseId": a.k.course })
}

/// The happy-path fixture's JSON.
fn fixture() -> Value {
    let text = std::fs::read_to_string(fixtures("test_dummy").join("test_dummy_1.json")).unwrap();
    serde_json::from_str::<Value>(&text).unwrap()["json"].clone()
}

fn answer(title: &str, body: &str) -> MockReply {
    MockReply::Json(
        json!({ "title": title, "body": body, "lessons": [{ "unit": "u1", "title": "Equivalent fractions" }] }),
    )
}

fn h(a: &AiKit) -> String {
    a.k.guardian.household_id.clone()
}

/// Check 1: The answer becomes three pending drafts in one group, with provenance; nothing else changes.
#[tokio::test]
async fn dummy_output_lands_in_drafts_inbox() {
    let a = AiKit::new("test_dummy").await;
    let (lessons, units) = (a.count("lesson").await, a.count("unit").await);
    let out = a.run(&a.k.guardian, "test_dummy", input(&a)).await.unwrap();
    assert_eq!(out["draftIds"].as_array().unwrap().len(), 3);
    assert_eq!((out["status"].clone(), out["where"].clone()), (json!("pending"), json!(INBOX)));
    assert_eq!(out["summary"], "Fractions review for Eli");
    let d = a.pending("test_dummy").await;
    assert_eq!(d.len(), 3);
    for (i, x) in d.iter().enumerate() {
        assert_eq!(x["source"], "ai");
        assert_eq!(x["promptVersion"], "test_dummy@1");
        assert_eq!(x["model"], MODEL);
        assert!(x["providerId"].is_string());
        assert_eq!(x["payload"]["op"], "create");
        assert_eq!(x["payload"]["meta"]["groupId"], d[0]["payload"]["meta"]["groupId"]);
        assert_eq!(x["payload"]["meta"]["part"], json!(i + 1));
        assert_eq!(x["payload"]["meta"]["of"], json!(3));
        assert_eq!(x["payload"]["meta"]["summary"], "Fractions review for Eli");
    }
    assert!(d[0]["payload"]["meta"]["groupId"].is_string());
    assert_eq!(d[0]["targetType"], "documents");
    assert_eq!(d[0]["payload"]["data"]["body"], "Two short lessons for Eli.", "names restored");
    assert_eq!(d[0]["payload"]["data"]["studentIds"], json!([a.k.eli]));
    assert_eq!((d[1]["targetType"].clone(), d[2]["targetType"].clone()), (json!("lessons"), json!("lessons")));
    assert_eq!(
        d[1]["payload"]["data"],
        json!({ "unitId": a.k.unit, "title": "Equivalent fractions", "studentId": a.k.eli })
    );
    assert_eq!((a.count("lesson").await, a.count("unit").await), (lessons, units), "a pending draft changes nothing");
}

/// Check 2: Accepting applies through the normal command; a document applies nothing.
#[tokio::test]
async fn accept_applies_through_the_normal_command() {
    let a = AiKit::new("test_dummy").await;
    a.run(&a.k.guardian, "test_dummy", input(&a)).await.unwrap();
    let d = a.pending("test_dummy").await;
    let before = a.count("lesson").await;
    let out = a.k.guardian("draft.accept", json!({ "id": d[1]["id"] })).await.unwrap();
    assert_eq!(a.count("lesson").await, before + 1);
    let (unit, title): (String, String) = sqlx::query_as("SELECT unit_id, title FROM lesson WHERE id=?")
        .bind(out["result"]["id"].as_str().unwrap())
        .fetch_one(&a.k.app.pool)
        .await
        .unwrap();
    assert_eq!((unit, title), (a.k.unit.clone(), "Equivalent fractions".to_string()), "the ref resolved to the unit");
    let doc = a.k.guardian("draft.accept", json!({ "id": d[0]["id"] })).await.unwrap();
    assert_eq!(doc["result"], Value::Null);
    assert_eq!(doc["draft"]["status"], "accepted");
    assert_eq!(a.count("lesson").await, before + 1, "a document writes nothing");
    let again = a.k.guardian("draft.accept", json!({ "id": d[1]["id"] })).await;
    assert!(matches!(again, Err(CoreError::Conflict(_))), "{again:?}");
}

/// Check 3: The model sees refs and labels, never ids, names, birthdates or the answer key.
#[tokio::test]
async fn model_never_sees_ids_or_real_names() {
    let a = AiKit::new("test_dummy").await;
    seed_answer_key(&a.k, &a.k.eli_textbook, &[("1.1.1", "SECRET-ANSWER-42")]).await;
    a.run(&a.k.guardian, "test_dummy", input(&a)).await.unwrap();
    let sent = a.sent();
    for never in [&a.k.eli, &a.k.course, &a.k.unit, "Eli", "2015-09-01", "SECRET-ANSWER-42"] {
        assert!(!sent.contains(never), "{never} was sent: {sent}");
    }
    assert!(sent.contains("Student A") && sent.contains("u1"), "{sent}");
    assert_eq!(a.requests().len(), 1);
}

/// Check 4: A ref the model made up stores nothing, and the bad answer is not kept in the cache.
#[tokio::test]
async fn unknown_ref_stores_nothing() {
    let mut a = AiKit::new("test_dummy").await;
    let bad = json!({ "title": "T", "body": "B", "lessons": [{ "unit": "u9", "title": "x" }] });
    a.mock_with(|m| m.on("test_dummy@1", [MockReply::Json(bad)]));
    let e = a.run(&a.k.guardian, "test_dummy", input(&a)).await.unwrap_err();
    assert!(matches!(e, CoreError::Unavailable(ref m) if m.contains("output.lessons[0].unit")), "{e:?}");
    assert!(a.pending("test_dummy").await.is_empty(), "all or none");
    // Try again: the model is asked again (no cache hit) and the good answer is stored.
    a.mock_with(|m| m);
    a.run(&a.k.guardian, "test_dummy", input(&a)).await.unwrap();
    assert_eq!(a.requests().len(), 1);
    assert!(!a.outcomes().await.contains(&"cache_hit".to_string()));
    assert_eq!(a.pending("test_dummy").await.len(), 3);
}

/// Check 5: An answer that never validates stores nothing.
#[tokio::test]
async fn invalid_answer_twice_stores_nothing() {
    let mut a = AiKit::new("test_dummy").await;
    a.mock_with(|m| m.on("test_dummy@1", [MockReply::InvalidJson("nope".into())]));
    let e = a.run(&a.k.guardian, "test_dummy", input(&a)).await.unwrap_err();
    assert!(matches!(e, CoreError::Unavailable(ref m) if m.contains("couldn't be used")), "{e:?}");
    assert!(a.pending("test_dummy").await.is_empty());
    assert_eq!(a.outcomes().await, ["invalid_output", "invalid_output"]);
}

/// Check 6: A `fallback: text` template turns a plain answer into one plain document, not kept in the
/// cache.
#[tokio::test]
async fn text_fallback_is_one_plain_document() {
    let mut a = AiKit::new("test_dummy").await;
    let mut lib = dummy::library();
    lib.insert(Template { fallback: Fallback::Text, ..dummy::template(ADULT.spec()) });
    a.k.app.ai.set_prompts(lib);
    a.mock_with(|m| m.on("test_dummy@1", [MockReply::InvalidJson("A plain plan for Student A.".into())]));
    let out = a.run(&a.k.guardian, "test_dummy", input(&a)).await.unwrap();
    assert_eq!(out["draftIds"].as_array().unwrap().len(), 1);
    let d = a.pending("test_dummy").await;
    assert_eq!(d.len(), 1);
    assert_eq!(d[0]["targetType"], "documents");
    assert_eq!(
        d[0]["payload"]["data"],
        json!({ "kind": "test_dummy", "title": "Test dummy", "body": "A plain plan for Eli." })
    );
    assert_eq!(d[0]["payload"]["meta"]["unstructured"], json!(true));
    assert!(d[0]["payload"]["meta"].get("groupId").is_none(), "one draft is not a group");
    assert_eq!(a.count("ai_cache").await, 0, "a plain-text answer is not reused");
}

/// Check 7: Off, not shipped, or no model that can serve it: hidden, and refused before anything is read.
#[tokio::test]
async fn off_feature_is_hidden_and_refused() {
    let a = AiKit::new("test_dummy").await;
    let listed = |v: &Value, key: &str| v["features"].as_array().unwrap().iter().any(|f| f["key"] == key);
    let on = a.k.guardian("ai.features", json!({})).await.unwrap();
    assert!(listed(&on, "test_dummy"));
    assert_eq!(on["inbox"], json!(true));
    assert_eq!(on["features"][0], json!({ "key": "test_dummy", "label": "Test dummy" }));

    turn_off(&a.k.app, &a.k.guardian, "test_dummy").await;
    assert!(!listed(&a.k.guardian("ai.features", json!({})).await.unwrap(), "test_dummy"));
    let e = a.k.guardian("ai.run", json!({ "feature": "test_dummy", "input": input(&a) })).await.unwrap_err();
    assert!(matches!(e, CoreError::Unavailable(ref m) if m.contains("turned off")), "{e:?}");
    assert_eq!(a.outcomes().await, ["denied_feature_off"]);
    assert_eq!(ADULT.calls_in(&h(&a)), 0, "no context was built");

    turn_on(&a.k.app, &a.k.guardian, "test_dummy", None).await;
    a.k.app.ai.set_prompts(PromptLibrary::builtin().unwrap());
    assert!(!listed(&a.k.guardian("ai.features", json!({})).await.unwrap(), "test_dummy"));
    let e = a.k.guardian("ai.run", json!({ "feature": "test_dummy", "input": input(&a) })).await.unwrap_err();
    assert!(matches!(e, CoreError::Invalid { ref message, .. } if message.contains("isn't available yet")), "{e:?}");
    let e = a.k.guardian("ai.run", json!({ "feature": "nonsense" })).await.unwrap_err();
    assert!(matches!(e, CoreError::Invalid { ref message, .. } if message == "Unknown AI feature"), "{e:?}");
    a.k.app.ai.set_prompts(dummy::library());

    // A feature that needs images is hidden while only a text model is set up.
    turn_on(&a.k.app, &a.k.guardian, "test_dummy_vision", None).await;
    assert!(!listed(&a.k.guardian("ai.features", json!({})).await.unwrap(), "test_dummy_vision"));
    a.caps(r#"{"probeVersion":1,"images":true}"#).await;
    assert!(listed(&a.k.guardian("ai.features", json!({})).await.unwrap(), "test_dummy_vision"));

    // No model at all: every feature is hidden.
    sqlx::query("DELETE FROM ai_model").execute(&a.k.app.pool).await.unwrap();
    assert_eq!(a.k.guardian("ai.features", json!({})).await.unwrap()["features"], json!([]));
    assert_eq!(ADULT.calls_in(&h(&a)), 0);
    assert_eq!(VISION.calls_in(&h(&a)), 0);
}

/// Check 8: Who may run what is checked before any record is read; students never reach AI features.
#[tokio::test]
async fn audience_checked_before_context() {
    let a = AiKit::new("test_dummy").await;
    for f in all() {
        turn_on(&a.k.app, &a.k.guardian, f.key(), None).await;
    }
    let req = |key: &str| json!({ "feature": key, "input": input(&a) });
    for f in all() {
        if f.spec().audience == Audience::Guardian {
            let r = a.k.as_actor(&a.k.coteacher, "ai.run", req(f.key())).await;
            assert!(matches!(r, Err(CoreError::Forbidden(_))), "{}: {r:?}", f.key());
        }
        for s in [&a.k.eli, &a.k.june] {
            let r = a.k.as_student(s, "ai.run", req(f.key())).await;
            assert!(matches!(r, Err(CoreError::Forbidden(_))), "{}: {r:?}", f.key());
        }
    }
    for d in [&ADULT, &GUARDIAN, &SCHEDULED, &EVIDENCE, &VISION] {
        assert_eq!(d.calls_in(&h(&a)), 0, "{}: no context was built", d.spec().key);
    }
    assert!(matches!(a.k.as_student(&a.k.eli, "ai.features", json!({})).await, Err(CoreError::Forbidden(_))));
    let co = a.k.as_actor(&a.k.coteacher, "ai.features", json!({})).await.unwrap();
    let keys: Vec<&str> = co["features"].as_array().unwrap().iter().map(|f| f["key"].as_str().unwrap()).collect();
    // Only the adult-audience features (the syllabus from S321, and the dummy), every one on, that
    // the kit's model can serve (it has no image support, so the vision dummy stays hidden). The kit
    // has no speech engine, so an engine-only feature (narration transcription) stays hidden too.
    let adult: Vec<&str> = all()
        .iter()
        .filter(|f| {
            f.spec().audience == Audience::Adult
                && f.spec().needs.iter().all(|c| ADULT.spec().needs.contains(c))
                && f.asks_model()
        })
        .map(|f| f.key())
        .collect();
    assert!(adult.contains(&"test_dummy"));
    assert_eq!(keys, adult);
    assert_eq!(co["inbox"], json!(false));
    // A co-teacher's run goes to the guardian's inbox; they learn only that it is there.
    let out = a.run(&a.k.coteacher, "test_dummy", input(&a)).await.unwrap();
    assert_eq!(out, json!({ "status": "pending", "where": INBOX, "count": 3 }));
    assert_eq!(a.pending("test_dummy").await.len(), 3);
}

/// Check 9: A context that says D1 cannot lower a D2 feature's class: a cloud model allowed only D1 is
/// refused.
#[tokio::test]
async fn class_floor_and_cloud_policy() {
    let a = AiKit::at("test_dummy_guardian", "https://api.example.com/v1", Some(DataClass::D1)).await;
    let e = a.run(&a.k.guardian, "test_dummy_guardian", input(&a)).await.unwrap_err();
    assert!(matches!(e, CoreError::Unavailable(ref m) if m.contains("cloud model")), "{e:?}");
    assert_eq!(GUARDIAN.calls_in(&h(&a)), 1, "the context (D1) was built, then the D2 floor applied");
    assert_eq!(a.outcomes().await, ["denied_cloud_not_allowed"]);
    assert!(a.requests().is_empty());
    assert!(a.pending("test_dummy_guardian").await.is_empty());
}

/// Check 10: The same cached answer, mapped to the same drafts, returns the drafts already waiting; mapped
/// to different records, it stores new ones.
#[tokio::test]
async fn cached_repeat_returns_the_same_pending_drafts() {
    let a = AiKit::new("test_dummy").await;
    let first = a.run(&a.k.guardian, "test_dummy", input(&a)).await.unwrap();
    let again = a.run(&a.k.guardian, "test_dummy", input(&a)).await.unwrap();
    assert_eq!(first["draftIds"], again["draftIds"]);
    assert_eq!(a.pending("test_dummy").await.len(), 3, "not 6");
    assert_eq!(a.outcomes().await, ["ok", "cache_hit"]);
    assert_eq!(a.requests().len(), 1);
    // Another course that reads the same to the model (same title, same unit title).
    let pool = &a.k.app.pool;
    let c2 = hearth_core::courses::create(
        pool,
        &a.k.guardian,
        hearth_core::courses::CourseInput {
            title: "Math 5".into(),
            grading_scheme: "points".into(),
            student_ids: vec![a.k.eli.clone()],
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .row
    .id;
    let u2 = hearth_core::lessons::create_unit(pool, &a.k.guardian, &c2, "Ratios").await.unwrap().id;
    let third = a.run(&a.k.guardian, "test_dummy", json!({ "studentId": a.k.eli, "courseId": c2 })).await.unwrap();
    assert_ne!(third["draftIds"], first["draftIds"]);
    assert_eq!(a.outcomes().await, ["ok", "cache_hit", "cache_hit"]);
    let d = a.pending("test_dummy").await;
    assert_eq!(d.len(), 6);
    assert_eq!(d.iter().filter(|x| x["payload"]["data"]["unitId"] == json!(u2)).count(), 2);
}

/// Check 11: Stop: nothing is stored and the call is logged as cancelled.
#[tokio::test]
async fn cancel_stores_nothing() {
    let mut a = AiKit::new("test_dummy").await;
    a.mock_with(|m| m.on("test_dummy@1", [MockReply::Hang]));
    let id = a.k.guardian("ai.run", json!({ "feature": "test_dummy", "input": input(&a) })).await.unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    wait_started(&a.k).await;
    a.k.guardian("ai.run.cancel", json!({ "runId": id })).await.unwrap();
    let e = a.follow(&a.k.guardian, &id).await.unwrap_err();
    assert!(matches!(e, CoreError::Conflict(ref m) if m == "Cancelled"), "{e:?}");
    assert!(a.pending("test_dummy").await.is_empty());
    assert_eq!(a.outcomes().await, ["cancelled"]);
}

fn utc(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}

fn day(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

/// Check 12: A scheduled feature runs once per period, as Hearth, only while it is on.
#[tokio::test]
async fn scheduled_feature_runs_once_per_period() {
    let mut a = AiKit::new("test_dummy_weekly").await;
    a.mock_with(|m| m.on("test_dummy_weekly@1", [MockReply::Json(fixture())]));
    let app = a.k.app.clone();
    // Saturday 2026-11-14, 03:00 in Chicago: due (from 02:00). One run per student in the course.
    assert_eq!(overnight::tick(app.clone(), utc("2026-11-14T09:00:00Z")).await.unwrap(), 2);
    assert_eq!(a.pending("test_dummy_weekly").await.len(), 6);
    assert_eq!(SCHEDULED.periods_in(&h(&a)), [day("2026-11-14")]);
    // Later the same week: nothing new.
    assert_eq!(overnight::tick(app.clone(), utc("2026-11-15T16:00:00Z")).await.unwrap(), 0);
    assert_eq!(a.pending("test_dummy_weekly").await.len(), 6);
    // The next Saturday, 01:00 local, is still last week's period; 03:00 is the new one.
    assert_eq!(overnight::tick(app.clone(), utc("2026-11-21T07:00:00Z")).await.unwrap(), 0);
    assert_eq!(overnight::tick(app.clone(), utc("2026-11-21T09:00:00Z")).await.unwrap(), 2);
    assert_eq!(a.pending("test_dummy_weekly").await.len(), 12);
    assert_eq!(SCHEDULED.periods_in(&h(&a)), [day("2026-11-14"), day("2026-11-21")]);
    // The AI log names Hearth, not a person.
    let log = hearth_core::ai::ledger::list(&app.pool, &a.k.guardian, &Default::default()).await.unwrap();
    assert!(!log.is_empty() && log.iter().all(|r| r.who == "Hearth (scheduled)"), "{log:?}");
    // Off: nothing runs, and nothing is logged.
    turn_off(&app, &a.k.guardian, "test_dummy_weekly").await;
    let calls = a.count("ai_call_log").await;
    assert_eq!(overnight::tick(app.clone(), utc("2026-11-28T09:00:00Z")).await.unwrap(), 0);
    assert_eq!((a.count("ai_call_log").await, a.pending("test_dummy_weekly").await.len()), (calls, 12));
}

#[test]
fn due_period_is_the_latest_weekday_hour_passed() {
    let tz = Utc;
    let s = Schedule::Weekly { weekday: chrono::Weekday::Sat, from_hour: 2 };
    assert_eq!(overnight::due_period(utc("2026-11-14T02:00:00Z"), &tz, s), day("2026-11-14"));
    assert_eq!(overnight::due_period(utc("2026-11-14T01:59:00Z"), &tz, s), day("2026-11-07"));
    assert_eq!(overnight::due_period(utc("2026-11-20T23:00:00Z"), &tz, s), day("2026-11-14"));
}

/// Check 13: Warnings reach the inbox: a real name in the answer, a number nobody gave the model, a
/// placeholder label that names nobody.
#[tokio::test]
async fn warnings_reach_the_inbox() {
    let mut a = AiKit::new("test_dummy").await;
    for key in ["test_dummy_evidence", "test_dummy_guardian"] {
        turn_on(&a.k.app, &a.k.guardian, key, None).await;
    }
    a.mock_with(|m| {
        m.on("test_dummy@1", [answer("Review for Eli", "Eli did well.")])
            .on("test_dummy_evidence@1", [answer("Review", "Student A scored 97% last week.")])
            .on("test_dummy_guardian@1", [answer("Review", "Student B can help Student A.")])
    });
    let warnings = |d: &Value| -> Vec<String> {
        d["payload"]["meta"]["warnings"]
            .as_array()
            .map(|w| w.iter().map(|x| x.as_str().unwrap().to_string()).collect())
            .unwrap_or_default()
    };
    a.run(&a.k.guardian, "test_dummy", input(&a)).await.unwrap();
    for d in a.pending("test_dummy").await {
        assert_eq!(warnings(&d), ["possible_real_name"]);
    }
    a.run(&a.k.guardian, "test_dummy_evidence", input(&a)).await.unwrap();
    let ev = a.pending("test_dummy_evidence").await;
    assert_eq!(ev.len(), 2);
    for d in &ev {
        assert_eq!(warnings(d), ["number_not_in_evidence"], "every draft of the group");
        assert_eq!(d["payload"]["meta"]["unsourced"], json!(["97"]));
    }
    assert_eq!(ev[0]["payload"]["data"]["body"], "Eli scored 97% last week.");
    a.run(&a.k.guardian, "test_dummy_guardian", input(&a)).await.unwrap();
    for d in a.pending("test_dummy_guardian").await {
        assert_eq!(warnings(&d), ["placeholder_name"]);
    }
}

/// Check 14: Every shipped feature template has a feature, and every feature a template that matches
/// its spec. Only the allow-listed document features may fall back to plain text.
#[test]
fn catalog_matches_templates() {
    let lib = PromptLibrary::builtin().unwrap();
    let adult = |a: Audience| matches!(a, Audience::Guardian | Audience::Adult);
    for (_, text) in prompts::BUILTIN {
        let feature = text.lines().find_map(|l| l.strip_prefix("feature:")).map(str::trim).unwrap_or_default();
        let Some(spec) = FEATURES.iter().find(|s| s.key == feature) else { continue };
        // A view feature (S355, translation) has its own command and no AiFeature.
        if adult(spec.audience) && !OWN_COMMAND.contains(&feature) {
            assert!(CATALOG.iter().any(|f| f.key() == feature), "{feature} has a template but no AiFeature");
        }
    }
    for f in CATALOG {
        let spec =
            FEATURES.iter().find(|s| s.key == f.key()).unwrap_or_else(|| panic!("{} is not in FEATURES", f.key()));
        assert!(std::ptr::eq(spec, f.spec()) || spec == f.spec(), "{}: its spec is FEATURES' row", f.key());
        assert!(adult(spec.audience), "{}: only guardian and adult features are in the catalog", f.key());
        // An engine-only feature (S348) ships no template: the speech engine alone answers it.
        if !f.asks_model() {
            assert!(ENGINE_ONLY.contains(&f.key()), "{}: a feature that asks no model is engine-only", f.key());
            assert!(lib.get(f.template()).is_none(), "{}: an engine-only feature has no template", f.key());
            continue;
        }
        let t = lib.get(f.template()).unwrap_or_else(|| panic!("{} has no template", f.key()));
        assert_eq!(t.tier, spec.tier, "{}", f.key());
        assert_eq!(t.data_class, spec.class, "{}: the template declares the feature's class", f.key());
        assert!(t.output_schema.is_some(), "{}: features answer in JSON", f.key());
        if matches!(t.fallback, Fallback::Text) {
            assert!(TEXT_FALLBACK.contains(&f.key()), "{}: only document features fall back to text", f.key());
        }
    }
    for k in TEXT_FALLBACK {
        assert!(FEATURES.iter().any(|s| s.key == *k), "{k}");
    }
    let mut keys: Vec<&str> = all().iter().map(|f| f.key()).collect();
    let n = keys.len();
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), n, "catalog keys are unique");
}

/// The template's input properties each appear as a placeholder, and its fixture is a valid reply.
fn check_fixture(f: &dyn AiFeature, t: &Template) {
    let props = t.input_schema["properties"].as_object().cloned().unwrap_or_default();
    for p in props.keys() {
        let re = regex::Regex::new(&format!(r"\{{\{{\s*{}\s*(\||\.|\}}\}})", regex::escape(p))).unwrap();
        assert!(re.is_match(&t.body), "{}: input {p} is never placed in the prompt", f.key());
    }
    let path = fixtures(f.key()).join(format!("{}.json", t.version_tag().replace('@', "_")));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("missing fixture {}", path.display()));
    let reply: MockReply = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    if let (MockReply::Json(v), Some(schema)) = (&reply, &t.output_schema) {
        let validator = validate::compile(schema).unwrap();
        validate::check(&validator, v).unwrap_or_else(|e| panic!("{}: {e:?}", path.display()));
    }
    for never in ["Eli", "June", "Nick"] {
        assert!(!text.contains(never), "{}: fixtures use labels, never names", path.display());
    }
}

/// Check 15: Every feature has a fixture for its current prompt version that its schema accepts.
#[test]
fn every_feature_has_a_valid_fixture() {
    let lib = PromptLibrary::builtin().unwrap();
    // An engine-only feature has no template and no model fixture: its fixtures are the speech
    // recordings its own tests use (`fixtures/speech`).
    for f in CATALOG.iter().filter(|f| f.asks_model()) {
        check_fixture(*f, lib.get(f.template()).unwrap());
    }
    // The framework's own dummy, so this test is never empty.
    check_fixture(&ADULT, &dummy::template(ADULT.spec()));
}

/// S348: every catalog feature that listens is one the gateway lets transcribe (`LISTENS`), and
/// every adult listening feature is in the catalog.
#[test]
fn speech_features_declare_listens() {
    for f in CATALOG {
        assert_eq!(f.listens(), LISTENS.contains(&f.key()), "{}", f.key());
        assert!(f.asks_model() || f.listens(), "{}: a feature that asks no model must listen", f.key());
    }
    for k in LISTENS {
        let spec = FEATURES.iter().find(|s| s.key == *k).unwrap();
        // Voice typing (S355) has its own command, `a11y.voiceType`.
        if matches!(spec.audience, Audience::Guardian | Audience::Adult) && !OWN_COMMAND.contains(k) {
            assert!(CATALOG.iter().any(|f| f.key() == *k), "{k} listens but has no AiFeature");
        }
    }
}

/// Check 16: Context builders never read what must never be sent (outside tests and comments).
#[test]
fn context_builders_never_read_forbidden_sources() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ai_features");
    let forbidden = [
        "answer_key",
        "answers::",
        "FROM note",
        "notes::",
        ".notes",
        "comment.body",
        "comments::list",
        "birthdate",
        "companions_json",
        "sqlx::",
        "students::get(",
        "registry()",
    ];
    let mut checked = 0;
    for e in std::fs::read_dir(&dir).unwrap() {
        let path = e.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if !name.ends_with(".rs") || matches!(name.as_str(), "testing.rs" | "tests.rs" | "dummy.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        // Up to the inline test module (`#[cfg(test)]` then `mod tests`), matched line by line.
        let end = (0..lines.len())
            .find(|&i| {
                lines[i].trim() == "#[cfg(test)]"
                    && lines
                        .get(i + 1)
                        .is_some_and(|n| n.trim_start().trim_start_matches("pub(crate) ").starts_with("mod tests {"))
            })
            .unwrap_or(lines.len());
        for l in &lines[..end] {
            if l.trim_start().starts_with("//") {
                continue;
            }
            for t in forbidden {
                // The evals run a case's setup commands as the guardian (a registry call); they
                // build no context, so that one token is allowed there.
                if name == "evals.rs" && t == "registry()" {
                    continue;
                }
                // A module path (`answers::`) is matched only where a name starts: it is the
                // answer-key module, not the `photo_answers::` feature (S335). Every other token
                // is matched anywhere.
                let hit = l.match_indices(t).any(|(i, _)| {
                    !t.ends_with("::") || !l[..i].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_')
                });
                assert!(!hit, "{name} uses {t}: {l}");
            }
        }
        checked += 1;
    }
    assert!(checked >= 4, "mod, run, overnight and evidence are scanned");
}

/// Another household's guardian naming A's records gets "not found", and nothing is sent or
/// stored.
#[tokio::test]
async fn test_dummy_refuses_another_households_ids() {
    let mut a = AiKit::new("test_dummy").await;
    let b = a.other_household("test_dummy").await;
    let e = a.run(&b, "test_dummy", input(&a)).await.unwrap_err();
    assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
    assert!(a.requests().is_empty());
    assert_eq!(a.count("ai_draft").await, 0);
    // B's own student with A's course is refused too.
    let zed: String = sqlx::query_scalar("SELECT id FROM student WHERE household_id=?")
        .bind(&b.household_id)
        .fetch_one(&a.k.app.pool)
        .await
        .unwrap();
    let e = a.run(&b, "test_dummy", json!({ "studentId": zed, "courseId": a.k.course })).await.unwrap_err();
    assert!(matches!(e, CoreError::NotFound(_)), "A's course is not B's: {e:?}");
    assert_eq!(a.count("ai_draft").await, 0);
}

#[test]
fn ref_kinds_are_distinct() {
    let mut letters: Vec<&str> = REF_KINDS.iter().map(|(l, _)| *l).collect();
    let mut names: Vec<&str> = REF_KINDS.iter().map(|(_, n)| *n).collect();
    assert!(
        letters.iter().all(|l| l.len() == 1 && l.chars().all(|c| c.is_ascii_lowercase())),
        "record kinds use one letter"
    );
    let n = letters.len();
    letters.sort();
    letters.dedup();
    names.sort();
    names.dedup();
    assert_eq!((letters.len(), names.len()), (n, n));
}

#[test]
fn refs_resolve_only_what_was_given() {
    let mut r = Refs::default();
    assert_eq!(r.add("u", "unit-a"), "u1");
    assert_eq!(r.add("u", "unit-b"), "u2");
    assert_eq!(r.add("u", "unit-a"), "u1", "the same id keeps its ref");
    assert_eq!(r.add("s", "eli"), "s1", "each kind counts from 1");
    assert_eq!(r.id("u", "u2", "unit").unwrap(), "unit-b");
    for (kind, bad) in [("u", "u3"), ("s", "u1"), ("u", "unit-a"), ("u", "")] {
        let e = r.id(kind, bad, "unit").unwrap_err();
        assert!(matches!(e, CoreError::Invalid { ref field, .. } if field == "unit"), "{e:?}");
    }
}
