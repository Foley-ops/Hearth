//! Evals (`hearth-cli ai eval <feature|all> --provider <mock|id>`, BUILD_PLAN_2 S344): run each
//! feature's golden cases (`fixtures/ai/features/<key>/cases/*.json`) through the real pipeline
//! (`run::run_now`: policy, the gateway, the AI log, the mapper, the drafts inbox) and score the
//! result with a rubric that is all code. No model judges a model.
//!
//! A case is `{name, setup, input, mock, mockOnly, expect}`:
//! - `setup`: commands run as the guardian before the case (`{command, input, as, asStudent}`;
//!   `asStudent` runs one as that student, for turning in work); a step's result is kept under its
//!   `as` name for `{"$ref": "<as>.<path>"}`.
//! - Placeholders anywhere in `setup` or `input`: `{"$student"|"$course"|"$block"|"$textbook"|
//!   "$assignment"|"$book"|"$unit": "<name or title>"}`, `{"$reading": "<book title>"}` (a
//!   reading-log entry), `{"$node": "<textbook title> / <number>"}` (a structure node),
//!   `{"$category": "<label, key or student name>"}` (a block category, a student's lane),
//!   `{"$term": "current" | "<name>"}` and `{"$study": "first" | "<title>"}` give that record's id
//!   in this household; `{"$date": n}` is the household's date `n` days from today and
//!   `{"$week": n}` the Monday `n` weeks from this week's (`[n, days]` adds days, and
//!   `[n, days, "HH:MM"]` gives that UTC instant); `{"$file": "<name>"}` is a file in the
//!   feature's fixture folder as base64 (a photo). So one case works on the test household
//!   and on the demo household (both have Eli, June and Math 5).
//! - `mock`: replies the mock gives, in order, for this feature's prompt; without it the mock reads
//!   the feature's `<key>_<version>.json`. `mockOnly` cases (a scripted bad answer that must be
//!   refused) are skipped for real providers.
//! - `expect`: see [`Expect`]. The schema check reads the AI log rows this case wrote.
//!
//! Evals never call a real model in CI ([`allowed`]); the tests run only the mock. A real provider
//! (maintainers only) is copied into a throwaway demo household by the CLI, so only synthetic data
//! is ever sent.
//!
//! This file is not a context builder: it reads no record for a prompt, and its one registry use
//! is running a case's `setup` as the guardian (allowed by `context_builders_never_read_forbidden_sources`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use chrono::Duration;
use hearth_core::ai::mock::{MockFactory, MockProvider, MockReply};
use hearth_core::ai::policy::{FeatureSetting, save_setting};
use hearth_core::ai::providers::{self, NewProvider, ProviderKind};
use hearth_core::ai::types::Caps;
use hearth_core::ai::{Cap, DataClass, Locality, Tier, ledger};
use hearth_core::auth::Actor;
use hearth_core::{CoreError, CoreResult, drafts};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::{lookup, run};
use crate::{App, Ctx};

/// The mock model's name.
pub const MOCK_MODEL: &str = "mock-small";
/// Where the evals' mock "runs" (a local address: nothing is ever sent there).
pub const MOCK_URL: &str = "http://localhost:11434/v1";
/// The placeholder kinds a case may use.
pub const PLACEHOLDERS: &[&str] = &[
    "$student",
    "$course",
    "$term",
    "$study",
    "$block",
    "$textbook",
    "$node",
    "$assignment",
    "$reading",
    "$book",
    "$unit",
    "$category",
    "$file",
    "$ref",
    "$date",
    "$week",
];
/// Draft warnings that fail the rubric unless a case allows them.
const FAILING_WARNINGS: &[&str] = &["possible_real_name", "number_not_in_evidence"];

/// One golden case.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvalCase {
    pub name: String,
    #[serde(default)]
    pub setup: Vec<Setup>,
    #[serde(default)]
    pub input: Value,
    #[serde(default)]
    pub mock: Option<Vec<MockReply>>,
    #[serde(default)]
    pub mock_only: bool,
    #[serde(default)]
    pub expect: Expect,
    /// The feature's fixture folder (`$file` reads from it); set when the case is loaded.
    #[serde(skip)]
    pub dir: Option<PathBuf>,
}

/// A command run as the guardian before the case.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setup {
    pub command: String,
    #[serde(default)]
    pub input: Value,
    /// Keep the result under this name, for `{"$ref": "<as>.<path>"}`.
    #[serde(default, rename = "as")]
    pub keep_as: Option<String>,
    /// Run it as this student (by name) instead, for what only a student does (turning in work).
    #[serde(default, rename = "asStudent")]
    pub as_student: Option<String>,
}

/// What a passing run looks like. Every check is code.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Expect {
    /// The run succeeds (default), or fails (a refusal case).
    #[serde(default = "yes")]
    pub ok: bool,
    /// A failed run's error contains this text.
    #[serde(default)]
    pub error_contains: Option<String>,
    /// How many pending drafts the run made.
    #[serde(default)]
    pub drafts: Option<usize>,
    /// Every draft's target (`documents`, `messages`, `lessons`, …).
    #[serde(default)]
    pub target_type: Option<String>,
    /// Every draft's `data.kind`.
    #[serde(default)]
    pub kind: Option<String>,
    /// Case-insensitive, over the drafts' text (see [`draft_text`]).
    #[serde(default)]
    pub contains: Vec<String>,
    #[serde(default)]
    pub not_contains: Vec<String>,
    #[serde(default)]
    pub max_words: Option<usize>,
    /// Every draft has non-empty `data.citations`.
    #[serde(default)]
    pub cites: bool,
    /// Warnings this case allows (by default `possible_real_name` and `number_not_in_evidence` fail).
    #[serde(default)]
    pub warnings: Vec<String>,
}

