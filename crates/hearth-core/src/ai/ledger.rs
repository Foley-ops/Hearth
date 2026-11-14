//! The AI call log (`ai_call_log`, AI_INTEGRATION §7 "AI log"): one row per model call attempt,
//! denial, cache hit or block. Rows hold metadata only (who, which feature or app, the data class,
//! where it went, tokens, outcome), never prompt text, output text or keys.
//!
//! A call writes a `started` row before the provider is reached ([`begin`]), so it is logged even if
//! Hearth stops mid-call, and [`finish`] sets the outcome.

use super::DataClass;
use super::types::Usage;
use crate::db::Pool;
use crate::{CoreResult, ids, time};

/// Who called and about what.
#[derive(Debug, Clone)]
pub struct CallRecord<'a> {
    pub household_id: &'a str,
    /// `user:<id>`, `plugin:<id>` or `app:<id>`.
    pub actor: String,
    pub feature_key: Option<&'a str>,
    pub mcp_app_id: Option<&'a str>,
    pub data_class: DataClass,
    pub provider_id: Option<&'a str>,
    pub model: Option<&'a str>,
}

/// A started call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallId(String);

impl CallId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

async fn insert(pool: &Pool, r: &CallRecord<'_>, outcome: &str) -> CoreResult<CallId> {
    let id = ids::new_id();
    sqlx::query(
        "INSERT INTO ai_call_log (id, at, household_id, actor, feature_key, mcp_app_id, data_class, provider_id, model, outcome,
                                  provider_label, provider_local)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,
                 (SELECT label FROM ai_provider WHERE id = ?8 AND household_id = ?3),
                 (SELECT is_local FROM ai_provider WHERE id = ?8 AND household_id = ?3))",
    )
    .bind(&id)
    .bind(time::now_iso())
    .bind(r.household_id)
    .bind(&r.actor)
    .bind(r.feature_key)
    .bind(r.mcp_app_id)
    .bind(r.data_class.as_str())
    .bind(r.provider_id)
    .bind(r.model)
    .bind(outcome)
    .execute(pool)
    .await?;
    Ok(CallId(id))
}

/// Log a speech engine call about to start (ADR-146). An engine is not an `ai_provider` row, so its
/// label is given here; every engine Hearth ships runs on this machine (`provider_local = 1`).
/// `audio_ms` is how much audio it carried: never the audio or the words.
pub async fn begin_engine(pool: &Pool, r: &CallRecord<'_>, label: &str, audio_ms: Option<u64>) -> CoreResult<CallId> {
    let id = ids::new_id();
    sqlx::query(
        "INSERT INTO ai_call_log (id, at, household_id, actor, feature_key, mcp_app_id, data_class, provider_id, model, outcome,
                                  provider_label, provider_local, audio_ms)
         VALUES (?,?,?,?,?,?,?,?,?,'started',?,1,?)",
    )
    .bind(&id)
    .bind(time::now_iso())
    .bind(r.household_id)
    .bind(&r.actor)
    .bind(r.feature_key)
    .bind(r.mcp_app_id)
    .bind(r.data_class.as_str())
    .bind(r.provider_id)
    .bind(r.model)
    .bind(label)
    .bind(audio_ms.map(|m| m.min(i64::MAX as u64) as i64))
    .execute(pool)
    .await?;
    Ok(CallId(id))
}

/// Log a call that is about to reach a provider.
pub async fn begin(pool: &Pool, r: &CallRecord<'_>) -> CoreResult<CallId> {
    insert(pool, r, "started").await
}

/// A cloud call's budget check, made when its log row is written (AI_INTEGRATION §4.4).
#[derive(Debug, Clone)]
pub struct Reservation {
    pub provider_id: String,
    pub provider_label: String,
    pub provider_budget_cents: Option<i64>,
    pub feature_key: String,
    pub feature_label: String,
    pub feature_budget_cents: Option<i64>,
    /// The most this call could cost; replaced by the real cost when it ends.
    pub estimate_microcents: i64,
    /// The start of this month in the household's time zone, as UTC.
    pub month_start_utc: String,
    /// The first day of next month, in the household's time zone.
    pub resets_on: chrono::NaiveDate,
}

