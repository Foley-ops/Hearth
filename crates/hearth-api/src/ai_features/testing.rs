//! The AI feature test kit: the fixture household (`Kit`) with a local mock model, the feature
//! switched on, the shipped templates plus the test ones, and the mock answering from
//! `fixtures/ai/features/<key>/`. Every feature step's tests start from `AiKit::new("<key>")`.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use hearth_core::ai::mock::{MockFactory, MockProvider};
use hearth_core::ai::policy::{FeatureSetting, save_setting};
use hearth_core::ai::speech::SpeechEngines;
use hearth_core::ai::speech::mock::{FakeStt, FakeTts};
use hearth_core::ai::types::ChatRequest;
use hearth_core::ai::{DataClass, Locality};
use hearth_core::auth::Actor;
use hearth_core::{CoreError, CoreResult};
use serde_json::{Value, json};

use super::dummy;
use crate::App;
use crate::testkit::Kit;

/// The model every kit sets up.
pub(crate) const MODEL: &str = super::evals::MOCK_MODEL;

/// Tables `AiKit::count` may count (what accepting a draft could touch, and the AI's own tables).
const COUNTABLE: &[&str] = &[
    "ai_draft",
    "attachment",
    "ai_call_log",
    "ai_cache",
    "lesson",
    "unit",
    "course",
    "schedule_block",
    "block_exception",
    "block_lane",
    "assignment",
    "assignment_item",
    "item_attempt",
    "comment",
    "portfolio_item",
    "grade",
    "answer_key",
    "reading_entry",
    "comprehension_check",
    "rubric",
    "rhythm",
    "rhythm_block",
    "textbook",
    "structure_node",
    "term",
    "tutor_session",
    "tutor_hint",
    "tutor_off",
    "setting",
];

/// `fixtures/speech`: the spoken WAVs and what each says (`FakeStt::from_fixtures`).
pub(crate) fn speech_fixtures() -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/speech")
}

/// A fixture recording as the browser sends it: base64 of its 16 kHz WAV.
pub(crate) fn speech_b64(file: &str) -> String {
    use base64::Engine;
    let bytes = std::fs::read(speech_fixtures().join(file)).unwrap_or_else(|_| panic!("fixtures/speech/{file}"));
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

pub(crate) fn fixtures(key: &str) -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ai/features").join(key)
}

/// Switch a feature on for `actor`'s household. Test keys are written directly, because
/// `save_setting` only takes real feature keys.
pub(crate) async fn turn_on(app: &Arc<App>, actor: &Actor, key: &str, allow_cloud: Option<DataClass>) {
    if key.starts_with("test_") {
        sqlx::query(
            "INSERT INTO ai_feature_setting (feature_key, household_id, enabled, allow_cloud_class) VALUES (?,?,1,?)
             ON CONFLICT (feature_key, household_id) DO UPDATE SET enabled=1, allow_cloud_class=excluded.allow_cloud_class",
        )
        .bind(key)
        .bind(&actor.household_id)
        .bind(allow_cloud.map(DataClass::as_str))
        .execute(&app.pool)
        .await
        .unwrap();
    } else {
        let s = FeatureSetting { enabled: true, allow_cloud, ..Default::default() };
        save_setting(&app.pool, actor, key, &s).await.unwrap();
    }
}

pub(crate) async fn turn_off(app: &Arc<App>, actor: &Actor, key: &str) {
    sqlx::query("UPDATE ai_feature_setting SET enabled=0 WHERE feature_key=? AND household_id=?")
        .bind(key)
        .bind(&actor.household_id)
        .execute(&app.pool)
        .await
        .unwrap();
}

/// The evals' mock installer (one provider, one probed model with what `key` needs, `key` on),
/// plus the switch for a `test_` key, which `save_setting` does not take. Returns the provider id.
async fn install_mock(app: &Arc<App>, actor: &Actor, key: &str, url: &str, allow: Option<DataClass>) -> String {
    let p = super::evals::install_mock(app, actor, key, url, allow).await.unwrap();
    if key.starts_with("test_") {
        turn_on(app, actor, key, allow).await;
    }
    p
}

/// An API error as a run reports it, back as a `CoreError`.
fn error_from(e: &Value) -> CoreError {
    let message = e["message"].as_str().unwrap_or("").to_string();
    match e["code"].as_str().unwrap_or("") {
        "not_found" => CoreError::NotFound(message),
        "forbidden" => CoreError::Forbidden(message),
        "invalid" => CoreError::invalid(e["details"]["field"].as_str().unwrap_or(""), message),
        "conflict" => CoreError::Conflict(message),
        "unavailable" => CoreError::Unavailable(message),
        _ => CoreError::Internal(message),
    }
}

