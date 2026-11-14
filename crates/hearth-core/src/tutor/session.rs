//! Helper sessions and transcripts (`tutor_session`, ADR-149): one storage for every student helper.
//!
//! - **One session** per student, work (none for the portal-level helpers), helper and household
//!   day, created at the first use; a unique index on the open ones stops two first asks from making
//!   two. A session that reaches [`MAX_STUDENT_TURNS`](super::MAX_STUDENT_TURNS) student turns is
//!   ended and the next use starts another.
//! - **`transcript_json`** is what the student saw ([`Turn`]). **`withheld_json`** is for the
//!   guardian only ([`Withheld`]): blocked model replies, dropped quiz questions, the quiz key.
//!   A student's read never selects it ([`STUDENT_COLS`]).
//! - **One write API**: [`open_today`], [`append`], [`lock`] / [`unlock`] and [`end`]. Nothing else
//!   writes `tutor_session`. Time used grows with each turn, a pause counting at most five minutes.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::limits;
use crate::db::Pool;
use crate::time::{self, UtcTime};
use crate::{CoreError, CoreResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Who {
    Student,
    Helper,
}

/// Who wrote a helper turn: the model, or Hearth (a safe text in place of a blocked one, or a
/// "can't answer right now").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Model,
    Hearth,
}

/// One turn as the student saw it. `kind` marks the helpers' own turns (`word`, `read_aloud`,
/// `quiz`, `quiz_answer`, `dictation`, `flag`; hint and coach turns have none). `source`, `flag` and
/// `data` are for the guardian and never reach a student.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Turn {
    pub n: u32,
    pub who: Who,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<String>,
    /// The problem's label when the turn was written (item ids change when an assignment is edited).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_label: Option<String>,
    pub at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    /// Why Hearth replaced or refused this reply (`answer`, `worked`, `long`, `name`, `unreadable`,
    /// `rewrite`, `not_question`, `unavailable`, `quiz_dropped`, `unusable`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl Turn {
    pub fn new(n: u32, who: Who, text: impl Into<String>, at: UtcTime) -> Turn {
        Turn {
            n,
            who,
            text: text.into(),
            item_id: None,
            item_label: None,
            at: time::format_iso(at),
            source: None,
            flag: None,
            kind: None,
            data: None,
        }
    }
}

/// The `Withheld.reason` of a quiz's answers and whys, which the server reads to check an answer.
/// It is not a blocked reply.
pub const QUIZ_KEY: &str = "quiz_key";

/// Something Hearth kept from the student, for the guardian: turn `n`'s blocked original, a dropped
/// quiz question, or the quiz key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Withheld {
    pub n: u32,
    pub reason: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

/// What a student may see of a turn: never `source`, `flag`, `data` or anything withheld.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StudentTurn {
    pub n: u32,
    pub who: Who,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_label: Option<String>,
    pub at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

/// A session as its student sees it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StudentSession {
    pub id: String,
    pub feature: String,
    pub assignment_id: Option<String>,
    pub on_date: String,
    pub ended: bool,
    pub turns: Vec<StudentTurn>,
    /// Minutes left today with this helper; `None` for a helper that counts uses instead.
    pub minutes_left: Option<i64>,
    /// Hint tutor only: item id → hints left for that problem.
    pub hints_left: BTreeMap<String, i64>,
}

/// A turn as the guardian reads it, with what Hearth withheld from the student.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuardianTurn {
    pub n: u32,
    pub who: Who,
    pub text: String,
    pub item_id: Option<String>,
    pub item_label: Option<String>,
    pub at: String,
    pub source: Option<Source>,
    pub flag: Option<String>,
    pub kind: Option<String>,
    pub data: Option<Value>,
    /// The first thing Hearth withheld with this turn (a blocked reply's original, a dropped quiz
    /// question, the quiz key).
    pub withheld: Option<Withheld>,
    /// The rest, in the order they were kept (a quiz turn can hold several dropped questions and
    /// its key).
    pub also_withheld: Vec<Withheld>,
}

