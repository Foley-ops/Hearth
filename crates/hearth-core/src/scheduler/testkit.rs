//! Fixture week for scheduler tests: the household from the mockups (Eli, June) with a fall
//! term that has a Thanksgiving-week break. Week of Mon 2026-11-09 to Fri 2026-11-13.

use crate::auth::Actor;
use crate::db::Pool;
use crate::students::{self, NewStudent};
use crate::terms::{self, NewTerm};
use crate::{categories, testutil};

#[allow(dead_code)]
pub struct Week {
    pub actor: Actor,
    pub eli: String,
    pub june: String,
    pub cat_eli: String,
    pub cat_june: String,
    pub cat_together: String,
    pub cat_life: String,
    pub cat_meal: String,
}

pub async fn week(pool: &Pool) -> Week {
    let (h, actor) = testutil::guardian(pool).await;
    let new = |n: &str, b: &str| NewStudent { display_name: n.into(), birthdate: b.into(), ..Default::default() };
    let eli = students::create(pool, &actor, new("Eli", "2015-09-01")).await.unwrap().id;
    let june = students::create(pool, &actor, new("June", "2020-03-01")).await.unwrap().id;
    let term = terms::create(
        pool,
        &actor,
        NewTerm {
            name: "Fall term".into(),
            start_date: "2026-08-17".into(),
            end_date: "2026-12-18".into(),
            school_days: None,
        },
    )
    .await
    .unwrap();
    terms::add_break(pool, &actor, &term.id, "Thanksgiving week", "2026-11-23", "2026-11-27").await.unwrap();
    let key = |k: &str| {
        let pool = pool.clone();
        let hid = h.id.clone();
        let k = k.to_string();
        async move { categories::by_key(&pool, &hid, &k).await.unwrap().id }
    };
    Week {
        cat_eli: key(&categories::student_key(&eli)).await,
        cat_june: key(&categories::student_key(&june)).await,
        cat_together: key("together").await,
        cat_life: key("life").await,
        cat_meal: key("meal").await,
        actor,
        eli,
        june,
    }
}
