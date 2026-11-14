//! S346 · Speech-to-text service (the Check): WAV, whisper.cpp's arguments and output, temp files,
//! the gateway path (policy, AI log, deadline, Stop, one job at a time) and model downloads/imports.
//! No test runs a real engine or reaches the network; `real_whisper_transcribes_the_fixture` runs only
//! when a developer points it at a built whisper.cpp (docs/DEFERRED.md S346).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::mock::FakeStt;
use super::models::{self, FAKE_GGML_SHA256, FixtureSource};
use super::stt::{SpeechError, Stt, SttOptions, WhisperCli, clean};
use super::tmp::{TempFiles, sweep};
use super::wav::{self, Pcm16k, encode, read, speech_input, to_speech_input};
use super::{ModelSource, NoNetwork, SpeechEngines, SttCall};
use crate::CoreError;
use crate::ai::features::lookup;
use crate::ai::gateway::tests::{G, setup, turn_on};
use crate::ai::policy::{FeatureSetting, Requester, save_setting};
use crate::auth::{Actor, Role};
use crate::config::Config;
use crate::db::Pool;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/speech")
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(fixtures().join(name)).unwrap()
}

fn scratch() -> PathBuf {
    let d = std::env::temp_dir().join(format!("hearth-speech-{}", crate::ids::new_id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn engines_in(dir: &Path, hosted: bool, source: Arc<dyn ModelSource>) -> SpeechEngines {
    let mut c = Config::default();
    c.storage.data_dir = dir.to_string_lossy().to_string();
    c.server.hosted = hosted;
    SpeechEngines::from_config(&c, source)
}

fn fractions() -> Pcm16k {
    wav::speech_input(&fixture("we-did-fractions.wav"), "audio", 60_000).unwrap()
}

fn invalid_message(e: CoreError) -> (String, String) {
    match e {
        CoreError::Invalid { field, message } => (field, message),
        other => panic!("expected Invalid, got {other:?}"),
    }
}

// ---- 1–4 · WAV

#[test]
fn wav_reads_the_fixture() {
    let w = read(&fixture("we-did-fractions.wav"), "audio").unwrap();
    assert_eq!((w.rate, w.channels), (16_000, 1));
    let pcm = to_speech_input(&w);
    // The README says "about 4.4 s".
    assert!((3_960..=4_840).contains(&pcm.duration_ms()), "{}", pcm.duration_ms());
    assert!(!pcm.is_silent());

    // The cross-language contract: 4,000 samples of trunc(0.5·sin(2π·440·i/16000)·32767), ±1.
    let c = to_speech_input(&read(&fixture("contract-440hz.wav"), "audio").unwrap());
    assert_eq!(c.samples().len(), 4_000);
    for (i, s) in c.samples().iter().take(8).enumerate() {
        let x = 0.5 * (2.0 * std::f64::consts::PI * 440.0 * i as f64 / 16_000.0).sin();
        let want = (x.clamp(-1.0, 1.0) * 32767.0).trunc() as i32;
        assert!((i32::from(*s) - want).abs() <= 1, "sample {i}: {s} vs {want}");
    }
}

#[test]
fn wav_converts_rates_and_channels() {
    // 0.5 s of 44.1 kHz stereo: left 1000, right 3000.
    let frames = 22_050;
    let stereo: Vec<i16> = (0..frames).flat_map(|_| [1000i16, 3000]).collect();
    let pcm = to_speech_input(&read(&encode(&stereo, 44_100, 2), "audio").unwrap());
    let want = frames as f64 * 16_000.0 / 44_100.0;
    assert!((pcm.samples().len() as f64 - want).abs() <= 1.0, "{}", pcm.samples().len());
    assert!(pcm.samples().iter().all(|s| *s == 2000), "left and right averaged");

    // WAVE_FORMAT_EXTENSIBLE with the PCM subformat.
    let mut ext = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
    ext.extend_from_slice(&40u32.to_le_bytes());
    ext.extend_from_slice(&0xFFFEu16.to_le_bytes());
    ext.extend_from_slice(&1u16.to_le_bytes());
    ext.extend_from_slice(&16_000u32.to_le_bytes());
    ext.extend_from_slice(&32_000u32.to_le_bytes());
    ext.extend_from_slice(&2u16.to_le_bytes());
    ext.extend_from_slice(&16u16.to_le_bytes());
    ext.extend_from_slice(&22u16.to_le_bytes());
    ext.extend_from_slice(&16u16.to_le_bytes());
    ext.extend_from_slice(&4u32.to_le_bytes());
    ext.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71]);
    ext.extend_from_slice(b"LIST");
    ext.extend_from_slice(&3u32.to_le_bytes());
    ext.extend_from_slice(b"abc\0"); // an odd-size chunk and its pad byte
    ext.extend_from_slice(b"data");
    ext.extend_from_slice(&4u32.to_le_bytes());
    ext.extend_from_slice(&[0x10, 0, 0x20, 0]);
    let w = read(&ext, "audio").unwrap();
    assert_eq!((w.rate, w.channels, w.samples), (16_000, 1, vec![16, 32]));
}

#[test]
fn wav_refuses_what_it_cannot_read() {
    let good = encode(&[100; 16_000], 16_000, 1);
    let with = |at: usize, bytes: &[u8]| {
        let mut b = good.clone();
        b[at..at + bytes.len()].copy_from_slice(bytes);
        b
    };
    let unreadable = ("audio".to_string(), "Hearth reads 16-bit PCM WAV recordings".to_string());
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("float", with(20, &3u16.to_le_bytes())),
        ("8-bit", with(34, &8u16.to_le_bytes())),
        ("24-bit", with(34, &24u16.to_le_bytes())),
        ("truncated data", good[..good.len() - 10].to_vec()),
        ("webm", vec![0x1A, 0x45, 0xDF, 0xA3, 0x9F, 0x42, 0x86, 0x81, 0x01, 0x42, 0xF7, 0x81, 0x01, 0x42, 0xF2]),
        ("nothing", vec![]),
        ("96 kHz", with(24, &96_000u32.to_le_bytes())),
    ];
    for (what, bytes) in cases {
        assert_eq!(invalid_message(read(&bytes, "audio").unwrap_err()), unreadable, "{what}");
    }
    let empty = encode(&[500; 1_000], 16_000, 1);
    assert_eq!(invalid_message(speech_input(&empty, "audio", 60_000).unwrap_err()).1, "The recording is empty");
    let long = encode(&vec![500i16; 16 * 60_001], 16_000, 1);
    assert_eq!(
        invalid_message(speech_input(&long, "audio", 60_000).unwrap_err()).1,
        "Hearth transcribes recordings up to 1 minute long"
    );
    let two = encode(&vec![500i16; 16 * 2_000], 16_000, 1);
    assert_eq!(
        invalid_message(speech_input(&two, "audio", 1_500).unwrap_err()).1,
        "Hearth transcribes recordings up to 1 second long"
    );
    assert_eq!(
        invalid_message(speech_input(&two, "audio", 1_000).unwrap_err()).1,
        "Hearth transcribes recordings up to 1 second long"
    );
    let three = encode(&vec![500i16; 16 * 3_000], 16_000, 1);
    assert_eq!(
        invalid_message(speech_input(&three, "audio", 2_000).unwrap_err()).1,
        "Hearth transcribes recordings up to 2 seconds long"
    );
    assert!(speech_input(&long, "audio", 300_000).is_ok(), "a minute is fine under five");
    assert!(speech_input(&encode(&vec![500i16; 16 * 60_000], 16_000, 1), "audio", 60_000).is_ok(), "exactly 1 min");
    assert_eq!(
        invalid_message(speech_input(&encode(&[0; 16_000], 16_000, 1), "audio", 300_000).unwrap_err()).1,
        "Hearth couldn't hear anything in the recording"
    );
}

