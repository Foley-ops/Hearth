//! S319 · Struggle playbook (`struggle_playbook`, D2, guardian): "What could help? (AI)" on a
//! Progress flag card. The strategies are a fixed list in code ([`STRATEGIES`]), and which ones fit
//! a flag is a fixed map from its rule ([`allowed`]). For each strategy that fits and has a target,
//! code builds the exact change it would draft (an "offer": a review assignment due on a computed
//! school day, or the next matching session shortened or moved to the next school day). The model
//! only picks one to three of the offers, says why, and writes one short instruction for the child.
//!
//! The answer becomes one group of pending drafts: a document (why each suggestion fits) plus one
//! `assignments`/`create` or `schedule`/`move` draft per suggestion, each checked now as the
//! command that applies it will check it (`proposals::assignment_create`,
//! `proposals::schedule_change`). Nothing changes until the guardian accepts a draft. Review
//! assignments carry no `structureNodeId` (the section is the draft's `target_id`), so the book's
//! own section times, mastery and flags stay computed from the book's own work (ADR-117).

use std::collections::BTreeMap;
use std::sync::LazyLock;

use async_trait::async_trait;
use chrono::{DateTime, Duration, NaiveDate, Utc};
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::ai::pseudo::leftover_label;
use hearth_core::analytics::textbooks as metrics;
use hearth_core::assignments::{self, ListFilter};
use hearth_core::books::textbooks::{self, Textbook};
use hearth_core::scheduler::blocks;
use hearth_core::scheduler::conflicts::all_occurrences;
use hearth_core::scheduler::expand::Occurrence;
use hearth_core::scheduler::ops::Scope as MoveScope;
use hearth_core::{CoreError, CoreResult, categories, courses, household, students, time};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::common::{self, cut};
use super::flag_explainer::facts;
use super::{AiFeature, Context, Refs};
use crate::Ctx;
use crate::commands::proposals::{self, Change, MoveBlock, Proposal, at, required_text};
use crate::registry::parse;

pub struct StrugglePlaybook;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("struggle_playbook").expect("struggle_playbook is in FEATURES"));

/// The strategies Hearth can draft (PROGRESS_ANALYTICS §4; the output schema's enum is these keys).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Serialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Strategy {
    RetrievalPractice,
    Spacing,
    SmallerChunks,
    RepresentationChange,
    PlacementCheck,
    Rest,
}

/// What a strategy's draft changes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Makes {
    /// A new assignment (`assignment.create`).
    Assignment,
    /// One session moved or shortened (`schedule.moveOccurrence`).
    Schedule,
}

use Strategy::*;

/// Every strategy: its key, the label the parent sees, and what its draft changes.
pub const STRATEGIES: [(Strategy, &str, Makes); 6] = [
    (RetrievalPractice, "Retrieval practice", Makes::Assignment),
    (Spacing, "Spaced review", Makes::Assignment),
    (SmallerChunks, "Smaller chunks", Makes::Schedule),
    (RepresentationChange, "A different representation", Makes::Assignment),
    (PlacementCheck, "Placement check", Makes::Assignment),
    (Rest, "A short break", Makes::Schedule),
];

/// Which strategies fit a flag's rule, most fitting first. A rule not listed gets none.
pub fn allowed(rule: &str) -> &'static [Strategy] {
    match rule {
        "section_slowdown" => &[SmallerChunks, RepresentationChange, RetrievalPractice, PlacementCheck, Rest],
        "behind_plan" => &[SmallerChunks, PlacementCheck, Rest],
        "grade_drift" | "slow_slide" | "consecutive_declines" => {
            &[RetrievalPractice, Spacing, RepresentationChange, PlacementCheck, Rest]
        }
        "practice_test_gap" => &[RetrievalPractice, Spacing],
        "crutch_pattern" => &[RetrievalPractice, SmallerChunks, RepresentationChange],
        "reading_pace_drop" | "long_book" | "carry_over_buildup" => &[SmallerChunks, Rest],
        _ => &[],
    }
}

impl Strategy {
    pub fn key(self) -> &'static str {
        match self {
            RetrievalPractice => "retrieval_practice",
            Spacing => "spacing",
            SmallerChunks => "smaller_chunks",
            RepresentationChange => "representation_change",
            PlacementCheck => "placement_check",
            Rest => "rest",
        }
    }

    fn entry(self) -> (&'static str, Makes) {
        STRATEGIES.iter().find(|(s, _, _)| *s == self).map(|(_, l, m)| (*l, *m)).expect("every strategy is listed")
    }

    pub fn label(self) -> &'static str {
        self.entry().0
    }

    /// It needs a finished section the model picks (the others use the current section or a session).
    fn picks_a_section(self) -> bool {
        matches!(self, RetrievalPractice | Spacing | PlacementCheck)
    }
}

/// Flags about a textbook (`subject` is its id).
const BOOK_RULES: [&str; 2] = ["section_slowdown", "behind_plan"];
/// Flags about a course (`subject` is its id).
const COURSE_RULES: [&str; 5] =
    ["grade_drift", "slow_slide", "consecutive_declines", "practice_test_gap", "crutch_pattern"];
