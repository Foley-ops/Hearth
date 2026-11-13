//! The flag lifecycle (PROGRESS_ANALYTICS §4): flags are computed nightly and on demand, kept in
//! `progress_flag`, and can be dismissed or snoozed for two weeks. A flag that stops firing is
//! resolved; one that was dismissed stays dismissed until it stops firing and later fires again.
//! At most three active flags per student are shown; the rest wait in a list, ranked by severity.

use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::Serialize;
use serde_json::json;

use super::flags::{self, Flag, Outcome, Settings};
use super::{grades, habits, reading, textbooks, week_start};
use crate::auth::Actor;
use crate::db::Pool;
use crate::{CoreError, CoreResult, audit, household, ids, terms, time};

/// Flags shown at once per student.
pub const SHOWN: usize = 3;
/// How long "Snooze" hides a flag.
pub const SNOOZE_DAYS: i64 = 14;

/// A stored flag.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredFlag {
    pub id: String,
    pub student_id: String,
    /// `active`, `snoozed`, `dismissed` or `resolved`.
    pub status: String,
    pub raised_at: String,
    pub snoozed_until: Option<String>,
    #[serde(flatten)]
    pub flag: Flag,
}

/// A student's flags as the Progress page shows them.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlagList {
    /// At most three, most serious first.
    pub shown: Vec<StoredFlag>,
    /// Other active flags, ranked.
    pub waiting: Vec<StoredFlag>,
}

fn fingerprint(f: &Flag) -> String {
    format!("{}:{}", f.rule, f.subject)
}

/// Run every rule for a student on `today` (the household's date).
pub async fn evaluate(pool: &Pool, household_id: &str, student_id: &str, now: DateTime<Utc>) -> CoreResult<Vec<Flag>> {
    let hh = household::get(pool, household_id).await?;
    let tz = hh.tz();
    let today = time::local_date(now, tz);
    let s: Settings = flags::load_settings(pool, household_id).await?;
    let name: String = sqlx::query_scalar("SELECT display_name FROM student WHERE id=? AND household_id=?")
        .bind(student_id)
        .bind(household_id)
        .fetch_one(pool)
        .await?;
    let mut out: Vec<Outcome> = Vec::new();

    // Reading.
    let (books, sessions) = reading::load(pool, student_id).await?;
    out.push(flags::reading_pace_drop(&sessions, today, &s));
    out.push(flags::long_book(&books, &name, &s));

    // Textbooks in use.
    let tbs: Vec<String> = sqlx::query_scalar("SELECT id FROM textbook WHERE student_id=? AND status='in_use'")
        .bind(student_id)
        .fetch_all(pool)
        .await?;
    for tb in tbs {
        let book = textbooks::load(pool, &tb, tz).await?;
        out.push(flags::section_slowdown(&book, &name, &s, today));
        if book.started_on.is_some() {
            out.push(flags::behind_plan(&textbooks::burn_up(&book, today), &book.title, &s, today));
        }
    }

    // Grades this term (the baseline restarts each term).
    let term_start = term_start(pool, household_id, today).await?;
    let (items, tries) = grades::load(pool, student_id, tz).await?;
    let items: Vec<grades::GradedItem> = items.into_iter().filter(|i| term_start.is_none_or(|t| i.on >= t)).collect();
    let mut courses: Vec<String> =
        items.iter().map(|i| i.course_id.clone()).chain(tries.iter().map(|t| t.course_id.clone())).collect();
    courses.sort();
    courses.dedup();
    for c in &courses {
        let title: String = sqlx::query_scalar("SELECT title FROM course WHERE id=?")
            .bind(c)
            .fetch_optional(pool)
            .await?
            .unwrap_or_else(|| c.clone());
        out.push(flags::grade_drift(&items, c, &title, &s));
        out.push(flags::slow_slide(&items, c, &title, &s));
        out.push(flags::consecutive_declines(&items, c, &title, &s));
        out.push(flags::practice_test_gap(&items, c, &title, today, &s));
        out.push(flags::crutch_pattern(
            &tries,
            c,
            &title,
            term_start.unwrap_or(today - Duration::weeks(12)),
            today,
            &s,
        ));
    }

    // Schedule: the last few whole weeks.
    let from = week_start(today) - Duration::weeks(s.carry_weeks as i64 + 1);
    let occs = habits::load(pool, household_id, student_id, from, today, tz, now).await?;
    out.extend(flags::carry_over_buildup(&habits::adherence(&occs, from, today), today, &s));

    Ok(out.into_iter().filter_map(Outcome::flag).collect())
}

