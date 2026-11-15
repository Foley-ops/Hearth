//! Read-only ICS feeds (RFC 5545) per household and per student, served at secret-token URLs.
//! Recurring blocks keep their RRULE; cancelled occurrences become EXDATEs and moved ones are
//! separate VEVENTs with a RECURRENCE-ID, so subscribed calendars match the planner.

use chrono::{Duration, NaiveDateTime};
use chrono_tz::Tz;
use icalendar::{Calendar, CalendarDateTime, Component, EventLike, Property};
use serde::{Deserialize, Serialize};

use crate::auth::Actor;
use crate::db::Pool;
use crate::ids::new_id;
use crate::time::{parse_iso, to_local};
use crate::{CoreError, CoreResult, audit, students};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Scope {
    /// `household` or `student`.
    pub scope: String,
    pub student_id: Option<String>,
}

fn token() -> String {
    // Two ULIDs' worth of randomness, lower-case, URL-safe.
    format!("{}{}", new_id(), new_id()).to_lowercase()
}

async fn find(pool: &Pool, household_id: &str, s: &Scope) -> CoreResult<Option<(String, String)>> {
    let rows: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT id, config_json, secret_token FROM calendar_link WHERE household_id=? AND provider='ics_out'",
    )
    .bind(household_id)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().find_map(|(id, cfg, tok)| {
        let c: Scope = serde_json::from_str(&cfg).ok()?;
        (c == *s).then(|| (id, tok.unwrap_or_default()))
    }))
}

async fn check_scope(pool: &Pool, actor: &Actor, s: &Scope) -> CoreResult<()> {
    match (s.scope.as_str(), &s.student_id) {
        ("household", None) => Ok(()),
        ("student", Some(id)) => students::get_in(pool, actor, id).await.map(|_| ()),
        _ => Err(CoreError::invalid("scope", "Use household, or student with a studentId")),
    }
}

/// The feed's token, created on first use.
pub async fn ensure_token(pool: &Pool, actor: &Actor, s: &Scope) -> CoreResult<String> {
    actor.require_guardian()?;
    check_scope(pool, actor, s).await?;
    if let Some((_, t)) = find(pool, &actor.household_id, s).await? {
        return Ok(t);
    }
    let t = token();
    sqlx::query("INSERT INTO calendar_link (id, household_id, provider, config_json, secret_token) VALUES (?,?,?,?,?)")
        .bind(new_id())
        .bind(&actor.household_id)
        .bind("ics_out")
        .bind(serde_json::to_string(s).map_err(CoreError::internal)?)
        .bind(&t)
        .execute(pool)
        .await?;
    Ok(t)
}

/// Replace the token: the old URL stops working at once.
pub async fn rotate(pool: &Pool, actor: &Actor, s: &Scope) -> CoreResult<String> {
    let _ = ensure_token(pool, actor, s).await?;
    let (id, _) = find(pool, &actor.household_id, s).await?.expect("just ensured");
    let t = token();
    sqlx::query("UPDATE calendar_link SET secret_token=? WHERE id=?").bind(&t).bind(&id).execute(pool).await?;
    audit::record(pool, Some(actor), "calendar.rotateIcsToken", &id, serde_json::json!({})).await?;
    Ok(t)
}

#[derive(sqlx::FromRow)]
struct BlockRow {
    id: String,
    title: String,
    start_at: String,
    duration_min: i64,
    rrule: Option<String>,
    timezone: String,
    notes: Option<String>,
    category_label: Option<String>,
}

fn local(tz: Tz, iso: &str) -> CoreResult<NaiveDateTime> {
    Ok(to_local(parse_iso(iso)?, tz))
}

fn stamp(dt: NaiveDateTime) -> String {
    dt.format("%Y%m%dT%H%M%S").to_string()
}