/// Reading flags (`subject` is "reading" or a reading entry).
const READING_RULES: [&str; 2] = ["reading_pace_drop", "long_book"];

/// Finished sections sent (the most recent ones, in book order), plus the current one.
const DONE_SECTIONS: usize = 6;
/// How far ahead a session to shorten or move is looked for.
const SESSION_DAYS: i64 = 14;
/// A shortened session is never shorter than this.
const MIN_SESSION: i64 = 15;

/// Assignment drafts' fixed fields (code, not the model).
const ANSWER_MODE: &str = "checkoff";
const GRADING_MODE: &str = "parent";
const CATEGORY: &str = "Practice";
/// The document's line under each suggestion.
const DRAFTED: &str = "Hearth drafted:";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    flag_id: String,
}

/// A date as offers and titles show it ("Mon Nov 16").
fn day(d: NaiveDate) -> String {
    d.format("%a %b %-d").to_string()
}

/// Half a session, to the nearest 5 minutes, never under [`MIN_SESSION`].
pub fn shorter(minutes: i64) -> i64 {
    let half = ((minutes as f64 / 2.0 / 5.0).round() * 5.0) as i64;
    half.max(MIN_SESSION)
}

/// The next session a schedule strategy would change: planned, local, the household's own
/// (not a program, imported or pack date), in the child's lane, after `now`, and about the flag.
struct Session {
    block_id: String,
    occurrence_start: String,
    start: DateTime<Utc>,
    duration_min: i64,
    title: String,
}

