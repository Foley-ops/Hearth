//! S346 · Speech-to-text service and S347 · Text-to-speech service (the Checks): WAV, whisper.cpp's
//! and Kokoro's arguments and output, temp files, the gateway path (policy, AI log, deadline, Stop, one
//! job at a time per engine) and model downloads and imports. No test runs a real engine or reaches the
//! network; `real_whisper_transcribes_the_fixture` and `real_kokoro_speaks` run only when a developer
//! points them at a built engine (docs/DEFERRED.md S346, S347).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::mock::{FakeStt, FakeTts};
use super::models::{self, FAKE_GGML_SHA256, FixtureSource};
use super::stt::{SpeechError, Stt, SttOptions, WhisperCli, clean};
use super::tmp::{TempFiles, sweep};
use super::tts::{self, KokoroCli, Tts, speakable};
use super::wav::{self, Pcm16k, encode, read, speech_input, to_speech_input};
use super::{ModelSource, NoNetwork, SpeechEngines, Spoken, SttCall, TtsCall, default_threads, threads_for};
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
    g.gw.set_speech(Arc::new(SpeechEngines::fake(Some(fake.clone()), None)));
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

#[test]
fn default_threads_leave_a_cpu_free() {
    assert_eq!([1, 2, 3, 4, 5, 8, 32].map(threads_for), [1, 1, 2, 3, 4, 4, 4]);
    assert!((1..=4).contains(&default_threads()));
}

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
    g.gw.set_speech(Arc::new(SpeechEngines::fake(Some(fake.clone()), None)));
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
    g.gw.set_speech(Arc::new(SpeechEngines::fake(Some(Arc::new(FakeStt::new().failing("exit 3"))), None)));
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
    g.gw.set_speech(Arc::new(SpeechEngines::fake(Some(slow.clone()), None)));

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
    g.gw.set_speech(Arc::new(SpeechEngines::fake(Some(quick.clone()), None)));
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
    assert!(s.catalog.iter().any(|c| c.id == "whisper-base.en" && c.host == "huggingface.co" && c.pinned));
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

