//! S345 (drift fix) · Placement interpretation (`placement_explainer`, D2, guardian): "Explain this
//! placement (AI)" on a finished placement check's report and "Explain (AI)" on a recorded outside
//! test result. Code computed everything that counts: the placement (the pack's rule), the section
//! path, each skill's level and points (`assessment::report`), and, for an outside test, the
//! change since the latest earlier result of the same test and subject (signed differences, whole
//! months, days). The model only explains them in parent terms, notes the check's skills by `sk`
//! ref, and says what the result does not show.
//!
//! Sent: the child's first name and grade (masked by the gateway), the check's title, subject,
//! grade band (empty when the pack gives none), whether it is a demo pack (sent as
//! `notForPlacement`, and the prompt never says "demo": the gateway masks a household-name word,
//! and the test and demo households are "Demo …"), how the placement was decided, the pack's
//! placement wording, the path, the skills and the level thresholds; or the test's name,
//! subject, date, scale score, percentile and earlier results. Never read or sent: item prompts,
//! choices, answers, rubrics, passages, the child's responses (the report's pending items),
//! authors, the guardian's own typed text on a result, attached score reports, dates of birth or
//! any id. An unfinished check, or a result without a scale score or a percentile, is refused
//! before anything is sent. The answer is one document draft; accepting it writes nothing, and the
//! attempt, the result and the placement never change (ADR-145).

use std::collections::BTreeMap;
use std::sync::LazyLock;

use async_trait::async_trait;
use chrono::{Datelike, NaiveDate};
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::assessment::external::{self, ExternalResult};
use hearth_core::assessment::report::{self, SkillStatus};
use hearth_core::{CoreError, CoreResult, students, time};
use serde::Deserialize;
use serde_json::{Value, json};

use super::common::{self, cut};
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::{Proposal, required_text};
use crate::registry::parse;

pub struct PlacementExplainer;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("placement_explainer").expect("placement_explainer is in FEATURES"));

/// The most sections of a path sent (the input schema's limit).
const MAX_PATH: usize = 20;
/// The most skills sent (the input schema's limit).
const MAX_SKILLS: usize = 30;
/// The most earlier results of the same test sent.
const MAX_EARLIER: usize = 4;
/// The largest scale score the input schema holds (nine digits).
const MAX_SCALE: f64 = 1e9;

/// The draft's section headings (code-written).
const CHECK_RESULT: &str = "The placement (from the check)";
const TEST_RESULT: &str = "The result (as you recorded it)";
const SKILLS: &str = "Skills";
const LIMITS: &str = "What this result does not show";
const TO_CHECK: &str = "Worth checking";

/// How the placement was decided, by the pack's `placement_rule` (code text, sent).
const HOW_SECTIONS: &str = "The check gives the placement for the highest section passed. A section is passed with enough right answers, and the pack's rules decide whether the check goes on or stops.";
const HOW_ABILITY: &str = "Hearth estimated ability from the answers one question at a time, and the pack's bands turn that estimate into the placement.";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    attempt_id: Option<String>,
    result_id: Option<String>,
}

/// A number as prose would cite it: whole numbers without `.0`, others to two decimals (the rule
/// of `flag_explainer`'s facts).
fn num(x: f64) -> String {
    let x = (x * 100.0).round() / 100.0;
    if x.fract() == 0.0 && x.abs() < 1e15 { format!("{}", x as i64) } else { format!("{x}") }
}

/// A change as prose would cite it: "+9", "-3", "0", "+2.5" (rounded to two decimals first, so
/// float noise never shows).
fn signed(x: f64) -> String {
    let x = (x * 100.0).round() / 100.0;
    if x == 0.0 {
        "0".into()
    } else if x > 0.0 {
        format!("+{}", num(x))
    } else {
        format!("-{}", num(-x))
    }
}

/// Whole months from `a` to `b` (never below 0).
fn whole_months(a: NaiveDate, b: NaiveDate) -> i64 {
    let m = i64::from(b.year() - a.year()) * 12 + i64::from(b.month())
        - i64::from(a.month())
        - i64::from(b.day() < a.day());
    m.max(0)
}

/// A skill level as the prompt says it and as the draft shows it.
fn level(s: SkillStatus) -> (&'static str, &'static str) {
    match s {
        SkillStatus::Secure => ("secure", "Secure"),
        SkillStatus::Developing => ("developing", "Developing"),
        SkillStatus::NotYet => ("not yet", "Not yet"),
        SkillStatus::NotReached => ("not reached", "Not reached"),
    }
}

/// What each level means, from the engine's own thresholds.
fn skill_levels() -> String {
    let s = (report::SECURE_AT * 100.0).round() as i64;
    let d = (report::DEVELOPING_AT * 100.0).round() as i64;
    format!(
        "secure: {s}% or more of the skill's points on scored questions; developing: {d}% or more but under {s}%; not yet: under {d}%; not reached: no scored questions on the skill"
    )
}

/// "May 1, 2026" for "2026-05-01" (the stored text when it doesn't parse).
fn long_date(s: &str) -> String {
    time::parse_date(s).map(|d| d.format("%b %-d, %Y").to_string()).unwrap_or_else(|_| s.to_string())
}

/// "1 month", "7 months".
fn plural(n: i64, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

/// A scale score the input schema holds.
fn fits(x: Option<f64>) -> bool {
    x.is_none_or(|s| s.is_finite() && (0.0..MAX_SCALE).contains(&s))
}

/// "scale score 205, percentile 58" (a missing part left out).
fn score_parts(r: &ExternalResult) -> Vec<String> {
    let mut v = vec![];
    if let Some(s) = r.scale_score {
        v.push(format!("scale score {}", num(s)));
    }
    if let Some(p) = r.percentile {
        v.push(format!("percentile {p}"));
    }
    v
}

/// Lines of a list in the answer as "- " bullets (blank ones dropped).
fn bullets(v: &Value) -> String {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s.as_str().map(str::trim).filter(|s| !s.is_empty()).map(|s| format!("- {s}")))
        .collect::<Vec<_>>()
        .join("\n")
}