type Row = (String, String, String, String, Option<String>, String);

/// Store what `evaluate` found: new flags are raised (and the plugin event emitted), ones still
/// firing are refreshed, ones that stopped firing are resolved.
pub async fn persist(
    pool: &Pool,
    household_id: &str,
    student_id: &str,
    found: &[Flag],
    now: DateTime<Utc>,
) -> CoreResult<()> {
    let at = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let open: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT id, fingerprint, status FROM progress_flag WHERE household_id=? AND student_id=? AND status IN ('active','snoozed','dismissed')",
    )
    .bind(household_id)
    .bind(student_id)
    .fetch_all(pool)
    .await?;
    for f in found {
        let fp = fingerprint(f);
        let json = serde_json::to_string(f).map_err(CoreError::internal)?;
        if let Some((id, _, _)) = open.iter().find(|(_, p, _)| *p == fp) {
            sqlx::query("UPDATE progress_flag SET flag_json=?, updated_at=? WHERE id=?")
                .bind(&json)
                .bind(&at)
                .bind(id)
                .execute(pool)
                .await?;
        } else {
            let id = ids::new_id();
            sqlx::query(
                "INSERT INTO progress_flag (id, household_id, student_id, rule, fingerprint, flag_json, status, raised_at, updated_at)
                 VALUES (?,?,?,?,?,?,'active',?,?)",
            )
            .bind(&id)
            .bind(household_id)
            .bind(student_id)
            .bind(&f.rule)
            .bind(&fp)
            .bind(&json)
            .bind(&at)
            .bind(&at)
            .execute(pool)
            .await?;
            let ev = json!({ "flag_id": id, "student_id": student_id, "rule": f.rule });
            crate::plugins::events::emit(pool, household_id, "progress.flag_raised", ev).await;
        }
    }
    for (id, fp, _) in &open {
        if !found.iter().any(|f| fingerprint(f) == *fp) {
            sqlx::query("UPDATE progress_flag SET status='resolved', updated_at=? WHERE id=?")
                .bind(&at)
                .bind(id)
                .execute(pool)
                .await?;
        }
    }
    Ok(())
}

/// Compute a student's flags now (on demand).
pub async fn refresh(pool: &Pool, household_id: &str, student_id: &str, now: DateTime<Utc>) -> CoreResult<()> {
    let found = evaluate(pool, household_id, student_id, now).await?;
    persist(pool, household_id, student_id, &found, now).await
}

fn stored(r: Row) -> Option<StoredFlag> {
    let (id, student_id, status, raised_at, snoozed_until, json) = r;
    Some(StoredFlag { id, student_id, status, raised_at, snoozed_until, flag: serde_json::from_str(&json).ok()? })
}

/// A student's flags to show (guardians). Snoozed flags come back once their date has passed.
pub async fn list(pool: &Pool, actor: &Actor, student_id: &str, now: DateTime<Utc>) -> CoreResult<FlagList> {
    actor.require_guardian()?;
    crate::students::get_in(pool, actor, student_id).await?;
    let at = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    sqlx::query("UPDATE progress_flag SET status='active', snoozed_until=NULL WHERE household_id=? AND student_id=? AND status='snoozed' AND snoozed_until <= ?")
        .bind(&actor.household_id)
        .bind(student_id)
        .bind(&at)
        .execute(pool)
        .await?;
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, student_id, status, raised_at, snoozed_until, flag_json FROM progress_flag
         WHERE household_id=? AND student_id=? AND status='active'",
    )
    .bind(&actor.household_id)
    .bind(student_id)
    .fetch_all(pool)
    .await?;
    let mut all: Vec<StoredFlag> = rows.into_iter().filter_map(stored).collect();
    all.sort_by(|a, b| {
        b.flag.severity.cmp(&a.flag.severity).then(b.flag.to.cmp(&a.flag.to)).then(a.flag.rule.cmp(&b.flag.rule))
    });
    let waiting = all.split_off(all.len().min(SHOWN));
    Ok(FlagList { shown: all, waiting })
}

