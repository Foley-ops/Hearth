//! S323 · Catch-up plan (`catch_up_plan`, D2, adult): "Catch-up plan (AI)" on a textbook's
//! "behind plan" flag card. Whether the book is behind is decided by code only: the context
//! builder re-runs the flag rule (`flags::behind_plan`) on the live burn-up and refuses before the
//! model is called when it doesn't fire. Code also picks the sections to catch up on (the first
//! `behind_by` unfinished ones, in book order, skipping any that already have work assigned) and
//! works out every catch-up option with real dates: `e` extra sessions a week on evenly spread
//! school days, with `e` never above half the planned pace (rounded up) and never above the number
//! of school days, so no option crams. The model only picks an option's ref (or none) and explains.
//!
//! The answer becomes pending drafts in the guardian's inbox: a document (the plan, with the
//! weekly lines built by code) and, when an option was chosen, one `assignments`/`generate` draft
//! (`assignment.generateCommit`: the catch-up sections, paced one per chosen day from next Monday
//! and placed on the planner). Nothing changes until the guardian accepts (ADR-121).
//!
//! The feature's audience is adults, so a co-teacher may run it; flags themselves are
//! guardian-only, which is why the input is the textbook (the flag's subject), not the flag.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use async_trait::async_trait;
use chrono::{DateTime, Duration, NaiveDate, Utc, Weekday};
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::analytics::flags::{self, Outcome};
use hearth_core::analytics::textbooks as metrics;
use hearth_core::analytics::week_start;
use hearth_core::assignments::{self, ListFilter};
use hearth_core::books::textbooks;
use hearth_core::templates::generate::{self, PreviewRequest};
use hearth_core::terms::SchoolCalendar;
use hearth_core::{CoreError, CoreResult, household, students, time};
use serde::Deserialize;
use serde_json::{Value, json};

use super::common::{self, cut};
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::{self, GenerateIn, Proposal, required_text};
use crate::registry::parse;

pub struct CatchUpPlan;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("catch_up_plan").expect("catch_up_plan is in FEATURES"));

/// The most sections one catch-up plan covers (the input schema's `maxItems`).
const MAX_SECTIONS: i64 = 20;
/// The template the catch-up work uses when the book has none of its own yet.
const DEFAULT_TEMPLATE: &str = "custom";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    textbook_id: String,
}

/// One catch-up option: `extra` sessions a week on `days`, with the due date of each catch-up
/// section in turn.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Opt {
    pub extra: usize,
    pub days: Vec<Weekday>,
    pub dates: Vec<NaiveDate>,
}

/// The most extra sessions a week an option may add: half the planned pace, rounded up (at least
/// one), and never more than the school days in a week.
pub(crate) fn cap(pace: i64, school_days: usize) -> usize {
    let half = ((pace.max(0) + 1) / 2).max(1) as usize;
    half.min(school_days)
}

/// `e` of the school days, spread evenly through the week (centred: 2 of Monday to Friday are
/// Tuesday and Thursday, 1 is Wednesday).
pub(crate) fn spread(days: &[Weekday], e: usize) -> Vec<Weekday> {
    let n = days.len();
    (0..e.min(n)).map(|i| days[((2 * i + 1) * n) / (2 * e.min(n))]).collect()
}

/// Every catch-up option for `n` sections from `start`: one per number of extra sessions a week,
/// 1 to [`cap`], each paced over the school calendar exactly as `assignment.generateCommit` will
/// pace it. None when there is nothing left to assign.
pub(crate) fn options(
    pace: i64,
    days: &[Weekday],
    cal: &SchoolCalendar,
    has_terms: bool,
    start: NaiveDate,
    n: usize,
) -> CoreResult<Vec<Opt>> {
    if n == 0 {
        return Ok(vec![]);
    }
    (1..=cap(pace, days.len()))
        .map(|e| {
            let chosen = spread(days, e);
            let dates = common::next_school_days(cal, has_terms, start, &chosen, n)?;
            Ok(Opt { extra: e, days: chosen, dates })
        })
        .collect()
}