pub(crate) struct AiKit {
    pub k: Kit,
    pub mock: Arc<MockProvider>,
    key: String,
    /// The providers installed, first the one `new` made.
    pub(crate) providers: Vec<String>,
    locality: Locality,
    /// The fake speech-to-text engine, once `with_speech` or `with_stt` set one.
    stt: Option<Arc<FakeStt>>,
}

impl AiKit {
    /// A local provider and probed model; `key` switched on; the gateway's prompts are the shipped
    /// templates plus the test ones; the mock reads `fixtures/ai/features/<key>/`.
    pub async fn new(key: &str) -> Self {
        Self::at(key, super::evals::MOCK_URL, None).await
    }

    /// The same with the model at `url` (an https URL is a cloud model) and a cloud allowance.
    pub async fn at(key: &str, url: &str, allow: Option<DataClass>) -> Self {
        Self::on_kit(Kit::new().await, key, url, allow).await
    }

    /// `new` with a changed `hearth.toml`.
    pub async fn with_config(key: &str, edit: impl FnOnce(&mut hearth_core::config::Config)) -> Self {
        Self::on_kit(Kit::with_config(edit).await, key, super::evals::MOCK_URL, None).await
    }

    /// The same on a hosted Hearth (`server.hosted`), where student work needs the parental
    /// consent hosted mode lacks (S350).
    pub async fn hosted(key: &str, url: &str, allow: Option<DataClass>) -> Self {
        Self::on_kit(Kit::with_config(|c| c.server.hosted = true).await, key, url, allow).await
    }

    async fn on_kit(k: Kit, key: &str, url: &str, allow: Option<DataClass>) -> Self {
        let provider = install_mock(&k.app, &k.guardian, key, url, allow).await;
        k.app.ai.set_prompts(dummy::library());
        let locality = if url.starts_with("https://") { Locality::Cloud } else { Locality::Local };
        let mock = Arc::new(MockProvider::new("mock", locality));
        let mut a = AiKit { k, mock, key: key.into(), providers: vec![provider], locality, stt: None };
        a.mock_with(|m| m);
        a
    }

    /// Speech engines that are always ready (S348): `FakeStt` answering by fixture recording
    /// (`fixtures/speech/transcripts.json`) and `FakeTts`.
    pub fn with_speech(self) -> Self {
        self.with_stt(FakeStt::from_fixtures(&speech_fixtures()))
    }

    /// The same with this speech-to-text fake (a queued reply, a slow one).
    pub fn with_stt(mut self, stt: FakeStt) -> Self {
        let stt = Arc::new(stt);
        let engines = SpeechEngines::fake(Some(stt.clone()), Some(Arc::new(FakeTts::new())));
        self.k.app.ai.set_speech(Arc::new(engines));
        self.stt = Some(stt);
        self
    }

    /// The fake speech-to-text engine (`with_speech` first).
    pub fn stt(&self) -> &FakeStt {
        self.stt.as_deref().expect("with_speech() first")
    }

    /// Replace the mock (it still reads this feature's fixtures): `a.mock_with(|m| m.on(..))`.
    pub fn mock_with(&mut self, f: impl FnOnce(MockProvider) -> MockProvider) {
        let m = Arc::new(f(MockProvider::new("mock", self.locality).with_fixtures(&fixtures(&self.key))));
        let factory = self.providers.iter().fold(MockFactory::default(), |acc, p| acc.with(p, m.clone()));
        self.k.app.ai.set_factory(Arc::new(factory));
        self.mock = m;
    }

    /// Run a feature as `who` (`ai.run`, then `ai.run.poll` until done): the run's result, or its
    /// error.
    pub async fn run(&self, who: &Actor, feature: &str, input: Value) -> CoreResult<Value> {
        let started = self.k.as_actor(who, "ai.run", json!({ "feature": feature, "input": input })).await?;
        let id = started["runId"].as_str().expect("run id").to_string();
        self.follow(who, &id).await
    }

    /// Poll a run until it is done.
    pub async fn follow(&self, who: &Actor, run_id: &str) -> CoreResult<Value> {
        let mut after = 0;
        for _ in 0..200 {
            let s =
                self.k.as_actor(who, "ai.run.poll", json!({ "runId": run_id, "after": after, "waitMs": 2000 })).await?;
            after = s["seq"].as_u64().unwrap_or(after);
            if s["done"] == json!(true) {
                return match &s["error"] {
                    Value::Null => Ok(s["result"].clone()),
                    e => Err(error_from(e)),
                };
            }
        }
        panic!("the run never finished");
    }