/// One conversation in the guardian's list.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummary {
    pub id: String,
    pub student_id: String,
    pub student_name: String,
    pub feature: String,
    pub assignment_id: Option<String>,
    pub assignment_title: Option<String>,
    pub course_title: Option<String>,
    pub on_date: String,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub messages: i64,
    pub hints: i64,
    pub blocked: i64,
    /// Time used, rounded up to whole minutes.
    pub minutes: i64,
    /// The guardian turned helpers off for this work (or its course).
    pub helper_off: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuardianSession {
    #[serde(flatten)]
    pub summary: SessionSummary,
    pub turns: Vec<GuardianTurn>,
}

/// A stored session, without what was withheld.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct SessionRow {
    pub id: String,
    pub student_id: String,
    pub assignment_id: Option<String>,
    pub feature_key: String,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub on_date: Option<String>,
    pub last_at: Option<String>,
    pub active_seconds: i64,
    pub transcript_json: String,
    pub hints_used: i64,
    pub blocked: i64,
    pub busy_since: Option<String>,
}

impl SessionRow {
    pub fn turns(&self) -> Vec<Turn> {
        serde_json::from_str(&self.transcript_json).unwrap_or_default()
    }

    /// The number the next turn takes.
    pub fn next_n(&self) -> u32 {
        self.turns().iter().map(|t| t.n).max().unwrap_or(0) + 1
    }

    pub fn student_turns(&self) -> usize {
        self.turns().iter().filter(|t| t.who == Who::Student).count()
    }
}

/// The columns a session is read with, for students as for everyone: never `withheld_json`.
pub const STUDENT_COLS: &str = "ts.id, ts.student_id, ts.assignment_id, ts.feature_key, ts.started_at, ts.ended_at, ts.on_date, ts.last_at, ts.active_seconds, ts.transcript_json, ts.hints_used, ts.blocked, ts.busy_since";

/// A session of this household (another household's is NotFound).
pub async fn get(pool: &Pool, household_id: &str, id: &str) -> CoreResult<SessionRow> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {STUDENT_COLS} FROM tutor_session ts JOIN student st ON st.id = ts.student_id WHERE ts.id=? AND st.household_id=?"
    )))
    .bind(id)
    .bind(household_id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| CoreError::not_found("helper conversation"))
}

async fn open_row(
    pool: &Pool,
    student_id: &str,
    key: &str,
    assignment_id: Option<&str>,
    day: &str,
) -> CoreResult<Option<SessionRow>> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {STUDENT_COLS} FROM tutor_session ts WHERE ts.student_id=? AND COALESCE(ts.assignment_id, '')=?
           AND ts.feature_key=? AND ts.on_date=? AND ts.ended_at IS NULL"
    )))
    .bind(student_id)
    .bind(assignment_id.unwrap_or(""))
    .bind(key)
    .bind(day)
    .fetch_optional(pool)
    .await?)
}

/// Today's open session for this student, work and helper, made if there is none. An open one from
/// an earlier day is ended at its last activity; a full one is ended and another started.
/// `assignment_id` is `None` for the portal-level helpers (word help, read-aloud, dictation).
pub async fn open_today(
    pool: &Pool,
    student_id: &str,
    key: &str,
    assignment_id: Option<&str>,
    now: UtcTime,
) -> CoreResult<SessionRow> {
    let day = time::format_date(limits::student_day(pool, student_id, now).await?);
    sqlx::query(
        "UPDATE tutor_session SET ended_at = COALESCE(last_at, started_at) WHERE student_id=? AND COALESCE(assignment_id, '')=?
           AND feature_key=? AND ended_at IS NULL AND (on_date IS NULL OR on_date <> ?)",
    )
    .bind(student_id)
    .bind(assignment_id.unwrap_or(""))
    .bind(key)
    .bind(&day)
    .execute(pool)
    .await?;
    if let Some(row) = open_row(pool, student_id, key, assignment_id, &day).await? {
        if row.student_turns() < super::MAX_STUDENT_TURNS {
            return Ok(row);
        }
        end(pool, &row, time::parse_iso(row.last_at.as_deref().unwrap_or(&row.started_at))?).await?;
    }
    let at = time::format_iso(now);
    // Two first uses of a day race here; the unique index keeps one.
    sqlx::query(
        "INSERT INTO tutor_session (id, student_id, assignment_id, feature_key, started_at, on_date, last_at)
         VALUES (?,?,?,?,?,?,?) ON CONFLICT DO NOTHING",
    )
    .bind(crate::ids::new_id())
    .bind(student_id)
    .bind(assignment_id)
    .bind(key)
    .bind(&at)
    .bind(&day)
    .bind(&at)
    .execute(pool)
    .await?;
    open_row(pool, student_id, key, assignment_id, &day)
        .await?
        .ok_or_else(|| CoreError::Internal("the helper session was not created".into()))
}