#[test]
fn catalog_is_pinned_to_one_revision_of_the_official_repository() {
    for m in models::CATALOG {
        let sha = m.sha256.unwrap_or_else(|| panic!("{} has no pinned SHA-256", m.id));
        assert!(sha.len() == 64 && sha.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')), "{}: {sha}", m.id);
        assert_eq!(
            m.url,
            format!("https://huggingface.co/ggerganov/whisper.cpp/resolve/{}/{}", models::WHISPER_REVISION, m.file)
        );
        assert!(!m.url.contains("/resolve/main/"));
        assert!(m.approx_bytes > 10_000_000, "{}: an exact size in bytes", m.id);
    }
    let shas: std::collections::BTreeSet<_> = models::CATALOG.iter().map(|m| m.sha256).collect();
    assert_eq!(shas.len(), models::CATALOG.len(), "every file has its own fingerprint");
    let base_en = models::CATALOG.iter().find(|m| m.id == "whisper-base.en").unwrap();
    assert_eq!(
        (base_en.approx_bytes, base_en.sha256),
        (147_964_211, Some("a03779c86df3323075f5e796cb2ce5029f00ec8869eee3fdfb897afe36c6d002"))
    );
}

#[tokio::test]
async fn pinned_download_needs_its_exact_size_and_fingerprint() {
    let g = setup().await;
    let dir = scratch();
    let models_dir = dir.join("speech").join("models");
    // The fixture with one byte changed after the magic: same size, still ggml, another SHA-256.
    let mut bytes = fixture("fake-ggml.bin");
    bytes[10] ^= 0xff;
    let tampered = dir.join("tampered.bin");
    std::fs::write(&tampered, &bytes).unwrap();
    let url = "https://models.example.test/ggml-test.bin".to_string();
    let serve = |file: PathBuf| {
        Arc::new(FixtureSource {
            files: BTreeMap::from([
                (url.clone(), file.clone()),
                ("https://models.example.test/ggml-size.bin".to_string(), file),
            ]),
            ..Default::default()
        })
    };

    // A file that isn't the pinned one is refused and deleted, and nothing is installed.
    let bad = Arc::new(engines_in(&dir, false, serve(tampered)));
    models::download(bad.clone(), g.pool.clone(), &g.actor, "test-pinned").await.unwrap().await.unwrap();
    assert!(!models_dir.join("ggml-test.bin").exists() && !models_dir.join("ggml-test.bin.part").exists());
    let s = bad.status(&g.pool, &g.actor.household_id).await;
    let p = s.downloading.iter().find(|p| p.id == "test-pinned").unwrap();
    assert_eq!(p.error.as_deref(), Some("The file doesn't match its known fingerprint"));
    assert!(s.stt.models.is_empty());

    // The right file but not the pinned size (65 bytes, though 64 is within 5%): refused.
    let good = Arc::new(engines_in(&dir, false, serve(fake_ggml())));
    models::download(good.clone(), g.pool.clone(), &g.actor, "test-pinned-size").await.unwrap().await.unwrap();
    assert!(!models_dir.join("ggml-size.bin").exists() && !models_dir.join("ggml-size.bin.part").exists());
    let s = good.status(&g.pool, &g.actor.household_id).await;
    let p = s.downloading.iter().find(|p| p.id == "test-pinned-size").unwrap();
    assert_eq!(p.error.as_deref(), Some("The file wasn't the expected size"));
    assert!(audits(&g.pool, "speech.model.download").await.is_empty(), "refusals install nothing");

    // One byte past the pin (63 bytes, the fixture is 64): stopped, said in the same words, deleted.
    let small = Arc::new(FixtureSource {
        files: BTreeMap::from([("https://models.example.test/ggml-small-pin.bin".to_string(), fake_ggml())]),
        ..Default::default()
    });
    let over = Arc::new(engines_in(&dir, false, small.clone()));
    models::download(over.clone(), g.pool.clone(), &g.actor, "test-pinned-small").await.unwrap().await.unwrap();
    assert_eq!(*small.limits.lock().unwrap(), [63], "a pinned download may not run past its size");
    assert!(!models_dir.join("ggml-small-pin.bin").exists() && !models_dir.join("ggml-small-pin.bin.part").exists());
    let s = over.status(&g.pool, &g.actor.household_id).await;
    let p = s.downloading.iter().find(|p| p.id == "test-pinned-small").unwrap();
    assert_eq!(p.error.as_deref(), Some("The file wasn't the expected size"));
    assert!(audits(&g.pool, "speech.model.download").await.is_empty(), "refusals install nothing");

    // The pinned file: accepted, with its fingerprint kept beside it and audited.
    models::download(good.clone(), g.pool.clone(), &g.actor, "test-pinned").await.unwrap().await.unwrap();
    assert!(models_dir.join("ggml-test.bin").is_file());
    assert_eq!(std::fs::read_to_string(models_dir.join("ggml-test.bin.sha256")).unwrap(), FAKE_GGML_SHA256);
    let s = good.status(&g.pool, &g.actor.household_id).await;
    assert!(s.downloading.iter().all(|p| p.id != "test-pinned"));
    assert_eq!(
        s.stt.models.iter().map(|m| (m.file.as_str(), m.sha256.as_deref())).collect::<Vec<_>>(),
        [("ggml-test.bin", Some(FAKE_GGML_SHA256))]
    );
    assert_eq!(audits(&g.pool, "speech.model.download").await, ["test-pinned"]);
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
        engines.configure(&g.pool, &g.actor, &super::SpeechChoice::stt(Some("ggml-none.bin"))).await.unwrap_err(),
        CoreError::Invalid { .. }
    ));
    engines.configure(&g.pool, &g.actor, &super::SpeechChoice::stt(Some("My_Model__v2_.bin"))).await.unwrap();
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
    let cli = WhisperCli {
        bin: bin.clone().into(),
        model: model.clone().into(),
        threads: default_threads(),
        tmp: dir.join("tmp"),
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(120);
    let t = cli.transcribe(&fractions(), &SttOptions::default(), deadline).await.unwrap();
    assert!(t.text.to_lowercase().contains("fractions"), "{}", t.text);
    assert_eq!(std::fs::read_dir(dir.join("tmp")).unwrap().count(), 0);

    // A data folder whose name Windows' ANSI command line can't carry (a user called Zoë 张), and a
    // vocabulary that isn't ASCII (ADR-175): the model and the recording are still found.
    let data = dir.join("Zoë 张").join("speech");
    let name = Path::new(&model).file_name().unwrap();
    std::fs::create_dir_all(data.join("models")).unwrap();
    if std::fs::hard_link(&model, data.join("models").join(name)).is_err() {
        std::fs::copy(&model, data.join("models").join(name)).unwrap();
    }
    let cli = WhisperCli {
        bin: bin.into(),
        model: data.join("models").join(name),
        threads: default_threads(),
        tmp: data.join("tmp"),
    };
    let o = SttOptions { vocabulary: vec!["Zoë".into(), "张伟".into(), "June".into()], ..SttOptions::default() };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(120);
    let t = cli.transcribe(&fractions(), &o, deadline).await.unwrap();
    assert!(t.text.to_lowercase().contains("fractions"), "{}", t.text);
    assert_eq!(std::fs::read_dir(data.join("tmp")).unwrap().count(), 0);
    eprintln!("whisper.cpp heard: {}", t.text);
    let _ = std::fs::remove_dir_all(dir);
}

// ---- 15–20 · text-to-speech (S347)

/// A Kokoro folder with the four required entries (empty files: nothing here runs an engine); `v1`
/// adds the multi-language model's lexicon and dict.
fn kokoro_folder(root: &Path, name: &str, v1: bool) -> PathBuf {
    let d = root.join(name);
    std::fs::create_dir_all(d.join("espeak-ng-data").join("voices")).unwrap();
    for f in ["model.onnx", "voices.bin", "tokens.txt"] {
        std::fs::write(d.join(f), b"x").unwrap();
    }
    std::fs::write(d.join("espeak-ng-data").join("phontab"), b"x").unwrap();
    if v1 {
        std::fs::write(d.join("lexicon-us-en.txt"), b"x").unwrap();
        std::fs::create_dir_all(d.join("dict")).unwrap();
    }
    d
}

