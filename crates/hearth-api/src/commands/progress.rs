//! `progress.*` (PROGRESS_ANALYTICS §7): the Progress page, its flags and settings (guardians),
//! and the student's own progress view (`progress.studentView`, when a guardian turned it on).

use hearth_core::analytics::flags::{self, Settings};
use hearth_core::analytics::student_view::{self, Options};
use hearth_core::analytics::{Range, balance, lifecycle, summary};
use hearth_core::{CoreError, CoreResult};
use serde::Deserialize;
use serde_json::Value;

use crate::Registry;
use crate::registry::{Ctx, MinRole, ok, parse};

fn range(r: Option<&str>) -> CoreResult<Range> {
    match r {
        None => Ok(Range::Term),
        Some(s) => Range::parse(s).ok_or_else(|| CoreError::invalid("range", "range is weeks4, term or year")),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SummaryReq {
    student_id: String,
    range: Option<String>,
}

async fn summary_cmd(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: SummaryReq = parse(v)?;
    ok(summary::summary(ctx.pool(), ctx.actor()?, &r.student_id, range(r.range.as_deref())?, chrono::Utc::now())
        .await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MetricReq {
    student_id: String,
    metric_key: String,
    range: Option<String>,
    subject_id: Option<String>,
}

async fn metric(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: MetricReq = parse(v)?;
    let rg = range(r.range.as_deref())?;
    ok(summary::metric(
        ctx.pool(),
        ctx.actor()?,
        &r.student_id,
        &r.metric_key,
        rg,
        r.subject_id.as_deref(),
        chrono::Utc::now(),
    )
    .await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StudentReq {
    student_id: String,
}

async fn flags_cmd(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: StudentReq = parse(v)?;
    let actor = ctx.actor()?.clone();
    actor.require_guardian()?;
    hearth_core::students::get_in(ctx.pool(), &actor, &r.student_id).await?;
    let now = chrono::Utc::now();
    lifecycle::refresh(ctx.pool(), &actor.household_id, &r.student_id, now).await?;
    ok(lifecycle::list(ctx.pool(), &actor, &r.student_id, now).await?)
}

#[derive(Deserialize)]
struct IdReq {
    id: String,
}

async fn dismiss(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: IdReq = parse(v)?;
    ok(lifecycle::dismiss(ctx.pool(), ctx.actor()?, &r.id, chrono::Utc::now()).await?)
}

async fn snooze(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: IdReq = parse(v)?;
    ok(lifecycle::snooze(ctx.pool(), ctx.actor()?, &r.id, chrono::Utc::now()).await?)
}

async fn settings_get(ctx: Ctx, _v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?;
    actor.require_guardian()?;
    ok(flags::load_settings(ctx.pool(), &actor.household_id).await?)
}

async fn settings_set(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    actor.require_guardian()?;
    let s: Settings = parse(v)?;
    flags::save_settings(ctx.pool(), &actor.household_id, &s).await?;
    hearth_core::audit::record(
        ctx.pool(),
        Some(&actor),
        "progress.settings",
        &actor.household_id,
        serde_json::json!({}),
    )
    .await?;
    ok(flags::load_settings(ctx.pool(), &actor.household_id).await?)
}

async fn student_options(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: StudentReq = parse(v)?;
    let actor = ctx.actor()?;
    actor.require_guardian()?;
    hearth_core::students::get_in(ctx.pool(), actor, &r.student_id).await?;
    ok(student_view::options(ctx.pool(), &actor.household_id, &r.student_id).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OptionsReq {
    student_id: String,
    #[serde(flatten)]
    options: Options,
}

async fn set_student_options(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: OptionsReq = parse(v)?;
    ok(student_view::set_options(ctx.pool(), ctx.actor()?, &r.student_id, &r.options).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BalanceReq {
    student_id: String,
    school_year: Option<String>,
}

/// Subject balance for one child and school year (COLLEGE_PREP §2); guardians only.
async fn balance_cmd(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: BalanceReq = parse(v)?;
    ok(balance::load(ctx.pool(), ctx.actor()?, &r.student_id, r.school_year.as_deref(), chrono::Utc::now()).await?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ViewReq {
    student_id: Option<String>,
}

/// A student's own view (only theirs); adults may preview a student's.
async fn student_view_cmd(ctx: Ctx, v: Value) -> CoreResult<Value> {
    let r: ViewReq = parse(v)?;
    let actor = ctx.actor()?.clone();
    let id = match (&actor.student_id, r.student_id) {
        (Some(own), None) => own.clone(),
        (_, Some(id)) => id,
        (None, None) => return Err(CoreError::invalid("studentId", "choose a student")),
    };
    ok(student_view::view(ctx.pool(), &actor, &id, chrono::Utc::now()).await?)
}

pub fn register(r: &mut Registry) {
    r.add("progress.summary", MinRole::Guardian, summary_cmd);
    r.add("progress.metric", MinRole::Guardian, metric);
    r.add("progress.balance", MinRole::Guardian, balance_cmd);
    r.add("progress.flags", MinRole::Guardian, flags_cmd);
    r.add("progress.dismissFlag", MinRole::Guardian, dismiss);
    r.add("progress.snoozeFlag", MinRole::Guardian, snooze);
    r.add("progress.settings.get", MinRole::Guardian, settings_get);
    r.add("progress.settings.set", MinRole::Guardian, settings_set);
    r.add("progress.studentOptions", MinRole::Guardian, student_options);
    r.add("progress.setStudentOptions", MinRole::Guardian, set_student_options);
    r.add("progress.studentView", MinRole::Member, student_view_cmd);
}