/// Today's open sessions of a student on one assignment, oldest first.
pub async fn open_for(pool: &Pool, student_id: &str, assignment_id: &str, now: UtcTime) -> CoreResult<Vec<SessionRow>> {
    let day = time::format_date(limits::student_day(pool, student_id, now).await?);
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {STUDENT_COLS} FROM tutor_session ts WHERE ts.student_id=? AND ts.assignment_id=? AND ts.on_date=?
           AND ts.ended_at IS NULL ORDER BY ts.started_at, ts.feature_key"
    )))
    .bind(student_id)
    .bind(assignment_id)
    .bind(&day)
    .fetch_all(pool)
    .await?)
}

/// Add turns (and what was withheld from them) to a session in one transaction. Each turn's
/// number must follow the session's last ([`SessionRow::next_n`]); a withheld entry names one of
/// the new turns. Time used grows by the gaps between the last activity, each turn and `now`, each
/// gap at most five minutes; `last_at` becomes `now`. A withheld entry other than the quiz key
/// counts as a blocked reply.
pub async fn append(
    pool: &Pool,
    row: &SessionRow,
    turns: &[Turn],
    withheld: &[Withheld],
    now: UtcTime,
) -> CoreResult<SessionRow> {
    append_with(pool, row, turns, withheld, None, now).await
}

/// A hint the student saw (the model's, or Hearth's safe hint in place of a blocked one): it counts
/// toward the problem's cap and, from S354, marks her next try on it as assisted.
#[derive(Debug, Clone)]
pub struct HintShown<'a> {
    pub assignment_id: &'a str,
    pub problem_label: &'a str,
    pub item_id: &'a str,
    pub replaced: bool,
}

/// [`append`], and in the same transaction the hint shown with these turns (`tutor_hint`, at
/// `now`, and the session's `hints_used`).
pub async fn append_with(
    pool: &Pool,
    row: &SessionRow,
    turns: &[Turn],
    withheld: &[Withheld],
    hint: Option<&HintShown<'_>>,
    now: UtcTime,
) -> CoreResult<SessionRow> {
    Ok(write(pool, row, turns, withheld, hint, false, now).await?.0)
}

/// [`append`] for a session two uses can write at once (the `word_help` day session holds word
/// help's lookups and the read-aloud turns, which take no lock): the turns are numbered in the
/// transaction from the session's last, in their order, and each withheld entry follows its turn.
/// Returns the session and the number the first new turn got.
pub async fn append_next(
    pool: &Pool,
    row: &SessionRow,
    turns: &[Turn],
    withheld: &[Withheld],
    now: UtcTime,
) -> CoreResult<(SessionRow, u32)> {
    write(pool, row, turns, withheld, None, true, now).await
}