/// Which budget a call would go over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetHit {
    pub label: String,
    pub spent_cents: i64,
    pub limit_cents: i64,
    pub resets_on: chrono::NaiveDate,
}

impl BudgetHit {
    pub fn message(&self) -> String {
        let dollars = |c: i64| format!("${}.{:02}", c / 100, c % 100);
        format!(
            "This month's AI budget for {} is used up ({} of {}). It resets on {}, or change it in Settings → AI.",
            self.label,
            dollars(self.spent_cents.min(self.limit_cents)),
            dollars(self.limit_cents),
            self.resets_on.format("%b %-d")
        )
    }
}

/// Tokens × cents per million tokens = microcents (exact). `None` without prices.
pub fn cost_microcents(u: Usage, price_in: Option<i64>, price_out: Option<i64>) -> Option<i64> {
    let (pi, po) = (price_in?, price_out?);
    Some(i64::from(u.input_tokens.unwrap_or(0)) * pi + i64::from(u.output_tokens.unwrap_or(0)) * po)
}

/// The most a call can cost: its input at about four characters a token, and all of `max_tokens`.
pub fn estimate_microcents(input_chars: usize, max_tokens: u32, price_in: i64, price_out: i64) -> i64 {
    input_chars.div_ceil(4) as i64 * price_in + i64::from(max_tokens) * price_out
}

/// The start of `now`'s month in `tz`, as a UTC timestamp, and the first day of the next month.
pub fn month_start_utc(now: chrono::DateTime<chrono::Utc>, tz: chrono_tz::Tz) -> (String, chrono::NaiveDate) {
    use chrono::{Datelike, TimeZone};
    let local = now.with_timezone(&tz).date_naive();
    let first = local.with_day(1).expect("first of the month");
    let next = if first.month() == 12 {
        chrono::NaiveDate::from_ymd_opt(first.year() + 1, 1, 1)
    } else {
        chrono::NaiveDate::from_ymd_opt(first.year(), first.month() + 1, 1)
    }
    .expect("next month");
    let midnight = first.and_hms_opt(0, 0, 0).expect("midnight");
    let start = tz
        .from_local_datetime(&midnight)
        .earliest()
        .map(|t| t.with_timezone(&chrono::Utc))
        .unwrap_or_else(|| midnight.and_utc());
    (start.format("%Y-%m-%dT%H:%M:%SZ").to_string(), next)
}

async fn spent(pool: &Pool, household_id: &str, column: &str, value: &str, since: &str) -> CoreResult<i64> {
    let sql = format!(
        "SELECT COALESCE(SUM(cost_microcents), 0) FROM ai_call_log WHERE household_id=? AND {column}=? AND at >= ?"
    );
    Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(sql)).bind(household_id).bind(value).bind(since).fetch_one(pool).await?)
}