#[tokio::test]
async fn silence_never_reaches_the_engine() {
    let g = setup().await;
    turn_on(&g, "narration_transcription", None, None).await;
    let fake = Arc::new(FakeStt::new().on("never"));
    g.gw.set_speech(Arc::new(SpeechEngines::fake(Some(fake.clone()))));
    let err = speech_input(&encode(&[0; 32_000], 16_000, 1), "audio", 300_000).unwrap_err();
    assert_eq!(invalid_message(err).1, "Hearth couldn't hear anything in the recording");
    // The gateway refuses it too, however the audio was built: silent, or too short to be speech.
    let mut c = stt_call(guardian(&g), "narration_transcription", vec![]);
    c.audio = Pcm16k::from_samples(vec![0; 32_000]);
    let e = g.gw.transcribe(c, None).await.unwrap_err();
    assert_eq!(invalid_message(e), ("audio".into(), "Hearth couldn't hear anything in the recording".into()));
    let mut c = stt_call(guardian(&g), "narration_transcription", vec![]);
    c.audio = Pcm16k::from_samples(vec![5_000; 1_600]);
    let e = g.gw.transcribe(c, None).await.unwrap_err();
    assert_eq!(invalid_message(e).1, "The recording is empty");
    assert_eq!(fake.calls(), 0);
    assert_eq!(log_rows(&g.pool).await.len(), 0, "a refused recording is never an AI call");
}

// ---- 5–8 · whisper.cpp

