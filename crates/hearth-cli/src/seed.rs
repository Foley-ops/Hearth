//! `hearth-cli seed --demo`: a demo household for trying Hearth and for end-to-end tests.
//! Dates are computed from today, never hard-coded.

use chrono::{Datelike, Duration, NaiveDate, Weekday};
use hearth_core::CoreResult;
use hearth_core::auth::Actor;
use hearth_core::auth::users::{self, SetupGuardian};
use hearth_core::db::Pool;
use hearth_core::students::{self, NewStudent};
use hearth_core::terms::{self, NewTerm};
use hearth_core::time::{format_date, today};

/// Demo guardian credentials (documented in the user guide; demo data only).
pub const DEMO_LOGIN: &str = "demo";
pub const DEMO_PASSWORD: &str = "demo-password";

pub struct Demo {
    pub actor: Actor,
    pub eli: String,
    pub june: String,
}

fn nth_weekday(year: i32, month: u32, weekday: Weekday, n: u8) -> NaiveDate {
    NaiveDate::from_weekday_of_month_opt(year, month, weekday, n).expect("valid nth weekday")
}

fn years_ago(d: NaiveDate, years: i32) -> NaiveDate {
    d.with_year(d.year() - years).unwrap_or_else(|| d - Duration::days(365 * years as i64))
}

/// Fall term for the school year containing `on`: third Monday of August to the third Friday
/// of December, with Thanksgiving week (the week of the fourth Thursday of November) as a break.
pub fn fall_term(on: NaiveDate) -> (NaiveDate, NaiveDate, NaiveDate, NaiveDate) {
    let year = if on.month() >= 7 { on.year() } else { on.year() - 1 };
    let start = nth_weekday(year, 8, Weekday::Mon, 3);
    let end = nth_weekday(year, 12, Weekday::Fri, 3);
    let thanksgiving = nth_weekday(year, 11, Weekday::Thu, 4);
    (start, end, thanksgiving - Duration::days(3), thanksgiving + Duration::days(1))
}

pub async fn seed_demo(pool: &Pool) -> CoreResult<Demo> {
    let tz_name = "America/Chicago";
    let (_, user) = users::setup_guardian(
        pool,
        SetupGuardian {
            guardian_name: "Demo Parent".into(),
            login: DEMO_LOGIN.into(),
            password: DEMO_PASSWORD.into(),
            household_name: "Demo Homeschool".into(),
            jurisdiction_id: "US-TX".into(),
            timezone: tz_name.into(),
        },
    )
    .await?;
    let actor = user.actor()?;
    let now = today(hearth_core::time::parse_tz(tz_name)?);
    let eli = students::create(
        pool,
        &actor,
        NewStudent {
            display_name: "Eli".into(),
            birthdate: format_date(years_ago(now, 11) - Duration::days(30)),
            grade_label: Some("5th grade".into()),
            color: Some("blue".into()),
            previously_enrolled: true,
            homeschool_start: Some(format_date(fall_term(now).0)),
            ..Default::default()
        },
    )
    .await?;
    let june = students::create(
        pool,
        &actor,
        NewStudent {
            display_name: "June".into(),
            birthdate: format_date(years_ago(now, 6) - Duration::days(60)),
            grade_label: Some("1st grade".into()),
            color: Some("amber".into()),
            simplified_mode: true,
            previously_enrolled: true,
            homeschool_start: Some(format_date(fall_term(now).0)),
            ..Default::default()
        },
    )
    .await?;
    let (start, end, brk_start, brk_end) = fall_term(now);
    let fall = terms::create(
        pool,
        &actor,
        NewTerm {
            name: "Fall term".into(),
            start_date: format_date(start),
            end_date: format_date(end),
            school_days: None,
        },
    )
    .await?;
    terms::add_break(pool, &actor, &fall.id, "Thanksgiving week", &format_date(brk_start), &format_date(brk_end))
        .await?;
    if now > end {
        // Keep the current week inside a term so the planner demo has school days.
        let spring_start = nth_weekday(end.year() + 1, 1, Weekday::Mon, 2);
        let spring_end = nth_weekday(end.year() + 1, 5, Weekday::Fri, 4);
        terms::create(
            pool,
            &actor,
            NewTerm {
                name: "Spring term".into(),
                start_date: format_date(spring_start),
                end_date: format_date(spring_end),
                school_days: None,
            },
        )
        .await?;
    }
    crate::seed_rhythms::seed_rhythms(pool, &actor, &eli.id, &june.id).await?;
    crate::seed_books::seed_books(pool, &actor, &eli.id, &june.id).await?;
    crate::seed_progress::seed_progress(pool, &actor, &eli.id, &june.id).await?;
    users::set_student_pin(pool, &actor, &eli.id, "1111").await?;
    users::set_student_pin(pool, &actor, &june.id, "2222").await?;
    Ok(Demo { actor, eli: eli.id, june: june.id })
}