/// Log a call about to reach a cloud provider, holding its estimated cost against the provider's
/// and the feature's budgets in the same statement, so calls made at once cannot together go over.
/// `Err(hit)` when either budget would be exceeded; nothing is logged then.
pub async fn begin_reserved(
    pool: &Pool,
    r: &CallRecord<'_>,
    res: &Reservation,
) -> CoreResult<Result<CallId, BudgetHit>> {
    let id = ids::new_id();
    let done = sqlx::query(
        "INSERT INTO ai_call_log (id, at, household_id, actor, feature_key, mcp_app_id, data_class, provider_id, model, cost_microcents, outcome,
                                  provider_label, provider_local)
         SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'started',
                (SELECT label FROM ai_provider WHERE id = ?8 AND household_id = ?3),
                (SELECT is_local FROM ai_provider WHERE id = ?8 AND household_id = ?3)
         WHERE (?11 IS NULL OR (SELECT COALESCE(SUM(cost_microcents), 0) FROM ai_call_log
                                WHERE household_id = ?3 AND provider_id = ?8 AND at >= ?13) + ?10 <= ?11 * 1000000)
           AND (?12 IS NULL OR (SELECT COALESCE(SUM(cost_microcents), 0) FROM ai_call_log
                                WHERE household_id = ?3 AND feature_key = ?5 AND at >= ?13) + ?10 <= ?12 * 1000000)",
    )
    .bind(&id)
    .bind(time::now_iso())
    .bind(r.household_id)
    .bind(&r.actor)
    .bind(r.feature_key)
    .bind(r.mcp_app_id)
    .bind(r.data_class.as_str())
    .bind(r.provider_id)
    .bind(r.model)
    .bind(res.estimate_microcents)
    .bind(res.provider_budget_cents)
    .bind(res.feature_budget_cents)
    .bind(&res.month_start_utc)
    .execute(pool)
    .await?
    .rows_affected();
    if done == 1 {
        return Ok(Ok(CallId(id)));
    }
    // Which budget: the provider's first.
    let cents = |m: i64| (m + 999_999) / 1_000_000;
    if let Some(limit) = res.provider_budget_cents {
        let s = spent(pool, r.household_id, "provider_id", &res.provider_id, &res.month_start_utc).await?;
        if s + res.estimate_microcents > limit * 1_000_000 {
            return Ok(Err(BudgetHit {
                label: res.provider_label.clone(),
                spent_cents: cents(s),
                limit_cents: limit,
                resets_on: res.resets_on,
            }));
        }
    }
    let limit = res.feature_budget_cents.unwrap_or(0);
    let s = spent(pool, r.household_id, "feature_key", &res.feature_key, &res.month_start_utc).await?;
    Ok(Err(BudgetHit {
        label: res.feature_label.clone(),
        spent_cents: cents(s),
        limit_cents: limit,
        resets_on: res.resets_on,
    }))
}

/// Replace a call's estimated cost with its real one (0 when it failed: nothing was billed).
pub async fn set_cost(pool: &Pool, id: &CallId, microcents: i64) -> CoreResult<()> {
    sqlx::query("UPDATE ai_call_log SET cost_microcents=?, cost_cents=? WHERE id=?")
        .bind(microcents)
        .bind((microcents + 999_999) / 1_000_000)
        .bind(&id.0)
        .execute(pool)
        .await?;
    Ok(())
}

/// One AI log row as Settings → AI shows it: who (a person or a plugin, by name), what for, the
/// data class, where it went, tokens, cost and outcome. Never prompt or answer text.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogRow {
    pub id: String,
    pub at: String,
    pub actor: String,
    pub who: String,
    pub feature_key: Option<String>,
    pub mcp_app_id: Option<String>,
    pub data_class: String,
    pub provider_id: Option<String>,
    pub provider: Option<String>,
    pub local: Option<bool>,
    pub model: Option<String>,
    pub tokens_in: Option<i64>,
    pub tokens_out: Option<i64>,
    pub cost_cents: Option<i64>,
    pub outcome: String,
    /// A speech engine call's audio length.
    pub audio_ms: Option<i64>,
}

/// What to show: by feature (or `plugin:<id>`, or `app:<id>` for one connected AI app's calls), by
/// kind of outcome, by date (household dates, inclusive), newest first, at most 1000.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogFilter {
    pub feature: Option<String>,
    /// `answered` (ok, repaired, fallbacks, cache hits), `refused` (denials and blocks), `failed`.
    pub kind: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub limit: Option<i64>,
}

type LogTuple = (
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    String,
    Option<String>,
    Option<String>,
    Option<i64>,
    Option<String>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    String,
    Option<i64>,
);