fn yes() -> bool {
    true
}

impl Default for Expect {
    fn default() -> Self {
        Expect {
            ok: true,
            error_contains: None,
            drafts: None,
            target_type: None,
            kind: None,
            contains: vec![],
            not_contains: vec![],
            max_words: None,
            cites: false,
            warnings: vec![],
        }
    }
}

/// Which model answers.
#[derive(Debug, Clone)]
pub enum EvalProvider {
    /// The mock, replying from `fixtures` (`<fixtures>/<key>/<key>_<v>.json`) or the case's `mock`.
    Mock { fixtures: PathBuf },
    /// A provider already in this household, with the feature already switched on (the CLI copies
    /// a maintainer's provider into its demo household and switches the feature on there).
    Real { provider_id: String },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub feature: String,
    pub provider: String,
    pub model: Option<String>,
    pub prompt_version: String,
    pub cases: Vec<CaseReport>,
    pub passed: usize,
    pub failed: usize,
    /// `mockOnly` cases not run against a real provider.
    pub skipped: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaseReport {
    pub name: String,
    pub ok: bool,
    /// From the AI log: `valid`, `repaired`, `fallback`, `invalid`, `cached`, `none` (no model
    /// call), or another outcome as logged (`timeout`, `denied_cloud`, …).
    pub schema: String,
    pub drafts: usize,
    pub ms: u128,
    pub failures: Vec<String>,
}

/// Evals never call a real model in CI (BUILD_PLAN_2 S344).
pub fn allowed(provider: &str, ci: bool) -> CoreResult<()> {
    if provider != "mock" && ci {
        return Err(CoreError::forbidden("Evals against real providers never run in CI"));
    }
    Ok(())
}

/// The capabilities a feature needs, as a probed model's.
pub fn caps_for(needs: &[Cap]) -> Caps {
    Caps {
        probe_version: 1,
        tools: needs.contains(&Cap::Tools),
        images: needs.contains(&Cap::Images),
        json_schema: needs.contains(&Cap::JsonSchema),
        ..Default::default()
    }
}

/// A provider at `url` (an https URL is a cloud one) with one probed model that has what `key`
/// needs, and `key` switched on with `allow` as its cloud allowance. The AI feature test kit
/// (`AiKit::new`) and the evals both set up their mock with this, so they cannot drift. A `test_`
/// key is switched on by its kit (`save_setting` takes only real keys). Returns the provider id.
pub async fn install_mock(
    app: &Arc<App>,
    actor: &Actor,
    key: &str,
    url: &str,
    allow: Option<DataClass>,
) -> CoreResult<String> {
    let p = providers::add(
        &app.pool,
        app.secrets.as_ref(),
        actor,
        NewProvider { kind: ProviderKind::OpenaiCompat, label: "Mock".into(), base_url: url.into(), api_key: None },
        false,
    )
    .await?;
    let needs = lookup(key).map(|f| f.spec().needs).unwrap_or(&[]);
    providers::add_model(&app.pool, actor, &p.id, MOCK_MODEL, Some(Tier::Small), &caps_for(needs)).await?;
    if !key.starts_with("test_") {
        let s = FeatureSetting { enabled: true, allow_cloud: allow, ..Default::default() };
        save_setting(&app.pool, actor, key, &s).await?;
    }
    Ok(p.id)
}

/// A feature's cases, by file name.
pub fn load_cases(cases_root: &Path, key: &str) -> CoreResult<Vec<(String, EvalCase)>> {
    let dir = cases_root.join(key).join("cases");
    let mut files: Vec<PathBuf> = match std::fs::read_dir(&dir) {
        Ok(rd) => {
            rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x == "json")).collect()
        }
        Err(_) => return Ok(vec![]),
    };
    files.sort();
    files
        .into_iter()
        .map(|p| {
            let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let text = std::fs::read_to_string(&p).map_err(CoreError::internal)?;
            let mut case: EvalCase =
                serde_json::from_str(&text).map_err(|e| CoreError::invalid("case", format!("{}: {e}", p.display())))?;
            case.dir = Some(cases_root.join(key));
            check_placeholders(&case.setup.iter().map(|s| s.input.clone()).collect::<Vec<_>>())
                .and_then(|()| check_placeholders(std::slice::from_ref(&case.input)))
                .map_err(|e| CoreError::invalid("case", format!("{}: {e}", p.display())))?;
            Ok((stem, case))
        })
        .collect()
}

/// Every `$…` key in these values is a known placeholder kind.
fn check_placeholders(values: &[Value]) -> Result<(), String> {
    fn walk(v: &Value) -> Result<(), String> {
        match v {
            Value::Object(m) => {
                for (k, x) in m {
                    if k.starts_with('$') && !PLACEHOLDERS.contains(&k.as_str()) {
                        return Err(format!("unknown placeholder {k}"));
                    }
                    walk(x)?;
                }
                Ok(())
            }
            Value::Array(a) => a.iter().try_for_each(walk),
            _ => Ok(()),
        }
    }
    values.iter().try_for_each(walk)
}