/// One flag (guardians).
pub async fn get(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<StoredFlag> {
    actor.require_guardian()?;
    let r: Option<Row> = sqlx::query_as(
        "SELECT id, student_id, status, raised_at, snoozed_until, flag_json FROM progress_flag WHERE household_id=? AND id=?",
    )
    .bind(&actor.household_id)
    .bind(id)
    .fetch_optional(pool)
    .await?;
    r.and_then(stored).ok_or_else(|| CoreError::not_found("flag"))
}

/// Dismiss: it stays hidden until the finding goes away and later comes back.
pub async fn dismiss(pool: &Pool, actor: &Actor, id: &str, now: DateTime<Utc>) -> CoreResult<StoredFlag> {
    get(pool, actor, id).await?;
    sqlx::query("UPDATE progress_flag SET status='dismissed', dismissed_by=?, updated_at=? WHERE id=?")
        .bind(&actor.user_id)
        .bind(now.format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .bind(id)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "progress.dismissFlag", id, json!({})).await?;
    get(pool, actor, id).await
}

/// Snooze for two weeks.
pub async fn snooze(pool: &Pool, actor: &Actor, id: &str, now: DateTime<Utc>) -> CoreResult<StoredFlag> {
    get(pool, actor, id).await?;
    let until = (now + Duration::days(SNOOZE_DAYS)).format("%Y-%m-%dT%H:%M:%SZ").to_string();
    sqlx::query("UPDATE progress_flag SET status='snoozed', snoozed_until=?, updated_at=? WHERE id=?")
        .bind(&until)
        .bind(now.format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .bind(id)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "progress.snoozeFlag", id, json!({ "until": until })).await?;
    get(pool, actor, id).await
}

/// Each student's most serious active flag, for Today's "Needs you" (guardians only): (student id, flag).
pub async fn top_per_student(pool: &Pool, actor: &Actor, now: DateTime<Utc>) -> CoreResult<Vec<(String, StoredFlag)>> {
    if !actor.is_guardian() {
        return Ok(vec![]);
    }
    let students: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT student_id FROM progress_flag WHERE household_id=? AND status IN ('active','snoozed')",
    )
    .bind(&actor.household_id)
    .fetch_all(pool)
    .await?;
    let mut out = Vec::new();
    for s in students {
        if let Some(f) = list(pool, actor, &s, now).await?.shown.into_iter().next() {
            out.push((s, f));
        }
    }
    Ok(out)
}

/// The nightly run: once per household per local day, refresh every active student's flags.
/// Returns how many students were computed.
pub async fn nightly(pool: &Pool, now: DateTime<Utc>) -> CoreResult<usize> {
    let households: Vec<(String, String)> =
        sqlx::query_as("SELECT id, timezone FROM household").fetch_all(pool).await?;
    let mut n = 0;
    for (h, tz) in households {
        let today = time::local_date(now, time::parse_tz(&tz).unwrap_or(chrono_tz::UTC)).format("%Y-%m-%d").to_string();
        let key = format!("progress.lastRun:{h}");
        if crate::settings::get::<String>(pool, &key).await?.as_deref() == Some(today.as_str()) {
            continue;
        }
        let students: Vec<String> = sqlx::query_scalar("SELECT id FROM student WHERE household_id=? AND archived=0")
            .bind(&h)
            .fetch_all(pool)
            .await?;
        for s in students {
            if let Err(e) = refresh(pool, &h, &s, now).await {
                tracing::warn!("progress flags for a student failed: {e}");
            }
            n += 1;
        }
        crate::settings::set(pool, &key, &today).await?;
    }
    Ok(n)
}

