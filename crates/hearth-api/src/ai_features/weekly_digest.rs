//! S317 · Weekly progress digest (`weekly_digest`, D2, guardian): a plain-language note about one
//! week for the whole household, built from what the Progress page computes (`progress.summary`)
//! and its flags. Every number in the prompt is computed here in code; the model only puts them
//! into words. It runs on its own every Monday morning (the previous week) and on request from
//! the Today card, and its answer is one document draft in the guardian's inbox: accepting it
//! writes nothing (ADR-114).

use std::collections::BTreeSet;
use std::sync::LazyLock;

use async_trait::async_trait;
use chrono::{Datelike, Duration, NaiveDate, Utc, Weekday};
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::analytics::summary::{self, Summary};
use hearth_core::analytics::{Range, week_start};
use hearth_core::{CoreError, CoreResult, students, time};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::common::{self, short_range};
use super::{AiFeature, Context, Refs, Schedule};
use crate::Ctx;
use crate::commands::proposals::{Proposal, at, required_text};
use crate::registry::parse;

pub struct WeeklyDigest;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("weekly_digest").expect("weekly_digest is in FEATURES"));

/// The most children one digest covers (the input schema's limit).
const MAX_STUDENTS: usize = 8;
/// How far back a digest may look: the Progress page's four-week range.
const WEEKS_BACK: i64 = 3;

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    /// The Monday that starts the week; by default the week containing yesterday (on a Monday,
    /// last week).
    #[serde(default)]
    week_of: Option<String>,
}

/// The Monday a request names, checked against `today`.
fn week_of(req: Option<&str>, today: NaiveDate) -> CoreResult<NaiveDate> {
    let this = week_start(today);
    let Some(s) = req else { return Ok(week_start(today - Duration::days(1))) };
    let d = time::parse_date(s).map_err(|_| CoreError::invalid("weekOf", "Use a date like 2026-11-09"))?;
    if d.weekday() != Weekday::Mon {
        return Err(CoreError::invalid("weekOf", "Pick the Monday that starts the week"));
    }
    if d > this {
        return Err(CoreError::invalid("weekOf", "That week hasn't started yet"));
    }
    if d < this - Duration::weeks(WEEKS_BACK) {
        return Err(CoreError::invalid("weekOf", "Pick one of the last four weeks"));
    }
    Ok(d)
}

