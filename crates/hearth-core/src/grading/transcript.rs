//! Transcript: courses, final grades and credits by school year, and its PDF. Lines are filled
//! from the gradebook (current average, no credits) and the guardian sets the final grade and
//! credits; Hearth never decides credits on its own.

use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::auth::Actor;
use crate::db::Pool;
use crate::ids::new_id;
use crate::pdf::{Doc, Font};
use crate::time::now_iso;
use crate::{CoreError, CoreResult, audit, courses, household, students};

#[derive(Debug, Clone, Serialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub student_id: String,
    pub course_id: Option<String>,
    pub school_year: String,
    pub grade_label: Option<String>,
    pub title: String,
    pub final_grade: String,
    pub credits: f64,
    pub notes: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryInput {
    /// Present to edit a line; absent to add one.
    pub id: Option<String>,
    pub student_id: String,
    pub school_year: String,
    pub grade_label: Option<String>,
    pub title: String,
    #[serde(default)]
    pub final_grade: String,
    #[serde(default)]
    pub credits: f64,
    #[serde(default)]
    pub notes: String,
}

/// "2026–27" for a date in August 2026 through July 2027.
pub fn school_year_of(d: NaiveDate) -> String {
    let start = if d.month() >= 8 { d.year() } else { d.year() - 1 };
    format!("{start}–{:02}", (start + 1) % 100)
}

fn check_year(y: &str) -> CoreResult<String> {
    let y = y.trim().replace('-', "–");
    let ok = y.len() >= 4 && y.chars().take(4).all(|c| c.is_ascii_digit());
    if !ok {
        return Err(CoreError::invalid("schoolYear", "Use a school year like 2026–27"));
    }
    Ok(y)
}

pub async fn list(pool: &Pool, actor: &Actor, student_id: &str) -> CoreResult<Vec<Entry>> {
    actor.require_adult()?;
    students::get_in(pool, actor, student_id).await?;
    Ok(sqlx::query_as(
        "SELECT id, student_id, course_id, school_year, grade_label, title, final_grade, credits, notes
         FROM transcript_entry WHERE student_id=? ORDER BY school_year, title",
    )
    .bind(student_id)
    .fetch_all(pool)
    .await?)
}

pub async fn upsert(pool: &Pool, actor: &Actor, e: EntryInput) -> CoreResult<Entry> {
    actor.require_guardian()?;
    let student = students::get_in(pool, actor, &e.student_id).await?;
    let year = check_year(&e.school_year)?;
    let title = e.title.trim();
    if title.is_empty() {
        return Err(CoreError::invalid("title", "Name the course"));
    }
    if !e.credits.is_finite() || e.credits < 0.0 || e.credits > 10.0 {
        return Err(CoreError::invalid("credits", "Credits are between 0 and 10"));
    }
    let grade_label = e.grade_label.or(student.grade_label.clone());
    let id = match e.id {
        Some(id) => {
            let n = sqlx::query(
                "UPDATE transcript_entry SET school_year=?, grade_label=?, title=?, final_grade=?, credits=?, notes=?
                 WHERE id=? AND household_id=? AND student_id=?",
            )
            .bind(&year)
            .bind(&grade_label)
            .bind(title)
            .bind(e.final_grade.trim())
            .bind(e.credits)
            .bind(e.notes.trim())
            .bind(&id)
            .bind(&actor.household_id)
            .bind(&e.student_id)
            .execute(pool)
            .await?;
            if n.rows_affected() == 0 {
                return Err(CoreError::not_found("transcript line"));
            }
            id
        }
        None => {
            let id = new_id();
            sqlx::query(
                "INSERT INTO transcript_entry (id, household_id, student_id, school_year, grade_label, title, final_grade, credits, notes, created_at)
                 VALUES (?,?,?,?,?,?,?,?,?,?)",
            )
            .bind(&id)
            .bind(&actor.household_id)
            .bind(&e.student_id)
            .bind(&year)
            .bind(&grade_label)
            .bind(title)
            .bind(e.final_grade.trim())
            .bind(e.credits)
            .bind(e.notes.trim())
            .bind(now_iso())
            .execute(pool)
            .await?;
            id
        }
    };
    audit::record(pool, Some(actor), "transcript.upsert", &id, serde_json::json!({})).await?;
    Ok(sqlx::query_as(
        "SELECT id, student_id, course_id, school_year, grade_label, title, final_grade, credits, notes FROM transcript_entry WHERE id=?",
    )
    .bind(&id)
    .fetch_one(pool)
    .await?)
}

