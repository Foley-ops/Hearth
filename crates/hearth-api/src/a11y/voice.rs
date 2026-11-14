//! Voice typing for adults (`a11y.voiceType`, AI_INTEGRATION §5.8, ADR-155): speak into a text
//! box instead of typing. The browser records 16 kHz mono PCM16 WAV (ADR-146), at most a minute;
//! it is held in memory for the call and never stored, and whisper.cpp turns it into text on this
//! machine. The words go back to the text box; nothing else is written.
//!
//! - On only when the guardian turned the `voice_typing` feature on (the gateway's policy, logged)
//!   and this person turned voice typing on for themselves.
//! - **Never off the machine.** Words dictated into a note are sensitive (D3), so a note's
//!   recording is a D3 call; every engine Hearth ships is local, and a speech engine that isn't
//!   local is refused before it hears anything.

use std::time::{Duration, Instant};

use hearth_core::a11y;
use hearth_core::ai::features::lookup;
use hearth_core::ai::policy::Requester;
use hearth_core::ai::speech::{Stt, SttCall, SttOptions};
use hearth_core::ai::{DataClass, Locality};
use hearth_core::{CoreError, CoreResult};
use serde::{Deserialize, Serialize};

use crate::Ctx;
use crate::ai_features::audio::{DICTATION_MAX_MS, from_base64};