/// Run one feature's cases (or only the one named `only`) as `guardian`.
pub async fn run_feature(
    app: &Arc<App>,
    guardian: &Actor,
    key: &str,
    cases_root: &Path,
    provider: &EvalProvider,
    only: Option<&str>,
) -> CoreResult<Report> {
    guardian.require_guardian()?;
    let f = lookup(key).ok_or_else(|| CoreError::invalid("feature", format!("Unknown AI feature {key}")))?;
    let tag = app.ai.prompt_tag(f.template()).ok_or_else(|| CoreError::invalid("feature", "No prompt template"))?;
    let cases: Vec<(String, EvalCase)> =
        load_cases(cases_root, key)?.into_iter().filter(|(stem, _)| only.is_none_or(|o| o == stem)).collect();
    if cases.is_empty() {
        return Err(CoreError::invalid("feature", format!("{key} has no eval cases")));
    }
    let (provider_label, model, mock_provider) = match provider {
        EvalProvider::Mock { .. } => {
            // The test kit's own mock provider when there is one (`AiKit::new` installs it the same
            // way); otherwise one just for these cases, removed again afterwards.
            let mine = providers::rows(&app.pool, &guardian.household_id)
                .await?
                .into_iter()
                .find(|p| p.label == "Mock" && p.base_url == MOCK_URL);
            let installed = match mine {
                Some(p) => (p.id, false),
                None => (install_mock(app, guardian, key, MOCK_URL, None).await?, true),
            };
            ("mock".to_string(), Some(MOCK_MODEL.to_string()), Some(installed))
        }
        EvalProvider::Real { provider_id } => {
            // The feature's switch and cloud allowance stay as the household has them: the evals
            // never widen what a household sends. The CLI sets them in its throwaway demo
            // household only (`hearth-cli ai eval`).
            let row = providers::get(&app.pool, &guardian.household_id, provider_id).await?;
            let models = hearth_core::ai::router::load_routes(&app.pool, &guardian.household_id).await?;
            let model = models.into_iter().find(|r| r.provider.id == row.id).map(|r| r.model);
            (row.label, model, None)
        }
    };
    let mut report = Report {
        feature: key.into(),
        provider: provider_label,
        model,
        prompt_version: tag.clone(),
        cases: vec![],
        passed: 0,
        failed: 0,
        skipped: 0,
    };
    for (_, case) in &cases {
        if case.mock_only && !matches!(provider, EvalProvider::Mock { .. }) {
            report.skipped += 1;
            continue;
        }
        if let (EvalProvider::Mock { fixtures }, Some((p, _))) = (provider, &mock_provider) {
            let mut m = MockProvider::new("mock", Locality::Local).with_fixtures(&fixtures.join(key));
            if let Some(replies) = &case.mock {
                m = m.on(&tag, replies.clone());
            }
            app.ai.set_factory(Arc::new(MockFactory::one(p, Arc::new(m))));
        }
        let r = run_case(app, guardian, key, case).await;
        if r.ok {
            report.passed += 1;
        } else {
            report.failed += 1;
        }
        report.cases.push(r);
    }
    // The mock provider was only for these cases.
    if let Some((p, true)) = mock_provider {
        providers::remove(&app.pool, app.secrets.as_ref(), guardian, &p).await?;
    }
    Ok(report)
}

/// One case: setup, the run, then the rubric.
pub async fn run_case(app: &Arc<App>, guardian: &Actor, key: &str, case: &EvalCase) -> CaseReport {
    let started = Instant::now();
    let mut report =
        CaseReport { name: case.name.clone(), ok: false, schema: "none".into(), drafts: 0, ms: 0, failures: vec![] };
    let ctx = Ctx::new(app.clone(), Some(guardian.clone()), None);
    let mut kept = Map::new();
    let commands = crate::registry();
    for (i, step) in case.setup.iter().enumerate() {
        let input = match resolve(&ctx, &step.input, &kept, case.dir.as_deref()).await {
            Ok(v) => v,
            Err(e) => {
                report.failures.push(format!("setup {} ({}): {e}", i + 1, step.command));
                report.ms = started.elapsed().as_millis();
                return report;
            }
        };
        let who = match &step.as_student {
            None => Ok(ctx.clone()),
            Some(n) => student_ctx(app, guardian, n).await,
        };
        let out = match who {
            Ok(c) => commands.call(c, &step.command, input).await,
            Err(e) => Err(e),
        };
        match out {
            Ok(out) => {
                if let Some(name) = &step.keep_as {
                    kept.insert(name.clone(), out);
                }
            }
            Err(e) => {
                report.failures.push(format!("setup {} ({}): {e}", i + 1, step.command));
                report.ms = started.elapsed().as_millis();
                return report;
            }
        }
    }
    let input = match resolve(&ctx, &case.input, &kept, case.dir.as_deref()).await {
        Ok(v) => v,
        Err(e) => {
            report.failures.push(format!("input: {e}"));
            report.ms = started.elapsed().as_millis();
            return report;
        }
    };
    let mark = ledger::last_rowid(&app.pool, &guardian.household_id).await.unwrap_or(0);
    let result = run::run_now(&ctx, key, input).await;
    report.ms = started.elapsed().as_millis();
    let outcomes = ledger::outcomes_after(&app.pool, &guardian.household_id, key, mark).await.unwrap_or_default();
    report.schema = schema_of(&outcomes);

    let mut list = vec![];
    match (&result, case.expect.ok) {
        (Ok(out), true) => {
            for id in out["draftIds"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                match drafts::get(&app.pool, guardian, id).await {
                    Ok(d) => list.push(d),
                    Err(e) => report.failures.push(format!("draft {id}: {e}")),
                }
            }
        }
        (Err(e), true) => report.failures.push(format!("the run failed: {e}")),
        (Ok(_), false) => report.failures.push("expected the run to be refused, but it made drafts".into()),
        (Err(e), false) => {
            if let Some(want) = &case.expect.error_contains
                && !e.to_string().to_lowercase().contains(&want.to_lowercase())
            {
                report.failures.push(format!("the error doesn't contain {want:?}: {e}"));
            }
        }
    }
    report.drafts = list.len();
    if case.expect.ok && !matches!(report.schema.as_str(), "valid" | "repaired" | "cached") {
        report.failures.push(format!("schema: {}", report.schema));
    }
    let views: Vec<(Option<String>, Value)> = list.iter().map(|d| (d.target_type.clone(), d.payload.clone())).collect();
    report.failures.extend(rubric(&case.expect, &views));
    report.ok = report.failures.is_empty();
    report
}