impl StrugglePlaybook {
    async fn build(&self, ctx: &Ctx, req: Req, now: DateTime<Utc>) -> CoreResult<Context> {
        let actor = ctx.actor()?;
        let pool = ctx.pool();
        let hid = &actor.household_id;
        // Guardian-only and household-scoped; a dismissed or resolved flag is refused.
        let sf = common::live_flag(ctx, &req.flag_id).await?;
        let s = students::get_in(pool, actor, &sf.student_id).await?;
        let tz = household::get(pool, hid).await?.tz();
        let today = time::local_date(now, tz);
        let (cal, has_terms, days) = common::school_days(ctx, today).await?;
        let f = &sf.flag;
        let rule = f.rule.as_str();

        // The course and textbook the flag is about (code, from the flag's subject).
        let (course_id, book): (Option<String>, Option<Textbook>) = if BOOK_RULES.contains(&rule) {
            let tb = textbooks::get(pool, actor, &f.subject).await?;
            (tb.row.course_id.clone(), Some(tb))
        } else if COURSE_RULES.contains(&rule) {
            let c = courses::find(pool, hid, &f.subject).await?;
            let tb = textbooks::list(pool, actor, Some(s.id.as_str()))
                .await?
                .into_iter()
                .find(|t| t.row.status == "in_use" && t.row.course_id.as_deref() == Some(c.row.id.as_str()));
            (Some(c.row.id), tb)
        } else {
            (None, None)
        };

        // The book's recent sections (structure and computed first-try shares), as refs.
        let mut refs = Refs::default();
        let mut sections: Vec<Value> = vec![];
        let mut kept_sections = serde_json::Map::new();
        let mut current: Option<(String, String)> = None; // (ref, label)
        if let (Some(tb), Some(_)) = (&book, &course_id) {
            let b = metrics::load(pool, &tb.row.id, tz).await?;
            let cells = metrics::mastery_map(&b);
            let done: Vec<usize> = (0..b.sections.len()).filter(|i| b.sections[*i].done).collect();
            let mut picked: Vec<usize> = done[done.len().saturating_sub(DONE_SECTIONS)..].to_vec();
            if let Some(i) = (0..b.sections.len()).find(|i| !b.sections[*i].done) {
                picked.push(i);
            }
            picked.sort_unstable();
            for i in picked {
                let sec = &b.sections[i];
                let label = cut(sec.label.trim(), 120);
                if label.is_empty() {
                    continue;
                }
                let r = refs.add("n", &sec.node_id);
                let mut v = json!({ "ref": r, "label": label, "done": sec.done });
                if let Some(p) = cells[i].first_try_pct {
                    v["firstTryPct"] = json!(p.round().clamp(0.0, 100.0) as i64);
                }
                sections.push(v);
                kept_sections.insert(r.clone(), json!({ "label": label, "done": sec.done }));
                if !sec.done && current.is_none() {
                    current = Some((r, label));
                }
            }
        }
        let any_done = kept_sections.values().any(|v| v["done"] == json!(true));

        // The next session a schedule strategy would change.
        let wants_session = allowed(rule).iter().any(|x| x.entry().1 == Makes::Schedule);
        let session = if wants_session {
            self.next_session(ctx, rule, &f.subject, &s.id, course_id.as_deref(), now).await?
        } else {
            None
        };

        // Dates and changes, computed in code. With no school day ahead (every term has ended), the
        // strategies that need one are simply not offered.
        let next_day = |from: NaiveDate| {
            common::next_school_days(&cal, has_terms, from, &days, 1).ok().and_then(|v| v.first().copied())
        };
        let d1 = next_day(today + Duration::days(1));
        let d7 = next_day(today + Duration::days(7));
        let mut offers: Vec<(Strategy, String)> = vec![];
        let mut kept_session = Value::Null;
        if let Some(o) = &session {
            let short = shorter(o.duration_min);
            let occ_day = time::local_date(o.start, tz);
            let next = next_day(occ_day + Duration::days(1));
            let rest_start = next.map(|n| time::local_to_utc(n.and_time(time::to_local(o.start, tz).time()), tz));
            // "Sat Nov 14 at 9:00 AM" (household time).
            let when = format!("{} at {}", day(occ_day), time::to_local(o.start, tz).format("%-I:%M %p"));
            kept_session = json!({
                "blockId": o.block_id,
                "occurrenceStart": o.occurrence_start,
                "start": time::format_iso(o.start),
                "durationMin": o.duration_min,
                "shortMin": (short < o.duration_min).then_some(short),
                "restStart": rest_start.map(time::format_iso),
            });
            for st in allowed(rule) {
                match (st, next) {
                    (SmallerChunks, _) if short < o.duration_min => offers.push((
                        *st,
                        format!("Shorten {} on {when} from {} to {short} minutes", o.title, o.duration_min),
                    )),
                    (Rest, Some(next)) => {
                        offers.push((*st, format!("Move {} on {when} to {} at the same time", o.title, day(next))))
                    }
                    _ => {}
                }
            }
        }
        if course_id.is_some() {
            for st in allowed(rule) {
                let text = match (st, d1, d7) {
                    (RetrievalPractice, Some(d1), _) if any_done => {
                        format!("A short review assignment on a finished section you pick, due {}", day(d1))
                    }
                    (Spacing, _, Some(d7)) if any_done => {
                        format!("A review assignment on a finished section you pick, due {}", day(d7))
                    }
                    (PlacementCheck, Some(d1), _) if any_done => {
                        format!("A quick check on an earlier finished section you pick, due {}", day(d1))
                    }
                    (RepresentationChange, Some(d1), _) => match &current {
                        Some((_, label)) => format!("An assignment on {label} done another way, due {}", day(d1)),
                        None => continue,
                    },
                    _ => continue,
                };
                offers.push((*st, text));
            }
        }
        // In the rule's order of fit.
        offers.sort_by_key(|(st, _)| allowed(rule).iter().position(|x| x == st));
        if offers.is_empty() {
            return Err(CoreError::invalid("flagId", "Hearth has nothing it can draft for this flag yet"));
        }

        let strategies: Vec<Value> = offers
            .iter()
            .map(|(st, text)| json!({ "key": st.key(), "label": st.label(), "offer": cut(text, 200) }))
            .collect();
        let prompt = json!({
            "student": common::student_brief(&s),
            "flag": {
                "title": cut(&f.title, 200),
                "detail": cut(&f.detail, 400),
                "rule": cut(&f.rule_text, 300),
                "facts": facts(&f.numbers),
                "from": f.from.format("%Y-%m-%d").to_string(),
                "to": f.to.format("%Y-%m-%d").to_string(),
            },
            "strategies": strategies,
            "sections": sections,
        });
        let offer_map: serde_json::Map<String, Value> =
            offers.iter().map(|(st, text)| (st.key().to_string(), json!(cut(text, 200)))).collect();
        let keep = json!({
            "flagId": sf.id,
            "studentId": s.id,
            "courseId": course_id,
            "rule": rule,
            "title": format!("Next steps: {}", f.title),
            "dates": { "d1": d1.map(time::format_date), "d7": d7.map(time::format_date) },
            "current": current.as_ref().map(|(r, _)| r.clone()),
            "sections": kept_sections,
            "session": kept_session,
            "offers": offer_map,
        });
        Ok(Context::new(prompt, DataClass::D2, vec![s.id.clone()], refs).with_keep(keep))
    }