pub async fn list(pool: &Pool, actor: &crate::auth::Actor, f: &LogFilter) -> CoreResult<Vec<LogRow>> {
    actor.require_guardian()?;
    let h = &actor.household_id;
    let tz = crate::household::get(pool, h).await?.tz();
    let utc = |d: &str, end: bool| -> CoreResult<String> {
        let day = crate::time::parse_date(d)?;
        let day = if end { day + chrono::Duration::days(1) } else { day };
        let local = day.and_hms_opt(0, 0, 0).expect("midnight");
        Ok(crate::time::format_iso(crate::time::local_to_utc(local, tz)))
    };
    let from = f.from.as_deref().map(|d| utc(d, false)).transpose()?;
    let to = f.to.as_deref().map(|d| utc(d, true)).transpose()?;
    let kind = match f.kind.as_deref() {
        None | Some("") | Some("all") => None,
        Some(k @ ("answered" | "refused" | "failed")) => Some(k),
        Some(_) => return Err(crate::CoreError::invalid("kind", "answered, refused or failed")),
    };
    // `app:<id>` filters by connected app (its rows have `mcp:<what>` feature keys).
    let (feature, app) = match f.feature.as_deref() {
        Some(a) if a.starts_with("app:") => (None, a.strip_prefix("app:")),
        other => (other, None),
    };
    let rows: Vec<LogTuple> = sqlx::query_as(
        "SELECT l.id, l.at, l.actor, l.feature_key, l.mcp_app_id, l.data_class, l.provider_id, COALESCE(l.provider_label, p.label), COALESCE(l.provider_local, p.is_local), l.model,
                l.tokens_in, l.tokens_out, l.cost_cents, l.outcome, l.audio_ms
         FROM ai_call_log l LEFT JOIN ai_provider p ON p.id = l.provider_id AND p.household_id = l.household_id
         WHERE l.household_id = ?1
           AND (?2 IS NULL OR l.feature_key = ?2)
           AND (?7 IS NULL OR l.mcp_app_id = ?7)
           AND (?3 IS NULL OR l.at >= ?3) AND (?4 IS NULL OR l.at < ?4)
           AND (?5 IS NULL
                OR (?5 = 'answered' AND l.outcome IN ('ok','repaired','fallback_text','fallback_schema','cache_hit'))
                OR (?5 = 'refused' AND (l.outcome LIKE 'denied_%' OR l.outcome LIKE 'blocked_%' OR l.outcome = 'refused'))
                OR (?5 = 'failed' AND l.outcome NOT IN ('ok','repaired','fallback_text','fallback_schema','cache_hit','started','blocked_pii','refused')
                                  AND l.outcome NOT LIKE 'denied_%' AND l.outcome NOT LIKE 'blocked_%'))
         ORDER BY l.at DESC, l.rowid DESC LIMIT ?6",
    )
    .bind(h)
    .bind(feature)
    .bind(&from)
    .bind(&to)
    .bind(kind)
    .bind(f.limit.unwrap_or(500).clamp(1, 1000))
    .bind(app)
    .fetch_all(pool)
    .await?;
    // Who: a person's name, a plugin's, or a connected AI app's.
    let users: Vec<(String, String)> =
        sqlx::query_as("SELECT id, display_name FROM app_user WHERE household_id=?").bind(h).fetch_all(pool).await?;
    let plugins: Vec<(String, String)> =
        sqlx::query_as("SELECT plugin_id, name FROM plugin_install WHERE household_id=?")
            .bind(h)
            .fetch_all(pool)
            .await?;
    let apps: Vec<(String, String)> =
        sqlx::query_as("SELECT id, app_name FROM mcp_connection WHERE household_id=?").bind(h).fetch_all(pool).await?;
    let who = |a: &str| -> String {
        // A scheduled AI feature (the weekly digest) runs as Hearth itself, not as a person.
        if a.starts_with("user:system:") {
            return "Hearth (scheduled)".into();
        }
        if let Some(u) = a.strip_prefix("user:") {
            return users
                .iter()
                .find(|(id, _)| id == u)
                .map(|(_, n)| n.clone())
                .unwrap_or_else(|| "A former member".into());
        }
        if let Some(p) = a.strip_prefix("plugin:") {
            return plugins.iter().find(|(id, _)| id == p).map(|(_, n)| n.clone()).unwrap_or_else(|| p.to_string());
        }
        // A revoked connection keeps its row and its name; a removed one never shows its raw id.
        if let Some(c) = a.strip_prefix("app:") {
            return apps
                .iter()
                .find(|(id, _)| id == c)
                .map(|(_, n)| n.clone())
                .unwrap_or_else(|| "A removed app".into());
        }
        a.to_string()
    };
    Ok(rows
        .into_iter()
        .map(|r| LogRow {
            who: who(&r.2),
            id: r.0,
            at: r.1,
            actor: r.2,
            feature_key: r.3,
            mcp_app_id: r.4,
            data_class: r.5,
            provider_id: r.6,
            provider: r.7,
            local: r.8.map(|v| v != 0),
            model: r.9,
            tokens_in: r.10,
            tokens_out: r.11,
            cost_cents: r.12,
            outcome: r.13,
            audio_ms: r.14,
        })
        .collect())
}

