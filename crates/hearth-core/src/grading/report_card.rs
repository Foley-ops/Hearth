//! A report card per student per term: each course with its scheme and average, graded work
//! counts, attendance and hours, and room for a guardian's signature.

use chrono::NaiveDate;

use crate::auth::Actor;
use crate::db::Pool;
use crate::pdf::{Doc, Font};
use crate::time::parse_date;
use crate::{CoreError, CoreResult, attendance, courses, household, students, terms};

fn scheme_label(s: &str) -> &'static str {
    match s {
        "weighted" => "Weighted percent",
        "points" => "Points",
        "letter" => "Letter",
        "mastery4" => "Mastery (4-point)",
        "complete" => "Complete / not yet",
        _ => "Other",
    }
}

pub async fn build(
    pool: &Pool,
    actor: &Actor,
    student_id: &str,
    term_id: Option<&str>,
    today: NaiveDate,
) -> CoreResult<Vec<u8>> {
    actor.require_adult()?;
    let student = students::get_in(pool, actor, student_id).await?;
    let hh = household::get(pool, &actor.household_id).await?;
    let all = terms::list(pool, &actor.household_id).await?;
    let term = match term_id {
        Some(id) => all.iter().find(|t| t.term.id == id).ok_or_else(|| CoreError::not_found("term"))?,
        None => all
            .iter()
            .find(|t| {
                parse_date(&t.term.start_date).is_ok_and(|s| s <= today)
                    && parse_date(&t.term.end_date).is_ok_and(|e| e >= today)
            })
            .or(all.first())
            .ok_or_else(|| CoreError::invalid("termId", "Add a term first"))?,
    };
    let from = parse_date(&term.term.start_date)?;
    let to = parse_date(&term.term.end_date)?.min(today);
    let long = |d: NaiveDate| d.format("%b %-d, %Y").to_string();

    let mut doc = Doc::new(&format!("{} · report card", student.display_name));
    doc.text(&hh.name, 11.0, Font::Regular);
    doc.text("Report card", 24.0, Font::Bold);
    doc.space(4.0);
    let mut who = vec![student.display_name.clone()];
    if let Some(g) = &student.grade_label {
        who.push(g.clone());
    }
    who.push(term.term.name.clone());
    doc.text(&who.join(" · "), 13.0, Font::Regular);
    doc.muted(
        &format!("{} – {}", long(parse_date(&term.term.start_date)?), long(parse_date(&term.term.end_date)?)),
        10.0,
    );
    doc.rule();

    let mut rows = Vec::new();
    for c in courses::list(pool, &actor.household_id, Some(student_id)).await? {
        let gb = super::store::gradebook(pool, &actor.household_id, &c.row.id, student_id).await?;
        let graded = gb.rows.iter().filter(|r| r.grade.is_some()).count();
        rows.push(vec![
            c.row.title.clone(),
            scheme_label(&c.row.grading_scheme).to_string(),
            format!("{graded} of {}", gb.rows.len()),
            gb.average.display.clone(),
        ]);
    }
    doc.heading("Courses", 15.0);
    if rows.is_empty() {
        doc.muted("No courses yet.", 11.0);
    } else {
        doc.table(&["Course", "Grading", "Graded work", "Average"], &rows, &[180.0, 130.0, 90.0, 104.0]);
    }
    let att = attendance::summary(pool, &actor.household_id, hh.tz(), student_id, from, to).await?;
    doc.heading("Attendance", 15.0);
    doc.text(
        &format!("{} school days · {:.1} hours recorded through {}", att.days, att.minutes as f64 / 60.0, long(to)),
        11.0,
        Font::Regular,
    );
    doc.space(40.0);
    doc.text("Guardian signature ______________________________     Date ____________", 11.0, Font::Regular);
    doc.space(8.0);
    doc.muted("Averages leave out work that has no score yet.", 9.0);
    Ok(doc.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::courses::CourseInput;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;
    use crate::terms::NewTerm;

    #[tokio::test]
    async fn report_card_lists_courses_and_attendance() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let today = NaiveDate::from_ymd_opt(2026, 11, 12).unwrap();
        let today_term = terms::create(
            &pool,
            &w.actor,
            NewTerm {
                name: "Fall term".into(),
                start_date: "2026-08-17".into(),
                end_date: "2026-12-18".into(),
                ..Default::default()
            },
        )
        .await;
        assert!(today_term.is_ok());
        courses::create(
            &pool,
            &w.actor,
            CourseInput {
                title: "Math 5".into(),
                grading_scheme: "points".into(),
                student_ids: vec![w.eli.clone()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let bytes = build(&pool, &w.actor, &w.eli, None, today).await.unwrap();
        assert!(bytes.starts_with(b"%PDF"));
        let text = String::from_utf8_lossy(&bytes);
        for s in ["(Report card)", "(Math 5)", "(Points)", "(Attendance)", "(Courses)"] {
            assert!(text.contains(s), "missing {s}");
        }
        let eli = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        assert!(build(&pool, &eli, &w.eli, None, today).await.is_err());
    }
}