fn capitalized(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

impl PlacementExplainer {
    /// A finished placement check taken in Hearth.
    async fn check(&self, ctx: &Ctx, id: &str) -> CoreResult<Context> {
        let actor = ctx.actor()?;
        // Adults only and household-scoped: another household's attempt is NotFound.
        let r = report::report(ctx.pool(), actor, id).await?;
        match r.attempt.status.as_str() {
            "complete" => {}
            "awaiting_scoring" => {
                return Err(CoreError::invalid("attemptId", "Score the waiting items first, then ask again"));
            }
            _ => return Err(CoreError::invalid("attemptId", "This check isn't finished yet")),
        }
        let s = students::get_in(ctx.pool(), actor, &r.attempt.student_id).await?;
        let titles: BTreeMap<&str, &str> = r.section_titles.iter().map(|(i, t)| (i.as_str(), t.as_str())).collect();
        let section =
            |sid: &str| titles.get(sid).map(|t| t.trim()).filter(|t| !t.is_empty()).unwrap_or(sid).to_string();

        let mut refs = Refs::default();
        let (mut sent_skills, mut kept_skills) = (vec![], vec![]);
        for sk in r.skills.iter().take(MAX_SKILLS) {
            let rf = refs.add("sk", &sk.skill_id);
            let name = match sk.name.trim() {
                "" => sk.skill_id.trim(),
                n => n,
            };
            let (said, label) = level(sk.status);
            sent_skills.push(json!({
                "ref": rf,
                "name": cut(name, 120),
                "level": said,
                "earned": num(sk.earned),
                "possible": num(sk.possible),
            }));
            let points = if sk.possible > 0.0 {
                format!(" ({} of {} points)", num(sk.earned), num(sk.possible))
            } else {
                String::new()
            };
            kept_skills.push(json!({ "ref": rf, "line": format!("{name} · {label}{points}") }));
        }
        let path: Vec<Value> = r
            .attempt
            .path
            .iter()
            .take(MAX_PATH)
            .map(|p| {
                json!({
                    "section": cut(&section(&p.section), 120),
                    "result": if p.passed { "passed" } else { "not passed" },
                    "right": p.correct.to_string(),
                    "of": p.of.to_string(),
                })
            })
            .collect();
        // Adaptive checks: the estimate as stored, only when it is whole and sane (two digits
        // before the point even after rounding, as the input schema holds).
        let ability = r.attempt.ability.as_ref().and_then(|a| {
            let f = |k: &str, max: f64| a[k].as_f64().filter(|x| x.is_finite() && x.abs() < max);
            let (theta, se, items) = (f("theta", 99.0)?, f("se", 99.0)?, f("items", 9999.0)?);
            (se >= 0.0 && items >= 0.0).then_some((theta, se, items.round() as i64))
        });
        let how = if r.placement_rule == "ability_band" { HOW_ABILITY } else { HOW_SECTIONS };
        let title = match r.attempt.title.trim() {
            "" => "Placement check",
            t => t,
        };
        let prompt = json!({
            "student": common::student_brief(&s),
            "check": {
                "included": true,
                "title": cut(title, 200),
                "subject": cut(&r.subject, 60),
                "gradeBand": cut(&r.grade_band.join("-"), 40),
                "notForPlacement": if r.attempt.demo { "yes" } else { "no" },
                "how": how,
                "placement": cut(r.placement.as_deref().unwrap_or(""), 300),
                "path": path,
                "skills": sent_skills,
                "skillLevels": skill_levels(),
                "ability": match ability {
                    Some((theta, se, n)) => json!({
                        "included": true,
                        "estimate": format!("{theta:.2}"),
                        "margin": format!("{se:.2}"),
                        "questions": n.to_string(),
                    }),
                    None => json!({ "included": false }),
                },
            },
            "test": { "included": false },
        });

        // The draft's first section: code's lines, as the report page shows them.
        let mut lines = vec![match r.placement.as_deref() {
            Some(p) => format!("Placement: {p}"),
            None => "The pack gives no placement for this result.".to_string(),
        }];
        if r.attempt.demo {
            lines.push(match r.attempt.notice.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
                Some(n) => format!("Demo only, not for placement. {n}"),
                None => "Demo only, not for placement.".to_string(),
            });
        }
        for p in &r.attempt.path {
            let state = if p.passed { "passed" } else { "not passed" };
            lines.push(format!("{}: {state} ({} of {})", section(&p.section), p.correct, p.of));
        }
        if let Some((theta, se, n)) = ability {
            lines.push(format!("Estimated ability {theta:.2} (± {se:.2}) after {n} questions"));
        }
        let keep = json!({
            "about": "check",
            "studentId": s.id,
            "attemptId": r.attempt.id,
            "title": format!("About the placement: {title}"),
            "result": { "heading": CHECK_RESULT, "body": lines.join("\n") },
            "skills": kept_skills,
        });
        Ok(Context::new(prompt, DataClass::D2, vec![s.id.clone()], refs).with_keep(keep))
    }

    /// An outside test result the family recorded.
    async fn test(&self, ctx: &Ctx, id: &str) -> CoreResult<Context> {
        let actor = ctx.actor()?;
        // Adults only and household-scoped: another household's result is NotFound.
        let r = external::get(ctx.pool(), actor, id).await?;
        if r.scale_score.is_none() && r.percentile.is_none() {
            return Err(CoreError::invalid("resultId", "Add a scale score or a percentile to explain"));
        }
        if !fits(r.scale_score) {
            return Err(CoreError::invalid("resultId", "That scale score is too large to explain"));
        }
        let s = students::get_in(ctx.pool(), actor, &r.student_id).await?;
        // Earlier results of the same test and subject, grouped exactly as the progress chart
        // groups them; other tests are never sent.
        let all = external::list(ctx.pool(), actor, &r.student_id).await?;
        let mut earlier: Vec<&ExternalResult> = all
            .iter()
            .filter(|x| x.id != r.id && x.test_name == r.test_name && x.subject == r.subject)
            .filter(|x| x.taken_on < r.taken_on)
            .filter(|x| (x.scale_score.is_some() || x.percentile.is_some()) && fits(x.scale_score))
            .collect();
        if earlier.len() > MAX_EARLIER {
            earlier.drain(..earlier.len() - MAX_EARLIER);
        }
        let score = |x: Option<f64>| x.map(num).unwrap_or_default();
        let pct = |x: Option<i64>| x.map(|p| p.to_string()).unwrap_or_default();

        let mut change = json!({ "included": false });
        let mut since_line = None;
        if let Some(prev) = earlier.last() {
            let scale = match (r.scale_score, prev.scale_score) {
                (Some(a), Some(b)) => signed(a - b),
                _ => String::new(),
            };
            let percentile = match (r.percentile, prev.percentile) {
                (Some(a), Some(b)) => signed((a - b) as f64),
                _ => String::new(),
            };
            if let (Ok(from), Ok(to)) = (time::parse_date(&prev.taken_on), time::parse_date(&r.taken_on))
                && !(scale.is_empty() && percentile.is_empty())
            {
                let (months, days) = (whole_months(from, to), (to - from).num_days());
                change = json!({
                    "included": true,
                    "since": prev.taken_on,
                    "months": months.to_string(),
                    "days": days.to_string(),
                    "scaleScore": scale,
                    "percentile": percentile,
                });
                let span = if months > 0 { plural(months, "month") } else { plural(days, "day") };
                let mut parts = vec![];
                if !scale.is_empty() {
                    parts.push(format!("scale score {scale}"));
                }
                if !percentile.is_empty() {
                    parts.push(format!("percentile {percentile}"));
                }
                since_line = Some(format!("Since {} ({span}): {}", long_date(&prev.taken_on), parts.join(", ")));
            }
        }
        let subject = r.subject.as_deref().unwrap_or("");
        let prompt = json!({
            "student": common::student_brief(&s),
            "check": { "included": false },
            "test": {
                "included": true,
                "name": cut(&r.test_name, 120),
                "subject": cut(subject, 60),
                "takenOn": r.taken_on,
                "scaleScore": score(r.scale_score),
                "percentile": pct(r.percentile),
                "earlier": earlier.iter().map(|x| json!({
                    "takenOn": x.taken_on,
                    "scaleScore": score(x.scale_score),
                    "percentile": pct(x.percentile),
                })).collect::<Vec<_>>(),
                "change": change,
            },
        });

        let mut first = score_parts(&r);
        first.push(format!("taken {}", long_date(&r.taken_on)));
        let mut lines = vec![capitalized(&first.join(" · "))];
        for x in &earlier {
            lines.push(format!("Earlier: {}: {}", long_date(&x.taken_on), score_parts(x).join(", ")));
        }
        lines.extend(since_line);
        let named = if subject.is_empty() { r.test_name.clone() } else { format!("{} · {subject}", r.test_name) };
        let keep = json!({
            "about": "test",
            "studentId": s.id,
            "resultId": r.id,
            "title": format!("About: {named}, {}", long_date(&r.taken_on)),
            "result": { "heading": TEST_RESULT, "body": lines.join("\n") },
            "skills": [],
        });
        Ok(Context::new(prompt, DataClass::D2, vec![s.id.clone()], Refs::default()).with_keep(keep))
    }
}

