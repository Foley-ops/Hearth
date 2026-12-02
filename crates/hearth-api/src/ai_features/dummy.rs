//! Test-only features that exercise the framework end to end (the S316 Check). Their keys are not
//! in `FEATURES`, so their specs and templates are built here; their settings are written directly
//! (`save_setting` refuses unknown keys).

use std::sync::Mutex;

use async_trait::async_trait;
use chrono::NaiveDate;
use hearth_core::ai::features::{Audience, FeatureSpec};
use hearth_core::ai::prompts::{PromptLibrary, Template};
use hearth_core::ai::validate::Fallback;
use hearth_core::ai::{Cap, DataClass, Tier};
use hearth_core::{CoreResult, courses, lessons, students};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{AiFeature, Context, Due, Refs, Schedule};
use crate::Ctx;
use crate::commands::proposals::{Proposal, at, required_text};
use crate::registry::parse;

const fn spec(key: &'static str, class: DataClass, audience: Audience, cacheable: bool) -> FeatureSpec {
    FeatureSpec { key, class, tier: Tier::Small, needs: &[], audience, cacheable, stream: false, phase: 24 }
}

static ADULT_SPEC: FeatureSpec = spec("test_dummy", DataClass::D1, Audience::Adult, true);
static GUARDIAN_SPEC: FeatureSpec = spec("test_dummy_guardian", DataClass::D2, Audience::Guardian, false);
static SCHEDULED_SPEC: FeatureSpec = spec("test_dummy_weekly", DataClass::D2, Audience::Guardian, false);
static EVIDENCE_SPEC: FeatureSpec = spec("test_dummy_evidence", DataClass::D1, Audience::Guardian, false);
static VISION_SPEC: FeatureSpec = FeatureSpec {
    key: "test_dummy_vision",
    class: DataClass::D1,
    tier: Tier::Vision,
    needs: &[Cap::Images],
    audience: Audience::Adult,
    cacheable: false,
    stream: false,
    phase: 24,
};

pub(crate) struct Dummy {
    spec: &'static FeatureSpec,
    /// The households its context builder ran for, once per run (tests run in parallel, each
    /// with its own household).
    calls: Mutex<Vec<String>>,
    evidence: bool,
    weekly: Option<Schedule>,
    /// The (household, period) pairs `scheduled_inputs` was asked for.
    periods: Mutex<Vec<(String, NaiveDate)>>,
}

impl Dummy {
    const fn new(spec: &'static FeatureSpec, evidence: bool, weekly: Option<Schedule>) -> Dummy {
        Dummy { spec, calls: Mutex::new(Vec::new()), evidence, weekly, periods: Mutex::new(Vec::new()) }
    }

    /// How many times the context builder ran for this household.
    pub fn calls_in(&self, household_id: &str) -> usize {
        self.calls.lock().unwrap().iter().filter(|h| *h == household_id).count()
    }

    /// The periods `scheduled_inputs` was asked for, for this household.
    pub fn periods_in(&self, household_id: &str) -> Vec<NaiveDate> {
        self.periods.lock().unwrap().iter().filter(|(h, _)| h == household_id).map(|(_, d)| *d).collect()
    }
}

pub(crate) static ADULT: Dummy = Dummy::new(&ADULT_SPEC, false, None);
pub(crate) static GUARDIAN: Dummy = Dummy::new(&GUARDIAN_SPEC, false, None);
pub(crate) static SCHEDULED: Dummy =
    Dummy::new(&SCHEDULED_SPEC, false, Some(Schedule::Weekly { weekday: chrono::Weekday::Sat, from_hour: 2 }));
pub(crate) static EVIDENCE: Dummy = Dummy::new(&EVIDENCE_SPEC, true, None);
pub(crate) static VISION: Dummy = Dummy::new(&VISION_SPEC, false, None);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    student_id: String,
    course_id: String,
}