fn day_name(w: Weekday) -> &'static str {
    match w {
        Weekday::Mon => "Mon",
        Weekday::Tue => "Tue",
        Weekday::Wed => "Wed",
        Weekday::Thu => "Thu",
        Weekday::Fri => "Fri",
        Weekday::Sat => "Sat",
        Weekday::Sun => "Sun",
    }
}

fn day_names(days: &[Weekday]) -> String {
    days.iter().map(|d| day_name(*d)).collect::<Vec<_>>().join(", ")
}

/// Calendar weeks from `start`'s week through the week of `last`.
fn weeks_spanned(start: NaiveDate, last: NaiveDate) -> i64 {
    (week_start(last) - week_start(start)).num_days() / 7 + 1
}

fn strings(v: &Value) -> Vec<String> {
    serde_json::from_value(v.clone()).unwrap_or_default()
}

impl CatchUpPlan {
    async fn build(&self, ctx: &Ctx, req: Req, now: DateTime<Utc>) -> CoreResult<Context> {
        let actor = ctx.actor()?;
        let pool = ctx.pool();
        // Household- and student-scoped (a co-teacher may run this adult feature).
        let tb = textbooks::get(pool, actor, &req.textbook_id).await?;
        if tb.row.course_id.is_none() {
            return Err(CoreError::invalid("textbookId", "Link this textbook to a course first"));
        }
        let s = students::get_in(pool, actor, &tb.row.student_id).await?;
        let tz = household::get(pool, &actor.household_id).await?.tz();
        let today = time::local_date(now, tz);

        // "Behind plan" is the flag rule's call, on the live burn-up; never the model's.
        let book = metrics::load(pool, &tb.row.id, tz).await?;
        let b = metrics::burn_up(&book, today);
        let settings = flags::load_settings(pool, &actor.household_id).await?;
        let title = cut(book.title.trim(), 200);
        if !matches!(flags::behind_plan(&b, &book.title, &settings, today), Outcome::Fires(_)) {
            return Err(CoreError::invalid("textbookId", format!("{title} isn't behind plan")));
        }

        // The sections to catch up on: the first `behind_by` unfinished ones, in book order.
        let behind = b.behind_by.clamp(0, MAX_SECTIONS) as usize;
        let pending: Vec<(String, String)> = book
            .sections
            .iter()
            .enumerate()
            .filter(|(_, x)| !x.done)
            .take(behind)
            .map(|(i, x)| {
                let label = match cut(x.label.trim(), 120) {
                    l if l.is_empty() => format!("Section {}", i + 1),
                    l => l,
                };
                (x.node_id.clone(), label)
            })
            .collect();
        if pending.is_empty() {
            return Err(CoreError::invalid("textbookId", format!("{title} has no sections left to catch up on")));
        }

        // Work already assigned on a section is listed, never assigned again. The book's own
        // template (its newest assignment's) is reused for the rest.
        let filter = ListFilter { student_id: Some(tb.row.student_id.clone()), ..Default::default() };
        let work = assignments::list(pool, &actor.household_id, &filter).await?;
        let nodes: BTreeSet<&str> = book.sections.iter().map(|x| x.node_id.as_str()).collect();
        let assigned: BTreeSet<&str> = work.iter().filter_map(|a| a.row.structure_node_id.as_deref()).collect();
        let template_key = work
            .iter()
            .filter(|a| a.row.structure_node_id.as_deref().is_some_and(|n| nodes.contains(n)))
            .filter_map(|a| a.row.template_key.as_ref().map(|k| (&a.row.created_at, &a.row.id, k)))
            .max()
            .map(|(_, _, k)| k.clone())
            .unwrap_or_else(|| DEFAULT_TEMPLATE.to_string());
        let to_generate: Vec<String> =
            pending.iter().filter(|(id, _)| !assigned.contains(id.as_str())).map(|(id, _)| id.clone()).collect();
        // A template that no longer fits these sections falls back to the plain one now, so the
        // draft never fails after the model has answered.
        let template_key = if to_generate.is_empty() || template_key == DEFAULT_TEMPLATE {
            template_key
        } else {
            let req = PreviewRequest {
                textbook_id: tb.row.id.clone(),
                node_ids: to_generate.clone(),
                template_key: template_key.clone(),
                ..Default::default()
            };
            match generate::preview(pool, actor, &req).await {
                Ok(_) => template_key,
                Err(_) => DEFAULT_TEMPLATE.to_string(),
            }
        };

        // The options, with real dates from next Monday on the school calendar.
        let (cal, has_terms, days) = common::school_days(ctx, today).await?;
        let start = week_start(today) + Duration::days(7);
        let opts = options(book.pace_per_week, &days, &cal, has_terms, start, to_generate.len())?;

        let mut refs = Refs::default();
        let sections: Vec<Value> = pending
            .iter()
            .map(|(id, label)| {
                json!({ "ref": refs.add("n", id), "label": label, "assigned": assigned.contains(id.as_str()) })
            })
            .collect();
        let mut kept_opts = serde_json::Map::new();
        let prompt_opts: Vec<Value> = opts
            .iter()
            .map(|o| {
                let key = o.extra.to_string();
                let r = refs.add("op", &key);
                let last = *o.dates.last().expect("an option paces at least one section");
                kept_opts.insert(
                    key,
                    json!({
                        "extra": o.extra,
                        "days": o.days.iter().map(|d| time::weekday_code(*d)).collect::<Vec<_>>(),
                        "dayNames": day_names(&o.days),
                        "dates": o.dates.iter().map(|d| time::format_date(*d)).collect::<Vec<_>>(),
                    }),
                );
                json!({
                    "ref": r,
                    "extraPerWeek": o.extra,
                    "days": day_names(&o.days),
                    "weeks": weeks_spanned(start, last),
                    "caughtUpBy": time::format_date(last),
                })
            })
            .collect();

        let mut book_facts = json!({
            "title": title,
            "unit": cut(&b.unit_kind.replace('_', " "), 40),
            "pacePerWeek": book.pace_per_week,
            "total": b.total,
            "done": b.done_now,
            "planned": b.planned_now,
            "behindBy": b.behind_by,
            "behindWeeks": (b.behind_weeks * 10.0).round() / 10.0,
        });
        if let Some(p) = &b.projection {
            book_facts["likelyFinish"] = json!(time::format_date(p.likely));
        }
        let prompt = json!({
            "student": common::student_brief(&s),
            "book": book_facts,
            "sections": sections,
            "options": prompt_opts,
        });
        let labels: BTreeMap<&str, &str> = pending.iter().map(|(id, l)| (id.as_str(), l.as_str())).collect();
        let keep = json!({
            "studentId": s.id,
            "textbookId": tb.row.id,
            "title": format!("Catch-up plan: {title}"),
            "templateKey": template_key,
            "start": time::format_date(start),
            "toGenerate": to_generate,
            "toGenerateLabels": to_generate.iter().map(|id| labels[id.as_str()]).collect::<Vec<_>>(),
            "alreadyAssigned": pending
                .iter()
                .filter(|(id, _)| assigned.contains(id.as_str()))
                .map(|(_, l)| l.clone())
                .collect::<Vec<_>>(),
            "options": kept_opts,
        });
        Ok(Context::new(prompt, DataClass::D2, vec![s.id.clone()], refs).with_keep(keep))
    }
}

