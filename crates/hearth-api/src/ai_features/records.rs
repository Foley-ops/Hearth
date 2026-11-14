//! Context builders the communication features share (S338, completed in S339): a student and how
//! their term is going, as a prompt may carry them. Everything here reads through household-scoped
//! hearth-core functions as `ctx.actor()`, hands out refs instead of ids, and sends only
//! code-computed numbers: never sensitive notes, comments, feedback, final grades or birthdates.

use chrono::Utc;
use hearth_core::analytics::Range;
use hearth_core::analytics::summary;
use hearth_core::grading::store;
use hearth_core::students::{self, Student};
use hearth_core::{CoreResult, courses, household};
use serde_json::{Value, json};

use super::Refs;
use super::common::{self, cut};
use crate::Ctx;

/// The most flags and courses `progress_brief` sends (input schemas: `maxItems`).
pub const MAX_FLAGS: usize = 3;
pub const MAX_COURSES: usize = 12;

/// One of the household's students as a prompt may carry them: `{ref, name, grade, age}` (the
/// gateway masks the name; never a birthdate or an id). Another household's student is NotFound.
pub(crate) async fn student_brief(ctx: &Ctx, sid: &str, refs: &mut Refs) -> CoreResult<(Value, Student)> {
    let actor = ctx.actor()?;
    let s = students::get_in(ctx.pool(), actor, sid).await?;
    let tz = household::get(ctx.pool(), &actor.household_id).await?.tz();
    let mut b = common::student_brief(&s);
    b["ref"] = json!(refs.add("s", &s.id));
    b["age"] = json!(s.age_today(tz).max(0));
    Ok((b, s))
}

/// How a student's term is going, as the Progress page computed it (guardians only:
/// `analytics::summary` refuses anyone else): the term's name and days, the flags shown (title and
/// detail, at most three) and each enrolled course's average to date, the number the gradebook card
/// shows. Nothing else from the summary is sent: no item scores, reading notes or feedback.
pub(crate) async fn progress_brief(ctx: &Ctx, s: &Student, refs: &mut Refs) -> CoreResult<Value> {
    let actor = ctx.actor()?;
    let pool = ctx.pool();
    let sum = summary::summary(pool, actor, &s.id, Range::Term, Utc::now()).await?;
    let flags: Vec<Value> = sum
        .flags
        .shown
        .iter()
        .take(MAX_FLAGS)
        .map(|f| json!({ "title": cut(&f.flag.title, 200), "detail": cut(&f.flag.detail, 400) }))
        .collect();
    let mut list = vec![];
    for c in courses::list(pool, &actor.household_id, Some(&s.id)).await?.into_iter().take(MAX_COURSES) {
        let gb = store::gradebook(pool, &actor.household_id, &c.row.id, &s.id).await?;
        list.push(json!({
            "ref": refs.add("c", &c.row.id),
            "title": cut(c.row.title.trim(), 120),
            "averageToDate": cut(&gb.average.display, 40),
        }));
    }
    Ok(json!({
        "included": true,
        "term": cut(sum.scope.term.as_deref().unwrap_or_default(), 80),
        "from": sum.scope.from.format("%Y-%m-%d").to_string(),
        "to": sum.scope.to.format("%Y-%m-%d").to_string(),
        "flags": flags,
        "courses": list,
    }))
}