async fn write(
    pool: &Pool,
    row: &SessionRow,
    turns: &[Turn],
    withheld: &[Withheld],
    hint: Option<&HintShown<'_>>,
    renumber: bool,
    now: UtcTime,
) -> CoreResult<(SessionRow, u32)> {
    let mut tx = pool.begin().await?;
    let (transcript, held, last_at, active): (String, String, Option<String>, i64) =
        sqlx::query_as("SELECT transcript_json, withheld_json, last_at, active_seconds FROM tutor_session WHERE id=?")
            .bind(&row.id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| CoreError::not_found("helper conversation"))?;
    let mut all: Vec<Turn> = serde_json::from_str(&transcript).unwrap_or_default();
    let mut kept: Vec<Withheld> = serde_json::from_str(&held).unwrap_or_default();
    let mut last_n = all.iter().map(|t| t.n).max().unwrap_or(0);
    let first = last_n + 1;
    // Renumbered: each turn and its withheld entries move by the same amount, in order.
    let (turns, withheld): (Vec<Turn>, Vec<Withheld>) = if renumber {
        let new_n = |old: u32| turns.iter().position(|t| t.n == old).map(|i| first + i as u32);
        let ts = turns.iter().enumerate().map(|(i, t)| Turn { n: first + i as u32, ..t.clone() }).collect();
        let ws = withheld.iter().map(|w| Withheld { n: new_n(w.n).unwrap_or(w.n), ..w.clone() }).collect();
        (ts, ws)
    } else {
        (turns.to_vec(), withheld.to_vec())
    };
    let (turns, withheld) = (turns.as_slice(), withheld.as_slice());
    let mut prev = last_at.as_deref().map(time::parse_iso).transpose()?;
    let mut seconds = active;
    for t in turns {
        if t.n <= last_n {
            return Err(CoreError::Internal(format!("turn {} does not follow turn {last_n}", t.n)));
        }
        last_n = t.n;
        let at = time::parse_iso(&t.at)?;
        if let Some(p) = prev {
            seconds += limits::add_seconds(p, at);
        }
        prev = Some(prev.map_or(at, |p| p.max(at)));
        all.push(t.clone());
    }
    if let Some(p) = prev {
        seconds += limits::add_seconds(p, now);
    }
    let last = prev.map_or(now, |p| p.max(now));
    if let Some(w) = withheld.iter().find(|w| !turns.iter().any(|t| t.n == w.n)) {
        return Err(CoreError::Internal(format!("withheld entry {} names no new turn", w.n)));
    }
    let blocked = withheld.iter().filter(|w| w.reason != QUIZ_KEY).count() as i64;
    kept.extend(withheld.iter().cloned());
    sqlx::query(
        "UPDATE tutor_session SET transcript_json=?, withheld_json=?, last_at=?, active_seconds=?, blocked = blocked + ?
         WHERE id=?",
    )
    .bind(serde_json::to_string(&all).map_err(CoreError::internal)?)
    .bind(serde_json::to_string(&kept).map_err(CoreError::internal)?)
    .bind(time::format_iso(last))
    .bind(seconds)
    .bind(blocked)
    .bind(&row.id)
    .execute(&mut *tx)
    .await?;
    if let Some(h) = hint {
        sqlx::query(
            "INSERT INTO tutor_hint (id, session_id, student_id, assignment_id, problem_label, assignment_item_id, at, replaced)
             VALUES (?,?,?,?,?,?,?,?)",
        )
        .bind(crate::ids::new_id())
        .bind(&row.id)
        .bind(&row.student_id)
        .bind(h.assignment_id)
        .bind(h.problem_label)
        .bind(h.item_id)
        .bind(time::format_iso(now))
        .bind(h.replaced)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE tutor_session SET hints_used = hints_used + 1 WHERE id=?")
            .bind(&row.id)
            .execute(&mut *tx)
            .await?;
    }
    let updated =
        sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {STUDENT_COLS} FROM tutor_session ts WHERE ts.id=?")))
            .bind(&row.id)
            .fetch_one(&mut *tx)
            .await?;
    tx.commit().await?;
    Ok((updated, first))
}

/// Mark a session as answering. A second use while one is answering is a Conflict; a lock older
/// than [`BUSY_SECONDS`](super::BUSY_SECONDS) is stale and taken over.
pub async fn lock(pool: &Pool, session_id: &str, now: UtcTime) -> CoreResult<()> {
    let stale = time::format_iso(now - chrono::Duration::seconds(super::BUSY_SECONDS));
    let n = sqlx::query("UPDATE tutor_session SET busy_since=? WHERE id=? AND (busy_since IS NULL OR busy_since < ?)")
        .bind(time::format_iso(now))
        .bind(session_id)
        .bind(&stale)
        .execute(pool)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(CoreError::Conflict("The helper is still answering.".into()));
    }
    Ok(())
}

