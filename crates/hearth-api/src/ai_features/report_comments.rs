//! S339 · Report-card comments (`report_comments`, D2, guardian): "Report comments (AI)" on the
//! gradebook, for the selected student. For the term the report card names (`terms::pick`), the
//! model gets each course's record as code computed it (average to date, the term's graded work as
//! "5 / 6", work counts, textbook titles), up to six starred samples (the guardian's captions and
//! the first 600 characters of typed work) and attendance, and writes one short paragraph per
//! course: a strength and a next step.
//!
//! The answer becomes one pending `documents` draft with the same contract as a connected app's
//! `hearth_draft_report_comments` (`proposals::report_comments`: `{kind, title, studentId,
//! termId, comments [{courseId, body}]}`), plus `sections` so the inbox shows the text. Accepting
//! it writes nothing, and never a grade: the parent decides grades. Numbers in the comments must be
//! ones Hearth gave it, or the inbox says "Check numbers".
//!
//! The same comments are also drafted overnight, once per term per student, the Saturday before
//! the term's last week (`Schedule::BeforeTermsLastWeek`, ADR-173), while the feature is on and a
//! model may take D2; a student who already has comments for that term is skipped.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use async_trait::async_trait;
use chrono::Weekday;
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::{CoreError, CoreResult, courses, drafts, students};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::records::{self, Depth, SampleOpts};
use super::{AiFeature, Context, Due, Refs, Schedule};
use crate::Ctx;
use crate::commands::proposals::{self, Proposal};
use crate::registry::parse;

pub struct ReportComments;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("report_comments").expect("report_comments is in FEATURES"));

/// The most starred samples the comments may draw on.
const MAX_SAMPLES: usize = 6;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    student_id: String,
    term_id: Option<String>,
}

