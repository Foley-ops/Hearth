//! Scheduled AI features (the S317 weekly digest): run from the hourly background loop, once per
//! period per household, as Hearth itself (a system guardian, shown as "Hearth (scheduled)" in the
//! AI log). Every guardrail still applies: the feature must ship and be on, policy and budgets
//! decide where it may go, and the answer only ever becomes pending drafts.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use chrono::{DateTime, Datelike, Duration, NaiveDate, TimeZone, Timelike, Utc};
use hearth_core::CoreResult;
use hearth_core::ai::policy;
use hearth_core::auth::{Actor, Role};
use hearth_core::household::{self, Household};

use super::{AiFeature, Schedule, all, run};
use crate::{App, Ctx};

/// The local date a weekly run is due for at `now`: the latest `weekday` whose `from_hour`:00
/// has passed in the household's time zone.
pub fn due_period<Tz: TimeZone>(now: DateTime<Utc>, tz: &Tz, s: Schedule) -> NaiveDate {
    let Schedule::Weekly { weekday, from_hour } = s;
    let local = now.with_timezone(tz).naive_local();
    let date = local.date();
    let back = (date.weekday().num_days_from_monday() + 7 - weekday.num_days_from_monday()) % 7;
    let mut due = date - Duration::days(back as i64);
    if back == 0 && local.hour() < from_hour {
        due -= Duration::days(7);
    }
    due
}

/// The setting that remembers the last period run (it names the household, so export and
/// household deletion take it along).
fn last_run_key(feature: &str, household_id: &str) -> String {
    format!("ai.lastRun:{feature}:{household_id}")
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
    let period = due_period(now, &h.tz(), s);
    let stamp = period.format("%Y-%m-%d").to_string();
    let key = last_run_key(f.key(), &h.id);
    if hearth_core::settings::get::<String>(&app.pool, &key).await?.as_deref() == Some(stamp.as_str()) {
        return Ok(0);
    }
    // Set first: one attempt per period, so a crash or a model that is down never retries hourly.
    hearth_core::settings::set(&app.pool, &key, &stamp).await?;
    let actor = Actor {
        user_id: format!("system:{}", f.key()),
        role: Role::Guardian,
        household_id: h.id.clone(),
        student_id: None,
    };
    let ctx = Ctx::new(app.clone(), Some(actor), None);
    let mut n = 0;
    for input in f.scheduled_inputs(&ctx, period).await? {
        // The gateway has already logged why a run failed (no model, budget, …).
        match run::run_now(&ctx, f.key(), input).await {
            Ok(_) => n += 1,
            Err(e) => tracing::warn!("scheduled AI feature {} failed: {e}", f.key()),
        }
    }
    Ok(n)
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