/// The plan's weekly lines, from the chosen option's dates (code, never the model's).
fn plan_lines(k: &Value, opt: Option<&Value>) -> String {
    let assigned = strings(&k["alreadyAssigned"]);
    let to_generate = strings(&k["toGenerateLabels"]);
    let mut lines: Vec<String> = vec![];
    match opt {
        Some(o) => {
            let dates: Vec<NaiveDate> = strings(&o["dates"]).iter().filter_map(|d| time::parse_date(d).ok()).collect();
            let extra = o["extra"].as_u64().unwrap_or(1);
            let start = time::parse_date(k["start"].as_str().unwrap_or_default()).ok();
            if let Some(start) = start {
                lines.push(format!(
                    "Starting Monday {}: {extra} extra session{} a week, on {}.",
                    start.format("%b %-d"),
                    if extra == 1 { "" } else { "s" },
                    o["dayNames"].as_str().unwrap_or_default()
                ));
            }
            let mut weeks: BTreeMap<NaiveDate, Vec<&str>> = BTreeMap::new();
            for (d, label) in dates.iter().zip(&to_generate) {
                weeks.entry(week_start(*d)).or_default().push(label);
            }
            for (w, labels) in weeks {
                lines.push(format!("Week of {}: {}", w.format("%b %-d"), labels.join(", ")));
            }
            if let Some(last) = dates.last() {
                lines.push(format!("Caught up by {}.", last.format("%a, %b %-d")));
            }
            if !assigned.is_empty() {
                lines.push(format!("Already assigned (not assigned again): {}", assigned.join(", ")));
            }
        }
        None if !assigned.is_empty() => {
            lines.push(format!("Finish what's already assigned: {}", assigned.join(", ")));
            if !to_generate.is_empty() {
                lines.push(format!("Not assigned yet: {}", to_generate.join(", ")));
            }
        }
        None => lines.push(format!("No extra sessions planned. Still to do: {}", to_generate.join(", "))),
    }
    lines.join("\n")
}