pub const KEY: &str = "voice_typing";
/// How long the engine may take on one clip.
pub const DEADLINE: Duration = Duration::from_secs(60);
/// Where the words go: a note (sensitive, D3), a comment, a message, or another text box.
pub const FIELDS: &[&str] = &["note", "comment", "message", "other"];

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VoiceReq {
    pub audio_base64: String,
    pub field: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Typed {
    /// What was heard ("" when no words were heard).
    pub text: String,
}

/// Every speech-to-text engine voice typing may use runs on this machine.
pub fn is_local(stt: std::sync::Arc<dyn Stt>) -> bool {
    stt.locality() == Locality::Local
}

/// `a11y.voiceType`.
pub async fn voice_type(ctx: &Ctx, req: &VoiceReq) -> CoreResult<Typed> {
    let actor = ctx.actor()?.clone();
    actor.require_adult()?;
    if !FIELDS.contains(&req.field.as_str()) {
        return Err(CoreError::invalid("field", "Choose where the words go"));
    }
    let pool = ctx.pool();
    if !a11y::get(pool, &actor).await?.voice_typing {
        return Err(CoreError::Unavailable(
            "Voice typing is off for you. Turn it on in Settings → Accessibility.".into(),
        ));
    }
    let class = if req.field == "note" { DataClass::D3 } else { DataClass::D2 };
    // A future engine that isn't on this machine never hears a guardian's voice.
    if let Some(stt) = ctx.app.ai.speech().stt_for(pool, &actor.household_id).await
        && !is_local(stt)
    {
        return Err(CoreError::Unavailable("Voice typing works only with speech-to-text on this computer.".into()));
    }
    // The recording is checked in code (length, WAV, duration, silence) before the engine runs.
    let audio = from_base64(&req.audio_base64, "audioBase64", DICTATION_MAX_MS)?;
    let spec = lookup(KEY).ok_or_else(|| CoreError::Internal("voice_typing isn't registered".into()))?;
    let call = SttCall {
        requester: Requester::User(actor),
        feature: spec,
        class,
        subjects: vec![],
        audio,
        options: SttOptions::default(),
        deadline: Some(Instant::now() + DEADLINE),
    };
    let heard = ctx.app.ai.transcribe(call, None).await?;
    Ok(Typed { text: heard.transcript.text.trim().to_string() })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use async_trait::async_trait;
    use hearth_core::CoreError;
    use hearth_core::ai::speech::{Pcm16k, SpeechEngines, SpeechError, Transcript};
    use serde_json::{Value, json};

    use super::*;
    use crate::ai_features::testing::{AiKit, speech_b64, turn_off};

    const WAV: &str = "we-did-fractions.wav";
    const SAID: &str = "We did thirty minutes of fractions and an hour nature walk with June.";

    async fn kit() -> AiKit {
        let a = AiKit::new(KEY).await.with_speech();
        a.k.guardian("a11y.set", json!({ "voiceTyping": true })).await.unwrap();
        a
    }

    async fn speak(a: &AiKit, field: &str) -> CoreResult<Value> {
        a.k.guardian("a11y.voiceType", json!({ "audioBase64": speech_b64(WAV), "field": field })).await
    }

    async fn rows(a: &AiKit) -> Vec<(String, String, String, Option<String>)> {
        sqlx::query_as("SELECT feature_key, data_class, outcome, provider_id FROM ai_call_log ORDER BY rowid")
            .fetch_all(&a.k.app.pool)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn adults_hear_their_words_and_nothing_is_kept() {
        let a = kit().await;
        let before = a.count("attachment").await;
        assert_eq!(speak(&a, "comment").await.unwrap()["text"], SAID);
        assert_eq!(speak(&a, "note").await.unwrap()["text"], SAID);
        assert_eq!(a.stt().calls(), 2);
        assert_eq!(a.count("attachment").await, before, "the recording is never stored");
        let r = rows(&a).await;
        assert_eq!(r.len(), 2, "{r:?}");
        assert_eq!((r[0].0.as_str(), r[0].1.as_str(), r[0].2.as_str()), (KEY, "D2", "ok"));
        assert_eq!(r[1].1, "D3", "words for a note are sensitive");
        assert!(r.iter().all(|x| x.3.as_deref() == Some("speech:whisper.cpp")), "{r:?}");
        // The co-teacher too, once they turn it on for themselves.
        let co = |p| a.k.as_actor(&a.k.coteacher, "a11y.voiceType", p);
        let e = co(json!({ "audioBase64": speech_b64(WAV), "field": "other" })).await.unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(_)), "{e:?}");
        a.k.as_actor(&a.k.coteacher, "a11y.set", json!({ "voiceTyping": true })).await.unwrap();
        assert_eq!(co(json!({ "audioBase64": speech_b64(WAV), "field": "other" })).await.unwrap()["text"], SAID);
    }

    #[tokio::test]
    async fn students_are_forbidden() {
        let a = kit().await;
        for s in [&a.k.eli, &a.k.june] {
            let p = json!({ "audioBase64": speech_b64(WAV), "field": "other" });
            assert!(matches!(a.k.as_student(s, "a11y.voiceType", p).await, Err(CoreError::Forbidden(_))));
        }
        assert_eq!(a.stt().calls(), 0);
    }

    #[tokio::test]
    async fn off_or_not_preferred_never_listens() {
        let a = AiKit::new(KEY).await.with_speech();
        // Not preferred: no engine, no row.
        assert!(matches!(speak(&a, "comment").await, Err(CoreError::Unavailable(_))));
        assert!(rows(&a).await.is_empty());
        // Preferred but the household switch off: the gateway refuses and logs it.
        a.k.guardian("a11y.set", json!({ "voiceTyping": true })).await.unwrap();
        turn_off(&a.k.app, &a.k.guardian, KEY).await;
        assert!(matches!(speak(&a, "comment").await, Err(CoreError::Unavailable(_))));
        assert_eq!(a.outcomes().await, ["denied_feature_off"]);
        assert_eq!(a.stt().calls(), 0);
        let g = a.k.guardian("a11y.get", json!({})).await.unwrap();
        assert_eq!(
            (g["voiceTyping"]["featureOn"].as_bool(), g["voiceTyping"]["available"].as_bool()),
            (Some(false), Some(false))
        );
        // A bad field or recording is refused before anything runs.
        let e = a.k.guardian("a11y.voiceType", json!({ "audioBase64": "AAAA", "field": "essay" })).await.unwrap_err();
        assert!(matches!(e, CoreError::Invalid { ref field, .. } if field == "field"), "{e:?}");
        assert!(
            a.k.guardian("a11y.voiceType", json!({ "audioBase64": "AAAA", "field": "x", "mime": "audio/wav" }))
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn speech_not_set_up_says_so() {
        let a = AiKit::new(KEY).await;
        a.k.guardian("a11y.set", json!({ "voiceTyping": true })).await.unwrap();
        let g = a.k.guardian("a11y.get", json!({})).await.unwrap();
        assert_eq!(
            g["voiceTyping"],
            json!({ "featureOn": true, "speechReady": false, "available": false, "on": false })
        );
        assert!(matches!(speak(&a, "comment").await, Err(CoreError::Unavailable(_))));
        assert_eq!(a.outcomes().await, ["denied_no_speech"]);
    }

    /// A speech engine that isn't on this machine.
    struct CloudStt;

    #[async_trait]
    impl Stt for CloudStt {
        fn engine(&self) -> &'static str {
            "cloud"
        }
        fn model(&self) -> String {
            "cloud".into()
        }
        fn locality(&self) -> Locality {
            Locality::Cloud
        }
        async fn transcribe(
            &self,
            _: &Pcm16k,
            _: &SttOptions,
            _: tokio::time::Instant,
        ) -> Result<Transcript, SpeechError> {
            panic!("a cloud engine must never hear voice typing")
        }
    }

    #[tokio::test]
    async fn a_non_local_engine_is_refused() {
        let a = kit().await;
        let local = a.k.app.ai.speech().stt_for(&a.k.app.pool, &a.k.guardian.household_id).await.unwrap();
        assert!(is_local(local), "every engine Hearth ships is local");
        a.k.app.ai.set_speech(Arc::new(SpeechEngines::fake(Some(Arc::new(CloudStt)), None)));
        assert!(matches!(speak(&a, "note").await, Err(CoreError::Unavailable(_))));
        assert!(matches!(speak(&a, "comment").await, Err(CoreError::Unavailable(_))));
        let g = a.k.guardian("a11y.get", json!({})).await.unwrap();
        assert_eq!(g["voiceTyping"]["speechReady"], false);
    }
}