fn kokoro(dir: &Path) -> KokoroCli {
    KokoroCli {
        bin: PathBuf::from("/opt/sherpa/sherpa-onnx-offline-tts"),
        dir: dir.into(),
        threads: 2,
        tmp: dir.join("tmp"),
    }
}

fn opt(name: &str, p: &Path) -> OsString {
    OsString::from(format!("--{name}={}", p.display()))
}

#[test]
fn kokoro_args_are_exact() {
    let root = scratch();
    let v0 = kokoro_folder(&root, "kokoro-en-v0_19", false);
    let out = Path::new("/data/speech/tmp/b.wav");
    let head = |d: &Path| {
        vec![
            opt("kokoro-model", &d.join("model.onnx")),
            opt("kokoro-voices", &d.join("voices.bin")),
            opt("kokoro-tokens", &d.join("tokens.txt")),
            opt("kokoro-data-dir", &d.join("espeak-ng-data")),
        ]
    };
    let tail = |sid: &str, scale: &str, text: &str| {
        os(&["--num-threads=2", sid, scale])
            .into_iter()
            .chain([opt("output-filename", out), "--".into(), text.into()])
            .collect::<Vec<_>>()
    };
    let mut want = head(&v0);
    want.extend(tail("--sid=3", "--kokoro-length-scale=1.00", "Hello there."));
    assert_eq!(kokoro(&v0).args("Hello there.", 3, 1.0, out), want);
    // Speed is a length scale (1 / speed), clamped to 0.7–1.3.
    let a = kokoro(&v0).args("x", 0, 1.25, out);
    assert!(a.contains(&OsString::from("--kokoro-length-scale=0.80")), "{a:?}");
    let a = kokoro(&v0).args("x", 0, 9.0, out);
    assert!(a.contains(&OsString::from("--kokoro-length-scale=0.77")), "{a:?}");
    let a = kokoro(&v0).args("x", 0, f32::NAN, out);
    assert!(a.contains(&OsString::from("--kokoro-length-scale=1.00")), "{a:?}");

    // v1.0 (lexicon present) adds the lexicon and dict.
    let v1 = kokoro_folder(&root, "kokoro-multi-lang-v1_0", true);
    let mut want = head(&v1);
    want.push(opt("kokoro-lexicon", &v1.join("lexicon-us-en.txt")));
    want.push(opt("kokoro-dict-dir", &v1.join("dict")));
    want.extend(tail("--sid=0", "--kokoro-length-scale=1.00", "Hi"));
    assert_eq!(kokoro(&v1).args("Hi", 0, 1.0, out), want);

    // The text is one argument, last, after "--": quotes, && and newlines stay inside it, and text
    // that looks like an option can't replace the output file.
    for text in ["say \"hi\" && del *.*\nnext line", "--output-filename=evil.wav", "--kokoro-model=x"] {
        let a = kokoro(&v0).args(text, 1, 1.0, out);
        assert_eq!(a.last().unwrap(), &OsString::from(text));
        assert_eq!(a[a.len() - 2], OsString::from("--"));
        let outputs: Vec<_> =
            a[..a.len() - 2].iter().filter(|x| x.to_string_lossy().starts_with("--output-filename=")).collect();
        assert_eq!(outputs, [&opt("output-filename", out)], "the output is still the temp file");
    }
    // And speakable() strips a leading run of dashes, so it never even looks like one.
    assert_eq!(speakable("--output-filename=evil.wav").unwrap(), "output-filename=evil.wav");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn kokoro_dir_check() {
    let root = scratch();
    let d = kokoro_folder(&root, "k", false);
    assert!(KokoroCli::check_dir(&d).is_ok());
    std::fs::remove_file(d.join("tokens.txt")).unwrap();
    assert_eq!(
        invalid_message(KokoroCli::check_dir(&d).unwrap_err()),
        ("dir".into(), "That Kokoro folder has no tokens.txt".into())
    );
    std::fs::write(d.join("tokens.txt"), b"x").unwrap();
    std::fs::remove_dir_all(d.join("espeak-ng-data")).unwrap();
    std::fs::write(d.join("espeak-ng-data"), b"not a folder").unwrap();
    assert_eq!(invalid_message(KokoroCli::check_dir(&d).unwrap_err()).1, "That Kokoro folder has no espeak-ng-data");
    assert_eq!(
        invalid_message(KokoroCli::check_dir(&d.join("model.onnx")).unwrap_err()).1,
        "That isn't a folder on this computer"
    );
    // Voices: v0.19's English list by speaker id, unless the folder names its own.
    let k = kokoro_folder(&root, "k2", false);
    let v = tts::voices_in(&k);
    assert_eq!(v.len(), 11);
    assert_eq!(
        (v[3].id.as_str(), v[3].label.as_str(), v[3].lang.as_str()),
        ("af_sarah", "American English · Sarah", "en-US")
    );
    assert_eq!((v[9].id.as_str(), v[9].lang.as_str()), ("bm_george", "en-GB"));
    assert_eq!(tts::default_voice(&v).unwrap().id, "af_sarah");
    std::fs::write(k.join("voices.txt"), "af_heart\nef_dora\n\nzf_xiaobei\n").unwrap();
    let v = tts::voices_in(&k);
    assert_eq!(
        v.iter().map(|x| x.label.as_str()).collect::<Vec<_>>(),
        ["American English · Heart", "Spanish · Dora", "Chinese · Xiaobei"]
    );
    assert_eq!(tts::default_voice(&v).unwrap().id, "af_heart", "no af_sarah: the first");
    std::fs::write(k.join("voices.txt"), "../evil\n").unwrap();
    assert_eq!(tts::voices_in(&k).len(), 11, "a list that isn't voice names is ignored");
    let _ = std::fs::remove_dir_all(root);
}

/// A `model.onnx` stand-in whose tail holds ONNX metadata as protobuf: `speaker_names` → `names`.
fn model_with_speakers(dir: &Path, names: &str, padding: usize) {
    let mut b = vec![0u8; padding];
    b.extend_from_slice(b"\x42\x00\x0a\x0dspeaker_names\x12");
    let mut n = names.len();
    while n >= 0x80 {
        b.push((n as u8 & 0x7f) | 0x80);
        n >>= 7;
    }
    b.push(n as u8);
    b.extend_from_slice(names.as_bytes());
    b.extend_from_slice(b"\x42\x09\x0a\x07version\x12\x011");
    std::fs::write(dir.join("model.onnx"), b).unwrap();
}

#[test]
fn kokoro_folders_of_sherpa_onnx_2_and_their_voices() {
    let root = scratch();
    // Multi-lang v1.0 for sherpa-onnx 2 (ADR-175): the lexicon is enough, espeak-ng-data may be gone,
    // and then no --kokoro-data-dir is passed.
    let v1 = kokoro_folder(&root, "kokoro-multi-lang-v1_0", true);
    std::fs::remove_dir_all(v1.join("espeak-ng-data")).unwrap();
    assert!(KokoroCli::check_dir(&v1).is_ok());
    let a = kokoro(&v1).args("Hi", 0, 1.0, Path::new("/data/speech/tmp/b.wav"));
    assert!(!a.iter().any(|x| x.to_string_lossy().starts_with("--kokoro-data-dir=")), "{a:?}");
    assert!(a.contains(&opt("kokoro-lexicon", &v1.join("lexicon-us-en.txt"))));
    std::fs::remove_file(v1.join("lexicon-us-en.txt")).unwrap();
    assert_eq!(invalid_message(KokoroCli::check_dir(&v1).unwrap_err()).1, "That Kokoro folder has no espeak-ng-data");

    // The speaker ids come from the model's own metadata: v1.0 has af_sarah at 9, not 3.
    let v1_names = "af_alloy, af_aoede, af_bella, af_heart, af_jessica, af_kore, af_nicole, af_nova, af_river, af_sarah, \
                    af_sky, am_adam, zf_xiaobei, em_santa";
    model_with_speakers(&v1, v1_names, 3 << 20);
    let v = tts::voices_in(&v1);
    assert_eq!(v.len(), 14);
    assert_eq!(v.iter().position(|x| x.id == tts::DEFAULT_VOICE), Some(9));
    assert_eq!((v[9].label.as_str(), v[12].label.as_str()), ("American English · Sarah", "Chinese · Xiaobei"));
    assert_eq!(tts::default_voice(&v).unwrap().id, "af_sarah");
    // v0.19's metadata gives the same list Hearth already knew, with its labels.
    let v0 = kokoro_folder(&root, "kokoro-en-v0_19", false);
    model_with_speakers(&v0, &tts::KOKORO_EN_VOICES.iter().map(|(id, _)| *id).collect::<Vec<_>>().join(", "), 10);
    assert_eq!(tts::voices_in(&v0), tts::default_voices());
    // A long list (a varint of two bytes) and a voices.txt, which still wins.
    let many = (0..60).map(|i| format!("af_v{i}")).collect::<Vec<_>>().join(",");
    model_with_speakers(&v0, &many, 0);
    assert_eq!(tts::voices_in(&v0).len(), 60);
    std::fs::write(v0.join("voices.txt"), "af_one\n").unwrap();
    assert_eq!(tts::voices_in(&v0).len(), 1);
    std::fs::remove_file(v0.join("voices.txt")).unwrap();
    // Names that aren't voice ids, or metadata beyond the last 1 MB, fall back to v0.19's list.
    model_with_speakers(&v0, "af_sarah, ../evil", 0);
    assert_eq!(tts::voices_in(&v0), tts::default_voices());
    let mut far = std::fs::read(v1.join("model.onnx")).unwrap();
    far.extend(vec![0u8; 2 << 20]);
    std::fs::write(v0.join("model.onnx"), far).unwrap();
    assert_eq!(tts::speakers_in_model(&v0.join("model.onnx")), None);
    assert_eq!(tts::speakers_in_model(&v0.join("missing.onnx")), None);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn kokoro_reads_accented_words_and_windows_gets_ascii() {
    // Folded everywhere: sherpa-onnx 2's English lexicon has "cafe" and "naive", not "café".
    assert_eq!(super::argv::fold("Café naïve — “Zoë’s” œuvre…"), "Cafe naive - \"Zoe's\" oeuvre...");
    assert_eq!(super::argv::fold("ﬁne\u{a0}Straße 你好"), "fine Strasse 你好");
    let t = KokoroCli::engine_text("Café naïve — 你好");
    if cfg!(windows) {
        // What Windows' ANSI command line can carry: nothing but ASCII (你好 would arrive as "??").
        assert_eq!(t, "Cafe naive -");
        assert_eq!(KokoroCli::engine_text("你好"), "");
    } else {
        assert_eq!(t, "Cafe naive - 你好");
    }
}

#[test]
fn speakable_limits() {
    assert_eq!(speakable("  Hello,\tthere.\n\u{7}Next\r\nline  ").unwrap(), "Hello, there. Next line");
    assert_eq!(speakable("- - --x").unwrap(), "x");
    assert_eq!(speakable(&"a".repeat(1_000)).unwrap().len(), 1_000);
    let e = speakable(&"a".repeat(1_001)).unwrap_err();
    assert_eq!(invalid_message(e), ("text".into(), "Hearth reads up to 1,000 characters at a time".into()));
    for empty in ["", "   ", "\n\t", "--", "\u{0}\u{1b}"] {
        assert_eq!(invalid_message(speakable(empty).unwrap_err()).1, "Nothing to read", "{empty:?}");
    }
    // Characters, not bytes.
    assert!(speakable(&"é".repeat(1_000)).is_ok());
}

fn tts_call(requester: Requester, feature: &str, subjects: Vec<String>, text: &str) -> TtsCall {
    TtsCall {
        requester,
        feature: lookup(feature).unwrap(),
        class: crate::ai::DataClass::D0,
        subjects,
        text: text.into(),
        voice: None,
        speed: 1.0,
        deadline: None,
    }
}

fn with_tts(g: &G, tts: FakeTts) -> Arc<FakeTts> {
    let fake = Arc::new(tts);
    g.gw.set_speech(Arc::new(SpeechEngines::fake(None, Some(fake.clone()))));
    fake
}

fn decode(spoken: &Spoken) -> wav::Wav {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD.decode(&spoken.audio).unwrap();
    read(&bytes, "audio").unwrap()
}

#[tokio::test]
async fn synthesize_logs_and_returns_wav() {
    let g = setup().await;
    let say = |c: TtsCall| g.gw.synthesize(c);
    // Off → denied_feature_off (the engine isn't looked up).
    let e = say(tts_call(guardian(&g), "read_aloud", vec![], "Hello there")).await.unwrap_err();
    assert!(matches!(e, CoreError::Unavailable(_)), "{e:?}");
    // On, no engine → denied_no_speech.
    turn_on(&g, "read_aloud", None, None).await;
    let e = say(tts_call(guardian(&g), "read_aloud", vec![], "Hello there")).await.unwrap_err();
    assert!(matches!(e, CoreError::Unavailable(ref m) if m.contains("Kokoro isn't set up")), "{e:?}");
    // Nothing to read is refused in code: never a row.
    let e = say(tts_call(guardian(&g), "read_aloud", vec![], " \n ")).await.unwrap_err();
    assert_eq!(invalid_message(e).1, "Nothing to read");

    let fake = with_tts(&g, FakeTts::new());
    let spoken = say(tts_call(guardian(&g), "read_aloud", vec![], "Hello  there")).await.unwrap();
    let w = decode(&spoken);
    assert_eq!((w.rate, w.channels, spoken.mime), (24_000, 1, "audio/wav"));
    assert_eq!(spoken.ms, 660, "60 ms a character of the speakable text");
    assert_eq!(w.samples.len() as u64 * 1000 / 24_000, spoken.ms);
    assert_eq!(spoken.voice, "af_sarah", "the default voice");
    assert_eq!(fake.seen.lock().unwrap().clone(), [("Hello there".to_string(), "af_sarah".to_string())]);
    // A voice the engine has; one it hasn't (Invalid, no row, never the engine).
    let mut c = tts_call(guardian(&g), "read_aloud", vec![], "Hi");
    c.voice = Some("bm_lewis".into());
    assert_eq!(say(c).await.unwrap().voice, "bm_lewis");
    let mut c = tts_call(guardian(&g), "read_aloud", vec![], "Hi");
    c.voice = Some("nope".into());
    assert_eq!(invalid_message(say(c).await.unwrap_err()).0, "voice");
    assert_eq!(fake.calls(), 2);

    let rows = log_rows(&g.pool).await;
    assert_eq!(
        rows.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(),
        ["denied_feature_off", "denied_no_speech", "ok", "ok"]
    );
    let (outcome, class, provider, label, local, model, audio_ms, tokens) = rows[2].clone();
    assert_eq!(
        (
            outcome.as_str(),
            class.as_str(),
            provider.as_deref(),
            label.as_deref(),
            local,
            model.as_deref(),
            audio_ms,
            tokens
        ),
        ("ok", "D2", Some("speech:kokoro"), Some("Kokoro on this Hearth"), Some(1), Some("fake-tts"), Some(660), None)
    );
    assert!(rows[..2].iter().all(|r| r.2.is_none() && r.6.is_none()), "refusals name no engine");
    // Only a feature that speaks.
    let e = say(tts_call(guardian(&g), "rubric", vec![], "Hi")).await.unwrap_err();
    assert!(matches!(e, CoreError::Internal(_)), "{e:?}");
    // A failing engine → speech_failed, with its words kept in the server log only.
    with_tts(&g, FakeTts::new().failing("exit 7"));
    let e = say(tts_call(guardian(&g), "read_aloud", vec![], "Hi")).await.unwrap_err();
    assert!(matches!(e, CoreError::Unavailable(ref m) if !m.contains("exit 7")), "{e:?}");
    // A deadline the engine misses → timeout.
    with_tts(&g, FakeTts::new().slow(Duration::from_secs(5)));
    let mut c = tts_call(guardian(&g), "read_aloud", vec![], "Hi");
    c.deadline = Some(Instant::now() + Duration::from_millis(100));
    assert!(matches!(say(c).await.unwrap_err(), CoreError::Unavailable(ref m) if m.contains("in time")));
    let all = outcomes(&g.pool).await;
    assert_eq!(&all[4..], ["speech_failed", "timeout"]);
    // The engines' gates are separate: a long narration never holds up read-aloud.
    let slow_stt = Arc::new(FakeStt::new().on("late").slow(Duration::from_secs(5)));
    let tts = Arc::new(FakeTts::new());
    g.gw.set_speech(Arc::new(SpeechEngines::fake(Some(slow_stt.clone()), Some(tts.clone()))));
    turn_on(&g, "narration_transcription", None, None).await;
    let gw = g.gw.clone();
    let c = stt_call(guardian(&g), "narration_transcription", vec![]);
    let narration = tokio::spawn(async move { gw.transcribe(c, None).await });
    for _ in 0..100 {
        if slow_stt.calls() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let started = Instant::now();
    let mut c = tts_call(guardian(&g), "read_aloud", vec![], "Hi");
    c.deadline = Some(Instant::now() + Duration::from_secs(2));
    assert!(say(c).await.is_ok());
    assert!(started.elapsed() < Duration::from_secs(1), "read-aloud didn't wait for the narration");
    narration.abort();
}

#[tokio::test]
async fn student_read_aloud_needs_word_help() {
    let g = setup().await;
    let say = |c: TtsCall| g.gw.synthesize(c);
    let as_student = |text: &str| {
        let mut c = tts_call(student(&g, &g.eli), "word_help", vec![g.eli.clone()], text);
        c.class = crate::ai::DataClass::D2;
        c
    };
    // `word_help` doesn't ship until S352, so its household switch is saved directly
    // (`settings::set_feature` would refuse it); Eli's own switch stays off.
    let on = FeatureSetting { enabled: true, ..Default::default() };
    save_setting(&g.pool, &g.actor, "word_help", &on).await.unwrap();
    // With no engine, a student whose switch is off learns nothing about it: denied_student_off.
    let e = say(as_student("Hello")).await.unwrap_err();
    assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
    let fake = with_tts(&g, FakeTts::new());
    let e = say(as_student("Hello")).await.unwrap_err();
    assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
    // A student can't use the adults' read-aloud, and an adult can't use the student helper.
    turn_on(&g, "read_aloud", None, None).await;
    let e = say(tts_call(student(&g, &g.eli), "read_aloud", vec![g.eli.clone()], "Hello")).await.unwrap_err();
    assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
    let e = say(tts_call(guardian(&g), "word_help", vec![], "Hello")).await.unwrap_err();
    assert!(matches!(e, CoreError::Forbidden(_)), "{e:?}");
    assert_eq!(fake.calls(), 0);
    assert_eq!(
        outcomes(&g.pool).await,
        ["denied_student_off", "denied_student_off", "denied_wrong_audience", "denied_wrong_audience"]
    );
    // A denial writes no transcript (S352 adds the "on → ok" case with its `word_help` turn).
    let sessions: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tutor_session").fetch_one(&g.pool).await.unwrap();
    assert_eq!(sessions, 0);
    // The student's row is logged as theirs, at D2.
    let actors: Vec<(String, String)> =
        sqlx::query_as("SELECT actor, data_class FROM ai_call_log ORDER BY rowid LIMIT 1")
            .fetch_all(&g.pool)
            .await
            .unwrap();
    assert_eq!(actors, [(student(&g, &g.eli).log_actor(), "D2".to_string())]);
}

#[tokio::test]
async fn kokoro_folders_import_and_choose_voices() {
    let g = setup().await;
    let dir = scratch();
    let engines = engines_in(&dir, false, Arc::new(NoNetwork));
    let src = kokoro_folder(&dir.join("downloads"), "kokoro en v0_19", false);
    std::fs::write(src.join("espeak-ng-data").join("voices").join("en"), b"voice data").unwrap();
    let m = models::import_dir(&engines, &g.pool, &g.actor, &src.to_string_lossy()).await.unwrap();
    assert_eq!(m.file, "kokoro_en_v0_19");
    let dest = dir.join("speech").join("models").join("kokoro").join("kokoro_en_v0_19");
    assert!(dest.join("espeak-ng-data").join("voices").join("en").is_file(), "copied recursively");
    assert_eq!(m.bytes, 3 + 1 + 10);
    assert_eq!(audits(&g.pool, "speech.voice.import").await, ["kokoro_en_v0_19"]);
    assert!(models::installed(&engines).is_empty(), "a Kokoro folder isn't a speech-to-text model");
    // Twice; a relative path; a folder that isn't Kokoro (names what is missing); a file.
    assert!(models::import_dir(&engines, &g.pool, &g.actor, &src.to_string_lossy()).await.is_err());
    assert!(models::import_dir(&engines, &g.pool, &g.actor, "kokoro").await.is_err());
    let bad = dir.join("not-kokoro");
    std::fs::create_dir_all(&bad).unwrap();
    std::fs::write(bad.join("model.onnx"), b"x").unwrap();
    let e = models::import_dir(&engines, &g.pool, &g.actor, &bad.to_string_lossy()).await.unwrap_err();
    assert_eq!(invalid_message(e).1, "That Kokoro folder has no voices.bin");
    assert!(models::import_dir(&engines, &g.pool, &g.actor, &src.join("model.onnx").to_string_lossy()).await.is_err());
    // Guardians only; a hosted server's speech is the operator's.
    let co = Actor { role: Role::Coteacher, ..g.actor.clone() };
    assert!(matches!(
        models::import_dir(&engines, &g.pool, &co, &src.to_string_lossy()).await.unwrap_err(),
        CoreError::Forbidden(_)
    ));
    let hosted = engines_in(&dir, true, Arc::new(NoNetwork));
    assert!(matches!(
        models::import_dir(&hosted, &g.pool, &g.actor, &src.to_string_lossy()).await.unwrap_err(),
        CoreError::Forbidden(ref m) if m.contains("server operator")
    ));
    assert_eq!(models::sanitize_dir("../.x y"), "_.x_y");
    assert_eq!(models::sanitize_dir(".hidden"), "hidden");

    // Status: the folder is there, but no program next to the test binary.
    let h = &g.actor.household_id;
    let s = engines.status(&g.pool, h).await;
    assert_eq!((s.tts.engine, s.tts.program, s.tts.ready), ("Kokoro", false, false));
    assert_eq!(s.tts.chosen.as_deref(), Some("kokoro_en_v0_19"));
    assert_eq!((s.tts.voices.len(), s.tts.voice.as_deref()), (11, Some("af_sarah")));
    assert!(engines.tts_for(&g.pool, h).await.is_none(), "no program, no engine");
    // Choosing a voice: one of the folder's, audited; a model that isn't installed is refused.
    let choice = |m: Option<Option<&str>>, v: Option<Option<&str>>| super::SpeechChoice {
        tts_model: m.map(|x| x.map(String::from)),
        tts_voice: v.map(|x| x.map(String::from)),
        ..Default::default()
    };
    engines.configure(&g.pool, &g.actor, &choice(None, Some(Some("bm_george")))).await.unwrap();
    assert_eq!(engines.status(&g.pool, h).await.tts.voice.as_deref(), Some("bm_george"));
    let e = engines.configure(&g.pool, &g.actor, &choice(None, Some(Some("nope")))).await.unwrap_err();
    assert_eq!(invalid_message(e).0, "ttsVoice");
    let e = engines.configure(&g.pool, &g.actor, &choice(Some(Some("other")), None)).await.unwrap_err();
    assert_eq!(invalid_message(e).0, "ttsModel");
    // Changing the voice leaves the speech-to-text choice as it was.
    engines.configure(&g.pool, &g.actor, &super::SpeechChoice::stt(Some("x.bin"))).await.unwrap_err();
    let c = super::config(&g.pool, h).await.unwrap();
    assert_eq!((c.stt_model, c.tts_voice.as_deref()), (None, Some("bm_george")));
    engines.configure(&g.pool, &g.actor, &choice(None, Some(None))).await.unwrap();
    assert_eq!(super::config(&g.pool, h).await.unwrap().tts_voice, None);
    assert_eq!(audits(&g.pool, "speech.configure").await.len(), 2);

    // With the program there, the engine is the imported folder.
    let bin = dir.join("sherpa-onnx-offline-tts");
    std::fs::write(&bin, b"not really").unwrap();
    let mut c = Config::default();
    c.storage.data_dir = dir.to_string_lossy().to_string();
    c.speech.tts_bin = bin.to_string_lossy().to_string();
    let with_bin = SpeechEngines::from_config(&c, Arc::new(NoNetwork));
    let t = with_bin.tts_for(&g.pool, h).await.unwrap();
    assert_eq!((t.engine(), t.model(), t.voices().len()), ("Kokoro", "kokoro_en_v0_19".to_string(), 11));
    assert!(with_bin.status(&g.pool, h).await.tts.ready);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn kokoro_missing_program_or_folder() {
    let dir = scratch();
    let k = kokoro_folder(&dir, "k", false);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut cli = kokoro(&k);
    cli.bin = dir.join("missing-sherpa");
    let e = cli.speak("Hi", "af_sarah", 1.0, deadline).await.unwrap_err();
    assert!(matches!(e, SpeechError::NotInstalled(ref w) if w == "sherpa-onnx-offline-tts"), "{e:?}");
    cli.bin = k.join("model.onnx"); // any file
    std::fs::remove_file(k.join("voices.bin")).unwrap();
    let e = cli.speak("Hi", "af_sarah", 1.0, deadline).await.unwrap_err();
    assert!(matches!(e, SpeechError::NotInstalled(ref w) if w == "k"), "{e:?}");
    assert!(!k.join("tmp").exists(), "nothing written before the engine can run");
    // An engine's WAV is checked and re-encoded with the plain header.
    let out = tts::normalize(&FakeTts::wav_for("ab")).unwrap();
    assert_eq!((out.audio_ms, out.wav.len()), (120, 44 + 2_880 * 2));
    assert!(tts::normalize(b"RIFF....WAVE").is_err());
    assert_eq!(format!("{out:?}"), "SpeechOut { bytes: 5804, ms: 120 }");
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn try_voice_works_before_read_aloud_is_on() {
    let g = setup().await;
    // No engine: refused, logged as a probe.
    let e = g.gw.try_voice(&g.actor, None).await.unwrap_err();
    assert!(matches!(e, CoreError::Unavailable(_)), "{e:?}");
    let fake = with_tts(&g, FakeTts::new());
    let spoken = g.gw.try_voice(&g.actor, Some("af_bella")).await.unwrap();
    assert_eq!((spoken.voice.as_str(), spoken.ms), ("af_bella", 27 * 60));
    assert_eq!(fake.seen.lock().unwrap()[0].0, super::run::TRY_TEXT);
    let co = Actor { role: Role::Coteacher, ..g.actor.clone() };
    assert!(matches!(g.gw.try_voice(&co, None).await.unwrap_err(), CoreError::Forbidden(_)));
    let rows: Vec<(Option<String>, String, String, Option<String>)> =
        sqlx::query_as("SELECT feature_key, data_class, outcome, provider_id FROM ai_call_log ORDER BY rowid")
            .fetch_all(&g.pool)
            .await
            .unwrap();
    assert_eq!(
        rows,
        [
            (Some("probe".into()), "D0".into(), "denied_no_speech".into(), None),
            (Some("probe".into()), "D0".into(), "ok".into(), Some("speech:kokoro".into())),
        ]
    );
}

// ---- 20 · the real engine, when a developer has one

#[tokio::test]
async fn real_kokoro_speaks() {
    let (Ok(bin), Ok(dir)) = (std::env::var("HEARTH_TEST_KOKORO_BIN"), std::env::var("HEARTH_TEST_KOKORO_DIR")) else {
        eprintln!("skipped: sherpa-onnx and Kokoro aren't here (docs/DEFERRED.md S347)");
        return;
    };
    let tmp = scratch();
    // The temp folder's name isn't ASCII, as under a Windows user called Zoë 张 (ADR-175).
    let jobs = tmp.join("Zoë 张").join("tmp");
    let cli = KokoroCli { bin: bin.clone().into(), dir: dir.into(), threads: default_threads(), tmp: jobs.clone() };
    assert!(KokoroCli::check_dir(&cli.dir).is_ok());
    // The folder's own speaker list (model metadata) has the default voice.
    let voices = cli.voices();
    assert!(voices.iter().any(|v| v.id == tts::DEFAULT_VOICE), "{voices:?}");
    // The speakers come from the real model.onnx, not the v0.19 fallback (which has af_sarah too,
    // at the wrong id). Multi-lang v1.0 (the lexicon folder) has 54, with af_sarah at 9 (ADR-175).
    let named = tts::speakers_in_model(&cli.dir.join("model.onnx")).expect("model.onnx has speaker_names");
    if !cli.dir.join("voices.txt").is_file() {
        assert_eq!(voices.iter().map(|v| v.id.as_str()).collect::<Vec<_>>(), named, "voices follow the metadata");
    }
    if cli.dir.join("lexicon-us-en.txt").is_file() {
        assert!(named.len() > 11, "{named:?}");
        assert_eq!(named.iter().position(|n| n == tts::DEFAULT_VOICE), Some(9), "{named:?}");
    }
    // The flags Hearth passes are ones this build knows.
    let help = std::process::Command::new(&bin).arg("--help").output().unwrap();
    let help = format!("{}{}", String::from_utf8_lossy(&help.stdout), String::from_utf8_lossy(&help.stderr));
    for a in cli.args("Hello", 0, 1.0, Path::new("x.wav")) {
        let a = a.to_string_lossy().to_string();
        if let Some(flag) =
            a.strip_prefix("--").and_then(|f| f.split('=').next()).filter(|f| !f.is_empty() && a.contains('='))
        {
            assert!(help.contains(flag), "sherpa-onnx-offline-tts --help lists --{flag}");
        }
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(120);
    let out = cli.speak("Hello", tts::DEFAULT_VOICE, 1.0, deadline).await.unwrap();
    assert!(out.audio_ms > 300, "{}", out.audio_ms);
    // Accented words are read, not skipped: sent as-is (and, on Windows, through the ANSI command
    // line) "Café naïve" came back as 0.2 s; folded, it is about a second.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(120);
    let accented = cli.speak("Café naïve — Zoë", tts::DEFAULT_VOICE, 1.0, deadline).await.unwrap();
    eprintln!("Kokoro read \"Hello\" in {} ms and \"Café naïve — Zoë\" in {} ms", out.audio_ms, accented.audio_ms);
    assert!(accented.audio_ms > 700, "{}", accented.audio_ms);
    assert_eq!(std::fs::read_dir(&jobs).unwrap().count(), 0);
    let _ = std::fs::remove_dir_all(tmp);
}