#[async_trait]
impl AiFeature for CatchUpPlan {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        self.build(ctx, req, Utc::now()).await
    }

    /// The plan (a document) and, when the model chose one of the options Hearth offered, the
    /// catch-up work as one `assignment.generateCommit` request. The sections, days, start date
    /// and template come from code; the model's words are only the summary, why and tips.
    async fn drafts(&self, ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let k = &c.keep;
        let summary = required_text("summary", out["summary"].as_str().unwrap_or(""))?;
        let why = required_text("why", out["why"].as_str().unwrap_or(""))?;
        let chosen = match &out["option"] {
            Value::String(r) => {
                let key = c.refs.id("op", r, "option")?;
                Some(k["options"].get(key).ok_or_else(|| CoreError::invalid("option", "That option wasn't offered"))?)
            }
            _ => None,
        };
        let tips: Vec<String> = out["tips"]
            .as_array()
            .map(|t| {
                t.iter().filter_map(|x| x.as_str()).map(str::trim).filter(|x| !x.is_empty()).map(String::from).collect()
            })
            .unwrap_or_default();

        let mut sections = vec![json!({ "heading": "Plan", "body": plan_lines(k, chosen) })];
        if !tips.is_empty() {
            let body = tips.iter().map(|t| format!("- {t}")).collect::<Vec<_>>().join("\n");
            sections.push(json!({ "heading": "Tips", "body": body }));
        }
        let title = k["title"].as_str().unwrap_or("Catch-up plan");
        let mut doc = Proposal::document(
            "catch_up_plan",
            title,
            &format!("{summary}\n\n{why}"),
            json!({ "sections": sections, "studentIds": [k["studentId"]], "textbookId": k["textbookId"] }),
        );
        doc.meta = json!({ "summary": title });
        let mut all = vec![doc];

        if let Some(o) = chosen {
            let start = k["start"].as_str().unwrap_or_default().to_string();
            let mut work = proposals::assignments_generate(
                ctx,
                GenerateIn {
                    textbook_id: k["textbookId"].as_str().unwrap_or_default().to_string(),
                    node_ids: strings(&k["toGenerate"]),
                    template_key: k["templateKey"].as_str().unwrap_or(DEFAULT_TEMPLATE).to_string(),
                    days: strings(&o["days"]),
                    start_date: Some(start.clone()),
                    ..Default::default()
                },
            )
            .await?;
            // Paced from that Monday: accepted later, the inbox can tell the dates have passed.
            work.meta["staleAfter"] = json!(start);
            all.push(work);
        }
        Ok(all)
    }

    fn numbers_from_evidence(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use chrono::Datelike;
    use hearth_core::ai::mock::MockReply;

    use super::*;
    use crate::ai_features::testing::{AiKit, behind_textbook, local_today};

    fn warnings(d: &Value) -> Vec<String> {
        d["payload"]["meta"]["warnings"]
            .as_array()
            .map(|w| w.iter().map(|x| x.as_str().unwrap().to_string()).collect())
            .unwrap_or_default()
    }

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    /// The book's units (sections) in book order: (node id, label).
    async fn sections(a: &AiKit, tb: &str) -> Vec<(String, String)> {
        let tz = household::get(&a.k.app.pool, &a.k.guardian.household_id).await.unwrap().tz();
        metrics::load(&a.k.app.pool, tb, tz).await.unwrap().sections.into_iter().map(|s| (s.node_id, s.label)).collect()
    }

    /// The S323 Check: a textbook that is behind plan becomes a plan document and one
    /// `assignment.generateCommit` draft in the guardian's inbox. Code picks the 7 sections, the
    /// days (two spread through the week) and the start (next Monday); nothing changes until the
    /// guardian accepts, and then the catch-up work lands only on those days.
    #[tokio::test]
    async fn catch_up_plan_lands_in_the_drafts_inbox() {
        let a = AiKit::new("catch_up_plan").await;
        let tb = behind_textbook(&a.k).await;
        let today = local_today(&a.k).await;
        let start = week_start(today) + Duration::days(7);
        let secs = sections(&a, &tb).await;
        let behind: Vec<String> = secs[2..9].iter().map(|(id, _)| id.clone()).collect();
        let before = a.live_counts().await;

        let out = a.run(&a.k.guardian, "catch_up_plan", json!({ "textbookId": tb })).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"], "the one model call is in the AI log");
        let drafts = a.pending("catch_up_plan").await;
        assert_eq!(drafts.len(), 2, "{drafts:#?}");
        let ids: Vec<Value> = drafts.iter().map(|d| d["id"].clone()).collect();
        assert_eq!(out["draftIds"], json!(ids));
        assert_eq!(out["status"], "pending");
        assert!(drafts.iter().all(|d| d["source"] == "ai" && d["promptVersion"] == "catch_up_plan@1"));
        let group = &drafts[0]["payload"]["meta"]["groupId"];
        assert!(group.is_string() && drafts.iter().all(|d| &d["payload"]["meta"]["groupId"] == group));
        assert!(
            drafts.iter().all(|d| !warnings(d).contains(&"number_not_in_evidence".to_string())),
            "every number the answer cites was sent: {drafts:#?}"
        );
        let shape: Vec<(&str, &str)> =
            drafts.iter().map(|d| (d["targetType"].as_str().unwrap(), d["payload"]["op"].as_str().unwrap())).collect();
        assert_eq!(shape, [("documents", "create"), ("assignments", "generate")]);

        // The plan: the model's words, then the weekly lines (code) and the tip.
        let doc = &drafts[0]["payload"]["data"];
        assert_eq!(
            (doc["kind"].as_str(), doc["title"].as_str()),
            (Some("catch_up_plan"), Some("Catch-up plan: Sample Math 6"))
        );
        assert!(doc["body"].as_str().unwrap().starts_with("Eli is 7 sections behind."), "names restored: {doc}");
        assert_eq!((doc["textbookId"].clone(), doc["studentIds"].clone()), (json!(tb), json!([a.k.eli])));
        let plan = doc["sections"][0]["body"].as_str().unwrap();
        assert_eq!(doc["sections"][0]["heading"], "Plan");
        let first = format!("Starting Monday {}: 2 extra sessions a week, on Tue, Thu.", start.format("%b %-d"));
        assert!(plan.starts_with(&first), "{plan}");
        let tue = start + Duration::days(1);
        let week1 = format!("Week of {}: {}, {}", start.format("%b %-d"), secs[2].1, secs[3].1);
        assert!(plan.contains(&week1), "{plan}");
        assert!(!plan.contains("Already assigned"), "{plan}");
        assert_eq!(doc["sections"][1], json!({ "heading": "Tips", "body": "- Keep extra sessions short." }));

        // The catch-up work: exactly the generateCommit request, every value from code.
        let gen_draft = &drafts[1];
        let data = &gen_draft["payload"]["data"];
        assert_eq!(data["days"], json!(["TU", "TH"]), "spread(MO-FR, 2)");
        assert_eq!(data["nodeIds"], json!(behind), "the first 7 unfinished sections, in book order");
        assert_eq!(data["startDate"], json!(time::format_date(start)), "next Monday");
        assert_eq!(data["templateKey"], "custom");
        assert_eq!(data["textbookId"], json!(tb));
        let meta = &gen_draft["payload"]["meta"];
        assert_eq!(meta["staleAfter"], json!(time::format_date(start)));
        assert_eq!(meta["preview"].as_array().unwrap().len(), 7);
        assert_eq!(meta["book"], "Sample Math 6");

        // A pending draft changes nothing.
        assert_eq!(a.live_counts().await, before);

        // The model saw labels, refs and code's numbers, never a name or an id.
        let sent = a.sent();
        for never in ["Eli", a.k.eli.as_str(), tb.as_str(), a.k.course.as_str(), behind[0].as_str()] {
            assert!(!sent.contains(never), "{never} was sent");
        }
        for want in ["Student A", "Sample Math 6", "\\\"behindBy\\\": 7", "\\\"ref\\\": \\\"op2\\\"", "Tue, Thu"] {
            assert!(sent.contains(want), "{want} not in {sent}");
        }

        // Accepting makes the 7 assignments through `assignment.generateCommit`: Tuesdays and
        // Thursdays only, at most two a week, from next Monday; the plan writes nothing.
        let r = a.k.guardian("draft.accept", json!({ "id": gen_draft["id"] })).await.unwrap();
        let made = r["result"]["assignments"].as_array().unwrap();
        assert_eq!(made.len(), 7);
        let nodes: Vec<Value> = made.iter().map(|m| m["structureNodeId"].clone()).collect();
        assert_eq!(json!(nodes), json!(behind));
        let due: Vec<NaiveDate> = made.iter().map(|m| d(m["dueDate"].as_str().unwrap())).collect();
        assert_eq!(due[0], tue);
        assert!(due.iter().all(|x| matches!(x.weekday(), Weekday::Tue | Weekday::Thu) && *x >= start), "{due:?}");
        let mut per_week: BTreeMap<NaiveDate, usize> = BTreeMap::new();
        for x in &due {
            *per_week.entry(week_start(*x)).or_default() += 1;
        }
        assert!(per_week.values().all(|n| *n <= 2), "{per_week:?}");
        assert_eq!(per_week.len(), 4, "about 4 weeks, as the option said");
        a.k.guardian("draft.accept", json!({ "id": drafts[0]["id"] })).await.unwrap();
        assert!(a.pending("catch_up_plan").await.is_empty());
    }

    /// No option crams: at most half the pace (rounded up) extra sessions a week, never more than
    /// the school days, and the dates hold at most that many a week, on the chosen days only.
    #[test]
    fn catch_up_options_never_cram() {
        use Weekday::*;
        let mo_fr = [Mon, Tue, Wed, Thu, Fri];
        assert_eq!(spread(&mo_fr, 2), [Tue, Thu]);
        assert_eq!(spread(&mo_fr, 1), [Wed]);
        assert_eq!(spread(&[Mon, Tue, Wed, Thu], 2), [Tue, Thu]);
        assert_eq!(spread(&mo_fr, 5), mo_fr);

        let cal = SchoolCalendar::from_terms(&[]).unwrap();
        let start = d("2026-11-16");
        assert!(options(3, &mo_fr, &cal, false, start, 0).unwrap().is_empty(), "nothing left to assign");
        for pace in 1..=10i64 {
            let half = ((pace + 1) / 2).max(1) as usize;
            for k in 1..=5usize {
                for days in [&mo_fr[..k], &mo_fr[5 - k..]] {
                    let opts = options(pace, days, &cal, false, start, 7).unwrap();
                    assert_eq!(opts.len(), half.min(days.len()), "pace {pace}, days {days:?}");
                    for o in opts {
                        assert!(o.extra <= half && o.extra <= days.len());
                        assert_eq!(o.days.len(), o.extra);
                        assert!(o.days.iter().all(|w| days.contains(w)));
                        assert_eq!(o.dates.len(), 7);
                        assert!(o.dates.windows(2).all(|w| w[0] < w[1]));
                        assert!(o.dates.iter().all(|x| o.days.contains(&x.weekday()) && *x >= start));
                        let mut per_week: BTreeMap<NaiveDate, usize> = BTreeMap::new();
                        for x in &o.dates {
                            *per_week.entry(week_start(*x)).or_default() += 1;
                        }
                        assert!(per_week.values().all(|n| *n <= o.extra), "pace {pace}, {o:?}");
                    }
                }
            }
        }
    }

    /// "Behind plan" is the rule's call: a textbook it doesn't fire for (Kit's "Sample Math 5" has
    /// no start date or pace) is refused before the model is called, and nothing is stored.
    #[tokio::test]
    async fn catch_up_plan_refuses_when_not_behind() {
        let a = AiKit::new("catch_up_plan").await;
        let e = a.run(&a.k.guardian, "catch_up_plan", json!({ "textbookId": a.k.eli_textbook })).await.unwrap_err();
        assert!(
            matches!(&e, CoreError::Invalid { field, message } if field == "textbookId" && message == "Sample Math 5 isn't behind plan"),
            "{e:?}"
        );
        assert!(a.requests().is_empty(), "the model is not called");
        assert_eq!(a.count("ai_draft").await, 0);
    }

    /// A behind section that already has work assigned is listed, never assigned again; the book's
    /// own template is reused for the rest.
    #[tokio::test]
    async fn catch_up_plan_skips_assigned_sections() {
        let a = AiKit::new("catch_up_plan").await;
        let tb = behind_textbook(&a.k).await;
        let secs = sections(&a, &tb).await;
        assignments::create(
            &a.k.app.pool,
            &a.k.guardian,
            assignments::AssignmentInput {
                course_id: a.k.course.clone(),
                student_id: a.k.eli.clone(),
                structure_node_id: Some(secs[2].0.clone()),
                template_key: Some("aops-section".into()),
                title: "Section 1.3".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();

        let ctx = Ctx::new(a.k.app.clone(), Some(a.k.guardian.clone()), None);
        let c = CatchUpPlan.build(&ctx, Req { textbook_id: tb.clone() }, Utc::now()).await.unwrap();
        let sent_sections = c.prompt["sections"].as_array().unwrap();
        assert_eq!(sent_sections.len(), 7);
        assert_eq!(sent_sections[0], json!({ "ref": "n1", "label": secs[2].1, "assigned": true }));
        assert!(sent_sections[1..].iter().all(|s| s["assigned"] == false));
        assert_eq!(c.prompt["book"]["behindBy"], 7);
        assert_eq!(c.prompt["options"][1]["weeks"], 3, "6 sections at two a week");

        a.run(&a.k.guardian, "catch_up_plan", json!({ "textbookId": tb })).await.unwrap();
        let drafts = a.pending("catch_up_plan").await;
        let data = &drafts[1]["payload"]["data"];
        let rest: Vec<&String> = secs[3..9].iter().map(|(id, _)| id).collect();
        assert_eq!(data["nodeIds"], json!(rest), "the assigned section is not assigned again");
        assert_eq!(data["templateKey"], "aops-section", "the book's own template");
        let plan = drafts[0]["payload"]["data"]["sections"][0]["body"].as_str().unwrap();
        assert!(plan.ends_with(&format!("Already assigned (not assigned again): {}", secs[2].1)), "{plan}");
    }

    /// The model may only pick an option Hearth offered; with none, the plan is the document only.
    #[tokio::test]
    async fn catch_up_plan_takes_only_offered_options() {
        let mut a = AiKit::new("catch_up_plan").await;
        let tb = behind_textbook(&a.k).await;
        for bad in ["op3", "op0"] {
            let answer = json!({ "summary": "Behind.", "option": bad, "why": "Because." });
            a.mock_with(|m| m.on("catch_up_plan@1", [MockReply::Json(answer)]));
            let e = a.run(&a.k.guardian, "catch_up_plan", json!({ "textbookId": tb })).await.unwrap_err();
            assert!(e.to_string().contains("output.option"), "{e:?}");
        }
        assert_eq!(a.count("ai_draft").await, 0, "all or nothing");

        let answer = json!({ "summary": "Behind.", "option": null, "why": "Finishing the week is enough." });
        a.mock_with(|m| m.on("catch_up_plan@1", [MockReply::Json(answer)]));
        a.run(&a.k.guardian, "catch_up_plan", json!({ "textbookId": tb })).await.unwrap();
        let drafts = a.pending("catch_up_plan").await;
        assert_eq!(drafts.len(), 1, "a plan with no option writes nothing on accept");
        assert_eq!(drafts[0]["targetType"], "documents");
        let data = &drafts[0]["payload"]["data"];
        assert_eq!(data["sections"].as_array().unwrap().len(), 1, "no tips, no Tips section");
        let plan = data["sections"][0]["body"].as_str().unwrap();
        assert!(plan.starts_with("No extra sessions planned. Still to do: "), "{plan}");
    }

    /// The feature is for adults: a co-teacher runs it, and the drafts wait in the guardian's
    /// inbox (the co-teacher gets only where they went).
    #[tokio::test]
    async fn catch_up_plan_runs_for_a_coteacher() {
        let a = AiKit::new("catch_up_plan").await;
        let tb = behind_textbook(&a.k).await;
        let before = a.live_counts().await;
        let out = a.run(&a.k.coteacher, "catch_up_plan", json!({ "textbookId": tb })).await.unwrap();
        assert_eq!(out["status"], "pending");
        assert_eq!(out["count"], 2);
        assert!(out.get("draftIds").is_none() && out.get("summary").is_none(), "{out}");
        let drafts = a.pending("catch_up_plan").await;
        assert_eq!(drafts.len(), 2, "pending in the guardian's draft.list");
        assert_eq!(a.live_counts().await, before);
    }

    /// Another household's textbook is NotFound before anything is read or sent; a student is
    /// refused (the feature is never theirs).
    #[tokio::test]
    async fn catch_up_plan_refuses_another_households_ids() {
        let mut a = AiKit::new("catch_up_plan").await;
        let tb = behind_textbook(&a.k).await;
        let b = a.other_household("catch_up_plan").await;
        let e = a.run(&b, "catch_up_plan", json!({ "textbookId": tb })).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        let input = json!({ "feature": "catch_up_plan", "input": { "textbookId": tb } });
        let e = a.k.as_student(&a.k.eli, "ai.run", input).await.unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);
    }
}