#[cfg(test)]
mod tests {
    use super::*;
    use hearth_core::time::parse_date;

    #[test]
    fn fall_term_dates_follow_the_calendar() {
        let (s, e, bs, be) = fall_term(parse_date("2026-11-12").unwrap());
        assert_eq!(format_date(s), "2026-08-17");
        assert_eq!(format_date(e), "2026-12-18");
        assert_eq!((format_date(bs), format_date(be)), ("2026-11-23".into(), "2026-11-27".into()));
        let (s2, ..) = fall_term(parse_date("2027-03-01").unwrap());
        assert_eq!(s2.year(), 2026);
    }

    #[tokio::test]
    async fn seed_then_student_list_returns_two() {
        let dir = std::env::temp_dir().join(format!("hearth-seed-{}", hearth_core::ids::new_id()));
        let pool = hearth_core::db::open(&dir).await.unwrap();
        let demo = seed_demo(&pool).await.unwrap();
        let mut config = hearth_core::config::Config::default();
        config.storage.data_dir = dir.to_string_lossy().to_string();
        let app = hearth_api::App::new(pool, config);
        let ctx_app = app.clone();
        let guardian = demo.actor.clone();
        let ctx = hearth_api::Ctx::new(app, Some(demo.actor), None);
        let list = hearth_api::registry().call(ctx, "student.list", serde_json::json!({})).await.unwrap();
        let names: Vec<_> =
            list.as_array().unwrap().iter().map(|s| s["displayName"].as_str().unwrap().to_string()).collect();
        assert_eq!(names, vec!["Eli", "June"]);
        assert_eq!(list[0]["age"], 11);
        assert_eq!(list[1]["age"], 6);
        let ctx = hearth_api::Ctx::new(ctx_app.clone(), Some(guardian.clone()), None);
        let books = hearth_api::registry().call(ctx, "textbook.list", serde_json::json!({})).await.unwrap();
        let mut titles: Vec<String> = books
            .as_array()
            .unwrap()
            .iter()
            .map(|b| format!("{} {}", b["book"]["title"].as_str().unwrap(), b["status"].as_str().unwrap()))
            .collect();
        titles.sort();
        assert_eq!(
            titles,
            vec![
                "Beast Academy 1A finished",
                "Beast Academy 1B in_use",
                "Beast Academy 1C queued",
                "Beast Academy 1D queued",
                "Introduction to Algebra queued",
                "Prealgebra in_use"
            ]
        );
    }

