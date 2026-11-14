//! Dictation (`helper.dictate`, ADR-152): the student speaks instead of typing. The recording is
//! 16 kHz mono PCM16 WAV made in the browser (ADR-146), at most a minute, held in memory for the
//! call and never stored; speech-to-text runs on this machine (whisper.cpp), never a cloud model.
//!
//! The words come back to the student, who adds them to her work herself ("Add it" / "Try
//! again"): nothing here changes the work. The session (`dictation`, one per student and household
//! day, no assignment) keeps what was heard as a student turn of kind `dictation`, for the
//! guardian. It is a medium helper: it stays on during an assessment. At most `DICTATION_DAILY`
//! clips a day.

use std::time::{Duration, Instant};

use hearth_core::ai::DataClass;
use hearth_core::ai::features::lookup;
use hearth_core::ai::policy::Requester;
use hearth_core::ai::speech::{SttCall, SttOptions};
use hearth_core::time::UtcTime;
use hearth_core::tutor::gate::{self, Refusal, Target};
use hearth_core::tutor::limits;
use hearth_core::tutor::session::{self, Turn, Who};
use hearth_core::{CoreError, CoreResult};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{refused, student};
use crate::Ctx;
use crate::ai_features::audio::{DICTATION_MAX_MS, from_base64};

pub const KEY: &str = "dictation";
/// How long the engine may take on one clip.
pub const DEADLINE: Duration = Duration::from_secs(60);
/// Where the words will go: the typed answer or a reading note (for the transcript only).
pub const FIELDS: &[&str] = &["typed", "reading_note"];

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DictateReq {
    pub audio_base64: String,
    pub field: String,
    #[serde(default)]
    pub assignment_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Dictated {
    /// What was heard ("" when no words were heard).
    pub text: String,
}

/// `helper.dictate`.
pub async fn dictate(ctx: &Ctx, req: &DictateReq, now: UtcTime) -> CoreResult<Dictated> {
    let actor = student(ctx)?;
    if !FIELDS.contains(&req.field.as_str()) {
        return Err(CoreError::invalid("field", "Choose where the words go"));
    }
    let pool = ctx.pool();
    let gw = &ctx.app.ai;
    let a = super::assignment(ctx, &actor, req.assignment_id.as_deref()).await?;
    let target = a.as_ref().map(Target::Assignment).unwrap_or(Target::None);
    let g = match gate::check(pool, gw, &actor, KEY, target, now).await? {
        Ok(g) => g,
        Err(r) => return Err(refused(&r)),
    };
    // The recording is checked in code (length, WAV, duration, silence) before the engine runs.
    let audio = from_base64(&req.audio_base64, "audioBase64", DICTATION_MAX_MS)?;
    let row = session::open_today(pool, &g.student_id, KEY, None, now).await?;
    session::lock(pool, &row.id, now).await?;
    let out = listen(ctx, &actor, &g.student_id, &row.id, req, audio, now).await;
    session::unlock(pool, &row.id).await?;
    out
}

async fn listen(
    ctx: &Ctx,
    actor: &hearth_core::auth::Actor,
    student_id: &str,
    session_id: &str,
    req: &DictateReq,
    audio: hearth_core::ai::speech::Pcm16k,
    now: UtcTime,
) -> CoreResult<Dictated> {
    let pool = ctx.pool();
    if let Some((cap, kind)) = limits::daily_count(KEY)
        && limits::count_today(pool, student_id, KEY, kind, now).await? >= cap
    {
        gate::log(&ctx.app.ai, actor, KEY, &Refusal::DailyCount).await?;
        return Err(refused(&Refusal::DailyCount));
    }
    let spec = lookup(KEY).ok_or_else(|| CoreError::Internal("dictation isn't registered".into()))?;
    let started = Instant::now();
    let call = SttCall {
        requester: Requester::User(actor.clone()),
        feature: spec,
        class: DataClass::D2,
        subjects: vec![student_id.to_string()],
        audio,
        options: SttOptions::default(),
        deadline: Some(started + DEADLINE),
    };
    let heard = ctx.app.ai.transcribe(call, None).await?;
    let text = heard.transcript.text.trim().to_string();
    if !text.is_empty() {
        let row = session::get(pool, &actor.household_id, session_id).await?;
        let mut t = Turn::new(row.next_n(), Who::Student, &text, super::after(now, started));
        t.kind = Some("dictation".into());
        t.data = Some(match &req.assignment_id {
            Some(a) => json!({ "field": req.field, "assignmentId": a }),
            None => json!({ "field": req.field }),
        });
        let at = super::after(now, started);
        session::append(pool, &row, &[t], &[], at).await?;
    }
    Ok(Dictated { text })
}