fn cli(model: &str) -> WhisperCli {
    WhisperCli {
        bin: PathBuf::from("/opt/whisper/whisper-cli"),
        model: PathBuf::from(format!("/models/{model}")),
        threads: 4,
        tmp: PathBuf::from("/data/speech/tmp"),
    }
}

fn os(v: &[&str]) -> Vec<OsString> {
    v.iter().map(OsString::from).collect()
}

#[test]
fn whisper_args_are_exact() {
    let (wav, base) = (Path::new("/data/speech/tmp/a.wav"), Path::new("/data/speech/tmp/a"));
    let plain = SttOptions::default();
    assert_eq!(
        cli("ggml-base.en.bin").args(wav, base, &SttOptions { language: Some("fr".into()), ..plain.clone() }),
        os(&[
            "-m",
            "/models/ggml-base.en.bin",
            "-f",
            "/data/speech/tmp/a.wav",
            "-of",
            "/data/speech/tmp/a",
            "-oj",
            "-np",
            "-t",
            "4",
            "-l",
            "en"
        ]),
        "an English-only model always gets en"
    );
    let multi = cli("ggml-base.bin");
    assert_eq!(multi.args(wav, base, &plain)[11], OsString::from("auto"));
    assert_eq!(
        multi.args(wav, base, &SttOptions { language: Some("es".into()), ..plain.clone() })[11],
        OsString::from("es")
    );
    assert_eq!(
        multi.args(wav, base, &SttOptions { language: Some("e s; rm".into()), ..plain.clone() })[11],
        OsString::from("auto"),
        "a language is letters only"
    );
    let vocab =
        SttOptions { vocabulary: vec!["Eli".into(), " June ".into(), "".into(), "Life of Fred".into()], ..plain };
    let a = multi.args(wav, base, &vocab);
    assert_eq!(&a[12..], &os(&["--prompt", "Eli, June, Life of Fred"])[..]);
    // At most 200 characters, whole words only.
    let many = SttOptions { vocabulary: (0..40).map(|i| format!("Word{i:02}xxxxxxxx")).collect(), ..vocab };
    let p = multi.args(wav, base, &many)[13].to_string_lossy().to_string();
    assert!(p.chars().count() <= 200 && p.ends_with("xxxxxxxx"), "{p}");
    // No shell anywhere: the arguments are an array, and the program is never `sh`/`cmd`.
    let src = include_str!("stt.rs");
    assert!(!src.contains("\"sh\"") && !src.contains("\"cmd\"") && !src.contains("/C"));
}

#[test]
fn whisper_output_parses_and_cleans() {
    let json = std::fs::read_to_string(fixtures().join("whisper-out.json")).unwrap();
    let t = WhisperCli::parse_output(&json, 5_000).unwrap();
    assert_eq!(t.text, "We did thirty minutes of fractions and an hour nature walk with June.");
    assert_eq!(t.segments.len(), 2, "the blank segment is dropped");
    assert_eq!((t.segments[1].from_ms, t.segments[1].to_ms), (2240, 4400));
    assert_eq!((t.language.as_deref(), t.audio_ms), (Some("en"), 5_000));
    assert!(matches!(WhisperCli::parse_output("not json", 1), Err(SpeechError::Failed(_))));
    assert!(matches!(WhisperCli::parse_output("{\"result\":{}}", 1), Err(SpeechError::Failed(_))));
    assert_eq!(clean(" [MUSIC] Hello (music) there [ Silence ] (Inaudible) friend "), "Hello there friend");
    assert_eq!(clean("Three (3) apples"), "Three (3) apples", "ordinary brackets stay");
}

