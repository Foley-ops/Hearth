//! S318 · Flag explainer (`flag_explainer`, D2, guardian): "Explain (AI)" on a Progress flag card.
//! The flag itself, its numbers and its rule were computed by code (`analytics::flags`); the model
//! only puts them into plain words and lists other things that could explain them. The context is
//! the one stored flag as code wrote it (title, detail, rule, chart, numbers and thresholds, dates),
//! the child's first name and grade, and the titles of their other open flags: never an id, a
//! note or a birthdate. The answer is one document draft in the guardian's inbox; accepting it
//! writes nothing and the flag itself never changes (ADR-114).

use std::sync::LazyLock;

use async_trait::async_trait;
use chrono::Utc;
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::analytics::lifecycle;
use hearth_core::{CoreError, CoreResult, students};
use serde::Deserialize;
use serde_json::{Value, json};

use super::common::{self, cut};
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::{Proposal, required_text};
use crate::registry::parse;

pub struct FlagExplainer;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("flag_explainer").expect("flag_explainer is in FEATURES"));

/// The most numbers (or thresholds) one flag sends (the input schema's limit).
const MAX_FACTS: usize = 12;
/// The most other open flags named (titles only).
const MAX_OTHERS: usize = 3;

/// The draft's section headings (code-written).
const OTHER_REASONS: &str = "What else could explain it";
const TO_CHECK: &str = "Worth checking";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    flag_id: String,
}

/// One number as prose would cite it: whole numbers without `.0`, others to two decimals, lists
/// joined by ", ". `None` for a missing value.
fn fact_value(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::Bool(b) => Some(if *b { "yes" } else { "no" }.to_string()),
        Value::Number(n) => match n.as_i64() {
            Some(i) => Some(i.to_string()),
            None => {
                let x = n.as_f64()?;
                let x = (x * 100.0).round() / 100.0;
                Some(if x.fract() == 0.0 && x.abs() < 1e15 { format!("{}", x as i64) } else { format!("{x}") })
            }
        },
        Value::String(s) => Some(s.clone()),
        Value::Array(a) => Some(a.iter().filter_map(fact_value).collect::<Vec<_>>().join(", ")),
        Value::Object(_) => Some(v.to_string()),
    }
}