    /// Drift question 16 (COLLEGE_PREP §4.6, §7.3): the demo seed holds no college target, no
    /// requirement row and no link; `college.list` is empty for both children.
    #[tokio::test]
    async fn demo_has_no_college_rows() {
        let dir = std::env::temp_dir().join(format!("hearth-seed-college-{}", hearth_core::ids::new_id()));
        let pool = hearth_core::db::open(&dir).await.unwrap();
        let demo = seed_demo(&pool).await.unwrap();
        let tables: Vec<String> = sqlx::query_scalar(
            "SELECT name FROM sqlite_master WHERE type='table' AND name LIKE 'college%' ORDER BY name",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(tables, ["college_link", "college_requirement", "college_target"]);
        for t in &tables {
            let n: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM {t}")))
                .fetch_one(&pool)
                .await
                .unwrap();
            assert_eq!(n, 0, "the demo seed has no {t} rows");
        }
        let mut config = hearth_core::config::Config::default();
        config.storage.data_dir = dir.to_string_lossy().to_string();
        let app = hearth_api::App::new(pool, config);
        for kid in [&demo.eli, &demo.june] {
            let ctx = hearth_api::Ctx::new(app.clone(), Some(demo.actor.clone()), None);
            let listed = hearth_api::registry()
                .call(ctx, "college.list", serde_json::json!({ "studentId": kid }))
                .await
                .unwrap();
            assert_eq!(listed["targets"], serde_json::json!([]));
            assert_eq!(listed["links"], serde_json::json!([]));
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod today_tests {
    use super::*;
    use chrono::{Datelike, Duration};

    /// S183: the Today aggregate against the demo household (Wednesday of the current week).
    #[tokio::test]
    async fn today_summary_on_the_demo_seed() {
        let dir = std::env::temp_dir().join(format!("hearth-today-{}", hearth_core::ids::new_id()));
        let pool = hearth_core::db::open(&dir).await.unwrap();
        let demo = seed_demo(&pool).await.unwrap();
        // The seed fills the current week by the household's date (America/Chicago), so take the
        // week from that date too: on Sunday evenings in Chicago it is already Monday in UTC.
        let now = today(hearth_core::time::parse_tz("America/Chicago").unwrap());
        let monday = now - Duration::days(now.weekday().num_days_from_monday() as i64);
        let wednesday = (monday + Duration::days(2)).and_hms_opt(16, 10, 0).unwrap().and_utc();
        let s = hearth_core::today::summary(&pool, &demo.actor, wednesday).await.unwrap();
        let names: Vec<_> = s.students.iter().map(|d| d.display_name.as_str()).collect();
        assert_eq!(names, ["Eli", "June"]);
        assert!(s.students.iter().all(|d| d.total > 0), "the demo rhythms fill the current week");
        let term = s.term.clone().expect("the demo fall term");
        assert_eq!(term.name, "Fall term");
        assert!(term.day >= 0 && term.day <= term.of && term.of > 60);
        let c = s.compliance.clone().unwrap();
        assert_eq!(c.jurisdiction, "Texas");
        // Both demo students left a public school; their withdrawal tasks are still open.
        assert!(!c.compliant && c.open_required >= 1);
        assert!(s.needs_you.iter().any(|n| n.kind == "compliance"));
        assert_eq!(s.reading.len(), 2);
        assert!(s.students.iter().any(|d| d.reading.is_some()), "the demo reading log has a book in progress");
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod progress_tests {
    use super::*;

    /// S283: the demo has a term of history; Progress shows every chart and three flags for Eli.
    #[tokio::test]
    async fn the_demo_progress_page_has_charts_and_three_flags() {
        let dir = std::env::temp_dir().join(format!("hearth-progress-{}", hearth_core::ids::new_id()));
        let pool = hearth_core::db::open(&dir).await.unwrap();
        let demo = seed_demo(&pool).await.unwrap();
        let now = chrono::Utc::now();
        let s = hearth_core::analytics::summary::summary(
            &pool,
            &demo.actor,
            &demo.eli,
            hearth_core::analytics::Range::Term,
            now,
        )
        .await
        .unwrap();
        let rules: Vec<&str> = s.flags.shown.iter().map(|f| f.flag.rule.as_str()).collect();
        assert_eq!(
            s.flags.shown.len(),
            3,
            "{rules:?} waiting {:?}",
            s.flags.waiting.iter().map(|f| &f.flag.rule).collect::<Vec<_>>()
        );
        let all: Vec<&str> = s.flags.shown.iter().chain(&s.flags.waiting).map(|f| f.flag.rule.as_str()).collect();
        for rule in ["section_slowdown", "practice_test_gap", "long_book"] {
            assert!(all.contains(&rule), "{rule} in {all:?}");
        }
        assert!(!all.contains(&"behind_plan"), "Prealgebra is on pace: {all:?}");
        assert!(s.a1.books.len() >= 3, "books finished this term");
        assert!(s.a2.weeks.iter().filter(|w| w.value > 0.0).count() >= 8);
        let pa = s.textbooks.iter().find(|t| t.title == "Prealgebra").expect("Prealgebra charts");
        assert!(pa.b1.sample >= 5 && pa.b2.weeks.len() >= 10 && pa.b3.iter().any(|c| c.first_try_pct.is_some()));
        assert!(s.courses.iter().any(|c| c.title == "Math 5" && c.c1.items.len() >= 10 && c.c1.baseline.is_some()));
        assert!(s.d1.iter().any(|d| d.weeks.iter().any(|w| w.done_hours > 0.0)));
        // June's history is light and unflagged.
        let j = hearth_core::analytics::summary::summary(
            &pool,
            &demo.actor,
            &demo.june,
            hearth_core::analytics::Range::Term,
            now,
        )
        .await
        .unwrap();
        assert!(j.flags.shown.is_empty(), "{:?}", j.flags.shown.iter().map(|f| &f.flag.title).collect::<Vec<_>>());
        let _ = std::fs::remove_dir_all(dir);
    }
}
