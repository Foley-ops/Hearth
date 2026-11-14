//! S348 · Narration transcription (`narration_transcription`, D2, adult, engine-only):
//! "Transcribe (AI)" under a student's recording on the review page. Speech-to-text on this Hearth
//! (whisper.cpp, ADR-146) turns one recording of turned-in work, or of a reading narration, into
//! text for the guardian to read. No chat model sees it: the answer is the engine's alone
//! (`features::ENGINE_ONLY`), so the recording and its words never leave the machine.
//!
//! The server can't decode the stored recording (WebM/Opus or MP4/AAC), so the adult's browser
//! converts the attachment it already plays into 16 kHz WAV and sends that with the request. That
//! audio is trusted like the rest of an adult's request; `documentExtra.audioSha256` names exactly
//! what was heard. It is held in memory for the run and never stored.
//!
//! The words become one pending `documents` draft of kind `transcription` (as handwriting,
//! ADR-135), linked to the work or reading entry, the recording, the student and the course, with
//! paragraphs split by code at pauses of 1.5 s or more. Accepting it writes nothing: it never edits
//! the child's work, adds a comment or sets a grade.

use std::sync::LazyLock;

use async_trait::async_trait;
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{self, FeatureSpec};
use hearth_core::ai::speech::{Heard, Segment, SttOptions};
use hearth_core::{CoreError, CoreResult, attachments, books, household, students, submissions, time};
use serde::Deserialize;
use serde_json::{Value, json};

use super::audio::{self, NARRATION_MAX_MS};
use super::handwriting::KIND;
use super::{AiFeature, Context, Refs, SpeechAudio};
use crate::Ctx;
use crate::commands::proposals::Proposal;
use crate::registry::parse;

pub struct NarrationTranscription;

static SPEC: LazyLock<&'static FeatureSpec> =
    LazyLock::new(|| features::lookup("narration_transcription").expect("narration_transcription is in FEATURES"));

/// A pause this long between two stretches of speech starts a new paragraph.
pub const PARAGRAPH_GAP_MS: u64 = 1500;
/// The engine's name in the draft's `meta`.
const ENGINE: &str = "whisper.cpp";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Req {
    /// A recording of one of the household's turned-in submissions or reading entries.
    attachment_id: String,
    /// That recording as 16 kHz WAV, converted by the browser (ADR-146).
    audio: String,
}

/// The words heard, as paragraphs: segments joined with spaces, and a blank line where the pause
/// between two segments is [`PARAGRAPH_GAP_MS`] or more.
pub fn paragraphs(segments: &[Segment]) -> String {
    let mut out = String::new();
    let mut last_end: Option<u64> = None;
    for s in segments {
        let text = s.text.trim();
        if text.is_empty() {
            continue;
        }
        match last_end {
            None => {}
            Some(end) if s.from_ms.saturating_sub(end) >= PARAGRAPH_GAP_MS => out.push_str("\n\n"),
            Some(_) => out.push(' '),
        }
        out.push_str(text);
        last_end = Some(s.to_ms);
    }
    out
}

/// A first name, for the engine's vocabulary (it stays on this machine).
fn first_name(display_name: &str) -> String {
    display_name.split_whitespace().next().unwrap_or_default().to_string()
}