#[async_trait]
impl AiFeature for Dummy {
    fn spec(&self) -> &'static FeatureSpec {
        self.spec
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let a = ctx.actor()?;
        self.calls.lock().unwrap().push(a.household_id.clone());
        let r: Req = parse(input)?;
        // Household-scoped reads, as the actor.
        let s = students::get_in(ctx.pool(), a, &r.student_id).await?;
        let c = courses::find(ctx.pool(), &a.household_id, &r.course_id).await?;
        let mut refs = Refs::default();
        let units: Vec<Value> = lessons::list_units(ctx.pool(), &a.household_id, &c.row.id)
            .await?
            .into_iter()
            .map(|u| json!({ "ref": refs.add("u", &u.id), "title": u.title }))
            .collect();
        let prompt = json!({
            "student": { "name": s.display_name, "grade": s.grade_label.unwrap_or_else(|| "school-age".into()) },
            "course": c.row.title,
            "units": units,
        });
        Ok(Context::new(prompt, DataClass::D1, vec![s.id.clone()], refs)
            .with_keep(json!({ "studentId": s.id, "courseId": c.row.id })))
    }

    async fn drafts(&self, _ctx: &Ctx, c: &Context, out: &Value) -> CoreResult<Vec<Proposal>> {
        let text = |v: &Value| v.as_str().unwrap_or("").to_string();
        let mut v = vec![Proposal::document(
            self.key(),
            &text(&out["title"]),
            &text(&out["body"]),
            json!({ "studentIds": [c.keep["studentId"]] }),
        )];
        for (i, l) in out["lessons"].as_array().into_iter().flatten().enumerate() {
            let unit = c.refs.id("u", l["unit"].as_str().unwrap_or(""), "unit").map_err(|e| at("lessons", i, e))?;
            let title = required_text("title", l["title"].as_str().unwrap_or("")).map_err(|e| at("lessons", i, e))?;
            v.push(Proposal {
                target_type: "lessons",
                target_id: None,
                op: "create",
                data: json!({ "unitId": unit, "title": title, "studentId": c.keep["studentId"] }),
                meta: json!({}),
            });
        }
        Ok(v)
    }

    fn numbers_from_evidence(&self) -> bool {
        self.evidence
    }

    fn schedule(&self) -> Option<Schedule> {
        self.weekly
    }

    /// One request per active student in the first course they share.
    async fn scheduled_inputs(&self, ctx: &Ctx, due: &Due) -> CoreResult<Vec<Value>> {
        let h = &ctx.actor()?.household_id;
        self.periods.lock().unwrap().push((h.clone(), due.date));
        let Some(course) = courses::list(ctx.pool(), h, None).await?.into_iter().next() else { return Ok(vec![]) };
        Ok(students::list(ctx.pool(), h, false)
            .await?
            .into_iter()
            .filter(|s| course.student_ids.contains(&s.id))
            .map(|s| json!({ "studentId": s.id, "courseId": course.row.id }))
            .collect())
    }
}

/// The dummies' template (built in code: `prompts::parse` refuses keys outside `FEATURES`).
pub(crate) fn template(spec: &FeatureSpec) -> Template {
    Template {
        feature: spec.key.into(),
        version: 1,
        tier: spec.tier,
        data_class: spec.class,
        input_schema: json!({
            "type": "object", "additionalProperties": false, "required": ["student", "course", "units"],
            "properties": { "student": { "type": "object" }, "course": { "type": "string" }, "units": { "type": "array" } }
        }),
        output_schema: Some(json!({
            "type": "object", "additionalProperties": false, "required": ["title", "body", "lessons"],
            "properties": {
                "title": { "type": "string", "maxLength": 200 },
                "body": { "type": "string", "maxLength": 4000 },
                "lessons": { "type": "array", "maxItems": 10, "items": {
                    "type": "object", "additionalProperties": false, "required": ["unit", "title"],
                    "properties": { "unit": { "type": "string", "pattern": "^u[0-9]+$" }, "title": { "type": "string", "maxLength": 200 } }
                } }
            }
        })),
        fallback: Fallback::Fail,
        max_tokens: 512,
        plugins: false,
        body: "Plan two lessons for {{student}} in {{course}}. Units (use their ref): {{units}}".into(),
    }
}

/// The shipped templates plus the dummies'.
pub(crate) fn library() -> PromptLibrary {
    let mut lib = PromptLibrary::builtin().unwrap_or_default();
    for f in super::TEST_CATALOG {
        lib.insert(template(f.spec()));
    }
    lib
}