pub async fn unlock(pool: &Pool, session_id: &str) -> CoreResult<()> {
    sqlx::query("UPDATE tutor_session SET busy_since=NULL WHERE id=?").bind(session_id).execute(pool).await?;
    Ok(())
}

/// End a session at `at` (an ended one stays as it is).
pub async fn end(pool: &Pool, row: &SessionRow, at: UtcTime) -> CoreResult<SessionRow> {
    sqlx::query("UPDATE tutor_session SET ended_at=?, busy_since=NULL WHERE id=? AND ended_at IS NULL")
        .bind(time::format_iso(at))
        .bind(&row.id)
        .execute(pool)
        .await?;
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {STUDENT_COLS} FROM tutor_session ts WHERE ts.id=?")))
        .bind(&row.id)
        .fetch_one(pool)
        .await?)
}

/// What Hearth withheld from a session's student (blocked replies, dropped quiz questions, the
/// quiz key), for the server's own checks (a quiz answer against its key). Never part of a
/// student's read.
pub async fn withheld(pool: &Pool, row: &SessionRow) -> CoreResult<Vec<Withheld>> {
    let held: String =
        sqlx::query_scalar("SELECT withheld_json FROM tutor_session WHERE id=?").bind(&row.id).fetch_one(pool).await?;
    Ok(serde_json::from_str(&held).unwrap_or_default())
}

/// The session as its student sees it.
pub async fn student_view(pool: &Pool, row: &SessionRow, now: UtcTime) -> CoreResult<StudentSession> {
    let turns = row
        .turns()
        .into_iter()
        .map(|t| StudentTurn {
            n: t.n,
            who: t.who,
            text: t.text,
            item_id: t.item_id,
            item_label: t.item_label,
            at: t.at,
            kind: t.kind,
        })
        .collect();
    let minutes_left = limits::minutes_left(pool, &row.student_id, &row.feature_key, now).await?;
    let mut hints_left = BTreeMap::new();
    if row.feature_key == "hint_tutor"
        && let Some(a) = &row.assignment_id
    {
        let cap = limits::limits(pool, &row.student_id, "hint_tutor").await?.hints_per_problem;
        let items: Vec<(String, String)> =
            sqlx::query_as("SELECT id, label FROM assignment_item WHERE assignment_id=? ORDER BY position")
                .bind(a)
                .fetch_all(pool)
                .await?;
        for (id, label) in items {
            let shown = limits::hints_shown(pool, &row.student_id, a, &label).await?;
            hints_left.insert(id, (cap - shown).max(0));
        }
    }
    Ok(StudentSession {
        id: row.id.clone(),
        feature: row.feature_key.clone(),
        assignment_id: row.assignment_id.clone(),
        on_date: row.on_date.clone().unwrap_or_default(),
        ended: row.ended_at.is_some(),
        turns,
        minutes_left,
        hints_left,
    })
}

#[derive(Debug, sqlx::FromRow)]
struct SummaryRow {
    id: String,
    student_id: String,
    student_name: String,
    feature_key: String,
    assignment_id: Option<String>,
    assignment_title: Option<String>,
    course_id: Option<String>,
    course_title: Option<String>,
    on_date: Option<String>,
    started_at: String,
    ended_at: Option<String>,
    transcript_json: String,
    hints_used: i64,
    blocked: i64,
    active_seconds: i64,
}

const SUMMARY_SQL: &str =
    "SELECT ts.id, ts.student_id, st.display_name AS student_name, ts.feature_key, ts.assignment_id,
    a.title AS assignment_title, a.course_id, c.title AS course_title, ts.on_date, ts.started_at, ts.ended_at,
    ts.transcript_json, ts.hints_used, ts.blocked, ts.active_seconds
  FROM tutor_session ts JOIN student st ON st.id = ts.student_id
  LEFT JOIN assignment a ON a.id = ts.assignment_id LEFT JOIN course c ON c.id = a.course_id";