#[async_trait]
impl AiFeature for PlacementExplainer {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        let pick = |v: &Option<String>| v.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(String::from);
        match (pick(&req.attempt_id), pick(&req.result_id)) {
            (Some(a), None) => self.check(ctx, &a).await,
            (None, Some(r)) => self.test(ctx, &r).await,
            _ => Err(CoreError::invalid("attemptId", "Choose a placement check or a test result")),
        }
    }

    /// One document: code's placement (or recorded scores) first, then every skill sent with its
    /// code-given level and points (the model's note after it, when it wrote one), then what the
    /// result does not show and ideas worth checking. A skill ref Hearth did not send, or one
    /// noted twice, refuses the whole answer.
    async fn drafts(&self, _ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let body = required_text("meaning", out["meaning"].as_str().unwrap_or(""))?;
        let mut notes: BTreeMap<String, String> = BTreeMap::new();
        for (i, s) in out["skills"].as_array().into_iter().flatten().enumerate() {
            let field = format!("skills[{i}].skill");
            let r = s["skill"].as_str().unwrap_or("").trim().to_string();
            c.refs.id("sk", &r, &field)?;
            let note = required_text(&format!("skills[{i}].note"), s["note"].as_str().unwrap_or(""))?;
            if notes.insert(r, note).is_some() {
                return Err(CoreError::invalid(field, "Each skill only once"));
            }
        }
        let mut sections = vec![c.keep["result"].clone()];
        let lines: Vec<String> = c.keep["skills"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|s| {
                let line = s["line"].as_str().unwrap_or_default();
                match notes.get(s["ref"].as_str().unwrap_or_default()) {
                    Some(n) => format!("- {line}: {n}"),
                    None => format!("- {line}"),
                }
            })
            .collect();
        if !lines.is_empty() {
            sections.push(json!({ "heading": SKILLS, "body": lines.join("\n") }));
        }
        let limits = bullets(&out["limits"]);
        if limits.is_empty() {
            return Err(CoreError::invalid("limits", "This can't be blank"));
        }
        sections.push(json!({ "heading": LIMITS, "body": limits }));
        let checks = bullets(&out["toCheck"]);
        if !checks.is_empty() {
            sections.push(json!({ "heading": TO_CHECK, "body": checks }));
        }
        let title = c.keep["title"].as_str().unwrap_or("About this result");
        let mut extra = json!({
            "sections": sections,
            "studentIds": [c.keep["studentId"]],
            "about": c.keep["about"],
        });
        if c.keep["about"] == "check" {
            extra["attemptId"] = c.keep["attemptId"].clone();
        } else {
            extra["resultId"] = c.keep["resultId"].clone();
        }
        let mut p = Proposal::document("placement_explainer", title, &body, extra);
        p.meta = json!({ "summary": title });
        Ok(vec![p])
    }

    fn numbers_from_evidence(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::ai::mock::MockReply;
    use hearth_core::ai::{DataClass, ledger};

    use super::*;
    use crate::ai_features::testing::{AiKit, MODEL, turn_off};

    const CHECK_TITLE: &str = "About the placement: Sample Math Check (fixture)";
    const TEST_TITLE: &str = "About: MAP Growth (Eli) · Math, May 1, 2026";

    /// Answers that complete Eli's fixture check as the core test does: Counting 4 of 5 (passed),
    /// Adding 1 of 3 with the short answer scored 1 of 2 (not passed, so it stops). With `score`
    /// false the short answer is left waiting for the parent.
    async fn answer_check(k: &crate::testkit::Kit, score: bool) {
        for (item, r) in [
            ("s1-q1", json!({ "choice": 1 })),
            ("s1-q2", json!({ "value": 13 })),
            ("s1-q3", json!({ "value": 9 })),
            ("s1-q4", json!({ "choice": 0 })),
            ("s1-q5", json!({ "value": 7 })),
            ("s2-q1", json!({ "value": 7 })),
            ("s2-q2", json!({ "value": 2 })),
            ("s2-q3", json!({ "text": "counted on" })),
        ] {
            k.guardian("assessment.respond", json!({ "attemptId": k.eli_attempt, "itemId": item, "response": r }))
                .await
                .unwrap();
        }
        if score {
            let done = k
                .guardian("assessment.score", json!({ "attemptId": k.eli_attempt, "itemId": "s2-q3", "points": 1 }))
                .await
                .unwrap();
            assert_eq!(done["status"], "complete");
        }
    }

    async fn complete_attempt(k: &crate::testkit::Kit) -> String {
        answer_check(k, true).await;
        k.eli_attempt.clone()
    }

    /// Two "MAP Growth" results for Eli under `name` (205/58 on 2025-09-15, then 214/62 on
    /// 2026-05-01 with a note) and an unrelated reading test. Returns (earlier id, later id).
    async fn map_results(k: &crate::testkit::Kit, name: &str) -> (String, String) {
        let add = |body: Value| async move { k.guardian("result.create", body).await.unwrap()["id"].clone() };
        let earlier = add(json!({ "studentId": k.eli, "testName": name, "subject": "Math", "takenOn": "2025-09-15",
                                  "scaleScore": 205, "percentile": 58 }))
        .await;
        let later = add(json!({ "studentId": k.eli, "testName": name, "subject": "Math", "takenOn": "2026-05-01",
                                "scaleScore": 214, "percentile": 62, "notes": "Eli was sick that week" }))
        .await;
        add(json!({ "studentId": k.eli, "testName": "i-Ready Reading", "takenOn": "2026-04-01",
                    "scaleScore": 480, "percentile": 40 }))
        .await;
        (earlier.as_str().unwrap().to_string(), later.as_str().unwrap().to_string())
    }

    /// The placement report and the recorded results, as the guardian reads them.
    async fn snapshot(a: &AiKit) -> Value {
        let k = &a.k;
        json!([
            k.guardian("assessment.report", json!({ "attemptId": k.eli_attempt })).await.unwrap(),
            k.guardian("result.list", json!({ "studentId": k.eli })).await.unwrap(),
        ])
    }

    fn warnings(d: &Value) -> Vec<String> {
        d["payload"]["meta"]["warnings"]
            .as_array()
            .map(|w| w.iter().map(|x| x.as_str().unwrap().to_string()).collect())
            .unwrap_or_default()
    }

    fn headings(d: &Value) -> Vec<String> {
        d["payload"]["data"]["sections"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["heading"].as_str().unwrap().to_string())
            .collect()
    }

    fn section(d: &Value, i: usize) -> String {
        d["payload"]["data"]["sections"][i]["body"].as_str().unwrap().to_string()
    }

    /// The eval case's reply (an outside test).
    fn test_reply() -> MockReply {
        MockReply::Json(json!({
            "meaning": "The scale score went from 205 to 214 in 7 months, and the percentile from 58 to 62.",
            "skills": [],
            "limits": ["One test on one day; the test's own score report explains its scale."],
            "toCheck": [],
        }))
    }

    /// The S345 drift Check: "Explain this placement (AI)" on a finished check is one pending
    /// document in the guardian's inbox, logged in the AI log; the placement, the path and every
    /// skill level are code's lines; the model never sees a name, an id, an item or a response;
    /// neither the run nor accepting the draft changes anything.
    #[tokio::test]
    async fn placement_explainer_lands_in_the_drafts_inbox() {
        let a = AiKit::new("placement_explainer").await;
        let attempt = complete_attempt(&a.k).await;
        let before = (a.live_counts().await, snapshot(&a).await);

        let out = a.run(&a.k.guardian, "placement_explainer", json!({ "attemptId": attempt })).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"], "the one model call is in the AI log");
        let log = ledger::list(&a.k.app.pool, &a.k.guardian, &Default::default()).await.unwrap();
        let rows: Vec<_> = log.iter().filter(|r| r.feature_key.as_deref() == Some("placement_explainer")).collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            (rows[0].data_class.as_str(), rows[0].local, rows[0].model.as_deref(), rows[0].outcome.as_str()),
            ("D2", Some(true), Some(MODEL), "ok")
        );

        let drafts = a.pending("placement_explainer").await;
        assert_eq!(drafts.len(), 1);
        assert_eq!(out["draftIds"], json!([drafts[0]["id"]]));
        assert_eq!((out["status"].as_str(), out["summary"].as_str()), (Some("pending"), Some(CHECK_TITLE)));
        let d = &drafts[0];
        assert_eq!((d["source"].as_str(), d["promptVersion"].as_str()), (Some("ai"), Some("placement_explainer@1")));
        assert_eq!((d["targetType"].as_str(), d["payload"]["op"].as_str()), (Some("documents"), Some("create")));
        let data = &d["payload"]["data"];
        assert_eq!(data["kind"], "placement_explainer");
        assert_eq!(data["title"], CHECK_TITLE, "the title comes from code");
        assert_eq!(data["attemptId"], json!(attempt));
        assert_eq!(data["studentIds"], json!([a.k.eli]));
        assert_eq!(data["about"], "check");
        assert!(data.get("resultId").is_none());
        assert_eq!(headings(d), [CHECK_RESULT, SKILLS, LIMITS, TO_CHECK]);

        // The placement, the demo notice and the path are code's lines.
        let result = section(d, 0);
        for want in [
            "Placement: Counting is solid",
            "Demo only, not for placement. Fixture for tests only.",
            "Counting: passed (4 of 5)",
            "Adding: not passed (1 of 3)",
        ] {
            assert!(result.contains(want), "{want} not in {result}");
        }
        // Every skill's level and points are code's prefix; the note after it is the model's.
        assert_eq!(
            section(d, 1),
            "- Count to 20 · Secure (4 of 5 points): Counting to 20 looks secure.\n\
             - Add within 20 · Developing (2 of 4 points): Adding within 20 is still developing; one answer was off.\n\
             - Explain your thinking · Developing (1 of 2 points): Explaining thinking earned partial credit."
        );
        assert!(!warnings(d).contains(&"number_not_in_evidence".to_string()), "{:?}", d["payload"]["meta"]);
        assert_eq!(d["payload"]["meta"]["summary"], CHECK_TITLE);
        assert!(
            data["body"].as_str().unwrap().starts_with("Eli passed the Counting section with 4 of 5 right"),
            "the name is restored: {data}"
        );

        // A pending draft changes nothing, and accepting the document writes nothing.
        assert_eq!((a.live_counts().await, snapshot(&a).await), before);
        let r = a.k.guardian("draft.accept", json!({ "id": d["id"] })).await.unwrap();
        assert_eq!(r["result"], Value::Null);
        assert_eq!((a.live_counts().await, snapshot(&a).await), before);
        assert!(a.pending("placement_explainer").await.is_empty());

        // What the model saw: the computed placement, levels and thresholds, with the child as a
        // label and the skills as refs; never a name, an id, an item, a response or the authors.
        let sent = a.sent();
        // The kit's household is "Demo Homeschool", so the gateway masks the word "demo": the
        // not-for-placement flag and its rule must survive masking.
        for want in [
            "Student A",
            "Counting is solid",
            r#"\"ref\": \"sk1\""#,
            r#"\"level\": \"secure\""#,
            "80%",
            r#"\"notForPlacement\": \"yes\""#,
            "marked it as a sample that is not meant for placement",
        ] {
            assert!(sent.contains(want), "{want} not in {sent}");
        }
        let asm = a.k.guardian("assessment.report", json!({ "attemptId": attempt })).await.unwrap()["attempt"]
            ["assessmentId"]
            .as_str()
            .unwrap()
            .to_string();
        for never in [
            "Eli",
            a.k.eli.as_str(),
            attempt.as_str(),
            asm.as_str(),
            "2015-09-01",
            "What number comes after 12?",
            "How did you work out 9 + 6?",
            "counted on",
            "Explains a strategy",
            "Fixture for tests only.",
            "Hearth test suite",
            "s1-q1",
            "count-to-20",
        ] {
            assert!(!sent.contains(never), "{never} was sent");
        }
    }

    /// An adaptive check: the band placement and the ability estimate are code's (the report's
    /// placement, the stored estimate rounded by code); the model is told how the placement was
    /// decided and never sees an item.
    #[tokio::test]
    async fn placement_explainer_explains_an_adaptive_check() {
        let mut a = AiKit::new("placement_explainer").await;
        // A synthetic calibrated bank (as the core adaptive test): q{i} asks "i + 1", difficulty
        // from -3 to 3.
        let items: Vec<Value> = (0..=60i32)
            .map(|i| {
                json!({ "id": format!("q{i}"), "type": "numeric", "prompt": format!("{i} + 1 = ?"),
                        "answer": i + 1, "skills": ["add"], "irt": { "b": -3.0 + f64::from(i) * 0.1 } })
            })
            .collect();
        let pack: hearth_core::assessment::pack::AssessmentPack = serde_json::from_value(json!({
            "id": "org.hearth.test.adaptive", "version": "1.0.0", "title": "Adaptive sample",
            "authors": [{ "name": "Hearth test suite" }], "subject": "math", "grade_band": ["K", "5"],
            "status": "draft", "license": "CC0-1.0", "skills": [{ "id": "add", "name": "Adding" }],
            "sections": [{ "id": "bank", "skill": "add", "items": items,
                           "route": { "pass_if": ">=50%", "on_pass": "stop", "on_fail": "stop" } }],
            "scoring": { "report": "skills_profile", "placement_rule": "ability_band",
                         "none_passed": "Below the bank",
                         "ability_bands": [{ "min_theta": -1.0, "label": "Middle" }, { "min_theta": 1.0, "label": "High" }] },
            "adaptive": { "model": "rasch", "se_target": 0.35, "min_items": 5, "max_items": 40 },
        }))
        .unwrap();
        let asm = hearth_core::assessment::engine::install(&a.k.app.pool, &a.k.guardian, &pack, None).await.unwrap();
        let at = a
            .k
            .guardian("assessment.assign", json!({ "assessmentId": asm.id, "studentId": a.k.eli }))
            .await
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
        for _ in 0..=40 {
            let d = a.k.guardian("assessment.current", json!({ "attemptId": at })).await.unwrap();
            let Some(item) = d["section"]["items"][0]["id"].as_str() else { break };
            let i: f64 = item[1..].parse().unwrap();
            a.k.guardian(
                "assessment.respond",
                json!({ "attemptId": at, "itemId": item, "response": { "value": i + 1.0 } }),
            )
            .await
            .unwrap();
        }
        let r = a.k.guardian("assessment.report", json!({ "attemptId": at })).await.unwrap();
        assert_eq!(r["attempt"]["status"], "complete");
        let placement = r["placement"].as_str().unwrap().to_string();
        let ab = &r["attempt"]["ability"];
        let (theta, se) = (ab["theta"].as_f64().unwrap(), ab["se"].as_f64().unwrap());
        let estimate = format!("{theta:.2}");

        a.mock_with(|m| {
            m.on(
                "placement_explainer@1",
                [MockReply::Json(json!({
                    "meaning": "Hearth estimated the level from the answers, one question at a time.",
                    "skills": [{ "skill": "sk1", "note": "Adding looks strong." }],
                    "limits": ["One sitting."],
                }))],
            )
        });
        a.run(&a.k.guardian, "placement_explainer", json!({ "attemptId": at })).await.unwrap();
        let d = a.pending("placement_explainer").await.pop().unwrap();
        assert_eq!(d["payload"]["data"]["title"], "About the placement: Adaptive sample");
        let result = section(&d, 0);
        for want in [
            format!("Placement: {placement}"),
            format!("Estimated ability {estimate} (± {se:.2}) after {} questions", ab["items"]),
        ] {
            assert!(result.contains(&want), "{want} not in {result}");
        }
        assert!(!result.contains("Demo only"), "a draft pack is not a demo: {result}");
        assert!(section(&d, 1).starts_with("- Adding · Secure ("), "{}", section(&d, 1));

        let sent = a.sent();
        for want in [
            HOW_ABILITY.to_string(),
            format!(r#"\"estimate\": \"{estimate}\""#),
            format!(r#"\"placement\": \"{placement}\""#),
            r#"\"gradeBand\": \"K-5\""#.to_string(),
            r#"\"notForPlacement\": \"no\""#.to_string(),
        ] {
            assert!(sent.contains(&want), "{want} not in {sent}");
        }
        for never in ["+ 1 = ?", "Hearth test suite", "org.hearth.test.adaptive", asm.id.as_str(), at.as_str()] {
            assert!(!sent.contains(never), "{never} was sent");
        }
    }

    /// "Explain (AI)" on an outside result: code writes the scores, the earlier result of the
    /// same test and the change since it; the guardian's typed text and other tests are never
    /// sent; free text in the test's name is masked.
    #[tokio::test]
    async fn placement_explainer_explains_an_outside_test() {
        let mut a = AiKit::new("placement_explainer").await;
        a.mock_with(|m| m.on("placement_explainer@1", [test_reply()]));
        let (earlier, later) = map_results(&a.k, "MAP Growth (Eli)").await;
        let before = (a.live_counts().await, snapshot(&a).await);

        a.run(&a.k.guardian, "placement_explainer", json!({ "resultId": later })).await.unwrap();
        let d = a.pending("placement_explainer").await.pop().unwrap();
        let data = &d["payload"]["data"];
        assert_eq!(data["title"], TEST_TITLE, "the title comes from code, the name restored");
        assert_eq!((data["about"].as_str(), data["resultId"].as_str()), (Some("test"), Some(later.as_str())));
        assert!(data.get("attemptId").is_none());
        assert_eq!(headings(&d), [TEST_RESULT, LIMITS], "no skills for an outside test");
        assert_eq!(
            section(&d, 0),
            "Scale score 214 · percentile 62 · taken May 1, 2026\n\
             Earlier: Sep 15, 2025: scale score 205, percentile 58\n\
             Since Sep 15, 2025 (7 months): scale score +9, percentile +4"
        );
        assert!(!warnings(&d).contains(&"number_not_in_evidence".to_string()), "{:?}", d["payload"]["meta"]);

        let sent = a.sent();
        for want in [
            r#"\"days\": \"228\""#,
            r#"\"months\": \"7\""#,
            r#"\"scaleScore\": \"+9\""#,
            r#"\"percentile\": \"+4\""#,
            "MAP Growth (Student A)",
        ] {
            assert!(sent.contains(want), "{want} not in {sent}");
        }
        for never in ["Eli", "sick", "i-Ready", earlier.as_str(), later.as_str(), a.k.eli.as_str()] {
            assert!(!sent.contains(never), "{never} was sent");
        }

        assert_eq!((a.live_counts().await, snapshot(&a).await), before);
        let r = a.k.guardian("draft.accept", json!({ "id": d["id"] })).await.unwrap();
        assert_eq!(r["result"], Value::Null);
        assert_eq!((a.live_counts().await, snapshot(&a).await), before);
    }

    /// Only a finished check or a scored result of this household, by a guardian: everything else
    /// is refused before anything is sent, and students never reach it.
    #[tokio::test]
    async fn placement_explainer_refuses_unfinished_or_foreign_results() {
        let mut a = AiKit::new("placement_explainer").await;
        let b = a.other_household("placement_explainer").await;
        let k = &a.k;
        let run = |input: Value| a.run(&k.guardian, "placement_explainer", input);

        let e = run(json!({ "attemptId": k.eli_attempt })).await.unwrap_err();
        assert!(
            matches!(&e, CoreError::Invalid { field, message } if field == "attemptId" && message.contains("isn't finished")),
            "{e:?}"
        );
        answer_check(k, false).await;
        let e = run(json!({ "attemptId": k.eli_attempt })).await.unwrap_err();
        assert!(
            matches!(&e, CoreError::Invalid { field, message } if field == "attemptId" && message.contains("Score the waiting items first")),
            "{e:?}"
        );
        k.guardian("assessment.score", json!({ "attemptId": k.eli_attempt, "itemId": "s2-q3", "points": 1 }))
            .await
            .unwrap();
        let (_, result) = map_results(k, "MAP Growth").await;
        let blank = k
            .guardian("result.create", json!({ "studentId": k.eli, "testName": "Spelling", "takenOn": "2026-05-02" }))
            .await
            .unwrap()["id"]
            .clone();

        for input in [
            json!({}),
            json!({ "attemptId": k.eli_attempt, "resultId": result }),
            json!({ "attemptId": k.eli_attempt, "extra": 1 }),
            json!({ "attemptId": "  " }),
        ] {
            let e = run(input.clone()).await.unwrap_err();
            assert!(matches!(e, CoreError::Invalid { .. }), "{input}: {e:?}");
        }
        let e = run(json!({ "resultId": blank })).await.unwrap_err();
        assert!(matches!(&e, CoreError::Invalid { field, .. } if field == "resultId"), "{e:?}");

        // Another household names A's records: not found.
        for input in [json!({ "attemptId": k.eli_attempt }), json!({ "resultId": result })] {
            let e = a.run(&b, "placement_explainer", input).await.unwrap_err();
            assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        }

        // A co-teacher may read the report but not run a guardian feature; students never.
        let e = a.run(&k.coteacher, "placement_explainer", json!({ "attemptId": k.eli_attempt })).await.unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
        let e = k
            .as_student(
                &k.eli,
                "ai.run",
                json!({ "feature": "placement_explainer", "input": { "attemptId": k.eli_attempt } }),
            )
            .await
            .unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
        let e = k.as_student(&k.eli, "ai.features", json!({})).await.unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
        let listed = k.as_actor(&k.coteacher, "ai.features", json!({})).await.unwrap();
        assert!(!listed["features"].as_array().unwrap().iter().any(|f| f["key"] == "placement_explainer"));

        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0, "no drafts in either household");
    }

    /// A skill note must name a skill Hearth sent, once; an outside test takes no skill notes; a
    /// non-JSON answer is refused (no plain-text fallback). Nothing is stored. A skill the model
    /// left out still has its line.
    #[tokio::test]
    async fn placement_explainer_skills_must_be_ones_hearth_sent() {
        let mut a = AiKit::new("placement_explainer").await;
        let attempt = complete_attempt(&a.k).await;
        let reply = |skills: Value| {
            MockReply::Json(json!({ "meaning": "A short check.", "skills": skills, "limits": ["One sitting."] }))
        };
        for (skills, want) in [
            (json!([{ "skill": "sk9", "note": "Made up." }]), "output.skills[0].skill"),
            (json!([{ "skill": "sk1", "note": "One." }, { "skill": "sk1", "note": "Two." }]), "output.skills[1].skill"),
            (json!([{ "skill": "sk1", "note": "  " }]), "output.skills[0].note"),
        ] {
            a.mock_with(|m| m.on("placement_explainer@1", [reply(skills.clone())]));
            let e = a.run(&a.k.guardian, "placement_explainer", json!({ "attemptId": attempt })).await.unwrap_err();
            assert!(matches!(&e, CoreError::Unavailable(m) if m.contains(want)), "{want}: {e:?}");
            assert!(a.pending("placement_explainer").await.is_empty());
        }

        let (_, result) = map_results(&a.k, "MAP Growth").await;
        a.mock_with(|m| m.on("placement_explainer@1", [reply(json!([{ "skill": "sk1", "note": "Counting." }]))]));
        let e = a.run(&a.k.guardian, "placement_explainer", json!({ "resultId": result })).await.unwrap_err();
        assert!(matches!(&e, CoreError::Unavailable(m) if m.contains("output.skills[0].skill")), "{e:?}");

        a.mock_with(|m| {
            m.on(
                "placement_explainer@1",
                [MockReply::InvalidJson("Not JSON.".into()), MockReply::InvalidJson("Still not JSON.".into())],
            )
        });
        let e = a.run(&a.k.guardian, "placement_explainer", json!({ "resultId": result })).await;
        assert!(e.is_err(), "{e:?}");
        assert_eq!(a.count("ai_draft").await, 0, "all or nothing; no plain-text document");

        // Only sk2 noted: the Skills section still lists all three, levels from code.
        a.mock_with(|m| {
            m.on("placement_explainer@1", [reply(json!([{ "skill": "sk2", "note": "Keep practising." }]))])
        });
        a.run(&a.k.guardian, "placement_explainer", json!({ "attemptId": attempt })).await.unwrap();
        let d = a.pending("placement_explainer").await.pop().unwrap();
        assert_eq!(
            section(&d, 1),
            "- Count to 20 · Secure (4 of 5 points)\n\
             - Add within 20 · Developing (2 of 4 points): Keep practising.\n\
             - Explain your thinking · Developing (1 of 2 points)"
        );
        assert_eq!(headings(&d), [CHECK_RESULT, SKILLS, LIMITS], "nothing to check, no section for it");
    }

    /// The given numbers are the only numbers the explanation may use: norms the model makes up
    /// are flagged "Check numbers" (it never blocks); code's own lines are never scanned.
    #[tokio::test]
    async fn placement_explainer_flags_made_up_numbers() {
        let mut a = AiKit::new("placement_explainer").await;
        let (_, later) = map_results(&a.k, "MAP Growth").await;
        let made_up = json!({
            "meaning": "A scale score of 214 is typical for grade 3 and above 75 of 100 children.",
            "skills": [],
            "limits": ["One test on one day."],
        });
        a.mock_with(|m| m.on("placement_explainer@1", [MockReply::Json(made_up)]));
        a.run(&a.k.guardian, "placement_explainer", json!({ "resultId": later })).await.unwrap();
        let d = a.pending("placement_explainer").await.pop().unwrap();
        assert!(warnings(&d).contains(&"number_not_in_evidence".to_string()), "{d}");
        assert_eq!(d["payload"]["meta"]["unsourced"], json!(["3", "75", "100"]));
    }

    /// D2: a cloud model only when the guardian allowed D2 for this feature.
    #[tokio::test]
    async fn placement_explainer_goes_to_a_cloud_model_only_when_allowed() {
        for allow in [None, Some(DataClass::D1)] {
            let mut a = AiKit::at("placement_explainer", "https://api.example.com/v1", allow).await;
            a.mock_with(|m| m.on("placement_explainer@1", [test_reply()]));
            let (_, later) = map_results(&a.k, "MAP Growth").await;
            let e = a.run(&a.k.guardian, "placement_explainer", json!({ "resultId": later })).await.unwrap_err();
            assert!(matches!(e, CoreError::Unavailable(ref m) if m.contains("cloud model")), "{allow:?}: {e:?}");
            assert_eq!(a.outcomes().await, ["denied_cloud_not_allowed"]);
            assert!(a.requests().is_empty());
            assert_eq!(a.count("ai_draft").await, 0);
        }
        let mut a = AiKit::at("placement_explainer", "https://api.example.com/v1", Some(DataClass::D2)).await;
        a.mock_with(|m| m.on("placement_explainer@1", [test_reply()]));
        let (_, later) = map_results(&a.k, "MAP Growth").await;
        a.run(&a.k.guardian, "placement_explainer", json!({ "resultId": later })).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"]);
        assert_eq!(a.pending("placement_explainer").await.len(), 1);
        let log = ledger::list(&a.k.app.pool, &a.k.guardian, &Default::default()).await.unwrap();
        assert_eq!((log[0].local, log[0].data_class.as_str()), (Some(false), "D2"));
    }

    /// Off by default (shipped, so available, but not enabled); turned off, it is hidden and
    /// refused before anything is sent.
    #[tokio::test]
    async fn placement_explainer_is_off_until_turned_on() {
        let k = crate::testkit::Kit::new().await;
        let settings = k.guardian("ai.settings", json!({})).await.unwrap();
        let row = settings["features"].as_array().unwrap().iter().find(|f| f["key"] == "placement_explainer").unwrap();
        assert_eq!(row["available"], true, "{row}");
        assert_eq!(row["setting"]["enabled"], false, "{row}");
        assert_eq!(row["setting"]["allowCloud"], Value::Null, "{row}");

        let a = AiKit::new("placement_explainer").await;
        turn_off(&a.k.app, &a.k.guardian, "placement_explainer").await;
        let listed = a.k.guardian("ai.features", json!({})).await.unwrap();
        assert!(!listed["features"].as_array().unwrap().iter().any(|f| f["key"] == "placement_explainer"));
        let (_, later) = map_results(&a.k, "MAP Growth").await;
        let e = a.run(&a.k.guardian, "placement_explainer", json!({ "resultId": later })).await.unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(ref m) if m.contains("turned off")), "{e:?}");
        assert_eq!(a.outcomes().await, ["denied_feature_off"]);
        assert!(a.requests().is_empty());
        assert_eq!(a.count("ai_draft").await, 0);
    }

    #[test]
    fn whole_months_counts_full_months() {
        let d = |s: &str| time::parse_date(s).unwrap();
        assert_eq!(whole_months(d("2025-09-15"), d("2026-05-01")), 7);
        assert_eq!(whole_months(d("2026-01-31"), d("2026-02-28")), 0);
        assert_eq!(whole_months(d("2026-05-01"), d("2026-05-01")), 0);
        assert_eq!(whole_months(d("2026-05-01"), d("2025-05-01")), 0, "never below 0");
        assert_eq!((d("2026-05-01") - d("2025-09-15")).num_days(), 228);
    }

    #[test]
    fn signed_numbers_read_as_changes() {
        assert_eq!(signed(9.0), "+9");
        assert_eq!(signed(-3.0), "-3");
        assert_eq!(signed(0.0), "0");
        assert_eq!(signed(2.5), "+2.5");
        assert_eq!(signed(214.3 - 205.1), "+9.2");
        assert_eq!(signed(0.001), "0");
        assert_eq!((num(4.0), num(2.5), num(1.0 / 3.0)), ("4".into(), "2.5".into(), "0.33".into()));
    }

    #[test]
    fn skill_levels_follow_the_engine() {
        let t = skill_levels();
        assert_eq!((report::SECURE_AT, report::DEVELOPING_AT), (0.8, 0.5));
        for want in ["80% or more", "50% or more but under 80%", "under 50%", "not reached"] {
            assert!(t.contains(want), "{want} not in {t}");
        }
        assert!(t.chars().count() <= 300, "the input schema's limit");
        assert_eq!(level(SkillStatus::NotYet), ("not yet", "Not yet"));
    }
}