/// At most `n` characters (schema limits; a code-written title is never cut in practice).
fn cut(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// One decimal, as the Progress page shows hours and paces.
fn one_decimal(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// One student's week, from their Progress summary: only the facts the note may cite, computed
/// and rounded here. `mon` is the week's Monday; flags get refs (`f1`, …) in `refs`.
pub fn week_facts(s: &Summary, mon: NaiveDate, refs: &mut Refs) -> Value {
    let sun = mon + Duration::days(6);
    let in_week = |d: NaiveDate| d >= mon && d <= sun;
    let flags: Vec<Value> = s
        .flags
        .shown
        .iter()
        .take(3)
        .map(|f| {
            json!({
                "ref": refs.add("f", &f.id),
                "title": cut(&f.flag.title, 200),
                "detail": cut(&f.flag.detail, 400),
                "chart": cut(&f.flag.metric, 3),
            })
        })
        .collect();
    let textbooks: Vec<Value> = s
        .textbooks
        .iter()
        .filter(|t| t.b2.total > 0)
        .take(8)
        .map(|t| {
            let b = &t.b2;
            // `done` is cumulative at the end of each week.
            let done_this_week = match b.weeks.iter().position(|w| *w == mon) {
                Some(i) => b.done[i] - if i == 0 { 0 } else { b.done[i - 1] },
                None => 0,
            };
            json!({
                "title": cut(&t.title, 200),
                "unit": cut(&b.unit_kind.replace('_', " "), 20),
                "doneThisWeek": done_this_week.max(0),
                "doneSoFar": b.done_now.max(0),
                "planned": b.planned_now.max(0),
                "total": b.total,
                "behindBy": b.behind_by.max(0),
            })
        })
        .collect();
    let finished: Vec<Value> =
        s.a1.books
            .iter()
            .filter(|b| in_week(b.finished_on))
            .take(10)
            .map(|b| json!({ "title": cut(&b.title, 200), "days": b.days.max(0) }))
            .collect();
    let per_week = s.a2.weeks.iter().find(|w| w.week_start == mon).map_or(0.0, |w| one_decimal(w.value));
    let minutes = s.a3.iter().find(|w| w.week_start == mon).map_or(0, |w| (w.independent + w.together).max(0));
    let grades: Vec<Value> = s
        .courses
        .iter()
        .filter_map(|c| {
            let week: Vec<f64> = c.c1.items.iter().filter(|i| in_week(i.on)).map(|i| i.percent).collect();
            if week.is_empty() {
                return None;
            }
            let mut g = json!({
                "course": cut(&c.title, 200),
                "graded": week.len(),
                "average": (week.iter().sum::<f64>() / week.len() as f64).round() as i64,
            });
            if let Some(b) = &c.c1.baseline {
                g["usual"] = json!(b.mean.round() as i64);
            }
            Some(g)
        })
        .take(10)
        .collect();
    let habits: Vec<Value> =
        s.d1.iter()
            .filter_map(|a| {
                let w = a.weeks.iter().find(|w| w.week_start == mon && w.planned_hours > 0.0)?;
                Some(json!({
                    "subject": cut(&a.subject, 100),
                    "plannedHours": one_decimal(w.planned_hours),
                    "doneHours": one_decimal(w.done_hours),
                    "carryOvers": w.carry_overs.max(0),
                }))
            })
            .take(12)
            .collect();
    json!({
        "flags": flags,
        "textbooks": textbooks,
        "reading": { "finished": finished, "perWeek": per_week, "unit": cut(&s.a2.unit, 10), "minutes": minutes },
        "grades": grades,
        "habits": habits,
    })
}

/// Whether a student's week has anything to say.
fn has_facts(f: &Value) -> bool {
    let some = |k: &str| f[k].as_array().is_some_and(|a| !a.is_empty());
    some("flags")
        || some("textbooks")
        || some("grades")
        || some("habits")
        || f["reading"]["finished"].as_array().is_some_and(|a| !a.is_empty())
        || f["reading"]["perWeek"].as_f64().unwrap_or(0.0) > 0.0
        || f["reading"]["minutes"].as_i64().unwrap_or(0) > 0
}

/// The charts a digest points to (chosen in code): each shown flag's chart, and each textbook's
/// plan-vs-done chart (B2), once each.
fn charts(student_id: &str, s: &Summary) -> Vec<Value> {
    let mut seen = BTreeSet::new();
    let mut out = vec![];
    let flags =
        s.flags.shown.iter().take(3).map(|f| (f.flag.metric.clone(), f.flag.subject.clone(), f.flag.title.clone()));
    let books = s
        .textbooks
        .iter()
        .filter(|t| t.b2.total > 0)
        .take(8)
        .map(|t| ("B2".to_string(), t.textbook_id.clone(), t.title.clone()));
    for (metric, subject, title) in flags.chain(books) {
        if seen.insert((metric.clone(), subject.clone())) {
            out.push(json!({ "studentId": student_id, "metric": metric, "subjectId": subject, "title": title }));
        }
    }
    out
}

impl WeeklyDigest {
    async fn build(&self, ctx: &Ctx, req: Req, now: chrono::DateTime<Utc>) -> CoreResult<Context> {
        let actor = ctx.actor()?;
        let today = common::local_today(ctx, now).await?;
        let mon = week_of(req.week_of.as_deref(), today)?;
        let list = students::list(ctx.pool(), &actor.household_id, false).await?;
        if list.is_empty() {
            return Err(CoreError::invalid("students", "Add a student first"));
        }
        let mut refs = Refs::default();
        let mut entries = vec![];
        let mut ids = vec![];
        let mut names = Map::new();
        let mut chart_list = vec![];
        let mut anything = false;
        for s in list.iter().take(MAX_STUDENTS) {
            // Guardian-only, household-scoped; refreshes the flags first.
            let sum = summary::summary(ctx.pool(), actor, &s.id, Range::Weeks4, now).await?;
            let r = refs.add("s", &s.id);
            let facts = week_facts(&sum, mon, &mut refs);
            anything |= has_facts(&facts);
            let mut entry = json!({ "ref": r, "student": common::student_brief(s) });
            if let (Some(e), Value::Object(f)) = (entry.as_object_mut(), facts) {
                e.extend(f);
            }
            entries.push(entry);
            chart_list.extend(charts(&s.id, &sum));
            names.insert(s.id.clone(), json!(s.display_name));
            ids.push(s.id.clone());
        }
        if !anything {
            return Err(CoreError::invalid("weekOf", "Nothing was recorded that week"));
        }
        // The week's school days (the term containing it, else Monday to Friday) name it.
        let sun = mon + Duration::days(6);
        let (cal, has_terms, days) = common::school_days(ctx, mon).await?;
        let school = common::school_days_in(&cal, has_terms, &days, mon, sun);
        let (first, last) = match (school.first(), school.last()) {
            (Some(a), Some(b)) => (*a, *b),
            _ => (mon, mon + Duration::days(4)),
        };
        let label = short_range(first, last);
        let title = format!("Weekly digest · {label}");
        let week = mon.format("%Y-%m-%d").to_string();
        let prompt = json!({ "weekLabel": label, "students": entries });
        let keep = json!({
            "title": title,
            "weekOf": week,
            "studentIds": ids,
            "names": names,
            "charts": chart_list,
            // A plain-text answer is still this week's digest.
            "documentExtra": { "kind": "weekly_digest", "title": title, "studentIds": ids, "weekOf": week, "charts": chart_list },
        });
        Ok(Context::new(prompt, DataClass::D2, ids.clone(), refs).with_keep(keep))
    }
}

#[async_trait]
impl AiFeature for WeeklyDigest {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = if input.is_null() { Req::default() } else { parse(input)? };
        self.build(ctx, req, Utc::now()).await
    }

    /// One document: the summary, a section per child (headings from code), and the suggestions.
    async fn drafts(&self, _ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let mut seen = BTreeSet::new();
        let mut sections = vec![];
        for (i, st) in out["students"].as_array().into_iter().flatten().enumerate() {
            let id =
                c.refs.id("s", st["student"].as_str().unwrap_or(""), "student").map_err(|e| at("students", i, e))?;
            if !seen.insert(id.to_string()) {
                return Err(at("students", i, CoreError::invalid("student", "This child appears twice")));
            }
            let text = required_text("text", st["text"].as_str().unwrap_or("")).map_err(|e| at("students", i, e))?;
            let name = c.keep["names"][id].as_str().unwrap_or_default();
            sections.push(json!({ "heading": name, "body": text }));
        }
        let ideas: Vec<String> = out["suggestions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| s.as_str().map(str::trim).filter(|s| !s.is_empty()).map(|s| format!("- {s}")))
            .collect();
        if !ideas.is_empty() {
            sections.push(json!({ "heading": "Suggestions", "body": ideas.join("\n") }));
        }
        let title = c.keep["title"].as_str().unwrap_or("Weekly digest");
        let body = required_text("summary", out["summary"].as_str().unwrap_or(""))?;
        let mut p = Proposal::document(
            "weekly_digest",
            title,
            &body,
            json!({
                "sections": sections,
                "studentIds": c.keep["studentIds"],
                "weekOf": c.keep["weekOf"],
                "charts": c.keep["charts"],
            }),
        );
        p.meta = json!({ "summary": title });
        Ok(vec![p])
    }

    fn numbers_from_evidence(&self) -> bool {
        true
    }

    /// Monday from 05:00, household time: "ready Monday morning".
    fn schedule(&self) -> Option<Schedule> {
        Some(Schedule::Weekly { weekday: Weekday::Mon, from_hour: 5 })
    }

    /// One digest for the household, about the week before `period`, when it has a student.
    async fn scheduled_inputs(&self, ctx: &Ctx, period: NaiveDate) -> CoreResult<Vec<Value>> {
        let h = &ctx.actor()?.household_id;
        if students::list(ctx.pool(), h, false).await?.is_empty() {
            return Ok(vec![]);
        }
        let week = week_start(period) - Duration::weeks(1);
        Ok(vec![json!({ "weekOf": week.format("%Y-%m-%d").to_string() })])
    }
}

#[cfg(test)]
mod tests {
    use chrono::{NaiveTime, TimeZone};
    use hearth_core::ai::mock::MockReply;
    use hearth_core::analytics::grades::{Baseline, CourseGrades, GradedItem, Kind};
    use hearth_core::analytics::summary::CourseCharts;

    use super::*;
    use crate::ai_features::overnight;
    use crate::ai_features::testing::{AiKit, behind_textbook, local_today, reading_this_week, turn_off};

    fn ymd(d: NaiveDate) -> String {
        d.format("%Y-%m-%d").to_string()
    }

    fn headings(d: &Value) -> Vec<String> {
        d["payload"]["data"]["sections"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["heading"].as_str().unwrap().to_string())
            .collect()
    }

    fn warnings(d: &Value) -> Vec<String> {
        d["payload"]["meta"]["warnings"]
            .as_array()
            .map(|w| w.iter().map(|x| x.as_str().unwrap().to_string()).collect())
            .unwrap_or_default()
    }

    /// The S317 Check: the digest is one pending document draft in the inbox, built from computed
    /// facts; the model never sees names or ids; nothing changes until (and after) it is accepted.
    #[tokio::test]
    async fn weekly_digest_lands_in_the_drafts_inbox() {
        let a = AiKit::new("weekly_digest").await;
        let book = behind_textbook(&a.k).await;
        reading_this_week(&a.k).await;
        let mon = week_start(local_today(&a.k).await);
        let before = a.live_counts().await;

        let out = a.run(&a.k.guardian, "weekly_digest", json!({ "weekOf": ymd(mon) })).await.unwrap();
        let drafts = a.pending("weekly_digest").await;
        assert_eq!(drafts.len(), 1);
        assert_eq!(out["draftIds"], json!([drafts[0]["id"]]));
        assert_eq!(out["status"], "pending");
        let d = &drafts[0];
        let title = format!("Weekly digest · {}", short_range(mon, mon + Duration::days(4)));
        assert_eq!(out["summary"], json!(title));
        assert_eq!((d["source"].as_str(), d["promptVersion"].as_str()), (Some("ai"), Some("weekly_digest@1")));
        assert_eq!((d["targetType"].as_str(), d["payload"]["op"].as_str()), (Some("documents"), Some("create")));
        let data = &d["payload"]["data"];
        assert_eq!(data["kind"], "weekly_digest");
        assert_eq!(data["title"], json!(title), "the title comes from code");
        assert_eq!(data["weekOf"], json!(ymd(mon)));
        assert_eq!(data["studentIds"], json!([a.k.eli, a.k.june]));
        assert_eq!(data["body"], "A steady week. Eli finished 2 sections and June read 3 chapters.");
        assert_eq!(headings(d), ["Eli", "June", "Suggestions"], "headings from refs, names restored");
        assert!(data["sections"][0]["body"].as_str().unwrap().starts_with("Eli finished 2 sections of Sample Math 6"));
        assert_eq!(data["sections"][2]["body"], "- Look at the Sample Math 6 flag together before adding new work.");
        // The behind-plan flag was raised by the real rule, and its chart is attached.
        let charts = data["charts"].as_array().unwrap();
        assert!(
            charts
                .iter()
                .any(|c| c["metric"] == "B2" && c["subjectId"] == json!(book) && c["studentId"] == json!(a.k.eli)),
            "{charts:?}"
        );
        assert!(!warnings(d).contains(&"number_not_in_evidence".to_string()), "{:?}", d["payload"]["meta"]);
        assert_eq!(d["payload"]["meta"]["summary"], json!(title));
        // A pending draft changes nothing.
        assert_eq!(a.live_counts().await, before);
        // The model saw labels and refs, never names or ids, and the computed numbers.
        let sent = a.sent();
        for never in ["Eli", "June", a.k.eli.as_str(), a.k.june.as_str(), book.as_str(), a.k.eli_textbook.as_str()] {
            assert!(!sent.contains(never), "{never} was sent");
        }
        // (The mock records the request as JSON, so quotes in it are escaped.)
        assert!(sent.contains("Student A") && sent.contains(r#"\"ref\": \"s1\""#), "{sent}");
        assert!(sent.contains(r#"\"behindBy\": 7"#) && sent.contains(r#"\"doneThisWeek\": 2"#), "{sent}");
        // Accepting a document writes nothing; the draft is kept as accepted.
        let r = a.k.guardian("draft.accept", json!({ "id": d["id"] })).await.unwrap();
        assert_eq!(r["result"], Value::Null);
        assert_eq!(a.live_counts().await, before);
        assert!(a.pending("weekly_digest").await.is_empty());
    }

    /// Every number comes from code: the week's facts are computed from the summary, and a number
    /// the model makes up is flagged "Check numbers".
    #[tokio::test]
    async fn weekly_digest_numbers_come_from_code() {
        let mut a = AiKit::new("weekly_digest").await;
        let book = behind_textbook(&a.k).await;
        let today = local_today(&a.k).await;
        let mon = week_start(today);
        let now = Utc::now();
        let mut s = summary::summary(&a.k.app.pool, &a.k.guardian, &a.k.eli, Range::Weeks4, now).await.unwrap();

        // Textbooks: done this week from the cumulative counts; behind never below 0.
        let i = s.textbooks.iter().position(|t| t.textbook_id == book).unwrap();
        s.textbooks[i].b2.done = vec![1, 3, 3, 6];
        s.textbooks[i].b2.behind_by = -2;
        // Grades: only this week's items, averaged and rounded; the usual from the baseline.
        let item = |pct: f64, on: NaiveDate| GradedItem {
            assignment_id: format!("a{pct}"),
            course_id: "c".into(),
            title: "Quiz".into(),
            kind: Kind::Test,
            percent: pct,
            mapped: false,
            on,
        };
        s.courses = vec![CourseCharts {
            course_id: "c".into(),
            title: "Math 5".into(),
            c1: CourseGrades {
                course_id: "c".into(),
                items: vec![item(50.0, mon - Duration::days(3)), item(80.0, mon), item(91.0, mon + Duration::days(2))],
                ewma: vec![],
                baseline: Some(Baseline { mean: 84.4, sd: 5.0, low: 74.4, high: 94.4, items: 6 }),
            },
            c2: vec![],
            c3: None,
        }];
        let mut refs = Refs::default();
        let f = week_facts(&s, mon, &mut refs);
        let tb = f["textbooks"].as_array().unwrap().iter().find(|t| t["title"] == "Sample Math 6").unwrap().clone();
        assert_eq!((tb["doneThisWeek"].clone(), tb["behindBy"].clone()), (json!(3), json!(0)));
        assert_eq!(
            (tb["planned"].clone(), tb["total"].clone(), tb["unit"].clone()),
            (json!(9), json!(12), json!("section"))
        );
        assert_eq!(f["grades"], json!([{ "course": "Math 5", "graded": 2, "average": 86, "usual": 84 }]));
        assert_eq!(f["flags"][0]["ref"], "f1");
        assert!(f["flags"].as_array().unwrap().iter().any(|x| x["chart"] == "B2"), "{f}");
        assert!(has_facts(&f));
        // A week before the book started: nothing done that week.
        let early = week_facts(&s, mon - Duration::weeks(5), &mut Refs::default());
        assert!(early["textbooks"].as_array().unwrap().iter().all(|t| t["doneThisWeek"] == 0));

        // A number nobody gave the model is flagged on the draft (it never blocks).
        let made_up = json!({
            "summary": "A good week.",
            "students": [{ "student": "s1", "text": "Student A scored 97% on every quiz." }],
        });
        a.mock_with(|m| m.on("weekly_digest@1", [MockReply::Json(made_up)]));
        a.run(&a.k.guardian, "weekly_digest", json!({ "weekOf": ymd(mon) })).await.unwrap();
        let d = a.pending("weekly_digest").await.pop().unwrap();
        assert!(warnings(&d).contains(&"number_not_in_evidence".to_string()), "{d}");
        assert_eq!(d["payload"]["meta"]["unsourced"], json!(["97"]));
        assert_eq!(headings(&d), ["Eli"], "no suggestions, no section for them");
    }

    /// Monday 05:30 at the household's clock, `weeks` from this week.
    async fn monday_morning(a: &AiKit, weeks: i64) -> chrono::DateTime<Utc> {
        let h = hearth_core::household::get(&a.k.app.pool, &a.k.guardian.household_id).await.unwrap();
        let mon = week_start(local_today(&a.k).await) + Duration::weeks(weeks);
        let local = mon.and_time(NaiveTime::from_hms_opt(5, 30, 0).unwrap());
        h.tz().from_local_datetime(&local).earliest().unwrap().with_timezone(&Utc)
    }

    /// The overnight job: one digest per household each Monday morning, about the week before, as
    /// Hearth itself; never twice for one week; nothing at all while the feature is off.
    #[tokio::test]
    async fn weekly_digest_runs_monday_morning_once() {
        let a = AiKit::new("weekly_digest").await;
        behind_textbook(&a.k).await;
        let app = a.k.app.clone();
        let first = monday_morning(&a, 0).await;
        let this_monday = week_start(local_today(&a.k).await);
        assert_eq!(overnight::tick(app.clone(), first).await.unwrap(), 1);
        let drafts = a.pending("weekly_digest").await;
        assert_eq!(drafts.len(), 1);
        assert_eq!(drafts[0]["payload"]["data"]["weekOf"], json!(ymd(this_monday - Duration::weeks(1))));
        let log = hearth_core::ai::ledger::list(&app.pool, &a.k.guardian, &Default::default()).await.unwrap();
        assert!(!log.is_empty() && log.iter().all(|r| r.who == "Hearth (scheduled)"), "{log:?}");
        // Later that morning, and late on Sunday: the same week, nothing new.
        assert_eq!(overnight::tick(app.clone(), first + Duration::minutes(210)).await.unwrap(), 0);
        assert_eq!(overnight::tick(app.clone(), first + Duration::days(6) + Duration::hours(17)).await.unwrap(), 0);
        assert_eq!(a.pending("weekly_digest").await.len(), 1);
        // The next Monday: this week's digest.
        assert_eq!(overnight::tick(app.clone(), monday_morning(&a, 1).await).await.unwrap(), 1);
        let weeks: BTreeSet<String> = a
            .pending("weekly_digest")
            .await
            .iter()
            .map(|d| d["payload"]["data"]["weekOf"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(weeks, BTreeSet::from([ymd(this_monday - Duration::weeks(1)), ymd(this_monday)]));

        // Off: no model call, no log row, no draft.
        let b = AiKit::new("weekly_digest").await;
        behind_textbook(&b.k).await;
        turn_off(&b.k.app, &b.k.guardian, "weekly_digest").await;
        assert_eq!(overnight::tick(b.k.app.clone(), monday_morning(&b, 0).await).await.unwrap(), 0);
        assert_eq!((b.count("ai_call_log").await, b.count("ai_draft").await), (0, 0));
        assert!(b.requests().is_empty());
    }

    /// A week that isn't a recent Monday is refused before anything is sent.
    #[tokio::test]
    async fn weekly_digest_refuses_bad_week() {
        let a = AiKit::new("weekly_digest").await;
        behind_textbook(&a.k).await;
        let mon = week_start(local_today(&a.k).await);
        for (week, why) in [
            (ymd(mon + Duration::days(1)), "Monday"),
            (ymd(mon + Duration::weeks(1)), "hasn't started"),
            (ymd(mon - Duration::weeks(4)), "last four weeks"),
            ("soon".to_string(), "date like"),
        ] {
            let e = a.run(&a.k.guardian, "weekly_digest", json!({ "weekOf": week })).await.unwrap_err();
            assert!(
                matches!(&e, CoreError::Invalid { field, message } if field == "weekOf" && message.contains(why)),
                "{e:?}"
            );
        }
        let e = a.run(&a.k.guardian, "weekly_digest", json!({ "studentId": a.k.eli })).await.unwrap_err();
        assert!(matches!(e, CoreError::Invalid { .. }), "{e:?}");
        assert!(a.requests().is_empty());
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// Another household's digest reads only its own children: household B (one child, nothing
    /// recorded) gets "Nothing was recorded", nothing is sent, and A's records stay out of it.
    #[tokio::test]
    async fn weekly_digest_refuses_another_households_ids() {
        let mut a = AiKit::new("weekly_digest").await;
        behind_textbook(&a.k).await;
        let b = a.other_household("weekly_digest").await;
        let e = a.run(&b, "weekly_digest", json!({})).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "weekOf"), "{e:?}");
        let e = a.run(&b, "weekly_digest", json!({ "studentId": a.k.eli })).await.unwrap_err();
        assert!(matches!(e, CoreError::Invalid { .. }), "{e:?}");
        assert!(a.requests().is_empty());
        let mine = a.k.as_actor(&b, "draft.list", json!({ "status": "pending" })).await.unwrap();
        assert_eq!(mine, json!([]));
    }

    /// A plain-text answer (the model couldn't give JSON twice) is still this week's digest: the
    /// title, week and charts come from code.
    #[tokio::test]
    async fn weekly_digest_plain_text_answer_keeps_its_title() {
        let mut a = AiKit::new("weekly_digest").await;
        behind_textbook(&a.k).await;
        let mon = week_start(local_today(&a.k).await);
        a.mock_with(|m| m.on("weekly_digest@1", [MockReply::InvalidJson("Student A had a good week.".into())]));
        a.run(&a.k.guardian, "weekly_digest", json!({ "weekOf": ymd(mon) })).await.unwrap();
        let d = a.pending("weekly_digest").await.pop().unwrap();
        let data = &d["payload"]["data"];
        assert_eq!(data["title"], json!(format!("Weekly digest · {}", short_range(mon, mon + Duration::days(4)))));
        assert_eq!(
            (data["kind"].as_str(), data["body"].as_str()),
            (Some("weekly_digest"), Some("Eli had a good week."))
        );
        assert_eq!(data["weekOf"], json!(ymd(mon)));
        assert!(!data["charts"].as_array().unwrap().is_empty());
        assert_eq!(d["payload"]["meta"]["unstructured"], json!(true));
    }
}
