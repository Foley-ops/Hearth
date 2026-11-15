//! Scheduled AI features (the S317 weekly digest, the term comments): run from the hourly
//! background loop, once per period per household, as Hearth itself (a system guardian, shown as
//! "Hearth (scheduled)" in the AI log). Every guardrail still applies: the feature must ship and be
//! on, policy and budgets decide where it may go, and the answer only ever becomes pending drafts.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveTime, TimeZone, Timelike, Utc, Weekday};
use hearth_core::CoreResult;
use hearth_core::ai::policy::{self, Candidate, Denial, PolicyInput, Requester};
use hearth_core::ai::{Locality, router};
use hearth_core::auth::{Actor, Role};
use hearth_core::household::{self, Household};
use hearth_core::terms::{self, SchoolCalendar, TermWithBreaks};
use hearth_core::time::{parse_date, week_start};

use super::{AiFeature, Due, Schedule, all, run};
use crate::{App, Ctx};

/// The local date a weekly run is due for at `now`: the latest `weekday` whose `from_hour`:00
/// has passed in the household's time zone.
pub fn due_period<Tz: TimeZone>(now: DateTime<Utc>, tz: &Tz, weekday: Weekday, from_hour: u32) -> NaiveDate {
    let local = now.with_timezone(tz).naive_local();
    let date = local.date();
    let back = (date.weekday().num_days_from_monday() + 7 - weekday.num_days_from_monday()) % 7;
    let mut due = date - Duration::days(back as i64);
    if back == 0 && local.hour() < from_hour {
        due -= Duration::days(7);
    }
    due
}

/// A term's run (`Schedule::BeforeTermsLastWeek`): the day it is due, the last `weekday` before
/// the Monday of the term's last week (the Monday-to-Sunday week holding its last school day),
/// and the last day it may still start, that week's Sunday. `None` when the term has no school
/// day (its weekdays never fall in its dates, or breaks cover them all), or when the due day is
/// before the term starts (the whole term is its last week, so there is no week before it).
pub fn term_window(t: &TermWithBreaks, weekday: Weekday) -> CoreResult<Option<(NaiveDate, NaiveDate)>> {
    let cal = SchoolCalendar::from_terms(std::slice::from_ref(t))?;
    let (start, end) = (parse_date(&t.term.start_date)?, parse_date(&t.term.end_date)?);
    let Some(last) = start.iter_days().take_while(|d| *d <= end).filter(|d| cal.is_school_day(*d)).last() else {
        return Ok(None);
    };
    let monday = week_start(last);
    let back = match (7 - weekday.num_days_from_monday()) % 7 {
        0 => 7,
        n => n,
    };
    let due = monday - Duration::days(back as i64);
    Ok((due >= start).then_some((due, monday + Duration::days(6))))
}

/// The setting that remembers the last period run (it names the household, so export and
/// household deletion take it along). A term run's key names the term too.
fn last_run_key(feature: &str, household_id: &str, term_id: Option<&str>) -> String {
    match term_id {
        Some(t) => format!("ai.lastRun:{feature}:{household_id}:{t}"),
        None => format!("ai.lastRun:{feature}:{household_id}"),
    }
}

/// Whether some model of the household may take this feature's data from Hearth (its class, as a
/// system guardian): what the gateway's router would allow, an unprobed model counting (the
/// gateway checks it on first use).
async fn routable(ctx: &Ctx, f: &'static dyn AiFeature) -> CoreResult<bool> {
    let actor = ctx.actor()?;
    let setting = policy::load_setting(ctx.pool(), &actor.household_id, f.key()).await?;
    let requester = Requester::User(actor.clone());
    let base = PolicyInput {
        spec: f.spec(),
        class: f.class(),
        setting: &setting,
        requester: &requester,
        student_enabled: false,
        subjects: &[],
        hosted: ctx.app.ai.hosted(),
        feature_plugin: None,
        candidate: Candidate { model_id: "", locality: Locality::Local, caps: None, chosen: false },
    };
    let rows = router::load_routes(ctx.pool(), &actor.household_id).await?;
    let (allowed, why) = router::candidates(&rows, &base);
    Ok(!allowed.is_empty() || matches!(why, Some((Denial::Unprobed, _))))
}