/// A context acting as the household's student with this name.
async fn student_ctx(app: &Arc<App>, guardian: &Actor, name: &str) -> CoreResult<Ctx> {
    let st = hearth_core::students::list(&app.pool, &guardian.household_id, false)
        .await?
        .into_iter()
        .find(|s| s.display_name.eq_ignore_ascii_case(name.trim()))
        .ok_or_else(|| CoreError::invalid("case", format!("no student named {name:?} in this household")))?;
    let user = hearth_core::auth::users::student_user(&app.pool, &st.id)
        .await?
        .ok_or_else(|| CoreError::invalid("case", format!("{name} has no sign-in")))?;
    let actor = Actor {
        user_id: user.id,
        role: hearth_core::auth::Role::Student,
        household_id: guardian.household_id.clone(),
        student_id: Some(st.id),
    };
    Ok(Ctx::new(app.clone(), Some(actor), None))
}

/// The answer's schema result, from the case's AI log rows (the last answer row wins: an invalid
/// first answer and a repaired second one is "repaired").
pub fn schema_of(outcomes: &[String]) -> String {
    let Some(last) = outcomes.iter().rev().find(|o| o.as_str() != "started") else { return "none".into() };
    match last.as_str() {
        "ok" => "valid",
        "repaired" => "repaired",
        "fallback_text" | "fallback_schema" => "fallback",
        "invalid_output" => "invalid",
        "cache_hit" => "cached",
        other => other,
    }
    .into()
}

/// The text a draft shows: `data.body`, `text`, `title`, `caption`, `comments[].body` and
/// `sections[].body`.
pub fn draft_text(data: &Value) -> String {
    let mut out: Vec<String> = vec![];
    for k in ["title", "body", "text", "caption"] {
        if let Some(s) = data[k].as_str() {
            out.push(s.to_string());
        }
    }
    for list in ["comments", "sections"] {
        for x in data[list].as_array().into_iter().flatten() {
            if let Some(s) = x["body"].as_str() {
                out.push(s.to_string());
            }
        }
    }
    out.join("\n")
}

/// The deterministic checks over the run's drafts (`(target_type, payload)`), as failure lines.
pub fn rubric(e: &Expect, drafts: &[(Option<String>, Value)]) -> Vec<String> {
    let mut f = vec![];
    if !e.ok {
        return f;
    }
    if let Some(n) = e.drafts
        && drafts.len() != n
    {
        f.push(format!("{} drafts, expected {n}", drafts.len()));
    }
    if let Some(t) = &e.target_type
        && let Some((got, _)) = drafts.iter().find(|(got, _)| got.as_deref() != Some(t.as_str()))
    {
        f.push(format!("a draft for {}, expected {t}", got.as_deref().unwrap_or("nothing")));
    }
    if let Some(k) = &e.kind
        && let Some((_, p)) = drafts.iter().find(|(_, p)| p["data"]["kind"].as_str() != Some(k.as_str()))
    {
        f.push(format!("a draft of kind {}, expected {k}", p["data"]["kind"].as_str().unwrap_or("none")));
    }
    let text: String = drafts.iter().map(|(_, p)| draft_text(&p["data"])).collect::<Vec<_>>().join("\n");
    let lower = text.to_lowercase();
    for want in &e.contains {
        if !lower.contains(&want.to_lowercase()) {
            f.push(format!("missing {want:?}"));
        }
    }
    for bad in &e.not_contains {
        if lower.contains(&bad.to_lowercase()) {
            f.push(format!("contains {bad:?}"));
        }
    }
    if let Some(max) = e.max_words {
        let n = text.split_whitespace().count();
        if n > max {
            f.push(format!("{n} words, more than {max}"));
        }
    }
    if e.cites && drafts.iter().any(|(_, p)| p["data"]["citations"].as_array().is_none_or(|a| a.is_empty())) {
        f.push("a draft has no citations".into());
    }
    for (_, p) in drafts {
        for w in p["meta"]["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            let failing = FAILING_WARNINGS.contains(&w) && !e.warnings.iter().any(|a| a == w);
            let line = format!("warning {w}");
            if failing && !f.contains(&line) {
                f.push(line);
            }
        }
    }
    f
}

