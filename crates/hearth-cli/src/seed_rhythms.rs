//! The three day rhythms from the approved week-planner mockup, applied to the current week.

use chrono::{Datelike, Duration};
use hearth_core::auth::Actor;
use hearth_core::db::Pool;
use hearth_core::scheduler::rhythms::{self, RhythmBlockInput, RhythmInput, TOGETHER};
use hearth_core::time::{format_date, parse_tz, today};
use hearth_core::{CoreResult, categories};

/// (slot from 8:00 in 30-minute steps, length in slots, lane, title, category key)
type Spec = (u32, u32, &'static str, &'static str, &'static str);

const STANDARD: [Spec; 12] = [
    (0, 1, "both", "Read-aloud & history", "together"),
    (1, 2, "june", "Phonics & reading", "june"),
    (1, 2, "eli", "Math (independent)", "eli"),
    (3, 1, "june", "Handwriting", "june"),
    (3, 1, "eli", "Grammar & spelling", "eli"),
    (4, 1, "both", "Outside break", "life"),
    (5, 2, "eli", "Writing conference 1:1", "eli"),
    (5, 2, "june", "Math with manipulatives 1:1", "june"),
    (7, 2, "both", "Lunch & kitchen cleanup", "meal"),
    (9, 3, "eli", "Science: simple machines", "eli"),
    (9, 2, "june", "Quiet time & audiobooks", "june"),
    (12, 2, "both", "Yard work", "life"),
];

const COOP: [Spec; 6] = [
    (0, 1, "both", "Read-aloud & history", "together"),
    (1, 6, "both", "Co-op: science & art", "coop"),
    (7, 2, "both", "Lunch & kitchen cleanup", "meal"),
    (9, 2, "eli", "Independent reading", "eli"),
    (9, 2, "june", "Quiet time & audiobooks", "june"),
    (11, 3, "both", "Car: oil change together", "life"),
];

const FRIDAY: [Spec; 9] = [
    (0, 1, "both", "Read-aloud & history", "together"),
    (1, 2, "eli", "Math (independent)", "eli"),
    (1, 2, "june", "Phonics & reading", "june"),
    (3, 1, "june", "Handwriting", "june"),
    (4, 3, "both", "Library visit", "together"),
    (7, 2, "both", "Lunch & kitchen cleanup", "meal"),
    (9, 3, "both", "Park time", "life"),
    (12, 2, "eli", "Independent reading", "eli"),
    (12, 2, "june", "Quiet time & audiobooks", "june"),
];

fn hm(slot: u32) -> String {
    let m = 8 * 60 + slot * 30;
    format!("{:02}:{:02}", m / 60, m % 60)
}

pub async fn seed_rhythms(pool: &Pool, actor: &Actor, eli: &str, june: &str) -> CoreResult<()> {
    let hid = &actor.household_id;
    let cat = |key: String| {
        let pool = pool.clone();
        let hid = hid.clone();
        async move { categories::by_key(&pool, &hid, &key).await.map(|c| c.id) }
    };
    let mut ids = std::collections::HashMap::new();
    for key in ["together", "life", "meal", "coop"] {
        ids.insert(key, cat(key.to_string()).await?);
    }
    ids.insert("eli", cat(categories::student_key(eli)).await?);
    ids.insert("june", cat(categories::student_key(june)).await?);
    let blocks = |specs: &[Spec]| -> Vec<RhythmBlockInput> {
        specs
            .iter()
            .map(|(slot, len, lane, title, key)| RhythmBlockInput {
                title: (*title).into(),
                category_id: ids[key].clone(),
                start_time: hm(*slot),
                duration_min: (*len * 30) as i64,
                lanes: vec![match *lane {
                    "eli" => eli.to_string(),
                    "june" => june.to_string(),
                    _ => TOGETHER.to_string(),
                }],
            })
            .collect()
    };
    let standard =
        rhythms::create(pool, actor, RhythmInput { name: "Standard weekday".into(), blocks: blocks(&STANDARD) })
            .await?;
    let coop =
        rhythms::create(pool, actor, RhythmInput { name: "Co-op Wednesday".into(), blocks: blocks(&COOP) }).await?;
    let friday =
        rhythms::create(pool, actor, RhythmInput { name: "Library & park Friday".into(), blocks: blocks(&FRIDAY) })
            .await?;

    let now = today(parse_tz("America/Chicago")?);
    let monday = now - Duration::days(now.weekday().num_days_from_monday() as i64);
    let day = |n: i64| format_date(monday + Duration::days(n));
    rhythms::apply(pool, actor, &standard.id, &[day(0), day(1), day(3)], None).await?;
    rhythms::apply(pool, actor, &coop.id, &[day(2)], None).await?;
    rhythms::apply(pool, actor, &friday.id, &[day(4)], None).await?;
    Ok(())
}