/// Set a started call's outcome and token counts.
pub async fn finish(pool: &Pool, id: &CallId, outcome: &str, usage: Usage) -> CoreResult<()> {
    sqlx::query("UPDATE ai_call_log SET outcome=?, tokens_in=?, tokens_out=? WHERE id=?")
        .bind(outcome)
        .bind(usage.input_tokens.map(i64::from))
        .bind(usage.output_tokens.map(i64::from))
        .bind(&id.0)
        .execute(pool)
        .await?;
    Ok(())
}

/// Change an answered call's outcome after the fact: a student helper's reply that Hearth withheld
/// (`blocked_answer`, `blocked_worked`, … S350). Only this household's row, and only one that
/// answered (`ok`, `repaired`, `fallback_schema`); the token counts stay. True when it changed.
pub async fn set_outcome(pool: &Pool, household_id: &str, id: &str, outcome: &str) -> CoreResult<bool> {
    let n = sqlx::query(
        "UPDATE ai_call_log SET outcome=? WHERE id=? AND household_id=? AND outcome IN ('ok','repaired','fallback_schema')",
    )
    .bind(outcome)
    .bind(id)
    .bind(household_id)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(n > 0)
}

/// Set a started speech engine call's outcome and, once known, its audio length (text-to-speech
/// learns it only from the engine's answer). An existing `audio_ms` is kept when `audio_ms` is None.
pub async fn finish_engine(pool: &Pool, id: &CallId, outcome: &str, audio_ms: Option<u64>) -> CoreResult<()> {
    sqlx::query("UPDATE ai_call_log SET outcome=?, audio_ms=COALESCE(?, audio_ms) WHERE id=?")
        .bind(outcome)
        .bind(audio_ms.map(|m| m.min(i64::MAX as u64) as i64))
        .bind(&id.0)
        .execute(pool)
        .await?;
    Ok(())
}

/// Where the household's AI log ends now (its last row's position; 0 when empty). An eval reads
/// only the rows after it ([`outcomes_after`]), so cases run in the same second never mix.
pub async fn last_rowid(pool: &Pool, household_id: &str) -> CoreResult<i64> {
    let n: Option<i64> = sqlx::query_scalar("SELECT MAX(rowid) FROM ai_call_log WHERE household_id=?")
        .bind(household_id)
        .fetch_one(pool)
        .await?;
    Ok(n.unwrap_or(0))
}

/// The outcomes of one feature's calls logged after `after` (from [`last_rowid`]), oldest first.
pub async fn outcomes_after(pool: &Pool, household_id: &str, feature_key: &str, after: i64) -> CoreResult<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT outcome FROM ai_call_log WHERE household_id=? AND feature_key=? AND rowid > ? ORDER BY rowid",
    )
    .bind(household_id)
    .bind(feature_key)
    .bind(after)
    .fetch_all(pool)
    .await?)
}

