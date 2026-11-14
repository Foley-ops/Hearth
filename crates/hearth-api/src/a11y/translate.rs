//! Translation of guardian pages (`a11y.translate`, AI_INTEGRATION §5.8, ADR-155): the visible
//! text of the page the adult is looking at, in short segments, into the language they chose.
//!
//! - **Adults only**, through the gateway as the adult (`translate`, D2, local unless the guardian
//!   allowed cloud for it at D2), names masked and restored, one AI log row per call.
//! - **A view, not a draft.** Nothing is stored or cached; the page shows the answer in place with
//!   "Translated by AI" and "Show original".
//! - **The server's backstop.** Before anything is sent, a segment that is a household note, or a
//!   student's own text (work, answers, comments, helper conversations, check responses), stays in
//!   English untouched: the same text, of any length, or containing / contained in one of 12+
//!   characters. The page marks those parts too; this catches a page that forgot.
//! - **Checked in code**, per segment: each number once and in range, not empty, a sensible
//!   length, every number of the original kept, no link the original lacks, no leftover
//!   placeholder. A segment that fails stays in English (`kept`).
//! - **Small calls.** At most 60 segments and 3,000 characters a call (the page sends several), so
//!   a small local model's context and the template's 3,000 output tokens hold any language.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use hearth_core::a11y::language;
use hearth_core::ai::DataClass;
use hearth_core::ai::features::{FeatureRef, lookup};
use hearth_core::ai::gateway::{AiCall, OutputSpec, PromptInput};
use hearth_core::ai::policy::Requester;
use hearth_core::ai::pseudo::leftover_label;
use hearth_core::auth::Actor;
use hearth_core::db::Pool;
use hearth_core::portfolio::pdf::strip_html;
use hearth_core::{CoreError, CoreResult, students};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::Ctx;
use crate::ai_features::materials::normalize;

pub const KEY: &str = "translate";
/// Segments in one call.
pub const MAX_SEGMENTS: usize = 60;
/// Characters in one segment.
pub const MAX_SEGMENT_CHARS: usize = 600;
/// Characters in one call.
pub const MAX_TOTAL_CHARS: usize = 3_000;
/// How long the model may take.
pub const DEADLINE: Duration = Duration::from_secs(60);
/// The most recent rows of each private source the backstop reads.
const PRIVATE_ROWS: i64 = 2_000;
/// Containment (either way) is checked from this many normalized characters; shorter text must
/// match exactly.
const CONTAIN_MIN: usize = 12;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TranslateReq {
    /// A code from `hearth_core::a11y::LANGUAGES`.
    pub language: String,
    pub segments: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Segment {
    /// Its place in the request.
    pub i: usize,
    pub text: String,
    /// The original, untouched: private text, or a translation that failed a check.
    pub kept: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Translated {
    pub segments: Vec<Segment>,
}

/// The household's private text, normalized: notes and every kind of student text a guardian page
/// can show. Read here in code and never sent.
pub(crate) async fn private_texts(pool: &Pool, household_id: &str) -> CoreResult<HashSet<String>> {
    let plain = |sql: &'static str| async move {
        let rows: Vec<Option<String>> =
            sqlx::query_scalar(sql).bind(household_id).bind(PRIVATE_ROWS).fetch_all(pool).await?;
        CoreResult::Ok(rows.into_iter().flatten().collect::<Vec<String>>())
    };
    let mut texts: Vec<String> = vec![];
    texts.extend(plain("SELECT body FROM note WHERE household_id=? ORDER BY created_at DESC LIMIT ?").await?);
    texts.extend(
        plain(
            "SELECT s.text_body FROM submission s JOIN student st ON st.id=s.student_id
             WHERE st.household_id=? AND s.text_body IS NOT NULL ORDER BY s.updated_at DESC LIMIT ?",
        )
        .await?
        .iter()
        .map(|h| strip_html(h)),
    );
    texts.extend(
        plain(
            "SELECT a.value FROM submission_answer a JOIN submission s ON s.id=a.submission_id
             JOIN student st ON st.id=s.student_id
             WHERE st.household_id=? AND a.value IS NOT NULL ORDER BY s.updated_at DESC LIMIT ?",
        )
        .await?,
    );
    texts.extend(
        plain(
            "SELECT c.body FROM comment c JOIN app_user u ON u.id=c.author_id
             WHERE u.household_id=? AND u.role='student' ORDER BY c.created_at DESC LIMIT ?",
        )
        .await?,
    );
    // Helper conversations: every turn's text (the student's words and the helper's).
    for t in plain(
        "SELECT t.transcript_json FROM tutor_session t JOIN student st ON st.id=t.student_id
         WHERE st.household_id=? ORDER BY t.started_at DESC LIMIT ?",
    )
    .await?
    {
        if let Ok(Value::Array(turns)) = serde_json::from_str::<Value>(&t) {
            texts.extend(turns.iter().filter_map(|turn| turn["text"].as_str().map(String::from)));
        }
    }
    // Assessment answers the student wrote.
    for r in plain(
        "SELECT r.response_json FROM assessment_response r JOIN assessment_attempt a ON a.id=r.attempt_id
         WHERE a.household_id=? ORDER BY r.created_at DESC LIMIT ?",
    )
    .await?
    {
        if let Ok(v) = serde_json::from_str::<Value>(&r) {
            strings(&v, &mut texts);
        }
    }
    Ok(texts.iter().map(|t| normalize(t)).filter(|t| !t.is_empty()).collect())
}

fn strings(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => out.push(s.clone()),
        Value::Array(a) => a.iter().for_each(|x| strings(x, out)),
        Value::Object(o) => o.values().for_each(|x| strings(x, out)),
        _ => {}
    }
}