#[async_trait]
impl AiFeature for ReportComments {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        let mut refs = Refs::default();
        // Household-scoped: another household's student (or term) is NotFound.
        let (student, s) = records::student_brief(ctx, req.student_id.trim(), &mut refs).await?;
        let scope = records::term_scope(ctx, req.term_id.as_deref()).await?;
        let list = courses::list(ctx.pool(), &ctx.actor()?.household_id, Some(&s.id)).await?;
        if list.is_empty() {
            return Err(CoreError::invalid("studentId", format!("{} has no courses yet", s.display_name)));
        }
        let mut courses = vec![];
        let mut titles = Map::new();
        for c in list.iter().take(records::MAX_COURSES) {
            let v = records::course_record(ctx, &s, c, Some(&scope), Depth::Performance, &mut refs).await?;
            titles.insert(v["ref"].as_str().unwrap_or_default().to_string(), v["title"].clone());
            courses.push(v);
        }
        let opts = SampleOpts {
            with_captions: true,
            with_text: true,
            only_uncaptioned: false,
            captionable_only: false,
            max: MAX_SAMPLES,
        };
        let samples: Vec<Value> =
            records::samples(ctx, &s, &scope, opts, &mut refs).await?.into_iter().map(|x| x.value).collect();
        let attendance = records::attendance(ctx, &s, &scope).await?;
        let prompt = json!({
            "student": student,
            "term": scope.brief(),
            "courses": courses,
            "samples": samples,
            "attendance": attendance,
        });
        let keep = json!({
            "studentId": s.id,
            "termId": scope.id,
            "summary": format!("Report comments: {} · {}", s.display_name, scope.name.trim()),
            "courses": titles,
        });
        Ok(Context::new(prompt, DataClass::D2, vec![s.id.clone()], refs).with_keep(keep))
    }

    /// One `documents` draft (`proposals::report_comments`, the MCP tool's contract), with the
    /// comments again as `sections` (course title and paragraph) for the inbox's "Show text".
    async fn drafts(&self, ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let student = students::get_in(ctx.pool(), ctx.actor()?, c.keep["studentId"].as_str().unwrap_or("")).await?;
        let mut seen = BTreeSet::new();
        let mut list = vec![];
        let mut sections = vec![];
        for (i, cm) in out["comments"].as_array().map(Vec::as_slice).unwrap_or_default().iter().enumerate() {
            let field = format!("comments[{i}].course");
            let r = cm["course"].as_str().unwrap_or("");
            let id = c.refs.id("c", r, &field)?;
            if !seen.insert(id.to_string()) {
                return Err(CoreError::invalid(field, "Each course once"));
            }
            let body = cm["body"].as_str().unwrap_or("").trim().to_string();
            sections.push(json!({ "heading": c.keep["courses"][r.trim()], "body": body }));
            list.push((id.to_string(), body));
        }
        let mut p = proposals::report_comments(ctx, &student, c.keep["termId"].as_str(), list).await?;
        p.data["sections"] = json!(sections);
        p.meta = json!({ "summary": c.keep["summary"], "studentIds": [student.id] });
        Ok(vec![p])
    }

    fn numbers_from_evidence(&self) -> bool {
        true
    }

    /// Drafted on their own the Saturday before each term's last week, from 05:00 household time
    /// (catching up until that week ends), so they wait in the inbox for the term's last days
    /// (AI_INTEGRATION §4.4 item 6, ADR-173).
    fn schedule(&self) -> Option<Schedule> {
        Some(Schedule::BeforeTermsLastWeek { weekday: Weekday::Sat, from_hour: 5 })
    }

    /// One request per active student with a course, for the term, unless comments for that
    /// student and term are already in the drafts (any status: asked for on demand, from a
    /// connected app, or drafted before), so a student never gets a second set.
    async fn scheduled_inputs(&self, ctx: &Ctx, due: &Due) -> CoreResult<Vec<Value>> {
        let Some(term) = due.term_id.as_deref() else { return Ok(vec![]) };
        let h = &ctx.actor()?.household_id;
        let mut out = vec![];
        for s in students::list(ctx.pool(), h, false).await? {
            if courses::list(ctx.pool(), h, Some(&s.id)).await?.is_empty() {
                continue;
            }
            let drafted = drafts::payloads_about(ctx.pool(), h, "documents", &s.id)
                .await?
                .iter()
                .any(|p| p["data"]["kind"] == "report_comments" && p["data"]["termId"].as_str() == Some(term));
            if !drafted {
                out.push(json!({ "studentId": s.id, "termId": term }));
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use hearth_core::ai::mock::MockReply;

    use super::*;
    use crate::ai_features::testing::AiKit;

    /// The S339 setup: a Fall term, Eli's Section 4.3 graded 5 of 6 with typed work starred
    /// (uncaptioned), and a quick note starred for Eli that must never be sent. Returns the note's
    /// portfolio item id.
    pub(crate) async fn setup(a: &AiKit) -> String {
        let k = &a.k;
        k.guardian("term.create", json!({ "name": "Fall term", "startDate": "2026-08-17", "endDate": "2026-12-18" }))
            .await
            .unwrap();
        k.guardian("grade.set", json!({ "assignmentId": k.eli_assignment, "score": 5 })).await.unwrap();
        k.as_student(
            &k.eli,
            "submission.saveDraft",
            json!({ "id": k.eli_submission, "textBody": "<div>I divided 156 by 12 and got 13.</div>" }),
        )
        .await
        .unwrap();
        let star = |v: Value| async move { k.guardian("portfolio.star", v).await.unwrap() };
        star(json!({ "studentId": k.eli, "sourceType": "submission", "sourceId": k.eli_submission,
                     "onDate": "2026-11-12" }))
        .await;
        let note = star(json!({ "studentId": k.eli, "sourceType": "note", "onDate": "2026-11-12",
                                "caption": "Eli was anxious about tests today" }))
        .await;
        note["id"].as_str().unwrap().to_string()
    }

    /// The S339 Check for report comments: one pending `documents` draft with the MCP tool's
    /// contract lands in the inbox; the model saw code's grade ("5 / 6") and course title, never a
    /// name, an id or the note; nothing changes before or after accept, and no grade is set.
    #[tokio::test]
    async fn report_comments_lands_in_the_drafts_inbox() {
        let a = AiKit::new("report_comments").await;
        setup(&a).await;
        let before = a.live_counts().await;
        let grades = a.count("grade").await;

        let out = a.run(&a.k.guardian, "report_comments", json!({ "studentId": a.k.eli })).await.unwrap();
        let drafts = a.pending("report_comments").await;
        assert_eq!(drafts.len(), 1, "{drafts:#?}");
        assert_eq!(out["draftIds"], json!([drafts[0]["id"]]));
        assert_eq!(out["summary"], "Report comments: Eli · Fall term");
        let d = &drafts[0];
        assert_eq!((d["source"].as_str(), d["promptVersion"].as_str()), (Some("ai"), Some("report_comments@1")));
        assert_eq!((d["targetType"].as_str(), d["targetId"].as_str()), (Some("documents"), Some(a.k.eli.as_str())));
        let data = &d["payload"]["data"];
        assert_eq!(data["kind"], "report_comments");
        assert_eq!(data["title"], "Report comments: Eli", "the MCP tool's title");
        assert_eq!(data["studentId"], json!(a.k.eli));
        assert!(data["termId"].as_str().is_some_and(|t| !t.is_empty()));
        assert_eq!(data["comments"][0]["courseId"], json!(a.k.course));
        let body = data["comments"][0]["body"].as_str().unwrap();
        assert!(body.starts_with("Eli worked steadily"), "names restored: {body}");
        assert_eq!(data["sections"][0], json!({ "heading": "Math 5", "body": body }));
        let warnings = d["payload"]["meta"]["warnings"].as_array().cloned().unwrap_or_default();
        assert!(!warnings.contains(&json!("number_not_in_evidence")), "{}", d["payload"]["meta"]);
        assert_eq!(a.live_counts().await, before, "a pending draft changes nothing");

        let sent = a.sent();
        for want in ["5 / 6", "Math 5", "Sample Math 5", "Section 4.3", "I divided 156 by 12", "averageToDate", "c1"] {
            assert!(sent.contains(want), "{want} not in {sent}");
        }
        for never in ["Eli", "anxious", a.k.eli.as_str(), a.k.course.as_str(), a.k.eli_submission.as_str()] {
            assert!(!sent.contains(never), "{never} was sent");
        }

        let r = a.k.guardian("draft.accept", json!({ "id": d["id"] })).await.unwrap();
        assert_eq!((r["draft"]["status"].as_str(), &r["result"]), (Some("accepted"), &Value::Null));
        assert_eq!(a.live_counts().await, before);
        assert_eq!(a.count("grade").await, grades, "no grade is ever filled in");
    }

    /// A number the model made up gets "Check numbers".
    #[tokio::test]
    async fn report_comments_number_warning() {
        let mut a = AiKit::new("report_comments").await;
        setup(&a).await;
        let reply =
            json!({ "comments": [{ "course": "c1", "body": "Student A scored 97% on every test this term." }] });
        a.mock_with(|m| m.on("report_comments@1", [MockReply::Json(reply)]));
        a.run(&a.k.guardian, "report_comments", json!({ "studentId": a.k.eli })).await.unwrap();
        let d = &a.pending("report_comments").await[0];
        assert_eq!(d["payload"]["meta"]["warnings"], json!(["number_not_in_evidence"]));
        assert_eq!(d["payload"]["meta"]["unsourced"], json!(["97"]));
    }

    /// A course the model wasn't given, or the same course twice, stores nothing.
    #[tokio::test]
    async fn report_comments_refuses_unknown_or_repeated_courses() {
        for comments in [
            json!([{ "course": "c9", "body": "Fine work." }]),
            json!([{ "course": "c1", "body": "Fine work." }, { "course": "c1", "body": "Again." }]),
        ] {
            let mut a = AiKit::new("report_comments").await;
            setup(&a).await;
            a.mock_with(|m| m.on("report_comments@1", [MockReply::Json(json!({ "comments": comments }))]));
            assert!(a.run(&a.k.guardian, "report_comments", json!({ "studentId": a.k.eli })).await.is_err());
            assert_eq!(a.count("ai_draft").await, 0);
        }
    }

    /// No term yet, or a student with no courses: refused before any model call.
    #[tokio::test]
    async fn report_comments_needs_a_term_and_courses() {
        let a = AiKit::new("report_comments").await;
        let e = a.run(&a.k.guardian, "report_comments", json!({ "studentId": a.k.eli })).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "termId"), "{e:?}");
        setup(&a).await;
        let sid = a.k.guardian("student.create", json!({ "displayName": "Rose", "birthdate": "2018-04-02" })).await;
        let sid = sid.unwrap()["id"].as_str().unwrap().to_string();
        let e = a.run(&a.k.guardian, "report_comments", json!({ "studentId": sid })).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "studentId"), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
    }

    /// A household-local time ("2026-12-12 05:30", the Kit's household is in Chicago) as UTC.
    async fn local(a: &AiKit, at: &str) -> chrono::DateTime<chrono::Utc> {
        use chrono::TimeZone;
        let h = hearth_core::household::get(&a.k.app.pool, &a.k.guardian.household_id).await.unwrap();
        let t = chrono::NaiveDateTime::parse_from_str(at, "%Y-%m-%d %H:%M").unwrap();
        h.tz().from_local_datetime(&t).earliest().unwrap().with_timezone(&chrono::Utc)
    }

    /// The pending report comments as (student id, term id).
    async fn drafted(a: &AiKit) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = a
            .pending("report_comments")
            .await
            .iter()
            .map(|d| {
                let data = &d["payload"]["data"];
                (data["studentId"].as_str().unwrap().to_string(), data["termId"].as_str().unwrap_or("").to_string())
            })
            .collect();
        v.sort();
        v
    }

    async fn fall_term(a: &AiKit) -> String {
        let terms = hearth_core::terms::list(&a.k.app.pool, &a.k.guardian.household_id).await.unwrap();
        terms.iter().find(|t| t.term.name == "Fall term").unwrap().term.id.clone()
    }

    /// The owner's schedule (ADR-173): the Fall term ends Friday 18 December, so its last week
    /// starts Monday the 14th and the comments are drafted from 05:00 on Saturday the 12th, one
    /// per student with a course, as Hearth, never twice.
    #[tokio::test]
    async fn term_comments_draft_the_saturday_before_the_last_week() {
        use super::super::overnight::tick;
        let a = AiKit::new("report_comments").await;
        setup(&a).await;
        let app = a.k.app.clone();
        let term = fall_term(&a).await;
        for early in ["2026-12-11 23:00", "2026-12-12 04:59", "2026-12-05 06:00"] {
            assert_eq!(tick(app.clone(), local(&a, early).await).await.unwrap(), 0, "{early}");
        }
        assert_eq!(a.count("ai_call_log").await, 0, "nothing is sent before it is due");

        assert_eq!(tick(app.clone(), local(&a, "2026-12-12 05:30").await).await.unwrap(), 2);
        let mut want = vec![(a.k.eli.clone(), term.clone()), (a.k.june.clone(), term.clone())];
        want.sort();
        assert_eq!(drafted(&a).await, want);
        let log = hearth_core::ai::ledger::list(&app.pool, &a.k.guardian, &Default::default()).await.unwrap();
        assert!(!log.is_empty() && log.iter().all(|r| r.who == "Hearth (scheduled)"), "{log:?}");
        let d = &a.pending("report_comments").await[0];
        assert_eq!(d["payload"]["data"]["kind"], "report_comments");
        assert!(d["payload"]["data"]["sections"][0]["body"].as_str().is_some_and(|b| !b.is_empty()));

        // Later that day, during the last week, and after a discard: never a second set.
        let calls = a.count("ai_call_log").await;
        for later in ["2026-12-12 09:00", "2026-12-14 05:30", "2026-12-19 05:30"] {
            assert_eq!(tick(app.clone(), local(&a, later).await).await.unwrap(), 0, "{later}");
        }
        a.k.guardian("draft.discard", json!({ "id": d["id"] })).await.unwrap();
        hearth_core::settings::set(
            &app.pool,
            &format!("ai.lastRun:report_comments:{}:{term}", a.k.guardian.household_id),
            &"2000-01-01".to_string(),
        )
        .await
        .unwrap();
        assert_eq!(tick(app.clone(), local(&a, "2026-12-15 05:30").await).await.unwrap(), 0, "already drafted");
        assert_eq!((a.count("ai_call_log").await, a.pending("report_comments").await.len()), (calls, 1));
    }

    /// Comments asked for on demand count: the overnight run drafts only the students without any
    /// for the term. A Saturday missed while Hearth was off is caught up during the last week, and
    /// never after it.
    #[tokio::test]
    async fn term_comments_catch_up_and_skip_on_demand_ones() {
        use super::super::overnight::tick;
        let a = AiKit::new("report_comments").await;
        setup(&a).await;
        let app = a.k.app.clone();
        let term = fall_term(&a).await;
        a.run(&a.k.guardian, "report_comments", json!({ "studentId": a.k.eli, "termId": term })).await.unwrap();
        // Off on Saturday; opened on Wednesday of the last week.
        assert_eq!(tick(app.clone(), local(&a, "2026-12-16 08:00").await).await.unwrap(), 1, "June only");
        let mut want = vec![(a.k.eli.clone(), term.clone()), (a.k.june.clone(), term.clone())];
        want.sort();
        assert_eq!(drafted(&a).await, want);

        // A household that first opens Hearth after the last week: nothing.
        let b = AiKit::new("report_comments").await;
        setup(&b).await;
        assert_eq!(tick(b.k.app.clone(), local(&b, "2026-12-21 08:00").await).await.unwrap(), 0);
        assert_eq!((b.count("ai_call_log").await, b.count("ai_draft").await), (0, 0));
    }

    /// Only while the feature is on and some model may take D2: a cloud model the guardian hasn't
    /// allowed means no call and no log row, and the run waits (in its window) until one is
    /// allowed. A household with no term has nothing to draft, even with a model that may take D2.
    #[tokio::test]
    async fn term_comments_need_the_feature_on_and_an_allowed_model() {
        use super::super::overnight::tick;
        use crate::ai_features::testing::{turn_off, turn_on};
        // No term yet, on the local mock (which may take D2): nothing until the term exists.
        let n = AiKit::new("report_comments").await;
        assert_eq!(tick(n.k.app.clone(), local(&n, "2026-12-12 05:30").await).await.unwrap(), 0, "no term yet");
        assert_eq!((n.count("ai_call_log").await, n.count("ai_draft").await), (0, 0));
        setup(&n).await;
        assert_eq!(tick(n.k.app.clone(), local(&n, "2026-12-12 06:30").await).await.unwrap(), 2, "term added");

        let a = AiKit::at("report_comments", "https://api.example.com/v1", None).await;
        let app = a.k.app.clone();
        setup(&a).await;
        assert_eq!(tick(app.clone(), local(&a, "2026-12-12 05:30").await).await.unwrap(), 0);
        assert_eq!((a.count("ai_call_log").await, a.count("ai_draft").await), (0, 0));
        turn_on(&app, &a.k.guardian, "report_comments", Some(DataClass::D2)).await;
        turn_off(&app, &a.k.guardian, "report_comments").await;
        assert_eq!(tick(app.clone(), local(&a, "2026-12-13 05:30").await).await.unwrap(), 0, "off");
        assert_eq!((a.count("ai_call_log").await, a.count("ai_draft").await), (0, 0));
        turn_on(&app, &a.k.guardian, "report_comments", Some(DataClass::D2)).await;
        assert_eq!(tick(app.clone(), local(&a, "2026-12-13 06:30").await).await.unwrap(), 2);
        assert_eq!(a.pending("report_comments").await.len(), 2);
    }

    fn term(start: &str, end: &str, days: &str, breaks: &[(&str, &str)]) -> hearth_core::terms::TermWithBreaks {
        use hearth_core::terms::{Term, TermBreak, TermWithBreaks};
        let s = |x: &str| x.to_string();
        TermWithBreaks {
            term: Term {
                id: s("t"),
                household_id: s("h"),
                name: s("Term"),
                start_date: s(start),
                end_date: s(end),
                school_days: s(days),
                created_at: s(""),
                updated_at: s(""),
            },
            breaks: breaks
                .iter()
                .map(|(a, b)| TermBreak {
                    id: s("b"),
                    term_id: s("t"),
                    name: s("Break"),
                    start_date: s(a),
                    end_date: s(b),
                })
                .collect(),
        }
    }

    /// The last week holds the term's last school day (so a break or a weekend at the end moves it
    /// back); a term with no school day, or no week before its last, has no run.
    #[test]
    fn term_window_is_the_saturday_before_the_last_school_week() {
        use chrono::NaiveDate;

        use super::super::overnight::term_window;
        let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        let sat = Weekday::Sat;
        let fall = Some((d("2026-12-12"), d("2026-12-20")));
        assert_eq!(term_window(&term("2026-08-17", "2026-12-18", "MO,TU,WE,TH,FR", &[]), sat).unwrap(), fall);
        assert_eq!(term_window(&term("2026-08-17", "2026-12-20", "MO,TU,WE,TH,FR", &[]), sat).unwrap(), fall);
        let winter_break = [("2026-12-21", "2027-01-01")];
        assert_eq!(term_window(&term("2026-08-17", "2027-01-01", "MO,TU,WE,TH,FR", &winter_break), sat).unwrap(), fall);
        // A Wednesday end: the last week is still Monday to Sunday.
        assert_eq!(
            term_window(&term("2027-01-04", "2027-05-26", "MO,TU,WE,TH", &[]), sat).unwrap(),
            Some((d("2027-05-22"), d("2027-05-30")))
        );
        assert_eq!(
            term_window(&term("2026-12-14", "2026-12-18", "MO,TU,WE,TH,FR", &[]), sat).unwrap(),
            None,
            "one week"
        );
        assert_eq!(
            term_window(&term("2026-12-19", "2026-12-20", "MO,TU,WE,TH,FR", &[]), sat).unwrap(),
            None,
            "no school day"
        );
        let all_break = [("2026-11-30", "2026-12-18")];
        assert_eq!(term_window(&term("2026-11-30", "2026-12-18", "MO,TU,WE,TH,FR", &all_break), sat).unwrap(), None);
    }

    /// Household B's guardian naming A's student is NotFound, and nothing is sent (framework FC4).
    #[tokio::test]
    async fn report_comments_refuses_another_households_ids() {
        let mut a = AiKit::new("report_comments").await;
        setup(&a).await;
        let b = a.other_household("report_comments").await;
        let e = a.run(&b, "report_comments", json!({ "studentId": a.k.eli })).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);
    }
}