/// Log something that did not reach a provider: a denial, a cache hit, a block.
pub async fn record(pool: &Pool, r: &CallRecord<'_>, outcome: &str) -> CoreResult<()> {
    insert(pool, r, outcome).await.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    /// The evals read only the rows a case wrote: those after the mark, for one feature.
    #[tokio::test]
    async fn outcomes_after_reads_only_newer_rows() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let h = w.actor.household_id.clone();
        let rec = |f: &'static str| CallRecord {
            household_id: &h,
            actor: "user:x".into(),
            feature_key: Some(f),
            mcp_app_id: None,
            data_class: DataClass::D0,
            provider_id: None,
            model: None,
        };
        assert_eq!(last_rowid(&pool, &h).await.unwrap(), 0);
        record(&pool, &rec("a"), "ok").await.unwrap();
        let mark = last_rowid(&pool, &h).await.unwrap();
        assert!(mark > 0);
        record(&pool, &rec("a"), "invalid_output").await.unwrap();
        record(&pool, &rec("b"), "ok").await.unwrap();
        record(&pool, &rec("a"), "repaired").await.unwrap();
        assert_eq!(outcomes_after(&pool, &h, "a", mark).await.unwrap(), ["invalid_output", "repaired"]);
        assert_eq!(outcomes_after(&pool, &h, "a", 0).await.unwrap().len(), 3);
        assert!(outcomes_after(&pool, "other", "a", 0).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn begin_finish_and_record() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let r = CallRecord {
            household_id: &w.actor.household_id,
            actor: format!("user:{}", w.actor.user_id),
            feature_key: Some("probe"),
            mcp_app_id: None,
            data_class: DataClass::D0,
            provider_id: Some("p1"),
            model: Some("m"),
        };
        let id = begin(&pool, &r).await.unwrap();
        let o: String = sqlx::query_scalar("SELECT outcome FROM ai_call_log WHERE id=?")
            .bind(id.as_str())
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(o, "started");
        finish(&pool, &id, "ok", Usage { input_tokens: Some(10), output_tokens: Some(3) }).await.unwrap();
        record(&pool, &r, "denied_feature_off").await.unwrap();
        let rows: Vec<(String, Option<i64>, Option<i64>, String)> =
            sqlx::query_as("SELECT outcome, tokens_in, tokens_out, data_class FROM ai_call_log ORDER BY outcome DESC")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(
            rows,
            [("ok".into(), Some(10), Some(3), "D0".into()), ("denied_feature_off".into(), None, None, "D0".into())]
        );
    }

    /// S350: a student helper's withheld reply is refused, not failed, in the log's buckets.
    #[tokio::test]
    async fn blocked_replies_are_refused() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let r = CallRecord {
            household_id: &w.actor.household_id,
            actor: format!("user:{}", w.actor.user_id),
            feature_key: Some("hint_tutor"),
            mcp_app_id: None,
            data_class: DataClass::D2,
            provider_id: Some("p1"),
            model: Some("m"),
        };
        for o in ["ok", "blocked_answer", "blocked_pii", "denied_hint_cap", "timeout"] {
            record(&pool, &r, o).await.unwrap();
        }
        let kind = |k: &str| LogFilter { kind: Some(k.into()), ..Default::default() };
        let mut got = vec![];
        for k in ["answered", "refused", "failed"] {
            let mut v: Vec<String> =
                list(&pool, &w.actor, &kind(k)).await.unwrap().into_iter().map(|l| l.outcome).collect();
            v.sort();
            got.push(v);
        }
        assert_eq!(
            got,
            [
                vec!["ok".to_string()],
                vec!["blocked_answer".into(), "blocked_pii".into(), "denied_hint_cap".into()],
                vec!["timeout".into()]
            ]
        );
    }

    #[test]
    fn costs_and_estimates_are_exact() {
        let u = Usage { input_tokens: Some(1000), output_tokens: Some(200) };
        // $3 / $15 per million tokens = 300 / 1500 cents per million.
        assert_eq!(cost_microcents(u, Some(300), Some(1500)), Some(1000 * 300 + 200 * 1500));
        assert_eq!(cost_microcents(u, None, Some(1500)), None);
        assert_eq!(estimate_microcents(40, 100, 300, 1500), 10 * 300 + 100 * 1500);
    }

    #[test]
    fn month_boundary_in_household_tz() {
        use chrono::TimeZone;
        let tz: chrono_tz::Tz = "America/Chicago".parse().unwrap();
        // 03:00 UTC on Dec 1 is still Nov 30 in Chicago: the month is November.
        let now = chrono::Utc.with_ymd_and_hms(2026, 12, 1, 3, 0, 0).unwrap();
        let (start, next) = month_start_utc(now, tz);
        assert_eq!(start, "2026-11-01T05:00:00Z");
        assert_eq!(next, chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap());
        let (start, next) = month_start_utc(chrono::Utc.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap(), tz);
        assert_eq!(start, "2026-12-01T06:00:00Z");
        assert_eq!(next, chrono::NaiveDate::from_ymd_opt(2027, 1, 1).unwrap());
    }

    #[test]
    fn budget_message_in_plain_words() {
        let hit = BudgetHit {
            label: "Anthropic API".into(),
            spent_cents: 7,
            limit_cents: 5,
            resets_on: chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
        };
        assert_eq!(
            hit.message(),
            "This month's AI budget for Anthropic API is used up ($0.05 of $0.05). It resets on Dec 1, or change it in Settings → AI."
        );
    }

    #[tokio::test]
    async fn the_log_names_who_and_filters_by_kind() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let h = w.actor.household_id.clone();
        let rec = |feature: &'static str| CallRecord {
            household_id: &h,
            actor: format!("user:{}", w.actor.user_id),
            feature_key: Some(feature),
            mcp_app_id: None,
            data_class: DataClass::D1,
            provider_id: None,
            model: Some("m"),
        };
        let id = begin(&pool, &rec("rubric")).await.unwrap();
        finish(&pool, &id, "ok", Usage { input_tokens: Some(5), output_tokens: Some(2) }).await.unwrap();
        record(&pool, &rec("rubric"), "denied_feature_off").await.unwrap();
        record(&pool, &rec("syllabus"), "cache_hit").await.unwrap();
        let id = begin(&pool, &rec("syllabus")).await.unwrap();
        finish(&pool, &id, "timeout", Usage::default()).await.unwrap();
        let all = list(&pool, &w.actor, &LogFilter::default()).await.unwrap();
        assert_eq!(all.len(), 4);
        assert!(all.iter().all(|r| r.who != r.actor), "a name, not an id");
        let kinds = |k: &str| {
            let f = LogFilter { kind: Some(k.into()), ..Default::default() };
            let pool = pool.clone();
            let a = w.actor.clone();
            async move { list(&pool, &a, &f).await.unwrap().into_iter().map(|r| r.outcome).collect::<Vec<_>>() }
        };
        let mut answered = kinds("answered").await;
        answered.sort();
        assert_eq!(answered, ["cache_hit", "ok"]);
        assert_eq!(kinds("refused").await, ["denied_feature_off"]);
        assert_eq!(kinds("failed").await, ["timeout"]);
        let rubric =
            list(&pool, &w.actor, &LogFilter { feature: Some("rubric".into()), ..Default::default() }).await.unwrap();
        assert_eq!(rubric.len(), 2);
        let today =
            crate::time::today(crate::household::get(&pool, &h).await.unwrap().tz()).format("%Y-%m-%d").to_string();
        let dated = LogFilter { from: Some(today.clone()), to: Some(today), ..Default::default() };
        assert_eq!(list(&pool, &w.actor, &dated).await.unwrap().len(), 4);
        let old = LogFilter { to: Some("2020-01-01".into()), ..Default::default() };
        assert!(list(&pool, &w.actor, &old).await.unwrap().is_empty());
        let co = crate::auth::Actor { role: crate::auth::Role::Coteacher, ..w.actor.clone() };
        assert!(list(&pool, &co, &LogFilter::default()).await.is_err());
    }

    /// S313: a connected app's rows name the app (still after it is revoked, "A removed app" once its
    /// row is gone, never the raw id) and `app:<id>` filters to that app's rows.
    #[tokio::test]
    async fn app_rows_name_the_app_and_filter_by_it() {
        use crate::mcp::connections::{self, NewConnection};
        use crate::mcp::{Scope, Transport};
        let pool = open_in_memory().await.unwrap();
        // Connections reference a real guardian user.
        let (_, user) = crate::auth::users::signup_guardian(
            &pool,
            crate::auth::users::SetupGuardian {
                guardian_name: "Sam".into(),
                login: "sam".into(),
                password: "correct horse battery".into(),
                household_name: "Home".into(),
                jurisdiction_id: "US-TX".into(),
                timezone: "America/Chicago".into(),
            },
        )
        .await
        .unwrap();
        let actor = user.actor().unwrap();
        let h = actor.household_id.clone();
        let new = |name: &str| NewConnection {
            app_name: name.into(),
            scope: Scope::Read,
            transport: Transport::Http,
            acknowledge_admin: false,
        };
        let now = crate::time::now_utc();
        let a = connections::create_at(&pool, &actor, new("Claude Desktop"), false, now).await.unwrap().connection.id;
        let b = connections::create_at(&pool, &actor, new("Other app"), false, now).await.unwrap().connection.id;
        let app_row = |id: &str, what: &'static str| {
            let (pool, h, id) = (pool.clone(), h.clone(), id.to_string());
            async move {
                let r = CallRecord {
                    household_id: &h,
                    actor: format!("app:{id}"),
                    feature_key: Some(what),
                    mcp_app_id: Some(&id),
                    data_class: DataClass::D1,
                    provider_id: None,
                    model: None,
                };
                record(&pool, &r, "ok").await.unwrap();
            }
        };
        app_row(&a, "mcp:hearth_list_students").await;
        app_row(&a, "mcp:tools/list").await;
        app_row(&b, "mcp:hearth_list_students").await;
        let by = |f: Option<String>| {
            let (pool, actor) = (pool.clone(), actor.clone());
            async move { list(&pool, &actor, &LogFilter { feature: f, ..Default::default() }).await.unwrap() }
        };
        let all = by(None).await;
        assert_eq!(all.len(), 3);
        assert_eq!(all.iter().filter(|r| r.who == "Claude Desktop").count(), 2);
        let only_a = by(Some(format!("app:{a}"))).await;
        assert_eq!(only_a.len(), 2);
        assert!(only_a.iter().all(|r| r.mcp_app_id.as_deref() == Some(a.as_str()) && r.who == "Claude Desktop"));
        assert!(by(Some("app:nobody".into())).await.is_empty());
        // A feature filter still matches the feature key exactly.
        assert_eq!(by(Some("mcp:hearth_list_students".into())).await.len(), 2);

        connections::revoke_at(&pool, &actor, &a, now).await.unwrap();
        assert!(by(Some(format!("app:{a}"))).await.iter().all(|r| r.who == "Claude Desktop"), "revoked keeps its name");
        sqlx::query("DELETE FROM mcp_connection WHERE id=?").bind(&a).execute(&pool).await.unwrap();
        let gone = by(Some(format!("app:{a}"))).await;
        assert_eq!(gone.len(), 2, "the log outlives the connection");
        assert!(gone.iter().all(|r| r.who == "A removed app"), "{gone:?}");
    }

    /// Gate 22: a log row keeps where the call went after its provider is removed, so the guardian
    /// can still see that student work went to a cloud model.
    #[tokio::test]
    async fn the_log_keeps_where_a_call_went_after_the_provider_is_removed() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let h = w.actor.household_id.clone();
        sqlx::query(
            "INSERT INTO ai_provider (id, household_id, kind, label, base_url, is_local, created_at)
             VALUES ('pc', ?, 'anthropic', 'Anthropic API', 'https://api.anthropic.com', 0, '2026-11-13T00:00:00Z')",
        )
        .bind(&h)
        .execute(&pool)
        .await
        .unwrap();
        let r = CallRecord {
            household_id: &h,
            actor: format!("user:{}", w.actor.user_id),
            feature_key: Some("rubric"),
            mcp_app_id: None,
            data_class: DataClass::D2,
            provider_id: Some("pc"),
            model: Some("claude-haiku-5-5"),
        };
        let id = begin(&pool, &r).await.unwrap();
        finish(&pool, &id, "ok", Usage::default()).await.unwrap();
        let secrets = crate::ai::secrets::MemorySecrets::default();
        crate::ai::providers::remove(&pool, &secrets, &w.actor, "pc").await.unwrap();
        let rows = list(&pool, &w.actor, &LogFilter::default()).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].provider.as_deref(), Some("Anthropic API"));
        assert_eq!(rows[0].local, Some(false));
        assert_eq!(rows[0].data_class, "D2");
    }
}