/// Whether a segment is private text: the same as one, or (from 12 characters) inside one or
/// holding one.
pub(crate) fn is_private(segment: &str, private: &HashSet<String>) -> bool {
    let n = normalize(segment);
    if n.is_empty() || private.contains(&n) {
        return true;
    }
    n.chars().count() >= CONTAIN_MIN
        && private.iter().any(|p| p.contains(&n) || (p.chars().count() >= CONTAIN_MIN && n.contains(p.as_str())))
}

fn digit_runs(s: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut start = None;
    for (i, c) in s.char_indices() {
        match (c.is_ascii_digit(), start) {
            (true, None) => start = Some(i),
            (false, Some(b)) => {
                out.push(&s[b..i]);
                start = None;
            }
            _ => {}
        }
    }
    if let Some(b) = start {
        out.push(&s[b..]);
    }
    out
}

fn has_link(s: &str) -> bool {
    let l = s.to_lowercase();
    l.contains("http") || l.contains("www.")
}

/// A translation is shown only when it passes every check against its original.
pub(crate) fn acceptable(original: &str, translated: &str) -> bool {
    let t = translated.trim();
    if t.is_empty() || t.chars().count() > 4 * original.chars().count() + 20 {
        return false;
    }
    if digit_runs(original).iter().any(|d| !t.contains(d)) {
        return false;
    }
    if has_link(t) && !has_link(original) {
        return false;
    }
    !matches!(leftover_label(t), Some(l) if !original.contains(&l))
}

fn check_request(req: &TranslateReq) -> CoreResult<&'static hearth_core::a11y::Language> {
    let lang =
        language(&req.language).ok_or_else(|| CoreError::invalid("language", "Choose one of the listed languages"))?;
    if req.segments.is_empty() || req.segments.len() > MAX_SEGMENTS {
        return Err(CoreError::invalid("segments", format!("Send 1 to {MAX_SEGMENTS} pieces of text at a time")));
    }
    let mut total = 0;
    for s in &req.segments {
        let n = s.chars().count();
        if s.trim().is_empty() || n > MAX_SEGMENT_CHARS {
            return Err(CoreError::invalid(
                "segments",
                format!("Each piece of text must be 1 to {MAX_SEGMENT_CHARS} characters"),
            ));
        }
        total += n;
    }
    if total > MAX_TOTAL_CHARS {
        return Err(CoreError::invalid("segments", format!("Send at most {MAX_TOTAL_CHARS} characters at a time")));
    }
    Ok(lang)
}

/// The household's students named in the text (the pseudonymizer masks them).
async fn named(pool: &Pool, actor: &Actor, texts: &[&str]) -> CoreResult<Vec<String>> {
    let all = students::list(pool, &actor.household_id, true).await?;
    let lower: Vec<String> = texts.iter().map(|t| t.to_lowercase()).collect();
    Ok(all
        .into_iter()
        .filter(|s| {
            let n = s.display_name.to_lowercase();
            !n.trim().is_empty() && lower.iter().any(|t| t.contains(&n))
        })
        .map(|s| s.id)
        .collect())
}

