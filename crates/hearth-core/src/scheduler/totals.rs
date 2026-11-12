//! "This week, as scheduled": minutes by kind of time and done-of-total, from Hearth's own
//! occurrences (imported external events are not counted).

use std::collections::HashMap;

use serde::Serialize;

use super::expand::occurrences;
use crate::db::Pool;
use crate::time::UtcTime;
use crate::{CoreResult, categories, students};

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct StudentTotals {
    pub student_id: String,
    /// The student's own academic blocks.
    pub academic_min: i64,
    pub done: u32,
    pub total: u32,
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub done: u32,
    pub total: u32,
    pub students: Vec<StudentTotals>,
    pub together_min: i64,
    /// Life skills, outdoor and physical blocks.
    pub life_min: i64,
    pub meal_min: i64,
    pub other_min: i64,
}

pub async fn totals(pool: &Pool, household_id: &str, from: UtcTime, to: UtcTime) -> CoreResult<Totals> {
    let kinds: HashMap<String, String> =
        categories::list(pool, household_id).await?.into_iter().map(|c| (c.id, c.kind)).collect();
    let mut t = Totals::default();
    let studs = students::list(pool, household_id, false).await?;
    t.students = studs.iter().map(|s| StudentTotals { student_id: s.id.clone(), ..Default::default() }).collect();
    for o in occurrences(pool, household_id, from, to).await? {
        if o.source == "external" {
            continue;
        }
        let done = o.status == "done";
        t.total += 1;
        t.done += done as u32;
        let kind = o.category_id.as_ref().and_then(|c| kinds.get(c)).map(String::as_str).unwrap_or("");
        match kind {
            "academic" => {}
            "together" => t.together_min += o.duration_min,
            "life" | "outdoor" | "physical" => t.life_min += o.duration_min,
            "meal" => t.meal_min += o.duration_min,
            _ => t.other_min += o.duration_min,
        }
        for st in t.students.iter_mut() {
            if !o.in_lane(&st.student_id) {
                continue;
            }
            st.total += 1;
            st.done += done as u32;
            if kind == "academic" && !o.together {
                st.academic_min += o.duration_min;
            }
        }
    }
    Ok(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::blocks::{NewBlock, create};
    use crate::scheduler::conflicts::tests::external;
    use crate::scheduler::ops::set_status;
    use crate::scheduler::testkit::week;
    use crate::time::parse_iso;

    #[tokio::test]
    async fn fixture_week_totals() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let hid = w.actor.household_id.clone();
        let mk = |title: &str, cat: &str, start: &str, min: i64, students: Vec<String>, together: bool| NewBlock {
            title: title.into(),
            category_id: cat.into(),
            start_at: start.into(),
            duration_min: min,
            student_ids: students,
            together,
            rrule: Some("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR".into()),
            ..Default::default()
        };
        create(&pool, &w.actor, mk("Math", &w.cat_eli, "2026-11-09T15:00:00Z", 60, vec![w.eli.clone()], false))
            .await
            .unwrap();
        create(&pool, &w.actor, mk("Math", &w.cat_june, "2026-11-09T15:00:00Z", 30, vec![w.june.clone()], false))
            .await
            .unwrap();
        create(&pool, &w.actor, mk("Read-aloud", &w.cat_together, "2026-11-09T14:00:00Z", 30, vec![], true))
            .await
            .unwrap();
        let lunch =
            create(&pool, &w.actor, mk("Lunch", &w.cat_meal, "2026-11-09T18:00:00Z", 45, vec![], true)).await.unwrap();
        create(
            &pool,
            &w.actor,
            NewBlock { rrule: None, ..mk("Park time", &w.cat_life, "2026-11-12T19:00:00Z", 60, vec![], true) },
        )
        .await
        .unwrap();
        external(&pool, &hid, "Dentist", "2026-11-12T19:30:00Z", "2026-11-12T20:30:00Z", Some(&w.june)).await;
        set_status(&pool, &w.actor, &lunch.row.id, "2026-11-09T18:00:00Z", "done").await.unwrap();

        let t =
            totals(&pool, &hid, parse_iso("2026-11-09T06:00:00Z").unwrap(), parse_iso("2026-11-14T06:00:00Z").unwrap())
                .await
                .unwrap();
        assert_eq!((t.done, t.total), (1, 21));
        assert_eq!(t.together_min, 150);
        assert_eq!(t.meal_min, 225);
        assert_eq!(t.life_min, 60);
        let eli = t.students.iter().find(|s| s.student_id == w.eli).unwrap();
        assert_eq!(eli.academic_min, 300);
        assert_eq!((eli.done, eli.total), (1, 16));
        let june = t.students.iter().find(|s| s.student_id == w.june).unwrap();
        assert_eq!(june.academic_min, 150);
    }
}