    /// The pending drafts of `feature`, as the inbox lists them.
    pub async fn pending(&self, feature: &str) -> Vec<Value> {
        let all = self.k.guardian("draft.list", json!({ "status": "pending" })).await.unwrap();
        let mut v: Vec<Value> =
            all.as_array().unwrap().iter().filter(|d| d["featureKey"] == feature).cloned().collect();
        v.sort_by_key(|d| d["payload"]["meta"]["part"].as_u64().unwrap_or(0));
        v
    }

    /// Everything sent to the model, for "never contains" checks.
    pub fn sent(&self) -> String {
        self.mock.seen_text()
    }

    pub fn requests(&self) -> Vec<ChatRequest> {
        self.mock.requests()
    }

    /// Rewrite every model's capabilities (`caps_json`), e.g. `{"probeVersion":1,"images":false}`.
    pub async fn caps(&self, caps_json: &str) {
        sqlx::query("UPDATE ai_model SET caps_json=?").bind(caps_json).execute(&self.k.app.pool).await.unwrap();
    }

    /// Rows in one of a fixed list of tables.
    pub async fn count(&self, table: &'static str) -> i64 {
        assert!(COUNTABLE.contains(&table), "{table} is not in AiKit's countable tables");
        sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}")))
            .fetch_one(&self.k.app.pool)
            .await
            .unwrap()
    }

    /// `ai_call_log` outcomes, oldest first.
    pub async fn outcomes(&self) -> Vec<String> {
        sqlx::query_scalar("SELECT outcome FROM ai_call_log ORDER BY rowid").fetch_all(&self.k.app.pool).await.unwrap()
    }

    /// Household B (`isolation::other_household`) with the same mock model and `key` switched on.
    /// Returns B's guardian.
    pub async fn other_household(&mut self, key: &str) -> Actor {
        let b = crate::isolation::other_household(&self.k).await;
        let p = install_mock(&self.k.app, &b.guardian, key, "http://localhost:11435/v1", None).await;
        self.providers.push(p);
        self.mock_with(|m| m);
        b.guardian
    }
}

/// A listed draft's `meta.warnings` codes (none: empty).
pub(crate) fn warnings(draft: &Value) -> Vec<String> {
    draft["payload"]["meta"]["warnings"]
        .as_array()
        .map(|a| a.iter().filter_map(|w| w.as_str().map(String::from)).collect())
        .unwrap_or_default()
}

/// Give a textbook an answer key (`(problem, answer)` pairs), to prove it is never sent.
pub(crate) async fn seed_answer_key(k: &Kit, textbook_id: &str, entries: &[(&str, &str)]) {
    let entries: Vec<hearth_core::answers::keys::KeyEntry> = entries
        .iter()
        .map(|(p, a)| hearth_core::answers::keys::KeyEntry {
            problem_label: p.to_string(),
            answer: a.to_string(),
            require_lowest_terms: false,
        })
        .collect();
    hearth_core::answers::keys::set(&k.app.pool, &k.guardian, textbook_id, &entries).await.unwrap();
}

