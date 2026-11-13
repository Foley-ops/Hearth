//! Running AI calls the UI follows (AI_INTEGRATION §4.2 "streaming to the UI"). A call started in
//! the background gets a run id; the UI polls `ai.run.poll` with the last sequence number it saw
//! and gets the whole restored text so far (names already put back), or waits up to two seconds for
//! more. Only the person who started a run can see or cancel it.
//!
//! Runs live in memory: a restart drops them, which is fine because what matters is saved as
//! drafts. At most 8 run at once per household; finished runs are forgotten after 10 minutes.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;
use tokio::sync::Notify;

use super::ledger::{self, CallId};
use crate::auth::Actor;
use crate::db::Pool;
use crate::{CoreError, CoreResult, ids};

pub const MAX_LIVE_PER_HOUSEHOLD: usize = 8;
pub const KEEP_DONE: Duration = Duration::from_secs(600);
pub const MAX_TEXT: usize = 256 * 1024;
pub const MAX_WAIT: Duration = Duration::from_secs(2);

#[derive(Default)]
struct State {
    text: String,
    result: Option<Value>,
    error: Option<Value>,
    finished_at: Option<Instant>,
    call: Option<CallId>,
    abort: Option<tokio::task::AbortHandle>,
}

pub struct RunState {
    household_id: String,
    user_id: String,
    seq: AtomicU64,
    done: AtomicBool,
    state: Mutex<State>,
    notify: Notify,
}

/// What a poll returns.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunSnapshot {
    pub text: String,
    pub seq: u64,
    pub done: bool,
    pub result: Option<Value>,
    pub error: Option<Value>,
}

/// The gateway's handle on a run.
#[derive(Clone)]
pub struct RunSink(Arc<RunState>);

impl RunSink {
    /// Replace the text shown so far (the restored whole, not a piece).
    pub fn set_text(&self, text: String) {
        if self.0.done.load(Ordering::SeqCst) {
            return;
        }
        let mut s = self.0.state.lock().expect("run");
        s.text = text.chars().take(MAX_TEXT).collect();
        drop(s);
        self.0.seq.fetch_add(1, Ordering::SeqCst);
        self.0.notify.notify_waiters();
    }

    /// The call log row of the attempt in flight, so a cancel can close it.
    pub fn set_call(&self, call: Option<CallId>) {
        self.0.state.lock().expect("run").call = call;
    }

    pub(in crate::ai) fn set_abort(&self, h: tokio::task::AbortHandle) {
        self.0.state.lock().expect("run").abort = Some(h);
    }

    /// Finish with a result or an error (as the API shows errors).
    pub fn finish(&self, r: CoreResult<Value>) {
        if self.0.done.swap(true, Ordering::SeqCst) {
            return;
        }
        let mut s = self.0.state.lock().expect("run");
        match r {
            Ok(v) => s.result = Some(v),
            Err(e) => s.error = Some(e.to_json()["error"].clone()),
        }
        s.finished_at = Some(Instant::now());
        s.call = None;
        drop(s);
        self.0.seq.fetch_add(1, Ordering::SeqCst);
        self.0.notify.notify_waiters();
    }

    fn snapshot(&self) -> RunSnapshot {
        let s = self.0.state.lock().expect("run");
        RunSnapshot {
            text: s.text.clone(),
            seq: self.0.seq.load(Ordering::SeqCst),
            done: self.0.done.load(Ordering::SeqCst),
            result: s.result.clone(),
            error: s.error.clone(),
        }
    }
}

pub struct RunHub {
    pool: Pool,
    runs: Mutex<HashMap<String, Arc<RunState>>>,
}

impl RunHub {
    pub fn new(pool: Pool) -> Self {
        RunHub { pool, runs: Mutex::new(HashMap::new()) }
    }

    fn prune(runs: &mut HashMap<String, Arc<RunState>>) {
        runs.retain(|_, r| {
            let s = r.state.lock().expect("run");
            s.finished_at.is_none_or(|t| t.elapsed() < KEEP_DONE)
        });
    }

    /// Start a run for `actor`.
    pub fn open(&self, actor: &Actor) -> CoreResult<(String, RunSink)> {
        let mut runs = self.runs.lock().expect("runs");
        Self::prune(&mut runs);
        let live =
            runs.values().filter(|r| r.household_id == actor.household_id && !r.done.load(Ordering::SeqCst)).count();
        if live >= MAX_LIVE_PER_HOUSEHOLD {
            return Err(CoreError::Conflict("Several AI requests are already running; wait for one to finish".into()));
        }
        let id = ids::new_id();
        let state = Arc::new(RunState {
            household_id: actor.household_id.clone(),
            user_id: actor.user_id.clone(),
            seq: AtomicU64::new(0),
            done: AtomicBool::new(false),
            state: Mutex::new(State::default()),
            notify: Notify::new(),
        });
        runs.insert(id.clone(), state.clone());
        Ok((id, RunSink(state)))
    }

    fn mine(&self, actor: &Actor, id: &str) -> CoreResult<RunSink> {
        let runs = self.runs.lock().expect("runs");
        runs.get(id)
            .filter(|r| r.household_id == actor.household_id && r.user_id == actor.user_id)
            .cloned()
            .map(RunSink)
            .ok_or_else(|| CoreError::not_found("AI run"))
    }

    /// The run's text and state once it has moved past `after`, or after waiting up to `wait`.
    pub async fn poll(&self, actor: &Actor, id: &str, after: u64, wait: Duration) -> CoreResult<RunSnapshot> {
        let sink = self.mine(actor, id)?;
        let deadline = Instant::now() + wait.min(MAX_WAIT);
        loop {
            let notified = sink.0.notify.notified();
            let snap = sink.snapshot();
            if snap.seq > after || snap.done {
                return Ok(snap);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() || tokio::time::timeout(left, notified).await.is_err() {
                return Ok(sink.snapshot());
            }
        }
    }

    /// Stop a run; its call is logged as cancelled.
    pub async fn cancel(&self, actor: &Actor, id: &str) -> CoreResult<()> {
        let sink = self.mine(actor, id)?;
        let (abort, call) = {
            let mut s = sink.0.state.lock().expect("run");
            (s.abort.take(), s.call.take())
        };
        if let Some(a) = abort {
            a.abort();
        }
        if let Some(c) = call {
            ledger::finish(&self.pool, &c, "cancelled", Default::default()).await?;
        }
        sink.finish(Err(CoreError::Conflict("Cancelled".into())));
        Ok(())
    }
}