    /// The first planned session in the next two weeks that a schedule strategy could change for
    /// this flag: a course's session (linked to one of the child's assignments in the flag's
    /// course), a subject's session (`carry_over_buildup`: its category is the subject), or a
    /// reading time (a together block, or one whose title says "read").
    async fn next_session(
        &self,
        ctx: &Ctx,
        rule: &str,
        subject: &str,
        student_id: &str,
        course_id: Option<&str>,
        now: DateTime<Utc>,
    ) -> CoreResult<Option<Session>> {
        let pool = ctx.pool();
        let hid = &ctx.actor()?.household_id;
        let cats: BTreeMap<String, (String, String)> =
            categories::list(pool, hid).await?.into_iter().map(|c| (c.id, (c.label, c.kind))).collect();
        let course_work: Vec<String> = match course_id {
            Some(c) if BOOK_RULES.contains(&rule) || COURSE_RULES.contains(&rule) => {
                let f = ListFilter {
                    student_id: Some(student_id.to_string()),
                    course_id: Some(c.to_string()),
                    ..Default::default()
                };
                assignments::list(pool, hid, &f).await?.into_iter().map(|a| a.row.id).collect()
            }
            _ => vec![],
        };
        let about = |o: &Occurrence| -> bool {
            let cat = o.category_id.as_ref().and_then(|c| cats.get(c));
            if BOOK_RULES.contains(&rule) || COURSE_RULES.contains(&rule) {
                o.assignment_id.as_ref().is_some_and(|a| course_work.contains(a))
            } else if READING_RULES.contains(&rule) {
                cat.is_some_and(|(_, kind)| kind == "together") || o.title.to_lowercase().contains("read")
            } else if rule == "carry_over_buildup" {
                cat.is_some_and(|(label, _)| label == subject)
            } else {
                false
            }
        };
        let mut occ = all_occurrences(pool, hid, now, now + Duration::days(SESSION_DAYS)).await?;
        occ.sort_by(|a, b| a.start.cmp(&b.start));
        for o in occ {
            if o.source != "local" || o.status != "planned" || !o.in_lane(student_id) || !about(&o) {
                continue;
            }
            let start = o.start_utc();
            if start <= now {
                continue;
            }
            // A pack's overlay date can't be changed (the draft check would refuse it after the
            // model ran), so it is never offered.
            let b = blocks::get(pool, hid, &o.block_id).await?;
            if b.row.source != "local" || b.row.source_pack_id.is_some() {
                continue;
            }
            return Ok(Some(Session {
                block_id: o.block_id,
                occurrence_start: o.occurrence_start,
                start,
                duration_min: o.duration_min,
                title: cut(o.title.trim(), 80),
            }));
        }
        Ok(None)
    }
}

/// A string field of a suggestion, trimmed and required.
fn text_of(sug: &Value, field: &str) -> CoreResult<String> {
    required_text(field, sug[field].as_str().unwrap_or(""))
}

