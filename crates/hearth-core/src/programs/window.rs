//! What the UI needs to show one program window: effective status, wording, countdown, timeline
//! positions over a month range, and reminder times. Every date comes from the stored feed record.

use chrono::{DateTime, Datelike, Duration, Months, NaiveDate, TimeZone, Timelike, Utc};
use chrono_tz::Tz;
use serde::Serialize;
use serde_json::Value;

use crate::db::Pool;
use crate::{CoreError, CoreResult};

/// Months shown on the timeline track.
pub const TRACK_MONTHS: u32 = 7;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct WindowRow {
    pub id: String,
    pub jurisdiction_id: String,
    pub program: String,
    pub cycle: String,
    pub status: String,
    pub opens_at: Option<String>,
    pub closes_at: Option<String>,
    pub timezone: String,
    pub projected_json: Option<String>,
    pub watch_json: String,
    pub links_json: String,
    pub feed_version: String,
    pub last_checked_at: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub url: String,
    pub name: String,
    pub kind: String,
    pub role: String,
    pub checked_at: String,
    pub result: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryItem {
    pub date: String,
    pub change: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Tick {
    pub label: String,
    /// Percent from the left of the track.
    pub left: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Band {
    pub left: f64,
    pub width: f64,
    pub official: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Timeline {
    pub start: String,
    pub end: String,
    pub months: Vec<Tick>,
    pub band: Option<Band>,
    pub today: Option<f64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Reminder {
    pub kind: String,
    pub at: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WindowView {
    pub id: String,
    pub jurisdiction_id: String,
    pub program: String,
    pub cycle: String,
    /// `projected` (not announced), `announced`, `open`, `closed`.
    pub status: String,
    pub pill: String,
    pub headline: String,
    pub sub: String,
    pub countdown: Option<String>,
    pub official: bool,
    pub opens_at: Option<String>,
    pub closes_at: Option<String>,
    pub timezone: String,
    pub timeline: Timeline,
    pub reminders: Vec<Reminder>,
    pub link: Option<(String, String)>,
    pub sources: Vec<Source>,
    pub history: Vec<HistoryItem>,
    pub watch: Value,
    pub feed_version: String,
    pub last_checked_at: String,
}

/// "CST"/"CDT" → "CT" (and the other US zones); anything else as chrono prints it.
fn zone_label(tz: Tz, at: DateTime<Utc>) -> String {
    let z = at.with_timezone(&tz).format("%Z").to_string();
    match z.as_str() {
        "CST" | "CDT" => "CT".into(),
        "EST" | "EDT" => "ET".into(),
        "MST" | "MDT" => "MT".into(),
        "PST" | "PDT" => "PT".into(),
        _ => z,
    }
}

/// "9:00 a.m." / "11:59 p.m.".
fn clock(tz: Tz, at: DateTime<Utc>) -> String {
    let l = at.with_timezone(&tz);
    let (pm, h) = l.hour12();
    format!("{h}:{:02} {}", l.minute(), if pm { "p.m." } else { "a.m." })
}

fn years(cycle: &str) -> String {
    cycle.split_whitespace().next().unwrap_or(cycle).replace('-', "–")
}

fn parse_ts(s: &Option<String>) -> Option<DateTime<Utc>> {
    s.as_deref().and_then(|x| DateTime::parse_from_rfc3339(x).ok()).map(|d| d.with_timezone(&Utc))
}

/// "2027-02" → first day of that month.
fn month_start(ym: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(&format!("{ym}-01"), "%Y-%m-%d").ok()
}

/// Calendar days between two instants, in the window's time zone.
fn days_until(tz: Tz, now: DateTime<Utc>, at: DateTime<Utc>) -> i64 {
    (at.with_timezone(&tz).date_naive() - now.with_timezone(&tz).date_naive()).num_days()
}

pub fn view(row: &WindowRow, sources: Vec<Source>, history: Vec<HistoryItem>, now: DateTime<Utc>) -> WindowView {
    let tz: Tz = row.timezone.parse().unwrap_or(chrono_tz::America::Chicago);
    let opens = parse_ts(&row.opens_at);
    let closes = parse_ts(&row.closes_at);
    let projected: Value =
        row.projected_json.as_deref().and_then(|j| serde_json::from_str(j).ok()).unwrap_or(Value::Null);
    let links: Value = serde_json::from_str(&row.links_json).unwrap_or(Value::Null);
    let official = opens.is_some() && closes.is_some();
    // The clock moves a window along its official dates; the feed can also move it (an agency may
    // open early or close a window). Whichever is further along wins. Without official dates a
    // window stays projected, whatever the feed says.
    const ORDER: [&str; 4] = ["projected", "announced", "open", "closed"];
    let by_clock = match (opens, closes) {
        (Some(o), Some(c)) => {
            if now < o {
                "announced"
            } else if now < c {
                "open"
            } else {
                "closed"
            }
        }
        _ => "projected",
    };
    let rank = |s: &str| ORDER.iter().position(|x| *x == s).unwrap_or(0);
    let status = if official && rank(&row.status) > rank(by_clock) { row.status.as_str() } else { by_clock };
    let status = if !official && row.status == "closed" { "closed" } else { status }.to_string();
    let y = years(&row.cycle);
    let day = |at: DateTime<Utc>| at.with_timezone(&tz).format("%b %-d").to_string();
    let long = |at: DateTime<Utc>| at.with_timezone(&tz).format("%a, %b %-d").to_string();
    let (pill, headline, sub, countdown, link_key, link_label) = match (status.as_str(), opens, closes) {
        ("announced", Some(o), Some(c)) => (
            "Announced",
            format!(
                "Opens {}, {}, {} {} · closes {}, {} {}",
                long(o),
                o.with_timezone(&tz).year(),
                clock(tz, o),
                zone_label(tz, o),
                long(c),
                clock(tz, c),
                zone_label(tz, c)
            ),
            "Reminders go out 1 day before opening and 7 days before closing.".to_string(),
            Some(format!("opens in {} days", days_until(tz, now, o))),
            "announcement",
            "Official announcement",
        ),
        ("open", _, Some(c)) => (
            "Open now",
            format!(
                "Applications are open · closes in {} days ({}, {} {})",
                days_until(tz, now, c),
                day(c),
                clock(tz, c),
                zone_label(tz, c)
            ),
            "Hearth can pre-fill your students’ names and grades; you submit on the state’s site.".to_string(),
            Some(format!("closes in {} days", days_until(tz, now, c))),
            "apply",
            "Apply on the official site",
        ),
        ("closed", _, c) => (
            "Closed",
            match c {
                Some(c) => format!(
                    "The {y} window closed {}.{}",
                    day(c),
                    if links.get("status").is_some() { " Award notices are tracked next." } else { "" }
                ),
                None => format!("The {y} window has closed."),
            },
            "The next cycle shows as a projection until it is announced.".to_string(),
            None,
            "status",
            "Check award status",
        ),
        _ => {
            let label = projected.get("label").and_then(Value::as_str).map(str::to_string).or_else(|| {
                projected
                    .get("opens")
                    .and_then(Value::as_str)
                    .and_then(month_start)
                    .map(|d| d.format("%B %Y").to_string())
            });
            let basis = projected.get("basis_cycle").and_then(Value::as_str).unwrap_or("last");
            let agency = projected.get("agency").and_then(Value::as_str).unwrap_or("the agency");
            (
                "Not announced",
                format!("Official {y} dates have not been announced."),
                match label {
                    Some(l) => format!(
                        "Projected: opens {l}, based on how the {basis} cycle ran. Hearth will replace this estimate with official dates the day {agency} posts them."
                    ),
                    None => "No projection yet.".to_string(),
                },
                None,
                "updates",
                "Join the state’s update list",
            )
        }
    };
    let link = links
        .get(link_key)
        .and_then(Value::as_str)
        .or_else(|| sources.first().map(|s| s.url.as_str()))
        .map(|u| (link_label.to_string(), u.to_string()));

    // Timeline: TRACK_MONTHS months starting at the month of today or the window start, whichever is first.
    let band_dates: Option<(NaiveDate, NaiveDate)> = match (opens, closes) {
        (Some(o), Some(c)) => Some((o.with_timezone(&tz).date_naive(), c.with_timezone(&tz).date_naive())),
        _ => {
            let a = projected.get("opens").and_then(Value::as_str).and_then(month_start);
            let b = projected
                .get("closes")
                .and_then(Value::as_str)
                .and_then(month_start)
                .and_then(|d| d.checked_add_months(Months::new(1)))
                .map(|d| d - Duration::days(1));
            a.map(|a| (a, b.unwrap_or(a + Duration::days(30))))
        }
    };
    let today = now.with_timezone(&tz).date_naive();
    let first = band_dates.map_or(today, |(a, _)| a.min(today));
    let start = first.with_day(1).unwrap_or(first);
    let end = start.checked_add_months(Months::new(TRACK_MONTHS)).unwrap_or(start);
    let total = (end - start).num_days().max(1) as f64;
    let pct = |d: NaiveDate| (((d - start).num_days() as f64 / total) * 100.0).clamp(0.0, 100.0);
    let round = |x: f64| (x * 100.0).round() / 100.0;
    let months = (0..TRACK_MONTHS)
        .filter_map(|i| start.checked_add_months(Months::new(i)))
        .map(|m| Tick { label: m.format("%b").to_string(), left: round(pct(m)) })
        .collect();
    let band = band_dates.map(|(a, b)| Band { left: round(pct(a)), width: round(pct(b) - pct(a)), official });
    let today_pos = (today >= start && today < end).then(|| round(pct(today)));

    let mut reminders = Vec::new();
    if let (Some(o), Some(c)) = (opens, closes) {
        reminders.push(Reminder { kind: "opens".into(), at: (o - Duration::days(1)).to_rfc3339() });
        reminders.push(Reminder { kind: "closes".into(), at: (c - Duration::days(7)).to_rfc3339() });
    }

    WindowView {
        id: row.id.clone(),
        jurisdiction_id: row.jurisdiction_id.clone(),
        program: row.program.clone(),
        cycle: row.cycle.clone(),
        status,
        pill: pill.to_string(),
        headline,
        sub,
        countdown,
        official,
        opens_at: row.opens_at.clone(),
        closes_at: row.closes_at.clone(),
        timezone: row.timezone.clone(),
        timeline: Timeline { start: start.to_string(), end: end.to_string(), months, band, today: today_pos },
        reminders,
        link,
        sources,
        history,
        watch: serde_json::from_str(&row.watch_json).unwrap_or(Value::Array(vec![])),
        feed_version: row.feed_version.clone(),
        last_checked_at: row.last_checked_at.clone(),
    }
}

fn source_kind(role: &str) -> String {
    match role {
        "primary" => "Official · primary".into(),
        "secondary" => "Official · secondary".into(),
        "watch" => "Watch · rules may change".into(),
        other => other.to_string(),
    }
}

pub async fn load(pool: &Pool, id: &str, now: DateTime<Utc>) -> CoreResult<WindowView> {
    let row: WindowRow = sqlx::query_as("SELECT * FROM program_window WHERE id=?")
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("program window"))?;
    let src: Vec<(String, String, String, String)> = sqlx::query_as(
        "SELECT url, role, checked_at, result FROM program_window_source WHERE window_id=? ORDER BY rowid",
    )
    .bind(id)
    .fetch_all(pool)
    .await?;
    let sources = src
        .into_iter()
        .map(|(url, role, checked_at, result)| {
            let (role, name) = role.split_once('|').map_or((role.clone(), url.clone()), |(r, n)| (r.into(), n.into()));
            Source { kind: source_kind(&role), url, name, role, checked_at, result }
        })
        .collect();
    let history: Vec<(String, String)> =
        sqlx::query_as("SELECT on_date, change FROM program_window_history WHERE window_id=? ORDER BY rowid")
            .bind(id)
            .fetch_all(pool)
            .await?;
    let history = history.into_iter().map(|(date, change)| HistoryItem { date, change }).collect();
    Ok(view(&row, sources, history, now))
}

pub async fn list(pool: &Pool, jurisdiction: &str, now: DateTime<Utc>) -> CoreResult<Vec<WindowView>> {
    let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM program_window WHERE jurisdiction_id=? ORDER BY id")
        .bind(jurisdiction)
        .fetch_all(pool)
        .await?;
    let mut out = Vec::new();
    for id in ids {
        out.push(load(pool, &id, now).await?);
    }
    Ok(out)
}

/// Helper for tests and fixtures: a UTC instant from a local wall-clock time.
pub fn at(tz: Tz, y: i32, m: u32, d: u32, h: u32) -> DateTime<Utc> {
    tz.with_ymd_and_hms(y, m, d, h, 0, 0).single().expect("valid local time").with_timezone(&Utc)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::programs::{client, verify};
    use chrono_tz::America::Chicago;

    async fn load_fixture(pool: &Pool, name: &str) -> WindowView {
        let dir = format!("{}/../../fixtures/feeds", env!("CARGO_MANIFEST_DIR"));
        let bytes = std::fs::read(format!("{dir}/{name}")).unwrap();
        let sig = std::fs::read_to_string(format!("{dir}/{name}.sig")).unwrap();
        let key = verify::testkey::signing().verifying_key();
        let feed = verify::verify_with(&key, &bytes, Some(&sig), None).unwrap();
        client::upsert(pool, &feed, "2026-11-12T16:00:00Z").await.unwrap();
        let now = match name {
            "us-tx.projected.json" | "us-tx.announced.json" => at(Chicago, 2026, 11, 12, 10),
            "us-tx.open.json" => at(Chicago, 2027, 2, 20, 10),
            _ => at(Chicago, 2027, 4, 15, 10),
        };
        load(pool, "us-tx/tefa/2027-28", now).await.unwrap()
    }

    #[tokio::test]
    async fn four_states_from_fixture_feeds() {
        let pool = open_in_memory().await.unwrap();

        let p = load_fixture(&pool, "us-tx.projected.json").await;
        assert_eq!((p.status.as_str(), p.pill.as_str(), p.official), ("projected", "Not announced", false));
        assert_eq!(p.headline, "Official 2027–28 dates have not been announced.");
        assert_eq!(
            p.sub,
            "Projected: opens early February 2027, based on how the 2026 cycle ran. Hearth will replace this estimate with official dates the day the Comptroller posts them."
        );
        assert_eq!(p.countdown, None);
        assert!(p.reminders.is_empty());
        let labels: Vec<_> = p.timeline.months.iter().map(|m| m.label.as_str()).collect();
        assert_eq!(labels, ["Nov", "Dec", "Jan", "Feb", "Mar", "Apr", "May"]);
        let band = p.timeline.band.clone().unwrap();
        assert!(!band.official);
        assert_eq!(band.left, p.timeline.months[3].left, "projected band starts Feb 1");
        assert!(band.left + band.width < p.timeline.months[5].left + 0.01, "and ends by Mar 31");
        assert!(p.timeline.today.unwrap() > 4.0 && p.timeline.today.unwrap() < 6.0, "Nov 12 is ~5% in");
        assert_eq!(p.link.clone().unwrap().0, "Join the state’s update list");
        assert_eq!(p.sources[0].name, "Texas Comptroller · TEFA program site");
        assert_eq!(p.sources[0].kind, "Official · primary");
        assert_eq!(p.sources[2].kind, "Watch · rules may change");
        assert_eq!(p.history.len(), 2);

        let a = load_fixture(&pool, "us-tx.announced.json").await;
        assert_eq!((a.status.as_str(), a.pill.as_str(), a.official), ("announced", "Announced", true));
        assert_eq!(a.headline, "Opens Wed, Feb 3, 2027, 9:00 a.m. CT · closes Tue, Mar 30, 11:59 p.m. CT");
        assert_eq!(a.countdown.as_deref(), Some("opens in 83 days"));
        assert_eq!(a.reminders[0], Reminder { kind: "opens".into(), at: "2027-02-02T15:00:00+00:00".into() });
        assert_eq!(a.reminders[1], Reminder { kind: "closes".into(), at: "2027-03-24T04:59:00+00:00".into() });
        assert!(a.timeline.band.as_ref().unwrap().official);
        assert_eq!(a.link.clone().unwrap().0, "Official announcement");

        let o = load_fixture(&pool, "us-tx.open.json").await;
        assert_eq!((o.status.as_str(), o.pill.as_str()), ("open", "Open now"));
        assert_eq!(o.headline, "Applications are open · closes in 38 days (Mar 30, 11:59 p.m. CT)");
        assert_eq!(o.countdown.as_deref(), Some("closes in 38 days"));
        assert_eq!(o.link.clone().unwrap().0, "Apply on the official site");

        let c = load_fixture(&pool, "us-tx.closed.json").await;
        assert_eq!((c.status.as_str(), c.pill.as_str()), ("closed", "Closed"));
        assert_eq!(c.headline, "The 2027–28 window closed Mar 30. Award notices are tracked next.");
        assert_eq!(c.link.clone().unwrap().0, "Check award status");
        assert_eq!(c.countdown, None);
    }
}
