//! Accessibility for every person (AI_INTEGRATION §5.8, ADR-155): the preferences
//! (`hearth_core::a11y`), translation of guardian pages ([`translate`]) and voice typing for adults
//! ([`voice`]). Read-aloud is the shared `speech.speak` / device voice (ADR-147) and is not here.
//!
//! - **Translation is a view.** It changes no record and reaches nobody but the reader, so it is
//!   not a draft: nothing is stored, nothing is cached, one AI log row per call.
//! - **Never student work, notes or the community.** The page leaves them out
//!   (`data-student-work`, `data-sensitive`, `data-no-translate`), and the server drops any segment
//!   that matches a note or a student's text before anything is sent.
//! - **Students** set only their display and their Hear it button; they have no translation and
//!   no voice typing (dictation is their own helper, ADR-152).

use hearth_core::CoreResult;
use hearth_core::a11y::{self, LANGUAGES};
use hearth_core::ai::features::lookup;
use hearth_core::ai::policy::{self, Candidate, Denial, PolicyInput, Requester};
use hearth_core::ai::{Locality, router};
use hearth_core::auth::Actor;
use hearth_core::tutor::gate;
use serde_json::{Value, json};

use crate::Ctx;

pub mod translate;
pub mod voice;

/// Whether `translate` could answer this adult now: the template ships, the household switch is
/// on, and the policy lets at least one model of the household answer at D2 (an adult's first call
/// may probe a model, so an unprobed one counts). The same rule as the gateway's, without a call.
pub async fn translate_available(ctx: &Ctx, actor: &Actor) -> CoreResult<bool> {
    let Some(spec) = lookup(translate::KEY) else { return Ok(false) };
    if actor.is_student() || ctx.app.ai.prompt_tag(translate::KEY).is_none() {
        return Ok(false);
    }
    let pool = ctx.pool();
    let setting = policy::load_setting(pool, &actor.household_id, spec.key).await?;
    if !setting.enabled {
        return Ok(false);
    }
    let rows = router::load_routes(pool, &actor.household_id).await?;
    let requester = Requester::User(actor.clone());
    let base = PolicyInput {
        spec,
        class: spec.class,
        setting: &setting,
        requester: &requester,
        student_enabled: false,
        subjects: &[],
        hosted: ctx.app.ai.hosted(),
        feature_plugin: None,
        candidate: Candidate { model_id: "", locality: Locality::Local, caps: None, chosen: false },
    };
    let (allowed, denial) = router::candidates(&rows, &base);
    Ok(!allowed.is_empty() || matches!(denial, Some((Denial::Unprobed, _))))
}

/// Voice typing for this adult: the household switch, speech-to-text on this machine, and the
/// person's own preference.
pub async fn voice_typing(ctx: &Ctx, actor: &Actor, pref: bool) -> CoreResult<Value> {
    let pool = ctx.pool();
    let on = policy::load_setting(pool, &actor.household_id, voice::KEY).await?.enabled;
    let ready = ctx.app.ai.speech().stt_for(pool, &actor.household_id).await.is_some_and(voice::is_local);
    Ok(json!({ "featureOn": on, "speechReady": ready, "available": on && ready, "on": on && ready && pref }))
}

/// Who reads aloud for this person: Kokoro on this Hearth when it is on for them, else the
/// device's own voice (`speech.available`'s rule).
async fn voice(ctx: &Ctx, actor: &Actor) -> CoreResult<&'static str> {
    let pool = ctx.pool();
    let kokoro = if actor.is_student() {
        gate::evaluate_read_aloud(pool, &ctx.app.ai, actor, chrono::Utc::now()).await?.is_ok()
    } else {
        policy::load_setting(pool, &actor.household_id, "read_aloud").await?.enabled
            && ctx.app.ai.speech().tts_for(pool, &actor.household_id).await.is_some()
    };
    Ok(if kokoro { "kokoro" } else { "device" })
}

/// `a11y.get`: this person's preferences, who reads aloud, and for adults the languages, whether
/// translation can run and whether voice typing is set up.
pub async fn get(ctx: &Ctx) -> CoreResult<Value> {
    let actor = ctx.actor()?.clone();
    let prefs = a11y::get(ctx.pool(), &actor).await?;
    let mut out = json!({ "prefs": prefs, "voice": voice(ctx, &actor).await? });
    if !actor.is_student() {
        let languages: Vec<Value> =
            LANGUAGES.iter().map(|l| json!({ "code": l.code, "name": l.endonym, "rtl": l.rtl })).collect();
        out["languages"] = json!(languages);
        out["translate"] = json!({ "available": translate_available(ctx, &actor).await? });
        out["voiceTyping"] = voice_typing(ctx, &actor, prefs.voice_typing).await?;
    }
    Ok(out)
}