pub async fn delete(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<()> {
    actor.require_guardian()?;
    sqlx::query("DELETE FROM transcript_entry WHERE id=? AND household_id=?")
        .bind(id)
        .bind(&actor.household_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Portable SQL (ADR-178): runs unchanged on SQLite and, with `$n` placeholders, on Postgres.
pub(crate) const SEED_ENTRY_SQL: &str = "INSERT INTO transcript_entry (id, household_id, student_id, course_id, school_year, grade_label, title, final_grade, credits, created_at)
     VALUES (?,?,?,?,?,?,?,?,0,?) ON CONFLICT DO NOTHING";

/// Add a line for each of the student's courses not yet on the transcript for `year`, with the
/// gradebook average as the starting grade and 0 credits.
pub async fn fill_from_gradebook(pool: &Pool, actor: &Actor, student_id: &str, year: &str) -> CoreResult<Vec<Entry>> {
    actor.require_guardian()?;
    let student = students::get_in(pool, actor, student_id).await?;
    let year = check_year(year)?;
    for c in courses::list(pool, &actor.household_id, Some(student_id)).await? {
        let gb = super::store::gradebook(pool, &actor.household_id, &c.row.id, student_id).await?;
        let grade = if gb.average.percent.is_some() || gb.average.letter.is_some() {
            gb.average.display
        } else {
            String::new()
        };
        sqlx::query(SEED_ENTRY_SQL)
            .bind(new_id())
            .bind(&actor.household_id)
            .bind(student_id)
            .bind(&c.row.id)
            .bind(&year)
            .bind(&student.grade_label)
            .bind(&c.row.title)
            .bind(grade)
            .bind(now_iso())
            .execute(pool)
            .await?;
    }
    list(pool, actor, student_id).await
}

fn credits(x: f64) -> String {
    let s = format!("{x:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

pub async fn pdf(pool: &Pool, actor: &Actor, student_id: &str, today: NaiveDate) -> CoreResult<Vec<u8>> {
    actor.require_adult()?;
    let student = students::get_in(pool, actor, student_id).await?;
    let hh = household::get(pool, &actor.household_id).await?;
    let lines = list(pool, actor, student_id).await?;
    let mut doc = Doc::new(&format!("{} · transcript", student.display_name));
    doc.text(&hh.name, 11.0, Font::Regular);
    doc.text("Transcript", 24.0, Font::Bold);
    doc.space(4.0);
    let mut who = vec![student.display_name.clone()];
    if !student.birthdate.is_empty() {
        who.push(format!("Born {}", student.birthdate));
    }
    doc.text(&who.join(" · "), 13.0, Font::Regular);
    doc.muted(&format!("Prepared {}", today.format("%b %-d, %Y")), 10.0);
    doc.rule();
    if lines.is_empty() {
        doc.muted("No courses on the transcript yet.", 11.0);
    }
    let mut years: Vec<&str> = lines.iter().map(|l| l.school_year.as_str()).collect();
    years.dedup();
    let mut total = 0.0;
    for y in years {
        let these: Vec<&Entry> = lines.iter().filter(|l| l.school_year == y).collect();
        let grade = these.iter().find_map(|l| l.grade_label.clone());
        doc.heading(
            &match grade {
                Some(g) => format!("{y} · {g}"),
                None => y.to_string(),
            },
            15.0,
        );
        let rows: Vec<Vec<String>> =
            these.iter().map(|l| vec![l.title.clone(), l.final_grade.clone(), credits(l.credits)]).collect();
        doc.table(&["Course", "Final grade", "Credits"], &rows, &[300.0, 110.0, 94.0]);
        let sum: f64 = these.iter().map(|l| l.credits).sum();
        total += sum;
        doc.muted(&format!("Credits this year: {}", credits(sum)), 10.0);
        doc.space(6.0);
    }
    doc.rule();
    doc.text(&format!("Total credits: {}", credits(total)), 12.0, Font::Bold);
    doc.space(36.0);
    doc.text("Guardian signature ______________________________     Date ____________", 11.0, Font::Regular);
    doc.space(8.0);
    doc.muted("Prepared by the parent or guardian as the student's home educator.", 9.0);
    Ok(doc.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::courses::CourseInput;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    #[test]
    fn school_years() {
        assert_eq!(school_year_of(NaiveDate::from_ymd_opt(2026, 11, 12).unwrap()), "2026–27");
        assert_eq!(school_year_of(NaiveDate::from_ymd_opt(2027, 3, 1).unwrap()), "2026–27");
        assert_eq!(school_year_of(NaiveDate::from_ymd_opt(2099, 8, 1).unwrap()), "2099–00");
        assert!(check_year("next year").is_err());
        assert_eq!(check_year("2025-26").unwrap(), "2025–26");
    }

    #[tokio::test]
    async fn transcript_fills_edits_and_renders_by_year() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        courses::create(
            &pool,
            &w.actor,
            CourseInput {
                title: "Prealgebra".into(),
                grading_scheme: "points".into(),
                student_ids: vec![w.eli.clone()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let filled = fill_from_gradebook(&pool, &w.actor, &w.eli, "2026–27").await.unwrap();
        assert_eq!(filled.len(), 1);
        assert_eq!(fill_from_gradebook(&pool, &w.actor, &w.eli, "2026-27").await.unwrap().len(), 1, "no duplicates");
        let line = &filled[0];
        upsert(
            &pool,
            &w.actor,
            EntryInput {
                id: Some(line.id.clone()),
                student_id: w.eli.clone(),
                school_year: line.school_year.clone(),
                title: line.title.clone(),
                final_grade: "A".into(),
                credits: 1.0,
                ..Default::default()
            },
        )
        .await
        .unwrap();
        upsert(
            &pool,
            &w.actor,
            EntryInput {
                student_id: w.eli.clone(),
                school_year: "2025–26".into(),
                title: "Life Science".into(),
                final_grade: "B+".into(),
                credits: 0.5,
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let all = list(&pool, &w.actor, &w.eli).await.unwrap();
        assert_eq!(all.iter().map(|e| e.school_year.as_str()).collect::<Vec<_>>(), ["2025–26", "2026–27"]);
        assert!(list(&pool, &w.actor, &w.june).await.unwrap().is_empty());
        let bytes = pdf(&pool, &w.actor, &w.eli, NaiveDate::from_ymd_opt(2026, 11, 12).unwrap()).await.unwrap();
        assert!(bytes.starts_with(b"%PDF"));
        let text = String::from_utf8_lossy(&bytes);
        for s in ["(Transcript)", "(Prealgebra)", "(Life Science)", "(Total credits: 1.5)", "(B+)"] {
            assert!(text.contains(s), "missing {s}");
        }
        let bad = EntryInput {
            credits: -1.0,
            ..EntryInput {
                student_id: w.eli.clone(),
                school_year: "2026–27".into(),
                title: "X".into(),
                ..Default::default()
            }
        };
        assert!(upsert(&pool, &w.actor, bad).await.is_err());
        let eli = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        assert!(pdf(&pool, &eli, &w.eli, NaiveDate::from_ymd_opt(2026, 11, 12).unwrap()).await.is_err());
        delete(&pool, &w.actor, &all[0].id).await.unwrap();
        assert_eq!(list(&pool, &w.actor, &w.eli).await.unwrap().len(), 1);
    }
}