#[tokio::test]
async fn whisper_missing_program_or_model() {
    let dir = scratch();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let missing = WhisperCli { bin: dir.join("nope.exe"), model: dir.join("m.bin"), threads: 1, tmp: dir.join("tmp") };
    let e = missing.transcribe(&fractions(), &SttOptions::default(), deadline).await.unwrap_err();
    assert!(matches!(e, SpeechError::NotInstalled(ref w) if w == "whisper-cli"), "{e:?}");
    assert_eq!(e.outcome(), "denied_no_speech");
    let bin = dir.join("whisper-cli.exe");
    std::fs::write(&bin, b"not a program").unwrap();
    let no_model = WhisperCli { bin, ..missing };
    let e = no_model.transcribe(&fractions(), &SttOptions::default(), deadline).await.unwrap_err();
    assert!(matches!(e, SpeechError::NotInstalled(ref w) if w == "m.bin"), "{e:?}");
    assert!(!dir.join("tmp").exists(), "nothing written before the engine can run");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn temp_audio_is_always_deleted() {
    let dir = scratch();
    let tmp = dir.join("speech").join("tmp");
    let written = {
        let mut t = TempFiles::new(&tmp).unwrap();
        let (a, b) = (t.file("wav"), t.file("json"));
        std::fs::write(&a, b"x").unwrap();
        std::fs::write(&b, b"y").unwrap();
        assert_eq!(t.base().with_extension("wav"), a);
        vec![a, b]
    };
    assert!(written.iter().all(|f| !f.exists()), "deleted on drop");
    // A panic in scope.
    let t2 = tmp.clone();
    let panicked = std::panic::catch_unwind(move || {
        let mut t = TempFiles::new(&t2).unwrap();
        std::fs::write(t.file("wav"), b"x").unwrap();
        panic!("mid-job");
    });
    assert!(panicked.is_err());
    // A job stopped mid-way (its future dropped, as Stop does).
    let t3 = tmp.clone();
    let job = tokio::spawn(async move {
        let mut t = TempFiles::new(&t3).unwrap();
        std::fs::write(t.file("wav"), b"x").unwrap();
        tokio::time::sleep(Duration::from_secs(30)).await;
        drop(t);
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    job.abort();
    let _ = job.await;
    assert_eq!(std::fs::read_dir(&tmp).unwrap().count(), 0, "every path leaves the folder empty");
    // Leftovers from a crash go at start-up.
    std::fs::write(tmp.join("old.wav"), b"x").unwrap();
    std::fs::write(tmp.join("old.json"), b"x").unwrap();
    assert_eq!(sweep(&tmp), 2);
    let e = engines_in(&dir, false, Arc::new(NoNetwork));
    assert_eq!(e.tmp_dir, tmp, "under <data_dir>/speech/tmp, never the OS temp dir");
    std::fs::write(tmp.join("again.wav"), b"x").unwrap();
    e.sweep_tmp();
    assert_eq!(std::fs::read_dir(&tmp).unwrap().count(), 0);
    let _ = std::fs::remove_dir_all(dir);
}

// ---- 9–11 · the gateway path

type LogRow = (String, String, Option<String>, Option<String>, Option<i64>, Option<String>, Option<i64>, Option<i64>);

async fn log_rows(pool: &Pool) -> Vec<LogRow> {
    sqlx::query_as(
        "SELECT outcome, data_class, provider_id, provider_label, provider_local, model, audio_ms, tokens_in
         FROM ai_call_log ORDER BY rowid",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

async fn outcomes(pool: &Pool) -> Vec<String> {
    log_rows(pool).await.into_iter().map(|r| r.0).collect()
}

fn stt_call(requester: Requester, feature: &str, subjects: Vec<String>) -> SttCall {
    SttCall {
        requester,
        feature: lookup(feature).unwrap(),
        class: crate::ai::DataClass::D0,
        subjects,
        audio: fractions(),
        options: SttOptions::default(),
        deadline: None,
    }
}

fn guardian(g: &G) -> Requester {
    Requester::User(g.actor.clone())
}

fn student(g: &G, id: &str) -> Requester {
    Requester::User(Actor { role: Role::Student, student_id: Some(id.to_string()), ..g.actor.clone() })
}

async fn with_fixtures(g: &G) -> Arc<FakeStt> {
    let fake = Arc::new(FakeStt::from_fixtures(&fixtures()));
    g.gw.set_speech(Arc::new(SpeechEngines::fake(Some(fake.clone()))));
    fake
}

#[tokio::test]
async fn transcribe_logs_one_local_row() {
    let g = setup().await;
    turn_on(&g, "narration_transcription", None, None).await;
    let fake = with_fixtures(&g).await;
    let heard = g.gw.transcribe(stt_call(guardian(&g), "narration_transcription", vec![g.eli.clone()]), None).await;
    let heard = heard.unwrap();
    assert_eq!(heard.transcript.text, "We did thirty minutes of fractions and an hour nature walk with June.");
    assert_eq!(
        (heard.provenance.provider_id.as_str(), heard.provenance.model.as_str()),
        ("speech:whisper.cpp", "fake-stt")
    );
    assert_eq!(heard.provenance.prompt_version, None);
    assert_eq!(fake.calls(), 1);
    let rows = log_rows(&g.pool).await;
    assert_eq!(rows.len(), 1);
    let (outcome, class, provider, label, local, model, audio_ms, tokens) = rows[0].clone();
    assert_eq!(
        (outcome.as_str(), class.as_str(), provider.as_deref(), label.as_deref(), local, model.as_deref(), tokens),
        ("ok", "D2", Some("speech:whisper.cpp"), Some("whisper.cpp on this Hearth"), Some(1), Some("fake-stt"), None)
    );
    let ms = audio_ms.unwrap();
    assert!((3_960..=4_840).contains(&ms), "{ms}");
    // The AI log as Settings shows it.
    let list = crate::ai::ledger::list(&g.pool, &g.actor, &Default::default()).await.unwrap();
    assert_eq!(
        (list[0].audio_ms, list[0].provider.as_deref(), list[0].local),
        (Some(ms), Some("whisper.cpp on this Hearth"), Some(true))
    );
    // The same recording gives the same provenance hash; another recording doesn't.
    let again = g.gw.transcribe(stt_call(guardian(&g), "narration_transcription", vec![]), None).await.unwrap();
    assert_eq!(again.provenance.input_hash, heard.provenance.input_hash);
    let mut other = stt_call(guardian(&g), "narration_transcription", vec![]);
    other.audio = wav::speech_input(&fixture("narration-river.wav"), "audio", 60_000).unwrap();
    let river = g.gw.transcribe(other, None).await.unwrap();
    assert_ne!(river.provenance.input_hash, heard.provenance.input_hash);
    assert!(river.transcript.text.contains("heron"));
}

#[tokio::test]
async fn transcribe_follows_policy() {
    let g = setup().await;
    let june: String =
        sqlx::query_scalar("SELECT id FROM student WHERE display_name='June'").fetch_one(&g.pool).await.unwrap();
    let call = |r: Requester, f: &str, s: Vec<String>| g.gw.transcribe(stt_call(r, f, s), None);

    // Off → denied_feature_off (and the engine isn't even looked up).
    let e = call(guardian(&g), "narration_transcription", vec![]).await.unwrap_err();
    assert!(matches!(e, CoreError::Unavailable(_)), "{e:?}");
    // On, no engine → denied_no_speech.
    turn_on(&g, "narration_transcription", None, None).await;
    let e = call(guardian(&g), "narration_transcription", vec![]).await.unwrap_err();
    assert!(matches!(e, CoreError::Unavailable(ref m) if m.contains("Settings → AI → Providers")), "{e:?}");
    // A student whose switch is off learns nothing about the engine: denied_student_off, Forbidden.
    // (`dictation` doesn't ship until S352, so the household switch is saved directly, as
    // `settings::set_feature` would refuse it.)
    let on = FeatureSetting { enabled: true, ..Default::default() };
    save_setting(&g.pool, &g.actor, "dictation", &on).await.unwrap();
    let e = call(student(&g, &g.eli), "dictation", vec![g.eli.clone()]).await.unwrap_err();
    assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
    // Engines from here on.
    let fake = with_fixtures(&g).await;
    let e = call(student(&g, &g.eli), "dictation", vec![g.eli.clone()]).await.unwrap_err();
    assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
    // On for Eli (a raw row: `set_student` refuses a helper that doesn't ship yet).
    sqlx::query("INSERT INTO ai_student_setting (student_id, feature_key, enabled) VALUES (?, 'dictation', 1)")
        .bind(&g.eli)
        .execute(&g.pool)
        .await
        .unwrap();
    let e = call(student(&g, &g.eli), "dictation", vec![june.clone()]).await.unwrap_err();
    assert!(matches!(e, CoreError::Forbidden(_)), "a sibling's recording: {e:?}");
    let ok = call(student(&g, &g.eli), "dictation", vec![g.eli.clone()]).await.unwrap();
    assert!(ok.transcript.text.contains("fractions"));
    // An adult asking for a student feature.
    let e = call(guardian(&g), "dictation", vec![g.eli.clone()]).await.unwrap_err();
    assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
    // A student asking for an adult feature.
    let e = call(student(&g, &g.eli), "narration_transcription", vec![g.eli.clone()]).await.unwrap_err();
    assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
    assert_eq!(fake.calls(), 1, "only the allowed call reached the engine");
    assert_eq!(
        outcomes(&g.pool).await,
        [
            "denied_feature_off",
            "denied_no_speech",
            "denied_student_off",
            "denied_student_off",
            "denied_not_own_work",
            "ok",
            "denied_wrong_audience",
            "denied_wrong_audience"
        ]
    );
    // A feature that doesn't listen is a programming error, never a log row.
    let e = call(guardian(&g), "rubric", vec![]).await.unwrap_err();
    assert!(matches!(e, CoreError::Internal(_)), "{e:?}");
    assert_eq!(outcomes(&g.pool).await.len(), 8);
    // Every refused row names no engine; the ok row does.
    let rows = log_rows(&g.pool).await;
    assert!(rows.iter().all(|r| (r.0 == "ok") == r.2.is_some()));
    // A failing engine → speech_failed.
    g.gw.set_speech(Arc::new(SpeechEngines::fake(Some(Arc::new(FakeStt::new().failing("exit 3"))))));
    let e = call(guardian(&g), "narration_transcription", vec![]).await.unwrap_err();
    assert!(
        matches!(e, CoreError::Unavailable(ref m) if !m.contains("exit 3")),
        "engine detail stays in the server log: {e:?}"
    );
    assert_eq!(outcomes(&g.pool).await.last().unwrap(), "speech_failed");
}

#[tokio::test]
async fn transcribe_timeout_and_cancel() {
    let g = setup().await;
    turn_on(&g, "narration_transcription", None, None).await;
    let slow = Arc::new(FakeStt::new().on("late").slow(Duration::from_secs(5)));
    g.gw.set_speech(Arc::new(SpeechEngines::fake(Some(slow.clone()))));

    // A deadline the engine misses.
    let mut c = stt_call(guardian(&g), "narration_transcription", vec![]);
    c.deadline = Some(Instant::now() + Duration::from_millis(100));
    let started = Instant::now();
    let e = g.gw.transcribe(c, None).await.unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(matches!(e, CoreError::Unavailable(ref m) if m.contains("in time")), "{e:?}");
    assert_eq!(outcomes(&g.pool).await, ["timeout"]);

    // Stop: the run's row becomes cancelled.
    let gw = g.gw.clone();
    let c = stt_call(guardian(&g), "narration_transcription", vec![]);
    let run =
        g.gw.start_task(&g.actor, move |sink| async move {
            let heard = gw.transcribe(c, Some(&sink)).await?;
            Ok(serde_json::json!({ "text": heard.transcript.text }))
        })
        .unwrap();
    for _ in 0..100 {
        if outcomes(&g.pool).await.len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(outcomes(&g.pool).await, ["timeout", "started"]);
    tokio::time::sleep(Duration::from_millis(30)).await;
    g.gw.runs.cancel(&g.actor, &run).await.unwrap();
    assert_eq!(outcomes(&g.pool).await, ["timeout", "cancelled"]);
    let snap = g.gw.runs.poll(&g.actor, &run, 0, Duration::ZERO).await.unwrap();
    assert!(snap.done && snap.result.is_none());

    // One job at a time: two calls at once never overlap.
    let quick = Arc::new(FakeStt::new().on("one").slow(Duration::from_millis(150)));
    g.gw.set_speech(Arc::new(SpeechEngines::fake(Some(quick.clone()))));
    let a = g.gw.transcribe(stt_call(guardian(&g), "narration_transcription", vec![]), None);
    let b = g.gw.transcribe(stt_call(guardian(&g), "narration_transcription", vec![]), None);
    let (ra, rb) = tokio::join!(a, b);
    assert!(ra.is_ok() && rb.is_ok());
    assert_eq!(quick.calls(), 2);
    assert_eq!(quick.max_in_flight.load(std::sync::atomic::Ordering::SeqCst), 1);
}

// ---- 12–13 · models

fn fake_ggml() -> PathBuf {
    fixtures().join("fake-ggml.bin")
}

async fn audits(pool: &Pool, action: &str) -> Vec<String> {
    sqlx::query_scalar("SELECT target FROM audit_log WHERE action=? ORDER BY rowid")
        .bind(action)
        .fetch_all(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn catalog_download_checks_the_file() {
    let g = setup().await;
    let dir = scratch();
    let not_magic = dir.join("not-magic.bin");
    std::fs::write(&not_magic, [7u8; 64]).unwrap();
    let source = Arc::new(FixtureSource {
        files: BTreeMap::from([
            ("https://models.example.test/ggml-test.bin".to_string(), fake_ggml()),
            ("https://models.example.test/ggml-unpinned.bin".to_string(), not_magic),
            ("https://models.example.test/ggml-wrong.bin".to_string(), fake_ggml()),
        ]),
        ..Default::default()
    });
    let engines = Arc::new(engines_in(&dir, false, source.clone()));
    let models_dir = dir.join("speech").join("models");

    // Pinned and matching: installed, audited, listed, chosen.
    models::download(engines.clone(), g.pool.clone(), &g.actor, "test-pinned").await.unwrap().await.unwrap();
    assert!(models_dir.join("ggml-test.bin").is_file());
    assert!(!models_dir.join("ggml-test.bin.part").exists());
    assert_eq!(audits(&g.pool, "speech.model.download").await, ["test-pinned"]);
    let s = engines.status(&g.pool, &g.actor.household_id).await;
    assert_eq!(s.stt.models.len(), 1);
    assert_eq!(
        (s.stt.models[0].file.as_str(), s.stt.models[0].sha256.as_deref()),
        ("ggml-test.bin", Some(FAKE_GGML_SHA256))
    );
    assert_eq!(s.stt.chosen.as_deref(), Some("ggml-test.bin"));
    assert!(!s.stt.program && !s.stt.ready, "no whisper-cli next to the test binary");
    assert!(s.downloading.is_empty() && s.can_download && s.can_import);
    let entry = s.catalog.iter().find(|c| c.id == "test-pinned").unwrap();
    assert!(entry.pinned && entry.installed && entry.host == "models.example.test");
    assert!(s.catalog.iter().any(|c| c.id == "whisper-base.en" && c.host == "huggingface.co" && !c.pinned));
    // Again: already installed.
    let e = models::download(engines.clone(), g.pool.clone(), &g.actor, "test-pinned").await.unwrap_err();
    assert!(matches!(e, CoreError::Conflict(_)));

    // No ggml magic: the part file goes and the error shows.
    models::download(engines.clone(), g.pool.clone(), &g.actor, "test-unpinned").await.unwrap().await.unwrap();
    assert!(!models_dir.join("ggml-unpinned.bin.part").exists() && !models_dir.join("ggml-unpinned.bin").exists());
    let s = engines.status(&g.pool, &g.actor.household_id).await;
    let p = s.downloading.iter().find(|p| p.id == "test-unpinned").unwrap();
    assert_eq!(p.error.as_deref(), Some("That isn't a whisper.cpp model file (ggml)"));
    // Pinned with another fingerprint.
    models::download(engines.clone(), g.pool.clone(), &g.actor, "test-wrong-hash").await.unwrap().await.unwrap();
    assert!(!models_dir.join("ggml-wrong.bin").exists() && !models_dir.join("ggml-wrong.bin.part").exists());
    let s = engines.status(&g.pool, &g.actor.household_id).await;
    let p = s.downloading.iter().find(|p| p.id == "test-wrong-hash").unwrap();
    assert_eq!(p.error.as_deref(), Some("The file doesn't match its known fingerprint"));
    assert_eq!(audits(&g.pool, "speech.model.download").await.len(), 1, "failures install nothing");

    // Unknown id, co-teacher, hosted.
    let e =
        models::download(engines.clone(), g.pool.clone(), &g.actor, "https://evil.example/x.bin").await.unwrap_err();
    assert!(matches!(e, CoreError::Invalid { .. }));
    let co = Actor { role: Role::Coteacher, ..g.actor.clone() };
    assert!(matches!(
        models::download(engines.clone(), g.pool.clone(), &co, "test-pinned").await.unwrap_err(),
        CoreError::Forbidden(_)
    ));
    let hosted = Arc::new(engines_in(&dir, true, source.clone()));
    let e = models::download(hosted.clone(), g.pool.clone(), &g.actor, "test-pinned").await.unwrap_err();
    assert!(matches!(e, CoreError::Forbidden(ref m) if m.contains("server operator")));
    let hs = hosted.status(&g.pool, &g.actor.household_id).await;
    assert!(!hs.can_download && !hs.can_import);
    // Only catalog URLs were ever asked for.
    let seen = source.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 3);
    assert!(seen.iter().all(|u| models::catalog().iter().any(|m| m.url == u)));

    // The default source in tests is NoNetwork.
    let offline = Arc::new(engines_in(&scratch(), false, Arc::new(NoNetwork)));
    models::download(offline.clone(), g.pool.clone(), &g.actor, "whisper-base.en").await.unwrap().await.unwrap();
    let s = offline.status(&g.pool, &g.actor.household_id).await;
    assert_eq!(s.downloading[0].error.as_deref(), Some("Downloads are off here"));
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn import_checks_magic_and_names() {
    let g = setup().await;
    let dir = scratch();
    let engines = engines_in(&dir, false, Arc::new(NoNetwork));
    let models_dir = dir.join("speech").join("models");
    let src = dir.join("My Model (v2).bin");
    std::fs::copy(fake_ggml(), &src).unwrap();
    let m = models::import_file(&engines, &g.pool, &g.actor, &src.to_string_lossy()).await.unwrap();
    assert_eq!((m.file.as_str(), m.bytes, m.sha256.as_deref()), ("My_Model__v2_.bin", 64, Some(FAKE_GGML_SHA256)));
    assert!(models_dir.join("My_Model__v2_.bin").is_file());
    assert_eq!(audits(&g.pool, "speech.model.import").await, ["My_Model__v2_.bin"]);
    // The same name twice.
    assert!(matches!(
        models::import_file(&engines, &g.pool, &g.actor, &src.to_string_lossy()).await.unwrap_err(),
        CoreError::Invalid { .. }
    ));
    // Not a model; a relative path; a folder.
    let text = dir.join("notes.txt");
    std::fs::write(&text, "hello there").unwrap();
    let e = models::import_file(&engines, &g.pool, &g.actor, &text.to_string_lossy()).await.unwrap_err();
    assert_eq!(invalid_message(e).1, "That isn't a whisper.cpp model file (ggml)");
    assert!(models::import_file(&engines, &g.pool, &g.actor, "models/x.bin").await.is_err());
    assert!(models::import_file(&engines, &g.pool, &g.actor, &dir.to_string_lossy()).await.is_err());
    // Names never leave the folder.
    assert_eq!(models::sanitize("../evil.bin"), "_evil.bin");
    assert_eq!(models::sanitize("..\\..\\evil"), "_.._evil.bin");
    assert_eq!(models::sanitize(".hidden.bin"), "hidden.bin");
    for bad in ["../x.bin", "..", "a/b.bin", "a\\b.bin", ".x.bin", "", "c:x.bin"] {
        assert!(!models::valid_name(bad), "{bad}");
        let e = models::remove(&engines, &g.pool, &g.actor, bad).await.unwrap_err();
        assert!(matches!(e, CoreError::Invalid { .. }), "{bad}: {e:?}");
    }
    // Choosing and removing.
    let h = &g.actor.household_id;
    assert!(matches!(
        engines.configure(&g.pool, &g.actor, Some("ggml-none.bin".into())).await.unwrap_err(),
        CoreError::Invalid { .. }
    ));
    engines.configure(&g.pool, &g.actor, Some("My_Model__v2_.bin".into())).await.unwrap();
    assert_eq!(super::config(&g.pool, h).await.unwrap().stt_model.as_deref(), Some("My_Model__v2_.bin"));
    // Hosted: import and remove are the operator's.
    let hosted = engines_in(&dir, true, Arc::new(NoNetwork));
    assert!(matches!(
        models::import_file(&hosted, &g.pool, &g.actor, &src.to_string_lossy()).await.unwrap_err(),
        CoreError::Forbidden(_)
    ));
    assert!(matches!(
        models::remove(&hosted, &g.pool, &g.actor, "My_Model__v2_.bin").await.unwrap_err(),
        CoreError::Forbidden(_)
    ));
    let co = Actor { role: Role::Coteacher, ..g.actor.clone() };
    assert!(models::remove(&engines, &g.pool, &co, "My_Model__v2_.bin").await.is_err());
    // Only an installed model goes: never its fingerprint file or anything else in the folder.
    std::fs::write(models_dir.join("notes.bin.part"), b"x").unwrap();
    for other in ["My_Model__v2_.bin.sha256", "notes.bin.part"] {
        let e = models::remove(&engines, &g.pool, &g.actor, other).await.unwrap_err();
        assert!(matches!(e, CoreError::NotFound(_)), "{other}: {e:?}");
    }
    assert!(models_dir.join("My_Model__v2_.bin.sha256").exists());
    models::remove(&engines, &g.pool, &g.actor, "My_Model__v2_.bin").await.unwrap();
    assert!(models::installed(&engines).is_empty());
    assert!(!models_dir.join("My_Model__v2_.bin.sha256").exists());
    assert!(matches!(
        models::remove(&engines, &g.pool, &g.actor, "My_Model__v2_.bin").await.unwrap_err(),
        CoreError::NotFound(_)
    ));
    assert_eq!(audits(&g.pool, "speech.model.remove").await, ["My_Model__v2_.bin"]);
    let _ = std::fs::remove_dir_all(dir);
}

// ---- 14 · the real engine, when a developer has one

#[tokio::test]
async fn real_whisper_transcribes_the_fixture() {
    let (Ok(bin), Ok(model)) = (std::env::var("HEARTH_TEST_WHISPER_BIN"), std::env::var("HEARTH_TEST_WHISPER_MODEL"))
    else {
        eprintln!("skipped: whisper.cpp isn't built here (docs/DEFERRED.md S346)");
        return;
    };
    // The flags Hearth passes are ones this build knows.
    let help = std::process::Command::new(&bin).arg("--help").output().unwrap();
    let help = format!("{}{}", String::from_utf8_lossy(&help.stdout), String::from_utf8_lossy(&help.stderr));
    for flag in ["-oj", "-of", "-np", "--prompt"] {
        assert!(help.contains(flag), "whisper-cli --help lists {flag}");
    }
    let dir = scratch();
    let cli = WhisperCli { bin: bin.into(), model: model.into(), threads: 4, tmp: dir.join("tmp") };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(120);
    let t = cli.transcribe(&fractions(), &SttOptions::default(), deadline).await.unwrap();
    assert!(t.text.to_lowercase().contains("fractions"), "{}", t.text);
    assert_eq!(std::fs::read_dir(dir.join("tmp")).unwrap().count(), 0);
    let _ = std::fs::remove_dir_all(dir);
}