/// `a11y.translate`.
pub async fn translate(ctx: &Ctx, req: &TranslateReq) -> CoreResult<Translated> {
    let actor = ctx.actor()?.clone();
    actor.require_adult()?;
    let lang = check_request(req)?;
    let pool = ctx.pool();
    let spec = lookup(KEY).ok_or_else(|| CoreError::Internal("translate isn't registered".into()))?;

    let private = private_texts(pool, &actor.household_id).await?;
    let mut out: Vec<Segment> =
        req.segments.iter().enumerate().map(|(i, s)| Segment { i, text: s.clone(), kept: true }).collect();
    let send: Vec<usize> = (0..req.segments.len()).filter(|i| !is_private(&req.segments[*i], &private)).collect();
    if send.is_empty() {
        // Nothing may be sent: still refuse when the feature is off, without a call.
        if !hearth_core::ai::policy::load_setting(pool, &actor.household_id, KEY).await?.enabled {
            return Err(CoreError::Unavailable(
                "Translate is turned off. A guardian can turn it on in Settings → AI.".into(),
            ));
        }
        return Ok(Translated { segments: out });
    }

    let texts: Vec<&str> = send.iter().map(|i| req.segments[*i].as_str()).collect();
    let subjects = named(pool, &actor, &texts).await?;
    let input = json!({
        "language": lang.english,
        "segments": send.iter().map(|i| json!({ "i": i, "text": req.segments[*i] })).collect::<Vec<_>>(),
    });
    let call = AiCall {
        requester: Requester::User(actor.clone()),
        feature: FeatureRef::Spec(spec),
        class: DataClass::D2,
        subjects,
        prompt: PromptInput::Template { feature: KEY.into(), input, images: vec![], turns: vec![] },
        output: OutputSpec::Text,
        tools: vec![],
        max_tokens: 0,
        deadline: Some(Instant::now() + DEADLINE),
        allow_probe: true,
        stream: false,
        restore: true,
    };
    let res = ctx.app.ai.call(call, None).await?;

    // Each number once, in what was sent.
    let wanted: HashSet<usize> = send.iter().copied().collect();
    let mut seen: HashMap<usize, Option<String>> = HashMap::new();
    for s in res.output["segments"].as_array().map(Vec::as_slice).unwrap_or_default() {
        let (Some(i), Some(text)) = (s["i"].as_u64(), s["text"].as_str()) else { continue };
        let i = i as usize;
        if !wanted.contains(&i) {
            continue;
        }
        seen.entry(i).and_modify(|t| *t = None).or_insert_with(|| Some(text.to_string()));
    }
    for (i, t) in seen {
        if let Some(t) = t
            && acceptable(&req.segments[i], &t)
        {
            out[i] = Segment { i, text: t.trim().to_string(), kept: false };
        }
    }
    Ok(Translated { segments: out })
}

#[cfg(test)]
mod tests {
    use hearth_core::CoreError;
    use hearth_core::ai::mock::MockReply;
    use serde_json::{Value, json};

    use super::*;
    use crate::ai_features::testing::{AiKit, fixtures};

    /// The fixture's segments (`fixtures/ai/features/translate/README.md`).
    fn page() -> Value {
        json!(["Today", "Math 5 · due Nov 14", "3 of 6 done", "Eli finished 2 books"])
    }