#[async_trait]
impl AiFeature for StrugglePlaybook {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        self.build(ctx, req, Utc::now()).await
    }

    /// One document (each suggestion: why, and what Hearth drafted) and one draft per suggestion.
    /// Every strategy must be one Hearth offered for this flag, at most once; a section must be a
    /// finished one Hearth sent. Dates, durations, the course, the student and the session come
    /// from code; the model's words are only the intro, each "why", and each "how" (the child's
    /// one-line instruction on a review assignment).
    async fn drafts(&self, ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let k = &c.keep;
        let intro = required_text("intro", out["intro"].as_str().unwrap_or(""))?;
        let list = out["suggestions"].as_array().cloned().unwrap_or_default();
        if list.is_empty() {
            return Err(CoreError::invalid("suggestions", "Pick at least one strategy"));
        }
        let hid = ctx.actor()?.household_id.clone();
        let mut seen: Vec<Strategy> = vec![];
        let mut sections: Vec<Value> = vec![];
        let mut changes: Vec<Proposal> = vec![];
        for (i, sug) in list.iter().enumerate() {
            let one = async {
                let st: Strategy = serde_json::from_value(sug["strategy"].clone())
                    .map_err(|_| CoreError::invalid("strategy", "Not one of Hearth's strategies"))?;
                let offer = k["offers"][st.key()]
                    .as_str()
                    .ok_or_else(|| CoreError::invalid("strategy", "Hearth didn't offer this for this flag"))?;
                if seen.contains(&st) {
                    return Err(CoreError::invalid("strategy", "Each strategy can be suggested once"));
                }
                let why = text_of(sug, "why")?;
                let how = text_of(sug, "how")?;
                let p = match st.entry().1 {
                    Makes::Assignment => {
                        // The child reads `how` on the assignment: never a placeholder name.
                        if let Some(l) = leftover_label(&how) {
                            return Err(CoreError::invalid("how", format!("The AI used a placeholder name ({l})")));
                        }
                        let r = if st.picks_a_section() {
                            let r = sug["section"].as_str().unwrap_or("");
                            if r.is_empty() {
                                return Err(CoreError::invalid("section", "Pick a finished section"));
                            }
                            c.refs.id("n", r, "section")?;
                            if k["sections"][r]["done"] != json!(true) {
                                return Err(CoreError::invalid("section", "Pick a section the child has finished"));
                            }
                            r.to_string()
                        } else {
                            // A different representation is always of the current section.
                            k["current"].as_str().unwrap_or_default().to_string()
                        };
                        let node = c.refs.id("n", &r, "section")?.to_string();
                        let label = k["sections"][&r]["label"].as_str().unwrap_or_default().to_string();
                        let due = if st == Spacing { &k["dates"]["d7"] } else { &k["dates"]["d1"] };
                        let data = json!({
                            "courseId": k["courseId"],
                            "studentId": k["studentId"],
                            "title": format!("{}: {label}", st.label()),
                            "steps": [{ "id": "do", "label": how }],
                            "answerMode": ANSWER_MODE,
                            "gradingMode": GRADING_MODE,
                            "category": CATEGORY,
                            "dueDate": due,
                        });
                        let meta = json!({ "section": { "label": label }, "strategy": st.key() });
                        let mut p = proposals::assignment_create(ctx, data, meta).await?;
                        p.target_id = Some(node);
                        p
                    }
                    Makes::Schedule => {
                        let o = &k["session"];
                        let new_duration_min = match st {
                            SmallerChunks => Some(o["shortMin"].as_i64().ok_or_else(|| {
                                CoreError::invalid("strategy", "Hearth didn't offer this for this flag")
                            })?),
                            _ => None,
                        };
                        let new_start = if st == Rest { &o["restStart"] } else { &o["start"] };
                        let m = MoveBlock {
                            block_id: o["blockId"].as_str().unwrap_or_default().to_string(),
                            occurrence_start: o["occurrenceStart"].as_str().unwrap_or_default().to_string(),
                            new_start: new_start.as_str().unwrap_or_default().to_string(),
                            new_duration_min,
                            scope: Some(MoveScope::This),
                        };
                        let mut p = proposals::schedule_change(ctx, &hid, Change::Move(m)).await?;
                        p.meta["strategy"] = json!(st.key());
                        p
                    }
                };
                Ok::<_, CoreError>((st, offer.to_string(), why, p))
            }
            .await
            .map_err(|e| at("suggestions", i, e))?;
            let (st, offer, why, p) = one;
            seen.push(st);
            sections.push(json!({ "heading": st.label(), "body": format!("{why}\n{DRAFTED} {offer}") }));
            changes.push(p);
        }
        let title = k["title"].as_str().unwrap_or("Next steps");
        let mut doc = Proposal::document(
            "struggle_playbook",
            title,
            &intro,
            json!({ "sections": sections, "studentIds": [k["studentId"]], "flagId": k["flagId"] }),
        );
        doc.meta = json!({ "summary": title });
        let mut all = vec![doc];
        all.extend(changes);
        Ok(all)
    }

    fn numbers_from_evidence(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::ai::mock::MockReply;
    use hearth_core::analytics::flags::{Flag, RULES};

    use super::*;
    use crate::ai_features::testing::{AiKit, flag_status, future_course_block, local_today, seed_flag, slowdown_flag};

    fn warnings(d: &Value) -> Vec<String> {
        d["payload"]["meta"]["warnings"]
            .as_array()
            .map(|w| w.iter().map(|x| x.as_str().unwrap().to_string()).collect())
            .unwrap_or_default()
    }

    /// A C-rule flag (`subject` is the course).
    fn course_flag(rule: &str, course: &str, today: NaiveDate) -> Flag {
        Flag {
            rule: rule.into(),
            metric: "C2".into(),
            subject: course.into(),
            title: "Tests in Math 5 lag behind practice".into(),
            detail: "Practice averages 92, tests average 71 over the last 6 weeks.".into(),
            rule_text: "tests trail practice by 15 points or more".into(),
            severity: 1,
            numbers: json!({ "practice": 92.0, "tests": 71.0 }),
            thresholds: json!({ "gap": 15 }),
            from: today,
            to: today,
        }
    }

    /// A reading flag (`subject` "reading").
    fn reading_flag(today: NaiveDate) -> Flag {
        Flag {
            rule: "reading_pace_drop".into(),
            metric: "A2".into(),
            subject: "reading".into(),
            title: "Reading has slowed down".into(),
            detail: "12 pages a day lately, against a usual 25.".into(),
            rule_text: "pace below half the usual for 2 weeks".into(),
            severity: 1,
            numbers: json!({ "recent": 12, "usual": 25 }),
            thresholds: json!({ "share": 0.5 }),
            from: today,
            to: today,
        }
    }

    async fn ctx_for(a: &AiKit) -> Ctx {
        Ctx::new(a.k.app.clone(), Some(a.k.guardian.clone()), None)
    }

    /// The S319 Check: suggestions for a section-slowdown flag become one group of pending drafts
    /// (a document, a review assignment and a shortened session) in the guardian's inbox; dates and
    /// minutes come from code; nothing changes until the guardian accepts, and then each draft is
    /// applied through its normal command.
    #[tokio::test]
    async fn struggle_playbook_lands_in_the_drafts_inbox() {
        let a = AiKit::new("struggle_playbook").await;
        let today = local_today(&a.k).await;
        let ctx = ctx_for(&a).await;
        hearth_core::books::structure::set_status(&a.k.app.pool, &a.k.guardian, &a.k.eli_node, "done").await.unwrap();
        let (block, _work) = future_course_block(&a.k).await;
        let flag = seed_flag(&a.k, &a.k.eli, &slowdown_flag(&a.k.eli_textbook, today), "active").await;
        let before = a.live_counts().await;

        let out = a.run(&a.k.guardian, "struggle_playbook", json!({ "flagId": flag })).await.unwrap();
        assert_eq!(a.outcomes().await, ["ok"], "the one model call is in the AI log");
        let drafts = a.pending("struggle_playbook").await;
        assert_eq!(drafts.len(), 3, "{drafts:#?}");
        let ids: Vec<Value> = drafts.iter().map(|d| d["id"].clone()).collect();
        assert_eq!(out["draftIds"], json!(ids));
        assert_eq!(out["status"], "pending");
        assert!(drafts.iter().all(|d| d["source"] == "ai" && d["promptVersion"] == "struggle_playbook@1"));
        let group = &drafts[0]["payload"]["meta"]["groupId"];
        assert!(group.is_string() && drafts.iter().all(|d| &d["payload"]["meta"]["groupId"] == group));
        assert!(drafts.iter().all(|d| !warnings(d).contains(&"number_not_in_evidence".to_string())));
        let shape: Vec<(&str, &str)> =
            drafts.iter().map(|d| (d["targetType"].as_str().unwrap(), d["payload"]["op"].as_str().unwrap())).collect();
        assert_eq!(shape, [("documents", "create"), ("assignments", "create"), ("schedule", "move")]);

        // The document: the model's intro and reasons, with what Hearth drafted (from code).
        let doc = &drafts[0]["payload"]["data"];
        let title = "Next steps: Section 1.2 took about 2.3 times as long as usual";
        assert_eq!((doc["kind"].as_str(), doc["title"].as_str()), (Some("struggle_playbook"), Some(title)));
        assert!(doc["body"].as_str().unwrap().contains("twice Eli's usual time"), "names restored: {doc}");
        assert_eq!((doc["flagId"].clone(), doc["studentIds"].clone()), (json!(flag), json!([a.k.eli])));
        let headings: Vec<&str> =
            doc["sections"].as_array().unwrap().iter().map(|s| s["heading"].as_str().unwrap()).collect();
        assert_eq!(headings, ["Retrieval practice", "Smaller chunks"]);
        assert!(doc["sections"][1]["body"].as_str().unwrap().contains("Hearth drafted: Shorten Practice 1.2 on"));

        // The review assignment: due the next school day (code), the child's instruction from the
        // answer, graded by the parent, and no structure node (the section is the target only).
        let (cal, has, days) = common::school_days(&ctx, today).await.unwrap();
        let d1 = common::next_school_days(&cal, has, today + Duration::days(1), &days, 1).unwrap()[0];
        let asg = &drafts[1];
        assert_eq!(asg["targetId"], json!(a.k.eli_node));
        let data = &asg["payload"]["data"];
        assert_eq!(data["dueDate"], json!(time::format_date(d1)));
        assert_eq!(data["steps"][0]["label"], "Do three problems from 1.1 from memory, then check them.");
        assert_eq!((data["gradingMode"].as_str(), data["answerMode"].as_str()), (Some("parent"), Some("checkoff")));
        assert_eq!((data["courseId"].clone(), data["studentId"].clone()), (json!(a.k.course), json!(a.k.eli)));
        assert!(data.get("structureNodeId").is_none(), "{data}");
        assert_eq!(asg["payload"]["meta"]["section"]["label"], "1.1");

        // The move: the same session, 40 minutes down to 20, with the inbox's "before".
        let mv = &drafts[2];
        assert_eq!(mv["targetId"], json!(block));
        assert_eq!(mv["payload"]["data"]["newDuration"], 20);
        assert_eq!(mv["payload"]["data"]["scope"], "this");
        assert_eq!(mv["payload"]["meta"]["before"]["title"], "Practice 1.2");

        // A pending draft changes nothing: no new assignment, the block still 40 minutes.
        assert_eq!(a.live_counts().await, before);
        let b = blocks::get(&a.k.app.pool, &a.k.guardian.household_id, &block).await.unwrap();
        assert_eq!(b.row.duration_min, 40);
        assert_eq!(flag_status(&a.k, &flag).await, "active", "the flag is code's, never the AI's");

        // The model saw the offers and section refs, never a name or an id.
        let sent = a.sent();
        for never in ["Eli", a.k.eli.as_str(), a.k.eli_textbook.as_str(), a.k.eli_node.as_str(), block.as_str()] {
            assert!(!sent.contains(never), "{never} was sent");
        }
        for want in ["Student A", "\\\"ref\\\": \\\"n1\\\"", "retrieval_practice", "from 40 to 20 minutes"] {
            assert!(sent.contains(want), "{want} not in {sent}");
        }

        // Accepting applies each draft through its normal command.
        let assignments_before = a.count("assignment").await;
        let r = a.k.guardian("draft.accept", json!({ "id": asg["id"] })).await.unwrap();
        let made = &r["result"];
        assert_eq!(made["title"], "Retrieval practice: 1.1");
        assert_eq!(made["structureNodeId"], Value::Null);
        assert_eq!(a.count("assignment").await, assignments_before + 1);
        a.k.guardian("draft.accept", json!({ "id": mv["id"] })).await.unwrap();
        let b = blocks::get(&a.k.app.pool, &a.k.guardian.household_id, &block).await.unwrap();
        assert_eq!(b.row.duration_min, 20);
        a.k.guardian("draft.accept", json!({ "id": drafts[0]["id"] })).await.unwrap();
        assert!(a.pending("struggle_playbook").await.is_empty());
    }

    /// The fixed list: every rule has strategies; a practice-test gap never offers rest or shorter
    /// sessions; and a strategy that fits another flag but wasn't offered for this one is refused
    /// after the model answers, with nothing stored.
    #[tokio::test]
    async fn struggle_playbook_only_offers_strategies_for_the_flag_type() {
        for rule in RULES {
            assert!(!allowed(rule).is_empty(), "{rule} has no strategies");
        }
        assert!(!allowed("practice_test_gap").contains(&Rest));
        assert!(!allowed("practice_test_gap").contains(&SmallerChunks));
        assert!(allowed("no_such_rule").is_empty());

        let mut a = AiKit::new("struggle_playbook").await;
        let today = local_today(&a.k).await;
        hearth_core::books::structure::set_status(&a.k.app.pool, &a.k.guardian, &a.k.eli_node, "done").await.unwrap();
        future_course_block(&a.k).await;
        let flag = seed_flag(&a.k, &a.k.eli, &course_flag("practice_test_gap", &a.k.course, today), "active").await;

        // What Hearth offers for this flag: only its own strategies, with the section refs.
        let c = StrugglePlaybook.build(&ctx_for(&a).await, Req { flag_id: flag.clone() }, Utc::now()).await.unwrap();
        let keys: Vec<&str> =
            c.prompt["strategies"].as_array().unwrap().iter().map(|s| s["key"].as_str().unwrap()).collect();
        assert_eq!(keys, ["retrieval_practice", "spacing"]);

        let answer = json!({ "intro": "A rest may help.",
                             "suggestions": [{ "strategy": "rest", "why": "A break.", "how": "Take a day off." }] });
        a.mock_with(|m| m.on("struggle_playbook@1", [MockReply::Json(answer)]));
        let e = a.run(&a.k.guardian, "struggle_playbook", json!({ "flagId": flag })).await.unwrap_err();
        assert!(e.to_string().contains("output.suggestions[0].strategy"), "{e:?}");
        assert_eq!(a.count("ai_draft").await, 0, "all or nothing");

        // A section that isn't finished, or isn't one Hearth sent, is refused too.
        for (section, want) in [("n2", "suggestions[0].section"), ("n9", "suggestions[0].section")] {
            let answer = json!({ "intro": "Review.", "suggestions": [
                { "strategy": "retrieval_practice", "section": section, "why": "Basics.", "how": "Do 3." }] });
            a.mock_with(|m| m.on("struggle_playbook@1", [MockReply::Json(answer)]));
            let e = a.run(&a.k.guardian, "struggle_playbook", json!({ "flagId": flag })).await.unwrap_err();
            assert!(e.to_string().contains(want), "{section}: {e:?}");
        }
        // The same strategy twice, or a placeholder name in the child's instruction.
        let twice = json!({ "intro": "Review.", "suggestions": [
            { "strategy": "spacing", "section": "n1", "why": "Basics.", "how": "Do 3." },
            { "strategy": "spacing", "section": "n1", "why": "Again.", "how": "Do 3 more." }] });
        a.mock_with(|m| m.on("struggle_playbook@1", [MockReply::Json(twice)]));
        let e = a.run(&a.k.guardian, "struggle_playbook", json!({ "flagId": flag })).await.unwrap_err();
        assert!(e.to_string().contains("output.suggestions[1].strategy"), "{e:?}");
        let label = json!({ "intro": "Review.", "suggestions": [
            { "strategy": "spacing", "section": "n1", "why": "Basics.", "how": "Ask Student B for help." }] });
        a.mock_with(|m| m.on("struggle_playbook@1", [MockReply::Json(label)]));
        let e = a.run(&a.k.guardian, "struggle_playbook", json!({ "flagId": flag })).await.unwrap_err();
        assert!(e.to_string().contains("output.suggestions[0].how"), "{e:?}");
        assert_eq!(a.count("ai_draft").await, 0);

        // A good answer: spacing is due a week out (code), on the section the model picked.
        let good = json!({ "intro": "Spread the review out.", "suggestions": [
            { "strategy": "spacing", "section": "n1", "why": "Practice is 92, tests 71.", "how": "Redo three problems." }] });
        a.mock_with(|m| m.on("struggle_playbook@1", [MockReply::Json(good)]));
        a.run(&a.k.guardian, "struggle_playbook", json!({ "flagId": flag })).await.unwrap();
        let drafts = a.pending("struggle_playbook").await;
        assert_eq!(drafts.len(), 2);
        assert_eq!(drafts[1]["payload"]["data"]["dueDate"], c.keep["dates"]["d7"]);
        assert_eq!(drafts[1]["payload"]["data"]["title"], "Spaced review: 1.1");
        assert!(!warnings(&drafts[0]).contains(&"number_not_in_evidence".to_string()));
    }

    /// The strategy enum in the output schema is exactly the code's list, so the prompt and the
    /// code cannot drift apart.
    #[test]
    fn struggle_playbook_strategy_list_matches_schema() {
        let schema = |p: &str| {
            let (_, text) = hearth_core::ai::prompts::SCHEMAS.iter().find(|(k, _)| *k == p).unwrap();
            serde_json::from_str::<Value>(text).unwrap()
        };
        let mut code: Vec<&str> = STRATEGIES.iter().map(|(s, _, _)| s.key()).collect();
        code.sort_unstable();
        for (path, pointer) in [
            ("schemas/struggle_playbook.output.json", "/properties/suggestions/items/properties/strategy/enum"),
            ("schemas/struggle_playbook.input.json", "/properties/strategies/items/properties/key/enum"),
        ] {
            let mut enum_: Vec<String> =
                serde_json::from_value(schema(path).pointer(pointer).unwrap().clone()).unwrap();
            enum_.sort_unstable();
            assert_eq!(enum_, code, "{path}");
        }
        for (s, _, _) in STRATEGIES {
            assert_eq!(serde_json::to_value(s).unwrap(), json!(s.key()));
        }
        assert_eq!(shorter(40), 20);
        assert_eq!(shorter(45), 25);
        assert_eq!(shorter(20), 15);
        assert_eq!(shorter(15), 15);
    }

    /// With nothing Hearth could draft (a reading flag and no reading time coming up), the run is
    /// refused before the model is called. With a reading time coming up, it offers only to shorten
    /// or move that session, and never a program date.
    #[tokio::test]
    async fn struggle_playbook_refuses_when_nothing_to_draft() {
        let a = AiKit::new("struggle_playbook").await;
        let today = local_today(&a.k).await;
        let flag = seed_flag(&a.k, &a.k.eli, &reading_flag(today), "active").await;
        let e = a.run(&a.k.guardian, "struggle_playbook", json!({ "flagId": flag })).await.unwrap_err();
        assert!(
            matches!(&e, CoreError::Invalid { field, message } if field == "flagId" && message.contains("nothing it can draft")),
            "{e:?}"
        );
        assert!(a.requests().is_empty(), "the model is not called");
        assert_eq!(a.count("ai_draft").await, 0);

        // A program date tomorrow is never offered; a together read-aloud is.
        let hid = &a.k.guardian.household_id;
        let together = categories::by_key(&a.k.app.pool, hid, "together").await.unwrap().id;
        let tomorrow = (today + Duration::days(1)).format("%Y-%m-%d").to_string();
        let mk = |title: &str, at: &str, source: Option<&str>| blocks::NewBlock {
            title: title.into(),
            category_id: together.clone(),
            start_at: format!("{tomorrow}T{at}:00Z"),
            duration_min: 30,
            together: true,
            source: source.map(str::to_string),
            ..Default::default()
        };
        blocks::insert(&a.k.app.pool, hid, &mk("Co-op reading day", "14:00", Some("program"))).await.unwrap();
        let read = blocks::insert(&a.k.app.pool, hid, &mk("Read-aloud", "16:00", None)).await.unwrap().row.id;
        let c = StrugglePlaybook.build(&ctx_for(&a).await, Req { flag_id: flag.clone() }, Utc::now()).await.unwrap();
        let keys: Vec<&str> =
            c.prompt["strategies"].as_array().unwrap().iter().map(|s| s["key"].as_str().unwrap()).collect();
        assert_eq!(keys, ["smaller_chunks", "rest"]);
        assert_eq!(c.keep["session"]["blockId"], json!(read));
        assert_eq!(c.keep["session"]["shortMin"], 15);
        assert_eq!(c.prompt["sections"], json!([]), "no book for a reading flag");
        assert!(c.prompt["strategies"][0]["offer"].as_str().unwrap().starts_with("Shorten Read-aloud on "));

        // Every term has ended: no school day to move the session to, so only shortening is
        // offered (the run is not refused for want of a date it doesn't need).
        let ended = (today - Duration::days(30)).format("%Y-%m-%d").to_string();
        let began = (today - Duration::days(120)).format("%Y-%m-%d").to_string();
        hearth_core::terms::create(
            &a.k.app.pool,
            &a.k.guardian,
            hearth_core::terms::NewTerm {
                name: "Spring".into(),
                start_date: began,
                end_date: ended,
                school_days: None,
            },
        )
        .await
        .unwrap();
        let c = StrugglePlaybook.build(&ctx_for(&a).await, Req { flag_id: flag }, Utc::now()).await.unwrap();
        let keys: Vec<&str> =
            c.prompt["strategies"].as_array().unwrap().iter().map(|s| s["key"].as_str().unwrap()).collect();
        assert_eq!(keys, ["smaller_chunks"]);
        assert_eq!(c.keep["session"]["restStart"], Value::Null);
        assert_eq!(c.keep["dates"], json!({ "d1": null, "d7": null }));
    }

    /// Another household's flag is NotFound before anything is read or sent; a co-teacher is
    /// refused (guardian-only feature).
    #[tokio::test]
    async fn struggle_playbook_refuses_another_households_ids() {
        let mut a = AiKit::new("struggle_playbook").await;
        let b = a.other_household("struggle_playbook").await;
        let today = local_today(&a.k).await;
        hearth_core::books::structure::set_status(&a.k.app.pool, &a.k.guardian, &a.k.eli_node, "done").await.unwrap();
        let flag = seed_flag(&a.k, &a.k.eli, &slowdown_flag(&a.k.eli_textbook, today), "active").await;
        let e = a.run(&b, "struggle_playbook", json!({ "flagId": flag })).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        let e = a.run(&a.k.coteacher, "struggle_playbook", json!({ "flagId": flag })).await.unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
        assert!(a.requests().is_empty(), "nothing was sent");
        assert_eq!(a.count("ai_draft").await, 0);
    }
}