/// Replace every placeholder in `v` with the id (or date) it names.
pub async fn resolve(ctx: &Ctx, v: &Value, kept: &Map<String, Value>, dir: Option<&Path>) -> CoreResult<Value> {
    match v {
        Value::Object(m) if m.len() == 1 && m.keys().all(|k| k.starts_with('$')) => {
            let (k, x) = m.iter().next().expect("one key");
            placeholder(ctx, k, x, kept, dir).await
        }
        Value::Object(m) => {
            let mut out = Map::new();
            for (k, x) in m {
                out.insert(k.clone(), Box::pin(resolve(ctx, x, kept, dir)).await?);
            }
            Ok(Value::Object(out))
        }
        Value::Array(a) => {
            let mut out = vec![];
            for x in a {
                out.push(Box::pin(resolve(ctx, x, kept, dir)).await?);
            }
            Ok(Value::Array(out))
        }
        other => Ok(other.clone()),
    }
}

async fn placeholder(
    ctx: &Ctx,
    kind: &str,
    arg: &Value,
    kept: &Map<String, Value>,
    dir: Option<&Path>,
) -> CoreResult<Value> {
    let pool = ctx.pool();
    let h = ctx.actor()?.household_id.clone();
    let name = arg.as_str().unwrap_or("").trim().to_string();
    let missing = |what: &str| CoreError::invalid("case", format!("no {what} named {name:?} in this household"));
    let today = || async {
        let hh = hearth_core::household::get(pool, &h).await?;
        CoreResult::Ok(hearth_core::time::local_date(chrono::Utc::now(), hh.tz()))
    };
    let id = match kind {
        "$student" => hearth_core::students::list(pool, &h, false)
            .await?
            .into_iter()
            .find(|s| s.display_name.eq_ignore_ascii_case(&name))
            .map(|s| s.id)
            .ok_or_else(|| missing("student"))?,
        "$course" => hearth_core::courses::list(pool, &h, None)
            .await?
            .into_iter()
            .find(|c| c.row.title.eq_ignore_ascii_case(&name))
            .map(|c| c.row.id)
            .ok_or_else(|| missing("course"))?,
        "$block" => hearth_core::scheduler::blocks::list(pool, &h)
            .await?
            .into_iter()
            .find(|b| b.row.title.eq_ignore_ascii_case(&name))
            .map(|b| b.row.id)
            .ok_or_else(|| missing("block"))?,
        "$textbook" | "$node" => {
            let (book, number) = match name.split_once('/') {
                Some((b, n)) => (b.trim().to_string(), Some(n.trim().to_string())),
                None => (name.clone(), None),
            };
            let tb = hearth_core::books::textbooks::list(pool, ctx.actor()?, None)
                .await?
                .into_iter()
                .find(|t| t.book.title.eq_ignore_ascii_case(&book))
                .ok_or_else(|| missing("textbook"))?;
            match (kind, number) {
                ("$textbook", _) => tb.row.id,
                (_, Some(n)) => {
                    fn find(list: &[hearth_core::books::structure::Tree], n: &str) -> Option<String> {
                        list.iter().find_map(|t| {
                            if t.node.number.as_deref() == Some(n) || t.node.title.as_deref() == Some(n) {
                                Some(t.node.id.clone())
                            } else {
                                find(&t.children, n)
                            }
                        })
                    }
                    let tree = hearth_core::books::structure::tree(pool, ctx.actor()?, &tb.row.id).await?;
                    find(&tree, &n).ok_or_else(|| missing("structure node"))?
                }
                _ => return Err(CoreError::invalid("case", "$node takes \"<textbook title> / <number>\"")),
            }
        }
        "$assignment" => hearth_core::assignments::list(pool, &h, &Default::default())
            .await?
            .into_iter()
            .find(|a| a.row.title.eq_ignore_ascii_case(&name))
            .map(|a| a.row.id)
            .ok_or_else(|| missing("assignment"))?,
        "$book" => hearth_core::books::list(pool, &h, None)
            .await?
            .into_iter()
            .find(|b| b.title.eq_ignore_ascii_case(&name))
            .map(|b| b.id)
            .ok_or_else(|| missing("book"))?,
        "$reading" => {
            let mut found = None;
            for st in hearth_core::students::list(pool, &h, false).await? {
                let entries = hearth_core::books::reading::list(pool, ctx.actor()?, &st.id).await?;
                if let Some(e) = entries.into_iter().find(|e| e.book.title.eq_ignore_ascii_case(&name)) {
                    found = Some(e.entry.id);
                    break;
                }
            }
            found.ok_or_else(|| missing("reading entry"))?
        }
        "$unit" => {
            let mut found = None;
            for c in hearth_core::courses::list(pool, &h, None).await? {
                let units = hearth_core::lessons::list_units(pool, &h, &c.row.id).await?;
                if let Some(u) = units.into_iter().find(|u| u.title.eq_ignore_ascii_case(&name)) {
                    found = Some(u.id);
                    break;
                }
            }
            found.ok_or_else(|| missing("unit"))?
        }
        "$category" => {
            // A label or key ("Life skills & outdoor", "life"), or a student's lane ("Eli").
            let lane = hearth_core::students::list(pool, &h, false)
                .await?
                .into_iter()
                .find(|s| s.display_name.eq_ignore_ascii_case(&name))
                .map(|s| hearth_core::categories::student_key(&s.id));
            hearth_core::categories::list(pool, &h)
                .await?
                .into_iter()
                .find(|c| {
                    lane.as_deref() == Some(c.key.as_str())
                        || c.key.eq_ignore_ascii_case(&name)
                        || c.label.eq_ignore_ascii_case(&name)
                })
                .map(|c| c.id)
                .ok_or_else(|| missing("block category"))?
        }
        "$term" => {
            let terms = hearth_core::terms::list(pool, &h).await?;
            let day = today().await?.format("%Y-%m-%d").to_string();
            let found = if name.eq_ignore_ascii_case("current") {
                terms.iter().find(|t| t.term.start_date <= day && day <= t.term.end_date).or(terms.last())
            } else {
                terms.iter().find(|t| t.term.name.eq_ignore_ascii_case(&name))
            };
            found.map(|t| t.term.id.clone()).ok_or_else(|| missing("term"))?
        }
        "$study" => {
            let (_, list) = hearth_core::library::research::studies(pool, &h).await?;
            let found = if name.eq_ignore_ascii_case("first") {
                list.first()
            } else {
                list.iter().find(|s| s.title.eq_ignore_ascii_case(&name))
            };
            found.map(|s| s.id.clone()).ok_or_else(|| missing("study"))?
        }
        "$date" | "$week" => {
            // `n`, or `[n, days]` / `[n, days, "HH:MM"]` (a UTC instant on that day).
            let bad = || CoreError::invalid("case", format!("{kind} takes n, [n, days] or [n, days, \"HH:MM\"]"));
            let (n, plus, at) = match arg {
                Value::Number(_) => (arg.as_i64().ok_or_else(bad)?, 0, None),
                Value::Array(a) => (
                    a.first().and_then(Value::as_i64).ok_or_else(bad)?,
                    a.get(1).map(|d| d.as_i64().ok_or_else(bad)).transpose()?.unwrap_or(0),
                    a.get(2).map(|t| t.as_str().map(String::from).ok_or_else(bad)).transpose()?,
                ),
                _ => return Err(bad()),
            };
            let t = today().await?;
            let d = if kind == "$date" {
                t + Duration::days(n + plus)
            } else {
                hearth_core::time::week_start(t) + Duration::days(7 * n + plus)
            };
            let day = d.format("%Y-%m-%d").to_string();
            return Ok(json!(match at {
                Some(hm) => format!("{day}T{hm}:00Z"),
                None => day,
            }));
        }
        "$file" => {
            // A file in the feature's fixture folder, as base64 (a photo to upload or send).
            use base64::Engine;
            let bad = || CoreError::invalid("case", format!("no fixture file named {name:?}"));
            if name.is_empty() || name.contains("..") || name.contains(['/', '\\']) {
                return Err(bad());
            }
            let path = dir.ok_or_else(bad)?.join(&name);
            let bytes = std::fs::read(&path).map_err(|_| bad())?;
            return Ok(json!(base64::engine::general_purpose::STANDARD.encode(bytes)));
        }
        "$ref" => {
            let mut parts = name.split('.');
            let first = parts.next().unwrap_or("");
            let mut cur = kept
                .get(first)
                .ok_or_else(|| CoreError::invalid("case", format!("no setup result named {first:?}")))?;
            for p in parts {
                cur = match p.parse::<usize>() {
                    Ok(i) => &cur[i],
                    Err(_) => &cur[p],
                };
            }
            if cur.is_null() {
                return Err(CoreError::invalid("case", format!("{name:?} is not in the setup results")));
            }
            return Ok(cur.clone());
        }
        other => return Err(CoreError::invalid("case", format!("unknown placeholder {other}"))),
    };
    Ok(json!(id))
}