/// A flag's `numbers` or `thresholds` (their keys differ per rule, and some hold lists) as a flat
/// list of `{name, value}` strings the input schema can hold strictly.
pub fn facts(v: &Value) -> Vec<Value> {
    let Value::Object(m) = v else { return vec![] };
    m.iter()
        .filter(|(k, _)| !k.trim().is_empty())
        .filter_map(|(k, v)| Some(json!({ "name": cut(k, 40), "value": cut(&fact_value(v)?, 200) })))
        .take(MAX_FACTS)
        .collect()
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

impl FlagExplainer {
    async fn build(&self, ctx: &Ctx, req: Req, now: chrono::DateTime<Utc>) -> CoreResult<Context> {
        let actor = ctx.actor()?;
        // Guardian-only and household-scoped; a dismissed or resolved flag is refused.
        let sf = common::live_flag(ctx, &req.flag_id).await?;
        let s = students::get_in(ctx.pool(), actor, &sf.student_id).await?;
        let open = lifecycle::list(ctx.pool(), actor, &sf.student_id, now).await?;
        let others: Vec<Value> = open
            .shown
            .iter()
            .chain(&open.waiting)
            .filter(|o| o.id != sf.id)
            .take(MAX_OTHERS)
            .map(|o| json!(cut(&o.flag.title, 200)))
            .collect();
        let f = &sf.flag;
        // `f.subject` is an id (a textbook or course): not sent; the title already names it.
        let prompt = json!({
            "student": common::student_brief(&s),
            "flag": {
                "title": cut(&f.title, 200),
                "detail": cut(&f.detail, 400),
                "rule": cut(&f.rule_text, 300),
                "chart": cut(&f.metric, 3),
                "facts": facts(&f.numbers),
                "thresholds": facts(&f.thresholds),
                "from": f.from.format("%Y-%m-%d").to_string(),
                "to": f.to.format("%Y-%m-%d").to_string(),
            },
            "otherFlags": others,
        });
        let title = format!("About: {}", f.title);
        let chart = json!({ "studentId": s.id, "metric": f.metric, "subjectId": f.subject, "title": f.title });
        let keep = json!({
            "flagId": sf.id,
            "studentId": s.id,
            "title": title,
            "chart": chart,
            // A plain-text answer is still this flag's explanation.
            "documentExtra": {
                "kind": "flag_explainer",
                "title": title,
                "studentIds": [s.id],
                "flagId": sf.id,
                "charts": [chart],
            },
        });
        Ok(Context::new(prompt, DataClass::D2, vec![s.id.clone()], Refs::default()).with_keep(keep))
    }
}

#[async_trait]
impl AiFeature for FlagExplainer {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        self.build(ctx, req, Utc::now()).await
    }

    /// One document: what the numbers mean, then other possible reasons and what may be worth
    /// checking (headings from code). The title, flag id, student and chart come from code.
    async fn drafts(&self, _ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let body = required_text("meaning", out["meaning"].as_str().unwrap_or(""))?;
        let reasons = bullets(&out["otherReasons"]);
        if reasons.is_empty() {
            return Err(CoreError::invalid("otherReasons", "This can't be blank"));
        }
        let mut sections = vec![json!({ "heading": OTHER_REASONS, "body": reasons })];
        let checks = bullets(&out["toCheck"]);
        if !checks.is_empty() {
            sections.push(json!({ "heading": TO_CHECK, "body": checks }));
        }
        let title = c.keep["title"].as_str().unwrap_or("About this flag");
        let mut p = Proposal::document(
            "flag_explainer",
            title,
            &body,
            json!({
                "sections": sections,
                "studentIds": [c.keep["studentId"]],
                "flagId": c.keep["flagId"],
                "charts": [c.keep["chart"]],
            }),
        );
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
    use hearth_core::analytics::flags::Flag;

    use super::*;
    use crate::ai_features::testing::{AiKit, flag_status, local_today, seed_flag, slowdown_flag};

    const TITLE: &str = "About: Section 1.2 took about 2.3 times as long as usual";

    /// Another open flag for Eli, on the course (its title names the child, to prove masking).
    fn drift_flag(course: &str, today: chrono::NaiveDate) -> Flag {
        Flag {
            rule: "grade_drift".into(),
            metric: "C1".into(),
            subject: course.into(),
            title: "Math 5 grades are below Eli's usual range".into(),
            detail: "The last 3 graded items average 71, against a usual 88.".into(),
            rule_text: "the trend falls below the usual range for 3 items".into(),
            severity: 1,
            numbers: json!({ "recent": 71.0, "usual": 88.0, "items": 3 }),
            thresholds: json!({ "items": 3 }),
            from: today,
            to: today,
        }
    }

    fn warnings(d: &Value) -> Vec<String> {
        d["payload"]["meta"]["warnings"]
            .as_array()
            .map(|w| w.iter().map(|x| x.as_str().unwrap().to_string()).collect())
            .unwrap_or_default()
    }

    /// The S318 Check: "Explain (AI)" on a flag is one pending document draft in the guardian's
    /// inbox, built from the flag code computed; the model never sees names or ids; neither the
    /// run nor accepting the draft changes the flag or any record.
    #[tokio::test]
    async fn flag_explainer_lands_in_the_drafts_inbox() {
        let a = AiKit::new("flag_explainer").await;
        let today = local_today(&a.k).await;
        let flag = seed_flag(&a.k, &a.k.eli, &slowdown_flag(&a.k.eli_textbook, today), "active").await;
        let other = seed_flag(&a.k, &a.k.eli, &drift_flag(&a.k.course, today), "active").await;
        let before = a.live_counts().await;

        let out = a.run(&a.k.guardian, "flag_explainer", json!({ "flagId": flag })).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"], "the one model call is in the AI log");
        let drafts = a.pending("flag_explainer").await;
        assert_eq!(drafts.len(), 1);
        assert_eq!(out["draftIds"], json!([drafts[0]["id"]]));
        assert_eq!((out["status"].as_str(), out["summary"].as_str()), (Some("pending"), Some(TITLE)));
        let d = &drafts[0];
        assert_eq!((d["source"].as_str(), d["promptVersion"].as_str()), (Some("ai"), Some("flag_explainer@1")));
        assert_eq!((d["targetType"].as_str(), d["payload"]["op"].as_str()), (Some("documents"), Some("create")));
        let data = &d["payload"]["data"];
        assert_eq!(data["kind"], "flag_explainer");
        assert_eq!(data["title"], TITLE, "the title comes from code");
        assert_eq!(data["flagId"], json!(flag));
        assert_eq!(data["studentIds"], json!([a.k.eli]));
        assert!(
            data["body"]
                .as_str()
                .unwrap()
                .starts_with("The last section took 42 minutes, more than twice Eli's usual 18"),
            "the name is restored: {data}"
        );
        let headings: Vec<&str> =
            data["sections"].as_array().unwrap().iter().map(|s| s["heading"].as_str().unwrap()).collect();
        assert_eq!(headings, [OTHER_REASONS, TO_CHECK]);
        assert!(data["sections"][0]["body"].as_str().unwrap().starts_with("- The section may simply be longer"));
        assert_eq!(
            data["charts"],
            json!([{ "studentId": a.k.eli, "metric": "B1", "subjectId": a.k.eli_textbook,
                     "title": "Section 1.2 took about 2.3 times as long as usual" }]),
            "the chart link comes from code"
        );
        assert!(!warnings(d).contains(&"number_not_in_evidence".to_string()), "{:?}", d["payload"]["meta"]);
        assert_eq!(d["payload"]["meta"]["summary"], TITLE);

        // A pending draft changes nothing, and explaining a flag never touches it.
        assert_eq!(a.live_counts().await, before);
        assert_eq!(
            (flag_status(&a.k, &flag).await, flag_status(&a.k, &other).await),
            ("active".into(), "active".into())
        );

        // The model saw the computed numbers, the rule and the other flag's title, with the child
        // as a label; never a name or an id. (The mock records the request as JSON.)
        let sent = a.sent();
        for never in
            ["Eli", a.k.eli.as_str(), a.k.eli_textbook.as_str(), a.k.course.as_str(), flag.as_str(), other.as_str()]
        {
            assert!(!sent.contains(never), "{never} was sent");
        }
        assert!(sent.contains("Student A"), "{sent}");
        for fact in [r#"\"value\": \"42\""#, r#"\"value\": \"18\""#, r#"\"value\": \"1.2\""#, r#"\"name\": \"factor\""#]
        {
            assert!(sent.contains(fact), "{fact} not in {sent}");
        }
        assert!(sent.contains("Math 5 grades are below Student A"), "{sent}");
        assert!(sent.contains("section time > 2 × median"), "{sent}");

        // Accepting a document writes nothing; the flag is still there to act on.
        let r = a.k.guardian("draft.accept", json!({ "id": d["id"] })).await.unwrap();
        assert_eq!(r["result"], Value::Null);
        assert_eq!(a.live_counts().await, before);
        assert_eq!(flag_status(&a.k, &flag).await, "active");
        assert!(a.pending("flag_explainer").await.is_empty());
    }

    /// Only an open flag of this household, by a guardian: a dismissed or resolved flag, another
    /// household's flag, a co-teacher and a request with extra fields are refused before anything
    /// is sent. A snoozed flag can still be explained.
    #[tokio::test]
    async fn flag_explainer_refuses_dead_or_foreign_flags() {
        let mut a = AiKit::new("flag_explainer").await;
        let b = a.other_household("flag_explainer").await;
        let today = local_today(&a.k).await;
        let f = slowdown_flag(&a.k.eli_textbook, today);
        let live = seed_flag(&a.k, &a.k.eli, &f, "active").await;
        for status in ["resolved", "dismissed"] {
            let id = seed_flag(&a.k, &a.k.eli, &f, status).await;
            let e = a.run(&a.k.guardian, "flag_explainer", json!({ "flagId": id })).await.unwrap_err();
            assert!(
                matches!(&e, CoreError::Invalid { field, message } if field == "flagId" && message.contains("no longer active")),
                "{status}: {e:?}"
            );
        }
        let e = a.run(&b, "flag_explainer", json!({ "flagId": live })).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        let e = a.run(&a.k.coteacher, "flag_explainer", json!({ "flagId": live })).await.unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
        let e =
            a.run(&a.k.guardian, "flag_explainer", json!({ "flagId": live, "studentId": a.k.eli })).await.unwrap_err();
        assert!(matches!(e, CoreError::Invalid { .. }), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);

        let snoozed = seed_flag(&a.k, &a.k.eli, &f, "snoozed").await;
        a.run(&a.k.guardian, "flag_explainer", json!({ "flagId": snoozed })).await.unwrap();
        assert_eq!(a.pending("flag_explainer").await.len(), 1);
        assert_eq!(flag_status(&a.k, &snoozed).await, "snoozed");
    }

    /// The flag's numbers are the only numbers the explanation may use: one the model makes up is
    /// flagged "Check numbers" on the draft (it never blocks).
    #[tokio::test]
    async fn flag_explainer_flags_made_up_numbers() {
        let mut a = AiKit::new("flag_explainer").await;
        let today = local_today(&a.k).await;
        let flag = seed_flag(&a.k, &a.k.eli, &slowdown_flag(&a.k.eli_textbook, today), "active").await;
        let made_up = json!({
            "meaning": "Student A took 42 minutes, longer than 97 out of 100 children.",
            "otherReasons": ["A busy week."],
        });
        a.mock_with(|m| m.on("flag_explainer@1", [MockReply::Json(made_up)]));
        a.run(&a.k.guardian, "flag_explainer", json!({ "flagId": flag })).await.unwrap();
        let d = a.pending("flag_explainer").await.pop().unwrap();
        assert!(warnings(&d).contains(&"number_not_in_evidence".to_string()), "{d}");
        assert_eq!(d["payload"]["meta"]["unsourced"], json!(["97", "100"]));
        let headings: Vec<&str> = d["payload"]["data"]["sections"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["heading"].as_str().unwrap())
            .collect();
        assert_eq!(headings, [OTHER_REASONS], "nothing to check, no section for it");
    }

    /// A plain-text answer (no JSON twice) is still this flag's explanation: title, flag id and
    /// chart come from code.
    #[tokio::test]
    async fn flag_explainer_plain_text_answer_keeps_its_title() {
        let mut a = AiKit::new("flag_explainer").await;
        let today = local_today(&a.k).await;
        let flag = seed_flag(&a.k, &a.k.eli, &slowdown_flag(&a.k.eli_textbook, today), "active").await;
        a.mock_with(|m| {
            m.on("flag_explainer@1", [MockReply::InvalidJson("Student A was slower on one section.".into())])
        });
        a.run(&a.k.guardian, "flag_explainer", json!({ "flagId": flag })).await.unwrap();
        let d = a.pending("flag_explainer").await.pop().unwrap();
        let data = &d["payload"]["data"];
        assert_eq!((data["kind"].as_str(), data["title"].as_str()), (Some("flag_explainer"), Some(TITLE)));
        assert_eq!(data["body"], "Eli was slower on one section.");
        assert_eq!((data["flagId"].clone(), data["studentIds"].clone()), (json!(flag), json!([a.k.eli])));
        assert_eq!(data["charts"][0]["metric"], "B1");
        assert_eq!(d["payload"]["meta"]["unstructured"], json!(true));
    }

    /// Every rule's numbers fit the strict input schema: flat `{name, value}` strings, numbers as
    /// prose cites them, lists joined.
    #[test]
    fn flag_facts_are_flat_strings() {
        let v = json!({ "section": "1.2", "minutes": 42.0, "median": 18.25, "p75": 2.333333,
                        "counts": [1, 2, 4], "sections": ["1.1", "1.2"], "harder": true, "none": null, "": 3 });
        let f = facts(&v);
        let get = |n: &str| f.iter().find(|x| x["name"] == n).map(|x| x["value"].as_str().unwrap().to_string());
        assert_eq!(get("minutes").as_deref(), Some("42"));
        assert_eq!(get("median").as_deref(), Some("18.25"));
        assert_eq!(get("p75").as_deref(), Some("2.33"));
        assert_eq!(get("counts").as_deref(), Some("1, 2, 4"));
        assert_eq!(get("sections").as_deref(), Some("1.1, 1.2"));
        assert_eq!(get("harder").as_deref(), Some("yes"));
        assert_eq!((get("none"), get("")), (None, None));
        assert!(facts(&json!("not an object")).is_empty());
        let many: serde_json::Map<String, Value> = (0..20).map(|i| (format!("n{i:02}"), json!(i))).collect();
        assert_eq!(facts(&Value::Object(many)).len(), MAX_FACTS);
    }
}