/// Render the feed for `token`; `None` when no feed has that token.
pub async fn render(pool: &Pool, token: &str) -> CoreResult<Option<String>> {
    if token.len() < 20 {
        return Ok(None);
    }
    let link: Option<(String, String)> = sqlx::query_as(
        "SELECT household_id, config_json FROM calendar_link WHERE provider='ics_out' AND secret_token=?",
    )
    .bind(token)
    .fetch_optional(pool)
    .await?;
    let Some((household_id, cfg)) = link else { return Ok(None) };
    let scope: Scope = serde_json::from_str(&cfg).map_err(CoreError::internal)?;
    let hh = crate::household::get(pool, &household_id).await?;
    let name = match &scope.student_id {
        Some(id) => format!("{} · Hearth", students::get(pool, id).await?.display_name),
        None => format!("{} · Hearth", hh.name),
    };
    // Students see their own lane and the together lane; external events are not re-published.
    let blocks: Vec<BlockRow> = sqlx::query_as(
        "SELECT b.id, b.title, b.start_at, b.duration_min, b.rrule, b.timezone, b.notes, c.label AS category_label
         FROM schedule_block b LEFT JOIN block_category c ON c.id = b.category_id
         WHERE b.household_id = ?1 AND b.source != 'external' AND b.deleted_at IS NULL
           AND (?2 IS NULL OR EXISTS (SELECT 1 FROM block_lane l WHERE l.block_id = b.id
                                      AND (l.student_id IS NULL OR l.student_id = ?2)))
         ORDER BY b.start_at",
    )
    .bind(&household_id)
    .bind(&scope.student_id)
    .fetch_all(pool)
    .await?;
    let mut cal = Calendar::new();
    cal.name(&name).timezone(hh.timezone.as_str());
    for b in blocks {
        let tz: Tz = b.timezone.parse().unwrap_or(chrono_tz::America::Chicago);
        let start = local(tz, &b.start_at)?;
        let at = |dt: NaiveDateTime| CalendarDateTime::WithTimezone { date_time: dt, tzid: b.timezone.clone() };
        let uid = format!("{}@hearth", b.id);
        let mut ev = icalendar::Event::new();
        ev.uid(&uid).summary(&b.title).starts(at(start)).ends(at(start + Duration::minutes(b.duration_min)));
        if let Some(n) = b.notes.as_deref().filter(|n| !n.is_empty()) {
            ev.description(n);
        }
        if let Some(c) = &b.category_label {
            ev.add_property("CATEGORIES", c);
        }
        let exceptions: Vec<(String, String, Option<String>, Option<i64>)> = sqlx::query_as(
            "SELECT kind, occurrence_start, new_start_at, new_duration_min FROM block_exception
             WHERE block_id=? AND kind IN ('moved','cancelled') ORDER BY occurrence_start",
        )
        .bind(&b.id)
        .fetch_all(pool)
        .await?;
        if let Some(r) = b.rrule.as_deref().filter(|r| !r.is_empty()) {
            ev.add_property("RRULE", r.trim_start_matches("RRULE:"));
            for (kind, occ, _, _) in exceptions.iter().filter(|e| e.0 == "cancelled" || e.0 == "moved") {
                // Moved occurrences are both excluded here and re-added below with RECURRENCE-ID.
                if kind == "cancelled" {
                    let mut p = Property::new("EXDATE", stamp(local(tz, occ)?));
                    p.add_parameter("TZID", &b.timezone);
                    ev.append_multi_property(p);
                }
            }
        }
        cal.push(ev.done());
        if b.rrule.is_some() {
            for (_, occ, new_start, new_dur) in exceptions.into_iter().filter(|e| e.0 == "moved") {
                let ns = local(tz, new_start.as_deref().unwrap_or(&occ))?;
                let mut moved = icalendar::Event::new();
                moved
                    .uid(&uid)
                    .summary(&b.title)
                    .starts(at(ns))
                    .ends(at(ns + Duration::minutes(new_dur.unwrap_or(b.duration_min))));
                let mut rid = Property::new("RECURRENCE-ID", stamp(local(tz, &occ)?));
                rid.add_parameter("TZID", &b.timezone);
                moved.append_property(rid);
                cal.push(moved.done());
            }
        }
    }
    Ok(Some(cal.done().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::blocks::{self, NewBlock};
    use crate::scheduler::{ops, testkit::week};
    use icalendar::CalendarComponent;

    fn events(text: &str) -> Vec<icalendar::Event> {
        let cal: Calendar = text.parse().expect("valid iCalendar");
        cal.components
            .into_iter()
            .filter_map(|c| match c {
                CalendarComponent::Event(e) => Some(e),
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn household_and_student_feeds() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let mk = |title: &str, cat: &str, rrule: Option<&str>, students: Vec<String>, together: bool| NewBlock {
            title: title.into(),
            category_id: cat.into(),
            start_at: "2026-11-09T15:00:00Z".into(),
            duration_min: 60,
            rrule: rrule.map(str::to_string),
            student_ids: students,
            together,
            ..Default::default()
        };
        let math = blocks::insert(
            &pool,
            &w.actor.household_id,
            &mk("Math 5", &w.cat_eli, Some("FREQ=WEEKLY;BYDAY=MO,WE,FR"), vec![w.eli.clone()], false),
        )
        .await
        .unwrap();
        blocks::insert(&pool, &w.actor.household_id, &mk("Phonics", &w.cat_june, None, vec![w.june.clone()], false))
            .await
            .unwrap();
        blocks::insert(&pool, &w.actor.household_id, &mk("Read-aloud", &w.cat_together, None, vec![], true))
            .await
            .unwrap();
        // Cancel Wednesday's math; move Friday's to 10:30 CT.
        sqlx::query("INSERT INTO block_exception (id,block_id,occurrence_start,kind) VALUES (?,?,?,'cancelled')")
            .bind(crate::ids::new_id())
            .bind(&math.row.id)
            .bind("2026-11-11T15:00:00Z")
            .execute(&pool)
            .await
            .unwrap();
        ops::move_occurrence(
            &pool,
            &w.actor,
            &math.row.id,
            "2026-11-13T15:00:00Z",
            "2026-11-13T16:30:00Z",
            None,
            ops::Scope::This,
        )
        .await
        .unwrap();

        let household =
            ensure_token(&pool, &w.actor, &Scope { scope: "household".into(), student_id: None }).await.unwrap();
        let text = render(&pool, &household).await.unwrap().unwrap();
        let ev = events(&text);
        assert_eq!(ev.iter().filter(|e| e.get_summary() == Some("Math 5")).count(), 2, "series + moved Friday");
        let series =
            ev.iter().find(|e| e.get_summary() == Some("Math 5") && e.property_value("RRULE").is_some()).unwrap();
        assert_eq!(series.property_value("RRULE"), Some("FREQ=WEEKLY;BYDAY=MO,WE,FR"));
        assert!(text.contains("EXDATE;TZID=America/Chicago:20261111T090000"));
        assert!(text.contains("RECURRENCE-ID;TZID=America/Chicago:20261113T090000"));
        assert!(text.contains("DTSTART;TZID=America/Chicago:20261113T103000"));
        assert_eq!(ev.len(), 4);

        // Eli's feed: his lane and the together lane, not June's phonics.
        let eli_scope = Scope { scope: "student".into(), student_id: Some(w.eli.clone()) };
        let eli = ensure_token(&pool, &w.actor, &eli_scope).await.unwrap();
        let titles: Vec<_> = events(&render(&pool, &eli).await.unwrap().unwrap())
            .iter()
            .filter_map(|e| e.get_summary().map(str::to_string))
            .collect();
        assert!(titles.contains(&"Read-aloud".to_string()) && titles.contains(&"Math 5".to_string()));
        assert!(!titles.contains(&"Phonics".to_string()));

        // Same token until rotated; the old one then stops working.
        assert_eq!(ensure_token(&pool, &w.actor, &eli_scope).await.unwrap(), eli);
        let fresh = rotate(&pool, &w.actor, &eli_scope).await.unwrap();
        assert_ne!(fresh, eli);
        assert!(render(&pool, &eli).await.unwrap().is_none());
        assert!(render(&pool, &fresh).await.unwrap().is_some());
        // Students cannot mint feed URLs.
        let june = Actor { role: crate::auth::Role::Student, student_id: Some(w.june.clone()), ..w.actor.clone() };
        assert!(ensure_token(&pool, &june, &eli_scope).await.is_err());
    }
}