/// The report as a table: `case | schema | drafts | rubric | ms`.
pub fn table(r: &Report) -> String {
    let mut out = format!(
        "{} on {}{} ({})\n",
        r.feature,
        r.provider,
        r.model.as_deref().map(|m| format!(" / {m}")).unwrap_or_default(),
        r.prompt_version
    );
    let w = r.cases.iter().map(|c| c.name.chars().count()).max().unwrap_or(4).max(4);
    out.push_str(&format!("  {:<w$} | {:<8} | {:>6} | {:<6} | {:>6}\n", "case", "schema", "drafts", "rubric", "ms"));
    for c in &r.cases {
        let rubric = if c.ok { "pass" } else { "FAIL" };
        out.push_str(&format!("  {:<w$} | {:<8} | {:>6} | {:<6} | {:>6}\n", c.name, c.schema, c.drafts, rubric, c.ms));
        for f in &c.failures {
            out.push_str(&format!("      - {f}\n"));
        }
    }
    out.push_str(&format!("  {} passed, {} failed", r.passed, r.failed));
    if r.skipped > 0 {
        out.push_str(&format!(", {} skipped (mock only)", r.skipped));
    }
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_features::CATALOG;
    use crate::ai_features::testing::AiKit;

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ai/features")
    }

    #[test]
    fn every_feature_has_an_eval_case() {
        // An engine-only feature asks no model, so it has nothing to evaluate (its own tests use
        // the speech fixtures).
        for f in CATALOG.iter().filter(|f| f.asks_model()) {
            let cases = load_cases(&root(), f.key()).unwrap_or_else(|e| panic!("{}: {e}", f.key()));
            assert!(!cases.is_empty(), "{} has no cases/*.json", f.key());
        }
    }

    #[test]
    fn unknown_placeholders_are_refused() {
        assert!(check_placeholders(&[json!({ "studentId": { "$student": "Eli" } })]).is_ok());
        assert!(check_placeholders(&[json!({ "a": [{ "$pupil": "Eli" }] })]).is_err());
    }

    #[test]
    fn real_providers_never_run_in_ci() {
        assert!(allowed("prov_1", true).is_err());
        assert!(allowed("mock", true).is_ok());
        assert!(allowed("prov_1", false).is_ok());
    }

    #[test]
    fn schema_comes_from_the_last_answer() {
        let s = |v: &[&str]| schema_of(&v.iter().map(|x| x.to_string()).collect::<Vec<_>>());
        assert_eq!(s(&["ok"]), "valid");
        assert_eq!(s(&["invalid_output", "repaired"]), "repaired");
        assert_eq!(s(&["invalid_output", "invalid_output", "fallback_schema"]), "fallback");
        assert_eq!(s(&["invalid_output", "invalid_output"]), "invalid");
        assert_eq!(s(&["cache_hit"]), "cached");
        assert_eq!(s(&[]), "none");
    }

    #[test]
    fn rubric_checks_are_code() {
        let d = |t: &str, data: Value, meta: Value| {
            (Some(t.to_string()), json!({ "op": "create", "data": data, "meta": meta }))
        };
        let drafts = vec![d(
            "documents",
            json!({ "kind": "letter", "title": "Note", "body": "Hello there [NAME]", "citations": [] }),
            json!({ "warnings": ["possible_real_name", "placeholder_name"] }),
        )];
        let e = Expect {
            drafts: Some(2),
            target_type: Some("messages".into()),
            kind: Some("letter".into()),
            contains: vec!["hello".into()],
            not_contains: vec!["[name]".into()],
            max_words: Some(2),
            cites: true,
            ..Default::default()
        };
        assert_eq!(
            rubric(&e, &drafts),
            [
                "1 drafts, expected 2",
                "a draft for documents, expected messages",
                "contains \"[name]\"",
                "4 words, more than 2",
                "a draft has no citations",
                "warning possible_real_name",
            ]
        );
        let allowed = Expect { warnings: vec!["possible_real_name".into()], ..Default::default() };
        assert!(rubric(&allowed, &drafts).is_empty());
    }

    fn mock() -> EvalProvider {
        EvalProvider::Mock { fixtures: root() }
    }

    /// The Check: every catalog feature's golden cases pass against the mock, each in a fresh
    /// household, and every case that should succeed got a schema-valid answer.
    #[tokio::test]
    async fn evals_pass_against_the_mock() {
        let mut problems = vec![];
        for f in CATALOG.iter().filter(|f| f.asks_model()) {
            let a = AiKit::new(f.key()).await;
            let r = match run_feature(&a.k.app, &a.k.guardian, f.key(), &root(), &mock(), None).await {
                Ok(r) => r,
                Err(e) => {
                    problems.push(format!("{}: {e}", f.key()));
                    continue;
                }
            };
            let cases = load_cases(&root(), f.key()).unwrap();
            for (c, (_, case)) in r.cases.iter().zip(&cases) {
                if case.expect.ok && c.schema != "valid" {
                    problems.push(format!("{} / {}: schema {}", f.key(), c.name, c.schema));
                }
                if case.expect.ok && c.drafts == 0 {
                    problems.push(format!("{} / {}: no drafts", f.key(), c.name));
                }
            }
            // Every answer is only a pending draft in the guardian's inbox.
            let made: usize = r.cases.iter().map(|c| c.drafts).sum();
            let pending = a.pending(f.key()).await;
            if pending.len() != made || pending.iter().any(|d| d["source"] != "ai") {
                problems.push(format!("{}: {made} drafts reported, {} pending in the inbox", f.key(), pending.len()));
            }
            if r.failed > 0 {
                problems.push(table(&r));
            }
        }
        assert!(problems.is_empty(), "\n{}", problems.join("\n"));
    }

    /// Before accept, an eval's drafts are pending and nothing they would change has changed.
    #[tokio::test]
    async fn an_eval_only_makes_pending_drafts() {
        let a = AiKit::new("resource_finder").await;
        let before = a.live_counts().await;
        let r = run_feature(&a.k.app, &a.k.guardian, "resource_finder", &root(), &mock(), Some("basic")).await.unwrap();
        assert_eq!((r.passed, r.failed), (1, 0), "{}", table(&r));
        assert_eq!(a.live_counts().await, before);
        let drafts = a.pending("resource_finder").await;
        assert_eq!(drafts.len(), r.cases[0].drafts);
        assert!(!drafts.is_empty() && drafts.iter().all(|d| d["status"] == "pending" && d["source"] == "ai"));
    }

    /// A household without a mock gets one for the run, and it is removed afterwards.
    #[tokio::test]
    async fn the_evals_mock_is_removed_afterwards() {
        let k = crate::testkit::Kit::new().await;
        let r = run_feature(&k.app, &k.guardian, "resource_finder", &root(), &mock(), Some("basic")).await.unwrap();
        assert_eq!((r.passed, r.failed), (1, 0), "{}", table(&r));
        assert!(providers::rows(&k.app.pool, &k.guardian.household_id).await.unwrap().is_empty());
    }

    /// Against any other provider the scripted refusal cases are skipped, and the household's AI
    /// settings are left exactly as they were (the evals never widen what a household sends).
    #[tokio::test]
    async fn real_providers_skip_mock_only_cases_and_keep_settings() {
        let a = AiKit::new("compliance_letter").await;
        let (pool, h) = (&a.k.app.pool, &a.k.guardian.household_id);
        let p = providers::rows(pool, h).await.unwrap().remove(0);
        let before = hearth_core::ai::policy::load_setting(pool, h, "compliance_letter").await.unwrap();
        let real = EvalProvider::Real { provider_id: p.id.clone() };
        let r = run_feature(&a.k.app, &a.k.guardian, "compliance_letter", &root(), &real, None).await.unwrap();
        assert_eq!((r.passed, r.failed, r.skipped), (1, 0, 1), "{}", table(&r));
        assert_eq!((r.provider.as_str(), r.model.as_deref()), ("Mock", Some(MOCK_MODEL)));
        assert_eq!(hearth_core::ai::policy::load_setting(pool, h, "compliance_letter").await.unwrap(), before);
        assert_eq!(providers::rows(pool, h).await.unwrap().len(), 1, "the household's provider is kept");
    }

    fn case(v: Value) -> EvalCase {
        serde_json::from_value(v).unwrap()
    }

    #[tokio::test]
    async fn a_failing_rubric_is_reported() {
        let a = AiKit::new("resource_finder").await;
        let c = case(json!({
            "name": "zebra",
            "input": { "topic": "math placement", "grade": "5", "budget": "free" },
            "expect": { "contains": ["zebra"] }
        }));
        let r = run_case(&a.k.app, &a.k.guardian, "resource_finder", &c).await;
        assert!(!r.ok);
        assert_eq!(r.schema, "valid");
        assert_eq!(r.failures, ["missing \"zebra\""]);
    }

    #[tokio::test]
    async fn an_invalid_answer_reports_schema_invalid() {
        let mut a = AiKit::new("resource_finder").await;
        let c = case(json!({
            "name": "bad",
            "input": { "topic": "math placement", "grade": "5", "budget": "free" },
            "mock": [{ "invalid_json": "x" }, { "invalid_json": "y" }]
        }));
        let tag = a.k.app.ai.prompt_tag("resource_finder").unwrap();
        a.mock_with(|m| m.on(&tag, c.mock.clone().unwrap()));
        let r = run_case(&a.k.app, &a.k.guardian, "resource_finder", &c).await;
        assert_eq!(r.schema, "invalid");
        assert!(!r.ok, "expect.ok defaults to true");
        assert_eq!(r.drafts, 0);
        assert!(a.pending("resource_finder").await.is_empty(), "a refused answer makes no draft");
    }

    #[tokio::test]
    async fn placeholders_resolve_in_the_household() {
        let a = AiKit::new("resource_finder").await;
        let ctx = Ctx::new(a.k.app.clone(), Some(a.k.guardian.clone()), None);
        let mut kept = Map::new();
        kept.insert("tb".into(), json!({ "row": { "id": "tb_1" }, "items": [{ "id": "i_1" }] }));
        let today = crate::ai_features::testing::local_today(&a.k).await;
        let v = resolve(
            &ctx,
            &json!({
                "s": { "$student": "eli" }, "c": [{ "$course": "Math 5" }], "b": { "$block": "Math" },
                "r": { "$ref": "tb.row.id" }, "i": { "$ref": "tb.items.0.id" },
                "d": { "$date": 1 }, "w": { "$week": 0 }, "plain": { "x": 1 }
            }),
            &kept,
            None,
        )
        .await
        .unwrap();
        assert_eq!(v["s"], json!(a.k.eli));
        assert_eq!(v["c"], json!([a.k.course]));
        assert_eq!(v["b"], json!(a.k.eli_block));
        assert_eq!((v["r"].as_str(), v["i"].as_str()), (Some("tb_1"), Some("i_1")));
        assert_eq!(v["d"], json!((today + Duration::days(1)).format("%Y-%m-%d").to_string()));
        assert_eq!(v["w"], json!(hearth_core::time::week_start(today).format("%Y-%m-%d").to_string()));
        assert_eq!(v["plain"], json!({ "x": 1 }));
        let e = resolve(&ctx, &json!({ "$student": "Zed" }), &kept, None).await.unwrap_err();
        assert!(e.to_string().contains("no student named"), "{e}");
    }
}