/// One period's runs, unless this period already ran. A term run first waits for a model that may
/// take its data (no stamp, no log row), so a household that allows one later in the week still
/// gets its comments. Returns how many runs stored drafts.
async fn attempt(ctx: &Ctx, f: &'static dyn AiFeature, due: Due) -> CoreResult<usize> {
    let h = &ctx.actor()?.household_id;
    let stamp = due.date.format("%Y-%m-%d").to_string();
    let key = last_run_key(f.key(), h, due.term_id.as_deref());
    if hearth_core::settings::get::<String>(ctx.pool(), &key).await?.as_deref() == Some(stamp.as_str()) {
        return Ok(0);
    }
    if due.term_id.is_some() && !routable(ctx, f).await? {
        return Ok(0);
    }
    // Set first: one attempt per period, so a crash or a model that is down never retries hourly.
    hearth_core::settings::set(ctx.pool(), &key, &stamp).await?;
    let mut n = 0;
    for input in f.scheduled_inputs(ctx, &due).await? {
        // The gateway has already logged why a run failed (no model, budget, …).
        match run::run_now(ctx, f.key(), input).await {
            Ok(_) => n += 1,
            Err(e) => tracing::warn!("scheduled AI feature {} failed: {e}", f.key()),
        }
    }
    Ok(n)
}

/// One scheduled feature for one household. Returns how many runs stored drafts.
async fn one(
    app: &Arc<App>,
    h: &Household,
    f: &'static dyn AiFeature,
    s: Schedule,
    now: DateTime<Utc>,
) -> CoreResult<usize> {
    // Off or not shipped: skip quietly (no AI-log row every hour).
    if app.ai.prompt_tag(f.template()).is_none() || !policy::load_setting(&app.pool, &h.id, f.key()).await?.enabled {
        return Ok(0);
    }
    let actor = Actor {
        user_id: format!("system:{}", f.key()),
        role: Role::Guardian,
        household_id: h.id.clone(),
        student_id: None,
    };
    let ctx = Ctx::new(app.clone(), Some(actor), None);
    match s {
        Schedule::Weekly { weekday, from_hour } => {
            let date = due_period(now, &h.tz(), weekday, from_hour);
            attempt(&ctx, f, Due { date, term_id: None }).await
        }
        Schedule::BeforeTermsLastWeek { weekday, from_hour } => {
            let local = now.with_timezone(&h.tz()).naive_local();
            let from = NaiveTime::from_hms_opt(from_hour, 0, 0).unwrap_or(NaiveTime::MIN);
            let mut n = 0;
            for t in terms::list(&app.pool, &h.id).await? {
                let window = term_window(&t, weekday).unwrap_or_else(|e| {
                    tracing::warn!("term {} has unreadable dates: {e}", t.term.id);
                    None
                });
                let Some((due, last)) = window else { continue };
                if local < due.and_time(from) || local.date() > last {
                    continue;
                }
                n += attempt(&ctx, f, Due { date: due, term_id: Some(t.term.id.clone()) }).await?;
            }
            Ok(n)
        }
    }
}

/// Run every scheduled feature that is due, for every household. Returns how many runs stored
/// drafts.
pub async fn tick(app: Arc<App>, now: DateTime<Utc>) -> CoreResult<usize> {
    let mut n = 0;
    for h in household::all(&app.pool).await? {
        for f in all() {
            let Some(s) = f.schedule() else { continue };
            match one(&app, &h, f, s, now).await {
                Ok(k) => n += k,
                Err(e) => tracing::warn!("scheduled AI feature {} failed: {e}", f.key()),
            }
        }
    }
    Ok(n)
}

static RUNNING: AtomicBool = AtomicBool::new(false);

/// Start a tick in the background unless one is still running, so a slow model never delays the
/// hourly backup and progress flags, and ticks never overlap.
pub fn spawn(app: &Arc<App>) {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    /// Clears the flag however the tick ends (even a panic).
    struct Done;
    impl Drop for Done {
        fn drop(&mut self) {
            RUNNING.store(false, Ordering::SeqCst);
        }
    }
    let app = app.clone();
    tokio::spawn(async move {
        let _done = Done;
        if let Err(e) = tick(app, Utc::now()).await {
            tracing::warn!("scheduled AI features failed: {e}");
        }
    });
}