#[async_trait]
impl AiFeature for NarrationTranscription {
    fn spec(&self) -> &'static FeatureSpec {
        *SPEC
    }

    fn listens(&self) -> bool {
        true
    }

    fn asks_model(&self) -> bool {
        false
    }

    async fn context(&self, ctx: &Ctx, input: Value) -> CoreResult<Context> {
        let req: Req = parse(input)?;
        let actor = ctx.actor()?;
        let pool = ctx.pool();
        // Household-scoped: another household's recording is NotFound before anything is read.
        let a = attachments::get(pool, actor, &req.attachment_id).await?;
        // Whose recording, of what. A note's file (sensitive), a textbook's or an assessment's is
        // never transcribed.
        let (student_id, vocabulary, title, link) = match a.owner_type.as_str() {
            "submission" => {
                let d = submissions::get(pool, actor, &a.owner_id).await?;
                if d.submission.status == "draft" {
                    return Err(CoreError::invalid("attachmentId", "This work hasn't been turned in yet"));
                }
                if !a.mime.starts_with("audio/") {
                    return Err(CoreError::invalid("attachmentId", "That file isn't a recording"));
                }
                // Recording n of the work, counted as the review page lists them.
                let n = attachments::list(pool, actor, "submission", &d.submission.id)
                    .await?
                    .iter()
                    .filter(|x| x.mime.starts_with("audio/"))
                    .position(|x| x.id == a.id)
                    .map_or(1, |i| i + 1);
                let title = format!("Transcription: {} (recording {n})", d.assignment.row.title.trim());
                let link = json!({
                    "courseId": d.assignment.row.course_id,
                    "submissionId": d.submission.id,
                });
                (d.submission.student_id.clone(), vec![d.assignment.course_title.trim().to_string()], title, link)
            }
            "reading_entry" => {
                // Any status: the story card records while the book is being read.
                let e = books::reading::get_entry(pool, actor, &a.owner_id).await?;
                if !a.mime.starts_with("audio/") {
                    return Err(CoreError::invalid("attachmentId", "That file isn't a recording"));
                }
                let book = books::get(pool, &actor.household_id, &e.book_id).await?;
                let tz = household::get(pool, &actor.household_id).await?.tz();
                let day = time::parse_iso(&a.created_at)
                    .map(|at| time::local_date(at, tz).format("%B %-d, %Y").to_string())
                    .unwrap_or_default();
                let title = format!("Transcription: {} narration ({day})", book.title.trim());
                let mut vocab = vec![book.title.trim().to_string()];
                vocab.extend(book.authors.iter().map(|x| x.trim().to_string()));
                (e.student_id.clone(), vocab, title, json!({ "readingEntryId": e.id }))
            }
            _ => {
                return Err(CoreError::invalid(
                    "attachmentId",
                    "Hearth transcribes recordings of turned-in work and reading narrations",
                ));
            }
        };
        let pcm = audio::from_base64(&req.audio, "audio", NARRATION_MAX_MS)?;

        // Words to spell right, on this machine only: the student's first name and the course or
        // book. An English-only model is told "en" by the engine.
        let student = students::get_in(pool, actor, &student_id).await?;
        let mut vocabulary: Vec<String> =
            std::iter::once(first_name(&student.display_name)).chain(vocabulary).filter(|w| !w.is_empty()).collect();
        vocabulary.dedup();
        let mut extra = json!({
            "kind": KIND,
            "title": title,
            "studentIds": [student_id],
            "attachmentId": a.id,
            // Exactly what was heard: the browser converted the recording (ADR-148).
            "audioSha256": pcm.sha256(),
        });
        for (k, v) in link.as_object().into_iter().flatten() {
            extra[k] = v.clone();
        }
        let options = SttOptions { language: None, vocabulary };
        Ok(Context::new(json!({}), DataClass::D2, vec![student_id], Refs::default())
            .with_audio(SpeechAudio { pcm, options })
            .with_keep(json!({ "documentExtra": extra })))
    }

    /// The words heard, as paragraphs by code. Nothing heard is the run's error: no draft.
    fn heard(&self, c: &mut Context, h: &Heard) -> CoreResult<()> {
        let text = paragraphs(&h.transcript.segments);
        if text.trim().is_empty() {
            return Err(CoreError::invalid("text", "Hearth couldn't make out any words in this recording"));
        }
        c.keep["text"] = json!(text);
        c.keep["seconds"] = json!((h.transcript.audio_ms + 500) / 1000);
        Ok(())
    }

    /// One document: the paragraphs code made from the words heard (the run's `{"text"}` is the
    /// same words), titled and linked by code.
    async fn drafts(&self, _ctx: &Ctx, c: &Context, _out: &Value) -> CoreResult<Vec<Proposal>> {
        let text = c.keep["text"]
            .as_str()
            .filter(|t| !t.trim().is_empty())
            .ok_or_else(|| CoreError::invalid("text", "Hearth couldn't make out any words in this recording"))?;
        let link = &c.keep["documentExtra"];
        let title = link["title"].as_str().unwrap_or("Transcription");
        let mut p = Proposal::document(KIND, title, text, link.clone());
        p.meta = json!({ "seconds": c.keep["seconds"], "engine": ENGINE });
        Ok(vec![p])
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hearth_core::ai::speech::mock::FakeStt;
    use hearth_core::ai::speech::{SpeechEngines, wav};
    use hearth_core::auth::Actor;

    use super::*;
    use crate::ai_features::testing::{AiKit, speech_b64, speech_fixtures, turn_off, turn_on, wait_started};
    use crate::commands::proposals::INBOX;
    use crate::testkit::Kit;

    const RIVER: &str = "narration-river.wav";
    const RIVER_TEXT: &str = "The river was fast after the rain. We saw a heron on the bank. It flew away.";
    const WEBM: &[u8] = include_bytes!("../../../../fixtures/uploads/tiny.webm");
    const PNG: &[u8] = include_bytes!("../../../../fixtures/uploads/tiny.png");

    fn river_seconds() -> u64 {
        let bytes = std::fs::read(speech_fixtures().join(RIVER)).unwrap();
        let ms = wav::to_speech_input(&wav::read(&bytes, "audio").unwrap()).duration_ms();
        (ms + 500) / 1000
    }

    fn river_sha() -> String {
        let bytes = std::fs::read(speech_fixtures().join(RIVER)).unwrap();
        wav::to_speech_input(&wav::read(&bytes, "audio").unwrap()).sha256()
    }

    async fn attach(a: &AiKit, who: &Actor, owner_type: &str, owner: &str, bytes: &[u8], mime: &str) -> String {
        let blobs = a.k.app.blobs_for(&a.k.guardian.household_id);
        attachments::create(&a.k.app.pool, &blobs, who, owner_type, owner, bytes, Some(mime), Some("rec"))
            .await
            .unwrap()
            .id
    }

    /// Eli's narration "The river" in the kit's course with `files` attached by Eli and, when
    /// `turn_in`, turned in. Returns (submission, the files' ids in order).
    async fn narration(a: &AiKit, files: &[(&[u8], &str)], turn_in: bool) -> (String, Vec<String>) {
        let r = a.k.guardian(
            "assignment.create",
            json!({
                "courseId": a.k.course,
                "studentId": a.k.eli,
                "title": "Narration: The river",
                "answerMode": "typed",
                "gradingMode": "parent",
                "pointsPossible": 10.0,
            }),
        );
        let assignment = r.await.unwrap()["id"].as_str().unwrap().to_string();
        let d = a.k.as_student(&a.k.eli, "submission.getOrCreateDraft", json!({ "assignmentId": assignment }));
        let sub = d.await.unwrap()["id"].as_str().unwrap().to_string();
        let eli = a.k.student_actor(&a.k.eli);
        let mut ids = vec![];
        for (bytes, mime) in files {
            ids.push(attach(a, &eli, "submission", &sub, bytes, mime).await);
        }
        if turn_in {
            a.k.as_student(&a.k.eli, "submission.submit", json!({ "id": sub })).await.unwrap();
        }
        (sub, ids)
    }

    fn input(id: &str) -> Value {
        json!({ "attachmentId": id, "audio": speech_b64(RIVER) })
    }

    async fn work_state(a: &AiKit, sub: &str) -> (Vec<(&'static str, String)>, Value, Value, Value) {
        let d = a.k.guardian("submission.get", json!({ "id": sub })).await.unwrap();
        let comments = a.k.guardian("comment.list", json!({ "targetType": "submission", "targetId": sub }));
        (a.live_counts().await, d["textBody"].clone(), d["status"].clone(), comments.await.unwrap())
    }

    /// N1: a recording on turned-in work lands in the drafts inbox as one pending transcription
    /// document, heard on this Hearth with no chat model; nothing changes before or after accept.
    #[tokio::test]
    async fn narration_lands_in_drafts_inbox() {
        let a = AiKit::new("narration_transcription").await.with_speech();
        let (sub, files) = narration(&a, &[(PNG, "image/png"), (WEBM, "audio/webm")], true).await;
        let before = work_state(&a, &sub).await;

        let out = a.run(&a.k.guardian, "narration_transcription", input(&files[1])).await.unwrap();
        let drafts = a.pending("narration_transcription").await;
        assert_eq!(drafts.len(), 1, "{drafts:#?}");
        let d = &drafts[0];
        assert_eq!(out["draftIds"], json!([d["id"]]));
        assert_eq!(out["summary"], "Transcription: Narration: The river (recording 1)");
        assert_eq!((d["targetType"].as_str(), d["payload"]["op"].as_str()), (Some("documents"), Some("create")));
        assert_eq!(
            d["payload"]["data"],
            json!({
                "kind": "transcription",
                "title": "Transcription: Narration: The river (recording 1)",
                "body": RIVER_TEXT,
                "studentIds": [a.k.eli],
                "courseId": a.k.course,
                "submissionId": sub,
                "attachmentId": files[1],
                "audioSha256": river_sha(),
            })
        );
        assert_eq!(d["payload"]["meta"], json!({ "seconds": river_seconds(), "engine": "whisper.cpp" }));
        assert_eq!((d["providerId"].as_str(), d["model"].as_str()), (Some("speech:whisper.cpp"), Some("fake-stt")));
        assert_eq!(d["promptVersion"], Value::Null);
        assert!(a.requests().is_empty(), "no chat model was asked");
        // The vocabulary stays here: the first name and the course.
        let seen = a.stt().seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].1.vocabulary, ["Eli", "Math 5"]);

        assert_eq!(a.outcomes().await, ["ok"]);
        let (class, local, audio_ms, provider): (String, bool, Option<i64>, String) = sqlx::query_as(
            "SELECT data_class, provider_local, audio_ms, provider_id FROM ai_call_log WHERE feature_key='narration_transcription'",
        )
        .fetch_one(&a.k.app.pool)
        .await
        .unwrap();
        assert_eq!((class.as_str(), local, provider.as_str()), ("D2", true, "speech:whisper.cpp"));
        assert!(audio_ms.is_some_and(|ms| ms > 5000), "{audio_ms:?}");

        assert_eq!(work_state(&a, &sub).await, before, "a pending draft changes nothing");
        let r = a.k.guardian("draft.accept", json!({ "id": d["id"] })).await.unwrap();
        assert_eq!(r["draft"]["status"], "accepted");
        assert_eq!(r["result"], Value::Null);
        assert_eq!(work_state(&a, &sub).await, before, "accepting writes nothing");
    }

    /// N2: only recordings of turned-in work (or reading narrations) are heard, and the audio is
    /// checked in code first. Every refusal comes before the engine: no call, no draft, no log row.
    #[tokio::test]
    async fn narration_only_reads_turned_in_recordings() {
        let a = AiKit::new("narration_transcription").await.with_speech();
        let (_, files) = narration(&a, &[(PNG, "image/png"), (WEBM, "audio/webm")], true).await;
        let (_, draft) = narration(&a, &[(WEBM, "audio/webm")], false).await;
        let book = attach(&a, &a.k.guardian, "textbook", &a.k.eli_textbook, WEBM, "audio/webm").await;
        let note = a.k.guardian("note.create", json!({ "studentId": a.k.eli, "body": "private" })).await.unwrap();
        let note_rec = attach(&a, &a.k.guardian, "note", note["id"].as_str().unwrap(), WEBM, "audio/webm").await;

        let silent = wav::encode(&vec![0i16; 32_000], 16_000, 1);
        let long: Vec<i16> = (0..6 * 60 * 16_000).map(|i| if (i / 20) % 2 == 0 { 8000 } else { -8000 }).collect();
        let b64 = |b: &[u8]| {
            use base64::Engine;
            base64::engine::general_purpose::STANDARD.encode(b)
        };
        let rec = &files[1];
        let cases = [
            (json!({ "attachmentId": files[0], "audio": speech_b64(RIVER) }), "attachmentId", "isn't a recording"),
            (json!({ "attachmentId": book, "audio": speech_b64(RIVER) }), "attachmentId", "reading narrations"),
            (json!({ "attachmentId": note_rec, "audio": speech_b64(RIVER) }), "attachmentId", "reading narrations"),
            (json!({ "attachmentId": draft[0], "audio": speech_b64(RIVER) }), "attachmentId", "hasn't been turned in"),
            (json!({ "attachmentId": rec, "audio": "not base64!" }), "audio", "could not be read"),
            (json!({ "attachmentId": rec, "audio": b64(WEBM) }), "audio", "16-bit PCM WAV"),
            (json!({ "attachmentId": rec, "audio": b64(&wav::encode(&long, 16_000, 1)) }), "audio", "5 minutes"),
            (json!({ "attachmentId": rec, "audio": b64(&silent) }), "audio", "couldn't hear anything"),
        ];
        for (input, field, words) in cases {
            let e = a.run(&a.k.guardian, "narration_transcription", input.clone()).await.unwrap_err();
            assert!(
                matches!(&e, CoreError::Invalid { field: f, message } if f == field && message.contains(words)),
                "{words}: {e:?}"
            );
        }
        let mut extra = input(rec);
        extra["mime"] = json!("audio/webm");
        let e = a.run(&a.k.guardian, "narration_transcription", extra).await.unwrap_err();
        assert!(matches!(e, CoreError::Invalid { .. }), "{e:?}");
        assert_eq!(a.stt().calls(), 0, "the engine heard nothing");
        assert_eq!(a.count("ai_draft").await, 0);
        assert!(a.outcomes().await.is_empty(), "input refusals write no log row");
    }

    /// N3: a reading-story recording by the student is a narration of that book.
    #[tokio::test]
    async fn narration_of_a_reading_story() {
        let a = AiKit::new("narration_transcription").await.with_speech();
        let eli = a.k.student_actor(&a.k.eli);
        let rec = attach(&a, &eli, "reading_entry", &a.k.eli_reading, WEBM, "audio/webm").await;
        a.run(&a.k.guardian, "narration_transcription", input(&rec)).await.unwrap();
        let d = &a.pending("narration_transcription").await[0];
        let data = &d["payload"]["data"];
        let created: String = sqlx::query_scalar("SELECT created_at FROM attachment WHERE id=?")
            .bind(&rec)
            .fetch_one(&a.k.app.pool)
            .await
            .unwrap();
        let tz = household::get(&a.k.app.pool, &a.k.guardian.household_id).await.unwrap().tz();
        let day = time::local_date(time::parse_iso(&created).unwrap(), tz).format("%B %-d, %Y").to_string();
        assert_eq!(data["title"], format!("Transcription: Treasure Island narration ({day})"));
        assert_eq!(data["readingEntryId"], json!(a.k.eli_reading));
        assert_eq!(data["studentIds"], json!([a.k.eli]));
        assert!(data.get("submissionId").is_none() && data.get("courseId").is_none(), "{data}");
        assert_eq!(a.stt().seen.lock().unwrap()[0].1.vocabulary, ["Eli", "Treasure Island"]);
    }

    /// N4: another household's recording is NotFound before anything is heard; a co-teacher may
    /// ask (an adult feature) and learns only that a draft waits; a student never reaches it.
    #[tokio::test]
    async fn narration_refuses_another_household_and_students() {
        let mut a = AiKit::new("narration_transcription").await.with_speech();
        let (_, files) = narration(&a, &[(WEBM, "audio/webm")], true).await;
        let b = a.other_household("narration_transcription").await;
        let e = a.run(&b, "narration_transcription", input(&files[0])).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{e:?}");
        assert_eq!(a.stt().calls(), 0);
        assert_eq!(a.count("ai_draft").await, 0);

        let out = a.run(&a.k.coteacher, "narration_transcription", input(&files[0])).await.unwrap();
        assert_eq!(out, json!({ "status": "pending", "where": INBOX, "count": 1 }));
        let student = a.k.student_actor(&a.k.eli);
        let e = a.run(&student, "narration_transcription", input(&files[0])).await.unwrap_err();
        assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
        assert_eq!(a.stt().calls(), 1, "only the co-teacher's run was heard");
    }

    /// N5: with no speech engine the feature is hidden and refused (logged `denied_no_speech`);
    /// switched off it is refused as any feature is; with an engine ready it is offered even with
    /// no chat model set up at all (engine-only).
    #[tokio::test]
    async fn narration_without_speech_or_switched_off() {
        let listed = |v: &Value| {
            v["features"].as_array().unwrap().iter().find(|f| f["key"] == "narration_transcription").cloned()
        };
        let a = AiKit::new("narration_transcription").await;
        let (_, files) = narration(&a, &[(WEBM, "audio/webm")], true).await;
        a.k.app.ai.set_speech(Arc::new(SpeechEngines::none()));
        assert!(listed(&a.k.guardian("ai.features", json!({})).await.unwrap()).is_none());
        let e = a.run(&a.k.guardian, "narration_transcription", input(&files[0])).await.unwrap_err();
        assert!(matches!(&e, CoreError::Unavailable(m) if m.contains("isn't set up")), "{e:?}");
        assert_eq!(a.outcomes().await, ["denied_no_speech"]);

        turn_off(&a.k.app, &a.k.guardian, "narration_transcription").await;
        let e = a.run(&a.k.guardian, "narration_transcription", input(&files[0])).await.unwrap_err();
        assert!(matches!(&e, CoreError::Unavailable(m) if m.contains("turned off")), "{e:?}");
        assert_eq!(a.outcomes().await, ["denied_no_speech", "denied_feature_off"]);

        // No provider and no model at all: the engine alone answers.
        let k = Kit::new().await;
        turn_on(&k.app, &k.guardian, "narration_transcription", None).await;
        let stt = Arc::new(FakeStt::from_fixtures(&speech_fixtures()));
        k.app.ai.set_speech(Arc::new(SpeechEngines::fake(Some(stt), None)));
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_model").fetch_one(&k.app.pool).await.unwrap();
        assert_eq!(n, 0);
        let row = listed(&k.guardian("ai.features", json!({})).await.unwrap()).expect("offered");
        assert_eq!(
            row,
            json!({ "key": "narration_transcription", "label": "Narration transcription", "listen": true })
        );
    }

    /// N6: the recording is never kept: no new attachment or file, nothing left in the speech temp
    /// folder, a small draft with no audio in it, no words in the AI log; with a cloud model set up
    /// and allowed, still no chat request and a local log row.
    #[tokio::test]
    async fn audio_is_never_kept() {
        let a =
            AiKit::at("narration_transcription", "https://api.example.com/v1", Some(DataClass::D2)).await.with_speech();
        let (_, files) = narration(&a, &[(WEBM, "audio/webm")], true).await;
        // Every file Hearth keeps (blobs included) is under the data folder.
        let data_dir = a.k.app.data_dir.clone();
        let (attachments_before, files_before) = (a.count("attachment").await, walk(&data_dir));
        a.run(&a.k.guardian, "narration_transcription", input(&files[0])).await.unwrap();
        assert_eq!(a.count("attachment").await, attachments_before);
        assert_eq!(walk(&data_dir), files_before, "no file was written");
        assert_eq!(walk(&data_dir.join("speech").join("tmp")), 0);
        let d = &a.pending("narration_transcription").await[0];
        let stored = d["payload"].to_string();
        assert!(stored.len() < 4096, "{}", stored.len());
        assert!(d["payload"]["data"].get("audio").is_none() && !stored.contains("\"audio\""));
        assert!(a.requests().is_empty(), "the cloud model was never asked");
        let log = a.k.guardian("ai.log", json!({})).await.unwrap().to_string();
        assert!(!log.contains("heron") && !log.contains("river"), "the AI log keeps no words");
        let local: Vec<bool> =
            sqlx::query_scalar("SELECT provider_local FROM ai_call_log").fetch_all(&a.k.app.pool).await.unwrap();
        assert_eq!(local, [true]);
    }

    fn walk(d: &std::path::Path) -> usize {
        let Ok(rd) = std::fs::read_dir(d) else { return 0 };
        rd.flatten().map(|e| if e.path().is_dir() { walk(&e.path()) } else { 1 }).sum()
    }

    /// N7: nothing heard is the run's error, not an empty draft.
    #[tokio::test]
    async fn nothing_heard_is_an_error_not_a_draft() {
        let a = AiKit::new("narration_transcription").await.with_stt(FakeStt::new().on(""));
        let (_, files) = narration(&a, &[(WEBM, "audio/webm")], true).await;
        let e = a.run(&a.k.guardian, "narration_transcription", input(&files[0])).await.unwrap_err();
        assert!(e.to_string().contains("couldn't make out any words"), "{e}");
        assert_eq!(a.count("ai_draft").await, 0);
        assert_eq!(a.outcomes().await, ["ok"], "the engine answered; there was nothing to keep");
    }

    /// N8: Stop cancels the transcription: logged `cancelled`, no draft.
    #[tokio::test]
    async fn stop_cancels_the_transcription() {
        let a = AiKit::new("narration_transcription")
            .await
            .with_stt(FakeStt::from_fixtures(&speech_fixtures()).slow(Duration::from_secs(30)));
        let (_, files) = narration(&a, &[(WEBM, "audio/webm")], true).await;
        let started =
            a.k.guardian("ai.run", json!({ "feature": "narration_transcription", "input": input(&files[0]) }));
        let id = started.await.unwrap()["runId"].as_str().unwrap().to_string();
        wait_started(&a.k).await;
        a.k.guardian("ai.run.cancel", json!({ "runId": id })).await.unwrap();
        let e = a.follow(&a.k.guardian, &id).await.unwrap_err();
        assert!(matches!(e, CoreError::Conflict(ref m) if m == "Cancelled"), "{e:?}");
        assert_eq!(a.count("ai_draft").await, 0);
        assert_eq!(a.outcomes().await, ["cancelled"]);
    }

    #[test]
    fn paragraphs_split_at_long_pauses() {
        let seg = |from: u64, to: u64, t: &str| Segment { from_ms: from, to_ms: to, text: t.into() };
        let text = paragraphs(&[
            seg(0, 1000, "The river was fast."),
            seg(1400, 2500, " We saw a heron. "),
            seg(4000, 5000, "It flew away."),
            seg(5000, 5100, ""),
        ]);
        assert_eq!(text, "The river was fast. We saw a heron.\n\nIt flew away.");
        assert_eq!(paragraphs(&[]), "");
    }

    use std::sync::Arc;
}