async fn summarize(pool: &Pool, household_id: &str, r: SummaryRow) -> CoreResult<SessionSummary> {
    let helper_off = match &r.course_id {
        Some(c) => limits::is_off(pool, household_id, c, r.assignment_id.as_deref()).await?,
        None => false,
    };
    let messages = serde_json::from_str::<Vec<Turn>>(&r.transcript_json).map(|t| t.len()).unwrap_or(0) as i64;
    Ok(SessionSummary {
        id: r.id,
        student_id: r.student_id,
        student_name: r.student_name,
        feature: r.feature_key,
        assignment_id: r.assignment_id,
        assignment_title: r.assignment_title,
        course_title: r.course_title,
        on_date: r.on_date.unwrap_or_default(),
        started_at: r.started_at,
        ended_at: r.ended_at,
        messages,
        hints: r.hints_used,
        blocked: r.blocked,
        minutes: (r.active_seconds + 59) / 60,
        helper_off,
    })
}

/// The session as the guardian reads it: every turn, each with what Hearth withheld from it.
pub async fn guardian_view(pool: &Pool, household_id: &str, row: &SessionRow) -> CoreResult<GuardianSession> {
    let r: SummaryRow =
        sqlx::query_as(sqlx::AssertSqlSafe(format!("{SUMMARY_SQL} WHERE ts.id=? AND st.household_id=?")))
            .bind(&row.id)
            .bind(household_id)
            .fetch_optional(pool)
            .await?
            .ok_or_else(|| CoreError::not_found("helper conversation"))?;
    let summary = summarize(pool, household_id, r).await?;
    let held: String =
        sqlx::query_scalar("SELECT withheld_json FROM tutor_session WHERE id=?").bind(&row.id).fetch_one(pool).await?;
    let held: Vec<Withheld> = serde_json::from_str(&held).unwrap_or_default();
    let mut turns = vec![];
    for t in row.turns() {
        let item_label = match (&t.item_label, &t.item_id) {
            (Some(l), _) => Some(l.clone()),
            (None, Some(id)) => {
                sqlx::query_scalar("SELECT label FROM assignment_item WHERE id=?").bind(id).fetch_optional(pool).await?
            }
            (None, None) => None,
        };
        let mut mine = held.iter().filter(|w| w.n == t.n).cloned();
        let withheld = mine.next();
        let also_withheld = mine.collect();
        turns.push(GuardianTurn {
            n: t.n,
            who: t.who,
            text: t.text,
            item_id: t.item_id,
            item_label,
            at: t.at,
            source: t.source,
            flag: t.flag,
            kind: t.kind,
            data: t.data,
            withheld,
            also_withheld,
        });
    }
    Ok(GuardianSession { summary, turns })
}

/// `tutor.sessions` filters.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ListFilter {
    pub student_id: Option<String>,
    pub assignment_id: Option<String>,
    #[serde(default)]
    pub blocked_only: bool,
    /// At most 200; 100 when not given.
    pub limit: Option<u32>,
}

/// A household's conversations with at least one turn, newest first.
pub async fn list(pool: &Pool, household_id: &str, f: &ListFilter) -> CoreResult<Vec<SessionSummary>> {
    let limit = i64::from(f.limit.unwrap_or(100).clamp(1, 200));
    let rows: Vec<SummaryRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SUMMARY_SQL} WHERE st.household_id = ?1 AND ts.transcript_json <> '[]'
           AND (?2 IS NULL OR ts.student_id = ?2) AND (?3 IS NULL OR ts.assignment_id = ?3)
           AND (?4 = 0 OR ts.blocked > 0)
         ORDER BY ts.started_at DESC, ts.id LIMIT ?5"
    )))
    .bind(household_id)
    .bind(&f.student_id)
    .bind(&f.assignment_id)
    .bind(f.blocked_only)
    .bind(limit)
    .fetch_all(pool)
    .await?;
    let mut out = vec![];
    for r in rows {
        out.push(summarize(pool, household_id, r).await?);
    }
    Ok(out)
}
