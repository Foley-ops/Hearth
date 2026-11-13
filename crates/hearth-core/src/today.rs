//! The Today dashboard in one call: per-student now/next and progress, what needs the guardian,
//! the compliance line, what's coming up, and reading this term.

use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Utc};
use serde::Serialize;

use crate::auth::Actor;
use crate::db::Pool;
use crate::scheduler::{conflicts, expand::Occurrence, tray};
use crate::terms::SchoolCalendar;
use crate::time::{format_iso, local_date, local_to_utc, parse_date};
use crate::{CoreResult, books, compliance, household, students, submissions, terms};

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Slot {
    pub title: String,
    pub start: String,
    pub end: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StudentDay {
    pub student_id: String,
    pub display_name: String,
    pub color: String,
    pub age: i32,
    pub grade_label: Option<String>,
    pub done: i64,
    pub total: i64,
    pub now: Option<Slot>,
    pub next: Option<Slot>,
    pub due_today: i64,
    pub reading: Option<String>,
    pub reading_chapters: i64,
}

/// A "Needs you" row: `grade`, `overlap`, `carry`, `compliance` or `window`.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Need {
    pub kind: String,
    pub title: String,
    pub detail: String,
    /// What the action opens: a submission id, a date, a requirement key or a window id.
    pub target: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Coming {
    pub title: String,
    pub who: String,
    pub when: String,
    /// `hearth`, `program`, `calendar` (another calendar) or `break`.
    pub source: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ReadingTile {
    pub student_id: String,
    pub books_finished: i64,
    pub avg_days_per_book: Option<f64>,
    pub last_finished: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ComplianceLine {
    pub jurisdiction: String,
    pub compliant: bool,
    pub open_required: i64,
    pub recommended: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TermDay {
    pub name: String,
    pub day: i64,
    pub of: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub date: String,
    pub term: Option<TermDay>,
    pub students: Vec<StudentDay>,
    pub needs_you: Vec<Need>,
    pub compliance: Option<ComplianceLine>,
    pub coming_up: Vec<Coming>,
    pub reading: Vec<ReadingTile>,
}

fn slot(o: &Occurrence) -> Slot {
    Slot { title: o.title.clone(), start: o.start.clone(), end: o.end.clone() }
}

pub async fn summary(pool: &Pool, actor: &Actor, now: DateTime<Utc>) -> CoreResult<Summary> {
    actor.require_adult()?;
    let hh = household::get(pool, &actor.household_id).await?;
    let tz = hh.tz();
    let today = local_date(now, tz);
    let day_start = local_to_utc(today.and_time(NaiveTime::MIN), tz);
    let all_terms = terms::list(pool, &actor.household_id).await?;
    let current = all_terms.iter().find(|t| {
        parse_date(&t.term.start_date).is_ok_and(|s| s <= today)
            && parse_date(&t.term.end_date).is_ok_and(|e| e >= today)
    });

    // Term day N of M (school days, breaks excluded).
    let term = match current {
        Some(t) => {
            let cal = SchoolCalendar::from_terms(std::slice::from_ref(t))?;
            let (s, e) = (parse_date(&t.term.start_date)?, parse_date(&t.term.end_date)?);
            let count =
                |to: NaiveDate| s.iter_days().take_while(|d| *d <= to).filter(|d| cal.is_school_day(*d)).count() as i64;
            Some(TermDay { name: t.term.name.clone(), day: count(today), of: count(e) })
        }
        None => None,
    };

    // Today's occurrences per student.
    let day = conflicts::all_occurrences(pool, &actor.household_id, day_start, day_start + Duration::days(1)).await?;
    let kids = students::list(pool, &actor.household_id, false).await?;
    let mut student_days = Vec::new();
    let mut reading_tiles = Vec::new();
    for k in &kids {
        let mine: Vec<&Occurrence> = day.iter().filter(|o| o.source != "external" && o.in_lane(&k.id)).collect();
        let done = mine.iter().filter(|o| o.status == "done").count() as i64;
        let current_slot = mine
            .iter()
            .find(|o| o.status == "now" || (o.status != "done" && o.start_utc() <= now && now < o.end_utc()));
        let next = mine.iter().find(|o| o.status != "done" && o.start_utc() > now);
        let due_today: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM assignment WHERE student_id=? AND due_date=? AND status IN ('todo','in_progress','returned')",
        )
        .bind(&k.id)
        .bind(today.to_string())
        .fetch_one(pool)
        .await?;
        let log = books::reading::list(pool, actor, &k.id).await?;
        let reading = log.iter().find(|r| r.entry.status == "reading");
        student_days.push(StudentDay {
            student_id: k.id.clone(),
            display_name: k.display_name.clone(),
            color: k.color.clone(),
            age: students::age_on(parse_date(&k.birthdate)?, today),
            grade_label: k.grade_label.clone(),
            done,
            total: mine.len() as i64,
            now: current_slot.map(|o| slot(o)),
            next: next.map(|o| slot(o)),
            due_today,
            reading: reading.map(|r| r.book.title.clone()),
            reading_chapters: reading.map_or(0, |r| r.chapters_read),
        });
        let (from, to) = match current {
            Some(t) => (parse_date(&t.term.start_date)?, today),
            None => (today - Duration::days(120), today),
        };
        let st = books::reading::stats(pool, actor, &k.id, from, to).await?;
        reading_tiles.push(ReadingTile {
            student_id: k.id.clone(),
            books_finished: st.books_finished,
            avg_days_per_book: st.avg_days_per_book,
            last_finished: st.last_finished,
        });
    }
    let name_of = |id: &str| kids.iter().find(|k| k.id == id).map(|k| k.display_name.clone()).unwrap_or_default();

    // Needs you.
    let mut needs = Vec::new();
    let filter = submissions::ListFilter { status: Some("submitted".into()), student_id: None };
    for s in submissions::list(pool, actor, &filter).await? {
        needs.push(Need {
            kind: "grade".into(),
            title: s.assignment_title.clone(),
            detail: format!("{} · {}", name_of(&s.student_id), s.course_title),
            target: s.id.clone(),
        });
    }
    let week_end = day_start + Duration::days(7);
    for c in conflicts::conflicts(pool, &actor.household_id, day_start, week_end).await? {
        let who = c.student_id.as_deref().map(name_of).unwrap_or_else(|| "Everyone".into());
        let when = c.a.occurrence_start.clone();
        needs.push(Need {
            kind: "overlap".into(),
            title: format!("{} overlaps {}", c.a.title, c.b.title),
            detail: who,
            target: when,
        });
    }
    for item in tray::unscheduled(pool, &actor.household_id, today).await? {
        if let Some(from) = &item.carried_from {
            needs.push(Need {
                kind: "carry".into(),
                title: item.title.clone(),
                detail: format!("{} · carried over from {from}", name_of(&item.student_id)),
                target: item.id.clone(),
            });
        }
    }
    let status = compliance::evaluate::evaluate(pool, &actor.household_id).await.ok();
    if let Some(s) = &status {
        for r in s.requirements.iter().filter(|r| r.level == "required" && r.state == "open") {
            needs.push(Need {
                kind: "compliance".into(),
                title: r.title.clone(),
                detail: s.jurisdiction.name.clone(),
                target: r.key.clone(),
            });
        }
    }
    // Each student's top progress flag (PROGRESS_ANALYTICS §4), guardians only.
    for (sid, f) in crate::analytics::lifecycle::top_per_student(pool, actor, now).await? {
        needs.push(Need { kind: "progress".into(), title: f.flag.title.clone(), detail: name_of(&sid), target: sid });
    }
    // Plugins paused after failed event deliveries (Plugin API v1 §7): the guardian is told here.
    if actor.is_guardian() {
        for (id, name) in crate::plugins::events::paused(pool, &actor.household_id).await? {
            needs.push(Need {
                kind: "plugin".into(),
                title: format!("{name} was paused"),
                detail: "It failed five times in a row. Its events are waiting.".into(),
                target: id,
            });
        }
    }
    let windows = crate::programs::window::list(pool, &hh.jurisdiction_id, now).await?;
    for w in &windows {
        let opens = w.opens_at.as_deref().and_then(|o| DateTime::parse_from_rfc3339(o).ok());
        if let Some(o) = opens
            && o > now
            && o <= now + Duration::days(30)
        {
            needs.push(Need {
                kind: "window".into(),
                title: format!("{} opens soon", w.program),
                detail: w.countdown.clone().unwrap_or_default(),
                target: w.id.clone(),
            });
        }
    }

    // Coming up: the next seven days of appointments, program dates, other calendars and breaks.
    let mut coming = Vec::new();
    let week = conflicts::all_occurrences(pool, &actor.household_id, now, week_end).await?;
    let appointment: Vec<String> =
        sqlx::query_scalar("SELECT id FROM block_category WHERE household_id=? AND kind IN ('appointment','coop')")
            .bind(&actor.household_id)
            .fetch_all(pool)
            .await?;
    for o in &week {
        let notable = o.source != "local" || o.category_id.as_ref().is_some_and(|c| appointment.contains(c));
        if notable {
            let who = if o.together || o.student_ids.is_empty() {
                "Everyone".to_string()
            } else {
                o.student_ids.iter().map(|s| name_of(s)).collect::<Vec<_>>().join(", ")
            };
            let source = match o.source.as_str() {
                "external" => "calendar",
                "program" => "program",
                _ => "hearth",
            };
            coming.push(Coming { title: o.title.clone(), who, when: o.start.clone(), source: source.into() });
        }
    }
    for t in &all_terms {
        for b in &t.breaks {
            if let Ok(s) = parse_date(&b.start_date)
                && s > today
                && s <= today + Duration::days(7)
            {
                let at = local_to_utc(s.and_time(NaiveTime::MIN), tz);
                coming.push(Coming {
                    title: b.name.clone(),
                    who: "Everyone".into(),
                    when: format_iso(at),
                    source: "break".into(),
                });
            }
        }
    }
    coming.sort_by(|a, b| a.when.cmp(&b.when));
    coming.truncate(8);

    let compliance = status.map(|s| ComplianceLine {
        jurisdiction: s.jurisdiction.name.clone(),
        compliant: s.compliant,
        open_required: s.requirements.iter().filter(|r| r.level == "required" && r.state == "open").count() as i64,
        recommended: s.requirements.iter().find(|r| r.level == "recommended").map(|r| r.title.clone()),
    });

    Ok(Summary {
        date: today.to_string(),
        term,
        students: student_days,
        needs_you: needs,
        compliance,
        coming_up: coming,
        reading: reading_tiles,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    #[tokio::test]
    async fn summary_shape_and_scoping() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let now: DateTime<Utc> = "2026-11-12T15:10:00Z".parse().unwrap();
        let s = summary(&pool, &w.actor, now).await.unwrap();
        assert_eq!(s.date, "2026-11-12");
        assert_eq!(s.students.len(), 2);
        let eli = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        assert!(summary(&pool, &eli, now).await.is_err(), "the dashboard is for adults");
    }
}