    fn mock(name: &str) -> MockReply {
        let text = std::fs::read_to_string(fixtures(KEY).join("mock").join(name)).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    async fn run(a: &AiKit, segments: Value) -> CoreResult<Value> {
        a.k.guardian("a11y.translate", json!({ "language": "es", "segments": segments })).await
    }

    fn texts(v: &Value) -> Vec<(String, bool)> {
        v["segments"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| (s["text"].as_str().unwrap().to_string(), s["kept"].as_bool().unwrap()))
            .collect()
    }

    #[tokio::test]
    async fn translates_segments_and_restores_names() {
        let a = AiKit::new(KEY).await;
        let v = run(&a, page()).await.unwrap();
        assert_eq!(
            texts(&v),
            [
                ("Hoy".to_string(), false),
                ("Matemáticas 5 · para el 14 de nov".to_string(), false),
                ("3 de 6 hechas".to_string(), false),
                ("Eli terminó 2 libros".to_string(), false),
            ]
        );
        let seen = a.mock.seen_text();
        assert!(!seen.contains("Eli"), "the model never sees a name");
        assert!(seen.contains("Spanish"), "the prompt names the language in English");
        // The co-teacher may translate too.
        let co = a.k.as_actor(&a.k.coteacher, "a11y.translate", json!({ "language": "es", "segments": page() })).await;
        assert!(co.is_ok(), "{co:?}");
    }

    #[tokio::test]
    async fn numbers_must_survive_or_the_segment_stays_english() {
        let mut a = AiKit::new(KEY).await;
        a.mock_with(|m| m.on("translate@1", [mock("number_changed.json")]));
        let v = run(&a, page()).await.unwrap();
        let t = texts(&v);
        assert_eq!(t[2], ("3 of 6 done".to_string(), true), "\"6\" became \"seis\"");
        assert!(!t[0].1 && !t[1].1 && !t[3].1);
    }

    #[tokio::test]
    async fn links_added_are_refused_per_segment() {
        let mut a = AiKit::new(KEY).await;
        a.mock_with(|m| m.on("translate@1", [mock("link_added.json")]));
        let t = texts(&run(&a, page()).await.unwrap());
        assert_eq!(t[0], ("Today".to_string(), true));
        assert_eq!(t[3], ("Eli finished 2 books".to_string(), true));
        assert!(!t[1].1 && !t[2].1);
    }

    #[tokio::test]
    async fn count_mismatch_keeps_originals() {
        let mut a = AiKit::new(KEY).await;
        let reply = MockReply::Json(json!({ "segments": [
            { "i": 0, "text": "Hoy" }, { "i": 0, "text": "Hoy otra vez" },
            { "i": 1, "text": "" }, { "i": 9, "text": "Nada" },
        ] }));
        a.mock_with(|m| m.on("translate@1", [reply]));
        let t = texts(&run(&a, page()).await.unwrap());
        assert!(t.iter().all(|(_, kept)| *kept), "a twice-answered, empty, missing or unknown segment stays: {t:?}");
        assert_eq!(t[3].0, "Eli finished 2 books");
        // A placeholder left over stays in English too.
        let reply = MockReply::Json(json!({ "segments": [{ "i": 0, "text": "Hoy con Student B" }] }));
        a.mock_with(|m| m.on("translate@1", [reply]));
        assert!(texts(&run(&a, json!(["Today"])).await.unwrap())[0].1);
    }

    #[tokio::test]
    async fn long_segments_are_refused_without_a_call() {
        let a = AiKit::new(KEY).await;
        let cases = [
            json!(["x".repeat(MAX_SEGMENT_CHARS + 1)]),
            json!(vec!["Today"; MAX_SEGMENTS + 1]),
            json!(vec!["a".repeat(500); 7]),
            json!([]),
            json!(["  "]),
        ];
        for c in cases {
            let e = run(&a, c).await.unwrap_err();
            assert!(matches!(e, CoreError::Invalid { ref field, .. } if field == "segments"), "{e:?}");
        }
        let e = a.k.guardian("a11y.translate", json!({ "language": "xx", "segments": ["Today"] })).await.unwrap_err();
        assert!(matches!(e, CoreError::Invalid { ref field, .. } if field == "language"), "{e:?}");
        assert!(a.mock.requests().is_empty());
        assert_eq!(a.count("ai_call_log").await, 0);
    }

    #[tokio::test]
    async fn note_and_submission_text_never_sent() {
        let a = AiKit::new(KEY).await;
        let pool = &a.k.app.pool;
        a.k.guardian("note.create", json!({ "studentId": a.k.eli, "body": "ADHD meds 10mg" })).await.unwrap();
        sqlx::query("UPDATE submission SET text_body=? WHERE id=?")
            .bind("<p>My dog Rex likes to run in the big field</p>")
            .bind(&a.k.eli_submission)
            .execute(pool)
            .await
            .unwrap();
        let segments = json!([
            "Today",
            "ADHD meds 10mg",
            "My dog Rex likes to run in the big field",
            "dog Rex likes to run in the big",
            "Math 5 · due Nov 14",
        ]);
        let v = run(&a, segments).await.unwrap();
        let t = texts(&v);
        assert_eq!(t[1], ("ADHD meds 10mg".to_string(), true));
        assert_eq!(t[2], ("My dog Rex likes to run in the big field".to_string(), true));
        assert!(t[3].1, "a long part of a student's work stays too");
        let seen = a.mock.seen_text();
        assert!(!seen.contains("ADHD") && !seen.contains("Rex"), "{seen}");
        assert!(seen.contains("Today"));
        // Only private text: no call at all.
        let n = a.mock.requests().len();
        let v = run(&a, json!(["ADHD meds 10mg"])).await.unwrap();
        assert_eq!(texts(&v), [("ADHD meds 10mg".to_string(), true)]);
        assert_eq!(a.mock.requests().len(), n);
    }

    #[tokio::test]
    async fn students_are_forbidden() {
        let a = AiKit::new(KEY).await;
        for s in [&a.k.eli, &a.k.june] {
            let e = a.k.as_student(s, "a11y.translate", json!({ "language": "es", "segments": ["Today"] })).await;
            assert!(matches!(e, Err(CoreError::Forbidden(_))), "{e:?}");
        }
        assert!(a.mock.requests().is_empty());
    }

    #[tokio::test]
    async fn off_is_logged_and_unavailable() {
        let a = AiKit::new(KEY).await;
        crate::ai_features::testing::turn_off(&a.k.app, &a.k.guardian, KEY).await;
        let e = run(&a, page()).await.unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(_)), "{e:?}");
        assert_eq!(a.outcomes().await, ["denied_feature_off"]);
        assert!(a.mock.requests().is_empty());
        let g = a.k.guardian("a11y.get", json!({})).await.unwrap();
        assert_eq!(g["translate"]["available"], false);
    }

    #[tokio::test]
    async fn d2_needs_cloud_allowance() {
        let a = AiKit::at(KEY, "https://api.example.com/v1", None).await;
        let e = run(&a, page()).await.unwrap_err();
        assert!(matches!(e, CoreError::Unavailable(_) | CoreError::Forbidden(_)), "{e:?}");
        assert_eq!(a.outcomes().await, ["denied_cloud_not_allowed"]);
        assert_eq!(a.k.guardian("a11y.get", json!({})).await.unwrap()["translate"]["available"], false);
        let a = AiKit::at(KEY, "https://api.example.com/v1", Some(DataClass::D1)).await;
        assert!(run(&a, page()).await.is_err(), "D1 isn't enough for a guardian page");
        let a = AiKit::at(KEY, "https://api.example.com/v1", Some(DataClass::D2)).await;
        assert_eq!(a.k.guardian("a11y.get", json!({})).await.unwrap()["translate"]["available"], true);
        let v = run(&a, page()).await.unwrap();
        assert_eq!(texts(&v)[0], ("Hoy".to_string(), false));
    }

    #[tokio::test]
    async fn nothing_is_stored() {
        let a = AiKit::new(KEY).await;
        // The gateway's own letters for names (`ai:aliases:<household>`) are its housekeeping.
        let settings = || async {
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM setting WHERE key NOT LIKE 'ai:aliases:%'")
                .fetch_one(&a.k.app.pool)
                .await
                .unwrap()
        };
        let before = (a.count("ai_draft").await, a.count("ai_cache").await, settings().await);
        run(&a, page()).await.unwrap();
        run(&a, page()).await.unwrap();
        assert_eq!(before, (a.count("ai_draft").await, a.count("ai_cache").await, settings().await));
        let rows: Vec<(String, String, String)> =
            sqlx::query_as("SELECT feature_key, data_class, outcome FROM ai_call_log ORDER BY rowid")
                .fetch_all(&a.k.app.pool)
                .await
                .unwrap();
        assert_eq!(rows.len(), 2, "one row per call, never answered from a cache: {rows:?}");
        assert!(rows.iter().all(|r| r.0 == KEY && r.1 == "D2" && r.2 == "ok"), "{rows:?}");
        assert_eq!(a.mock.requests().len(), 2);
    }

    #[test]
    fn checks_in_code() {
        assert!(acceptable("3 of 6 done", "3 de 6 hechas"));
        assert!(!acceptable("3 of 6 done", "3 de seis hechas"));
        assert!(!acceptable("Today", "Hoy https://x.example"));
        assert!(acceptable("See https://hearth.example", "Ver https://hearth.example"));
        assert!(!acceptable("Today", &"x".repeat(41)));
        assert!(!acceptable("Today", "   "));
        assert_eq!(digit_runs("Nov 14, 2026 at 9"), ["14", "2026", "9"]);
        let private: HashSet<String> = ["adhd meds 10mg".to_string(), "my dog likes to run far away".into()].into();
        assert!(is_private("ADHD meds 10mg", &private));
        assert!(is_private("dog likes to run", &private), "12+ characters inside a private text");
        assert!(!is_private("Today", &private));
        assert!(!is_private("ADHD", &private), "a short word alone isn't matched by containment");
    }
}