/// Where the grade baseline starts: the most recent term that has started (between terms, the
/// last one), or `None` without terms.
pub async fn term_start(pool: &Pool, household_id: &str, today: NaiveDate) -> CoreResult<Option<NaiveDate>> {
    Ok(terms::list(pool, household_id)
        .await?
        .iter()
        .filter_map(|t| NaiveDate::parse_from_str(&t.term.start_date, "%Y-%m-%d").ok())
        .filter(|a| *a <= today)
        .max())
}

/// The C1 band for each course: the flags' baseline over this term's items.
pub async fn grade_baselines(
    pool: &Pool,
    household_id: &str,
    items: &[grades::GradedItem],
    today: NaiveDate,
) -> CoreResult<impl Fn(&str) -> Option<grades::Baseline> + use<>> {
    let s = flags::load_settings(pool, household_id).await?;
    let start = term_start(pool, household_id, today).await?;
    let term: Vec<grades::GradedItem> =
        items.iter().filter(|i| start.is_none_or(|t| i.on >= t) && i.on <= today).cloned().collect();
    Ok(move |course_id: &str| flags::grade_baseline(&term, course_id, &s))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::books::{self, BookInput, reading as r};
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    fn t(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().to_utc()
    }

    fn fake(rule: &str, subject: &str, severity: u8) -> Flag {
        Flag {
            rule: rule.into(),
            metric: "X".into(),
            subject: subject.into(),
            title: format!("{rule} {subject}"),
            detail: String::new(),
            rule_text: String::new(),
            severity,
            numbers: json!({}),
            thresholds: json!({}),
            from: NaiveDate::from_ymd_opt(2026, 11, 1).unwrap(),
            to: NaiveDate::from_ymd_opt(2026, 11, 10).unwrap(),
        }
    }

    /// Five finished books, the last much longer than the rest: one long-book flag.
    async fn long_book_history(pool: &Pool, w: &crate::scheduler::testkit::Week) -> String {
        let mut last = String::new();
        for (i, (start, end)) in [
            ("2026-08-01", "2026-08-10"),
            ("2026-08-11", "2026-08-20"),
            ("2026-08-21", "2026-08-30"),
            ("2026-09-01", "2026-09-10"),
            ("2026-09-11", "2026-10-20"),
        ]
        .iter()
        .enumerate()
        {
            let b = books::create(
                pool,
                &w.actor,
                BookInput { title: format!("Book {i}"), kind: "reading".into(), ..Default::default() },
            )
            .await
            .unwrap();
            let e = r::start(
                pool,
                &w.actor,
                r::StartInput {
                    student_id: w.eli.clone(),
                    book_id: b.id,
                    started_on: (*start).into(),
                    read_together: false,
                },
            )
            .await
            .unwrap();
            r::finish(pool, &w.actor, &e.id, end, None, None).await.unwrap();
            last = e.id;
        }
        last
    }

    /// The S270 check: compute, show, dismiss, snooze, resolve, and the nightly run.
    #[tokio::test]
    async fn the_flag_lifecycle() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let h = w.actor.household_id.clone();
        let last = long_book_history(&pool, &w).await;
        let now = t("2026-11-12T15:00:00Z");
        refresh(&pool, &h, &w.eli, now).await.unwrap();
        refresh(&pool, &h, &w.eli, now).await.unwrap(); // not raised twice
        let l = list(&pool, &w.actor, &w.eli, now).await.unwrap();
        assert_eq!(l.shown.len(), 1);
        assert_eq!(
            (l.shown[0].flag.rule.as_str(), l.shown[0].flag.title.as_str()),
            ("long_book", "Book 4 took 40 days")
        );
        let raised: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM progress_flag").fetch_one(&pool).await.unwrap();
        assert_eq!(raised, 1);
        // Snooze hides it for two weeks; it comes back after.
        let id = l.shown[0].id.clone();
        snooze(&pool, &w.actor, &id, now).await.unwrap();
        assert!(list(&pool, &w.actor, &w.eli, now).await.unwrap().shown.is_empty());
        refresh(&pool, &h, &w.eli, now).await.unwrap(); // still firing: stays snoozed
        assert!(list(&pool, &w.actor, &w.eli, now + Duration::days(13)).await.unwrap().shown.is_empty());
        assert_eq!(list(&pool, &w.actor, &w.eli, now + Duration::days(15)).await.unwrap().shown.len(), 1);
        // Dismissed stays dismissed while it keeps firing.
        dismiss(&pool, &w.actor, &id, now).await.unwrap();
        refresh(&pool, &h, &w.eli, now).await.unwrap();
        assert!(list(&pool, &w.actor, &w.eli, now).await.unwrap().shown.is_empty());
        // Marking the book harder makes it stop firing: resolved.
        r::set_harder(&pool, &w.actor, &last, true).await.unwrap();
        refresh(&pool, &h, &w.eli, now).await.unwrap();
        assert_eq!(get(&pool, &w.actor, &id).await.unwrap().status, "resolved");
        // Guardians only; a sibling's flags are not reachable.
        let co = Actor { role: crate::auth::Role::Coteacher, ..w.actor.clone() };
        assert!(list(&pool, &co, &w.eli, now).await.is_err());
        let eli = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        assert!(list(&pool, &eli, &w.eli, now).await.is_err(), "students never see flags");
    }

    #[tokio::test]
    async fn at_most_three_are_shown_most_serious_first() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let found = [
            fake("long_book", "a", 1),
            fake("grade_drift", "math", 3),
            fake("behind_plan", "tb", 2),
            fake("slow_slide", "math", 3),
            fake("carry_over_buildup", "Math", 1),
        ];
        let now = t("2026-11-12T15:00:00Z");
        persist(&pool, &w.actor.household_id, &w.eli, &found, now).await.unwrap();
        let l = list(&pool, &w.actor, &w.eli, now).await.unwrap();
        let rules = |v: &[StoredFlag]| v.iter().map(|f| f.flag.rule.clone()).collect::<Vec<_>>();
        assert_eq!(rules(&l.shown), ["grade_drift", "slow_slide", "behind_plan"]);
        assert_eq!(rules(&l.waiting), ["carry_over_buildup", "long_book"]);
        // The plugin event fired for each new flag only when someone listens; nothing to assert
        // beyond not failing. A flag that stops firing is resolved.
        persist(&pool, &w.actor.household_id, &w.eli, &found[..1], now).await.unwrap();
        assert_eq!(rules(&list(&pool, &w.actor, &w.eli, now).await.unwrap().shown), ["long_book"]);
    }

    #[tokio::test]
    async fn the_nightly_run_happens_once_a_day() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        long_book_history(&pool, &w).await;
        assert_eq!(nightly(&pool, t("2026-11-12T08:00:00Z")).await.unwrap(), 2, "Eli and June");
        assert_eq!(nightly(&pool, t("2026-11-12T20:00:00Z")).await.unwrap(), 0, "already ran today");
        assert_eq!(nightly(&pool, t("2026-11-13T08:00:00Z")).await.unwrap(), 2);
        let flags: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM progress_flag WHERE status='active'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(flags, 1);
    }

    /// S281: each student's top flag shows in Today's "Needs you" for guardians.
    #[tokio::test]
    async fn the_top_flag_shows_on_today() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        long_book_history(&pool, &w).await;
        let now = t("2026-11-12T15:00:00Z");
        refresh(&pool, &w.actor.household_id, &w.eli, now).await.unwrap();
        let s = crate::today::summary(&pool, &w.actor, now).await.unwrap();
        let need = s.needs_you.iter().find(|n| n.kind == "progress").expect("a progress need");
        assert_eq!(
            (need.title.as_str(), need.detail.as_str(), need.target.as_str()),
            ("Book 4 took 40 days", "Eli", w.eli.as_str())
        );
        let co = Actor { role: crate::auth::Role::Coteacher, ..w.actor.clone() };
        let s = crate::today::summary(&pool, &co, now).await.unwrap();
        assert!(s.needs_you.iter().all(|n| n.kind != "progress"), "flags are for guardians");
    }
}