/// Wait until a model call is in flight (its log row says `started`).
pub(crate) async fn wait_started(k: &Kit) {
    for _ in 0..200 {
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_call_log WHERE outcome='started'")
            .fetch_one(&k.app.pool)
            .await
            .unwrap();
        if n > 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("no call started");
}

/// The household's local date now (the Kit's household is in America/Chicago).
pub(crate) async fn local_today(k: &Kit) -> chrono::NaiveDate {
    let h = hearth_core::household::get(&k.app.pool, &k.guardian.household_id).await.unwrap();
    hearth_core::time::local_date(chrono::Utc::now(), h.tz())
}

/// Eli's "Sample Math 6": 2 chapters of 6 sections, started 21 days ago at 3 sections a week, with
/// 2 sections done today. `burn_up` then gives `planned_now` 9 and `behind_by` 7 (on any weekday),
/// so the real `behind_plan` rule fires. Returns the textbook id.
pub(crate) async fn behind_textbook(k: &Kit) -> String {
    use hearth_core::books;
    let today = local_today(k).await;
    let tb = books::textbooks::add(
        &k.app.pool,
        &k.guardian,
        books::textbooks::TextbookInput {
            book: Some(books::BookInput {
                title: "Sample Math 6".into(),
                kind: "textbook".into(),
                ..Default::default()
            }),
            student_id: k.eli.clone(),
            course_id: Some(k.course.clone()),
            started_on: Some((today - chrono::Duration::days(21)).format("%Y-%m-%d").to_string()),
            pace_units_per_week: Some(3),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let tree = books::structure::quick_entry(
        &k.app.pool,
        &k.guardian,
        books::structure::QuickEntry {
            textbook_id: tb.row.id.clone(),
            chapters: 2,
            sections_per_chapter: vec![6],
            exercises_per_section: vec![4],
            ..Default::default()
        },
    )
    .await
    .unwrap();
    for s in tree[0].children.iter().take(2) {
        books::structure::set_status(&k.app.pool, &k.guardian, &s.node.id, "done").await.unwrap();
    }
    tb.row.id
}

/// June reads 3 chapters (30 minutes) today. Returns the reading entry id.
pub(crate) async fn reading_this_week(k: &Kit) -> String {
    use hearth_core::books;
    let today = local_today(k).await.format("%Y-%m-%d").to_string();
    let book = books::create(
        &k.app.pool,
        &k.guardian,
        books::BookInput { title: "The Wind in the Willows".into(), kind: "reading".into(), ..Default::default() },
    )
    .await
    .unwrap()
    .id;
    let entry = books::reading::start(
        &k.app.pool,
        &k.guardian,
        books::reading::StartInput {
            student_id: k.june.clone(),
            book_id: book,
            started_on: today.clone(),
            read_together: false,
        },
    )
    .await
    .unwrap()
    .id;
    books::reading::log_session(
        &k.app.pool,
        &k.guardian,
        books::reading::SessionInput {
            entry_id: entry.clone(),
            on_date: today,
            minutes: Some(30),
            pages: None,
            chapters: Some(3),
        },
    )
    .await
    .unwrap();
    entry
}

impl AiKit {
    /// Row counts of the tables accepting a draft could change, plus every block's start and length
    /// (moving a one-off block patches it in place, which a count can't see): equal before and
    /// after a run means a pending draft changed nothing.
    pub async fn live_counts(&self) -> Vec<(&'static str, String)> {
        let mut out = vec![];
        for t in [
            "lesson",
            "unit",
            "course",
            "schedule_block",
            "block_exception",
            "assignment",
            "assignment_item",
            "comment",
            "grade",
            "portfolio_item",
            "reading_entry",
            "comprehension_check",
            "rubric",
            "rhythm",
            "rhythm_block",
            "textbook",
        ] {
            out.push((t, self.count(t).await.to_string()));
        }
        let blocks: Option<String> = sqlx::query_scalar(
            "SELECT group_concat(id || '|' || start_at || '|' || duration_min, ',') FROM (SELECT * FROM schedule_block ORDER BY id)",
        )
        .fetch_one(&self.k.app.pool)
        .await
        .unwrap();
        out.push(("schedule_block times", blocks.unwrap_or_default()));
        // An exception is upserted per (block, occurrence, kind), so a count can miss a change too.
        let exceptions: Option<String> = sqlx::query_scalar(
            "SELECT group_concat(id || '|' || kind || '|' || coalesce(new_start_at, '') || '|' || coalesce(new_duration_min, '') || '|' || coalesce(status, ''), ',') FROM (SELECT * FROM block_exception ORDER BY id)",
        )
        .fetch_one(&self.k.app.pool)
        .await
        .unwrap();
        out.push(("block_exception changes", exceptions.unwrap_or_default()));
        // Attaching a rubric changes an assignment in place (S330), which a count can't see.
        let rubrics: Option<String> = sqlx::query_scalar(
            "SELECT group_concat(id || '|' || coalesce(rubric_id, ''), ',') FROM (SELECT * FROM assignment ORDER BY id)",
        )
        .fetch_one(&self.k.app.pool)
        .await
        .unwrap();
        out.push(("assignment rubrics", rubrics.unwrap_or_default()));
        out
    }
}

/// Eli's next "Practice 1.2" session: an assignment in `k.course` and a one-off 40-minute block in
/// Eli's lane linked to it, tomorrow (household time) at 15:00Z. Returns (block id, assignment id).
pub(crate) async fn future_course_block(k: &Kit) -> (String, String) {
    let today = local_today(k).await;
    let work = hearth_core::assignments::create(
        &k.app.pool,
        &k.guardian,
        hearth_core::assignments::AssignmentInput {
            course_id: k.course.clone(),
            student_id: k.eli.clone(),
            title: "Section 1.2".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .row
    .id;
    let hid = &k.guardian.household_id;
    let cat = hearth_core::categories::by_key(&k.app.pool, hid, &hearth_core::categories::student_key(&k.eli))
        .await
        .unwrap()
        .id;
    let block = hearth_core::scheduler::blocks::insert(
        &k.app.pool,
        hid,
        &hearth_core::scheduler::blocks::NewBlock {
            title: "Practice 1.2".into(),
            category_id: cat,
            start_at: format!("{}T15:00:00Z", (today + chrono::Duration::days(1)).format("%Y-%m-%d")),
            duration_min: 40,
            student_ids: vec![k.eli.clone()],
            assignment_id: Some(work.clone()),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .row
    .id;
    (block, work)
}

/// A `section_slowdown` (B1) flag on `textbook` as the rule writes one, ending `today`: section
/// "1.2" took 42 minutes against a usual 18.
pub(crate) fn slowdown_flag(textbook: &str, today: chrono::NaiveDate) -> hearth_core::analytics::flags::Flag {
    hearth_core::analytics::flags::Flag {
        rule: "section_slowdown".into(),
        metric: "B1".into(),
        subject: textbook.into(),
        title: "Section 1.2 took about 2.3 times as long as usual".into(),
        detail: "About 42 active minutes. Eli's typical section in Sample Math 5 takes 18 minutes.".into(),
        rule_text: "section time > 2 × median, or the latest 3 above the 75th percentile; 5+ sections".into(),
        severity: 2,
        numbers: json!({ "section": "1.2", "minutes": 42.0, "median": 18.0 }),
        thresholds: json!({ "factor": 2.0, "percentile": 75.0, "minSections": 5 }),
        from: today,
        to: today,
    }
}

/// Store a flag for `student` with `status` (`active`, `snoozed`, `dismissed`, `resolved`), as the
/// nightly check would. Tests store flags directly so each one controls the flag exactly; only
/// paths that never refresh flags may rely on it. Returns the flag id.
pub(crate) async fn seed_flag(
    k: &Kit,
    student: &str,
    flag: &hearth_core::analytics::flags::Flag,
    status: &str,
) -> String {
    let id = hearth_core::ids::new_id();
    let at = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    sqlx::query(
        "INSERT INTO progress_flag (id, household_id, student_id, rule, fingerprint, flag_json, status, raised_at, updated_at)
         VALUES (?,?,?,?,?,?,?,?,?)",
    )
    .bind(&id)
    .bind(&k.guardian.household_id)
    .bind(student)
    .bind(&flag.rule)
    .bind(format!("{}:{}", flag.rule, flag.subject))
    .bind(serde_json::to_string(flag).unwrap())
    .bind(status)
    .bind(&at)
    .bind(&at)
    .execute(&k.app.pool)
    .await
    .unwrap();
    id
}

/// A flag's stored status.
pub(crate) async fn flag_status(k: &Kit, id: &str) -> String {
    sqlx::query_scalar("SELECT status FROM progress_flag WHERE id=?").bind(id).fetch_one(&k.app.pool).await.unwrap()
}

/// Eli's first tries on a section: an assignment in `k.course` made from `node` with one item per
/// label, and an `item_attempt` at attempt 1 for each (`true` = right), as auto-checking writes
/// them. B3 then counts them. Returns the assignment id.
pub(crate) async fn seed_first_tries(k: &Kit, node: &str, tries: &[(&str, bool)]) -> String {
    let a = hearth_core::assignments::create(
        &k.app.pool,
        &k.guardian,
        hearth_core::assignments::AssignmentInput {
            course_id: k.course.clone(),
            student_id: k.eli.clone(),
            structure_node_id: Some(node.to_string()),
            title: "Section work".into(),
            answer_mode: Some("answer".into()),
            grading_mode: Some("auto".into()),
            items: tries
                .iter()
                .map(|(l, _)| hearth_core::assignments::ItemInput { label: l.to_string(), ..Default::default() })
                .collect(),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    for (item, (_, right)) in a.items.iter().zip(tries) {
        sqlx::query(
            "INSERT INTO item_attempt (id, assignment_item_id, student_id, attempt_no, result, assisted, at)
             VALUES (?, ?, ?, 1, ?, 0, ?)",
        )
        .bind(hearth_core::ids::new_id())
        .bind(&item.id)
        .bind(&k.eli)
        .bind(if *right { "correct" } else { "incorrect" })
        .bind(hearth_core::time::now_iso())
        .execute(&k.app.pool)
        .await
        .unwrap();
    }
    a.row.id
}
