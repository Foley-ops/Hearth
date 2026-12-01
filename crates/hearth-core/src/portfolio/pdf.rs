//! The portfolio PDF (PROJECT §8.14): a cover page, one section per subject with captioned
//! samples (photos scaled to fit), the reading log, attendance and hours, and grades if wanted.

use chrono::NaiveDate;

use super::{Filter, Item, list};
use crate::auth::Actor;
use crate::blobs::BlobStore;
use crate::db::Pool;
use crate::pdf::{Doc, Font};
use crate::time::parse_date;
use crate::{CoreResult, attendance, books, courses, grading, household, students, terms};

#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Options {
    pub term_id: Option<String>,
    #[serde(default)]
    pub include_grades: bool,
    /// Progress charts to include (PROGRESS_ANALYTICS §3): `A1`, `A2`, `B2`, `C1`, `D1`.
    #[serde(default)]
    pub progress: Vec<String>,
}

/// Visible text of stored rich text (already sanitized on save).
pub fn strip_html(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in html.replace("</p>", "\n").replace("<br>", "\n").replace("</li>", "\n").chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&nbsp;", " ").replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").trim().to_string()
}

fn long(d: &str) -> String {
    parse_date(d).map(|d| d.format("%b %-d, %Y").to_string()).unwrap_or_else(|_| d.to_string())
}

async fn images_of(pool: &Pool, owner_type: &str, owner_id: &str) -> CoreResult<Vec<(String, String)>> {
    Ok(sqlx::query_as(
        "SELECT blob_hash, COALESCE(original_name, '') FROM attachment
         WHERE owner_type=? AND owner_id=? AND mime IN ('image/jpeg','image/png') ORDER BY created_at",
    )
    .bind(owner_type)
    .bind(owner_id)
    .fetch_all(pool)
    .await?)
}

async fn sample(doc: &mut Doc, pool: &Pool, blobs: &BlobStore, item: &Item) -> CoreResult<()> {
    doc.ensure(60.0);
    let caption = item.caption.clone().unwrap_or_default();
    match item.source_type.as_str() {
        "attachment" => {
            let row: Option<(String, String)> = sqlx::query_as("SELECT blob_hash, mime FROM attachment WHERE id=?")
                .bind(&item.source_id)
                .fetch_optional(pool)
                .await?;
            if let Some((hash, mime)) = row
                && (mime == "image/jpeg" || mime == "image/png")
                && let Ok(bytes) = blobs.get(&hash)
            {
                let _ = doc.image(&bytes, 360.0, 280.0);
            }
        }
        "submission" => {
            let row: Option<(String, Option<String>)> = sqlx::query_as(
                "SELECT a.title, s.text_body FROM submission s JOIN assignment a ON a.id = s.assignment_id WHERE s.id=?",
            )
            .bind(&item.source_id)
            .fetch_optional(pool)
            .await?;
            if let Some((title, body)) = row {
                doc.text(&title, 11.0, Font::Bold);
                if let Some(b) = body.filter(|b| !b.trim().is_empty()) {
                    doc.text(&strip_html(&b), 10.0, Font::Serif);
                }
            }
            for (hash, _) in images_of(pool, "submission", &item.source_id).await?.into_iter().take(2) {
                if let Ok(bytes) = blobs.get(&hash) {
                    let _ = doc.image(&bytes, 360.0, 280.0);
                }
            }
        }
        _ => {}
    }
    if !caption.is_empty() {
        doc.text(&caption, 10.5, Font::Regular);
    }
    doc.muted(&long(&item.on_date), 9.0);
    doc.space(10.0);
    Ok(())
}

/// Build the portfolio PDF for one student.
pub async fn build(
    pool: &Pool,
    blobs: &BlobStore,
    actor: &Actor,
    student_id: &str,
    opts: &Options,
    today: NaiveDate,
) -> CoreResult<Vec<u8>> {
    actor.require_adult()?;
    let student = students::get_in(pool, actor, student_id).await?;
    let hh = household::get(pool, &actor.household_id).await?;
    let all_terms = terms::list(pool, &actor.household_id).await?;
    let term = match &opts.term_id {
        Some(id) => all_terms.iter().find(|t| &t.term.id == id),
        None => all_terms.iter().find(|t| {
            parse_date(&t.term.start_date).is_ok_and(|s| s <= today)
                && parse_date(&t.term.end_date).is_ok_and(|e| e >= today)
        }),
    };
    let items =
        list(pool, actor, student_id, &Filter { term_id: term.map(|t| t.term.id.clone()), subject_id: None }).await?;
    let (from, to) = match term {
        Some(t) => (parse_date(&t.term.start_date)?, parse_date(&t.term.end_date)?.min(today)),
        None => (items.iter().filter_map(|i| parse_date(&i.on_date).ok()).min().unwrap_or(today), today),
    };

    let mut doc = Doc::new(&format!("{} · portfolio", student.display_name));
    // Cover.
    doc.space(180.0);
    doc.text(&format!("{} · Portfolio", student.display_name), 28.0, Font::Bold);
    doc.space(6.0);
    let period = match term {
        Some(t) => format!("{} · {} – {}", t.term.name, long(&t.term.start_date), long(&t.term.end_date)),
        None => format!("{} – {}", from.format("%b %-d, %Y"), to.format("%b %-d, %Y")),
    };
    doc.text(&period, 14.0, Font::Regular);
    doc.space(4.0);
    let mut meta = vec![hh.name.clone()];
    if let Some(g) = &student.grade_label {
        meta.push(g.clone());
    }
    doc.muted(&meta.join(" · "), 12.0);
    doc.muted(&format!("{} work samples", items.len()), 12.0);
    doc.new_page();

    // Samples by subject.
    let mut subjects: Vec<String> =
        items.iter().map(|i| i.subject_name.clone().unwrap_or_else(|| "Other".into())).collect();
    subjects.sort();
    subjects.dedup();
    if let Some(i) = subjects.iter().position(|s| s == "Other") {
        let other = subjects.remove(i);
        subjects.push(other);
    }
    for subject in &subjects {
        doc.heading(subject, 18.0);
        let mut samples: Vec<&Item> =
            items.iter().filter(|i| i.subject_name.as_deref().unwrap_or("Other") == subject).collect();
        samples.sort_by(|a, b| a.on_date.cmp(&b.on_date));
        for s in samples {
            sample(&mut doc, pool, blobs, s).await?;
        }
    }
    if items.is_empty() {
        doc.muted("No work samples have been starred for this period yet.", 11.0);
    }

    // Reading log.
    doc.heading("Reading log", 18.0);
    let reading = books::reading::list(pool, actor, student_id).await?;
    let in_range: Vec<Vec<String>> = reading
        .iter()
        .filter(|r| {
            let started = parse_date(&r.entry.started_on).unwrap_or(from);
            let finished = r.entry.finished_on.as_deref().and_then(|d| parse_date(d).ok());
            started <= to && finished.is_none_or(|f| f >= from)
        })
        .map(|r| {
            vec![
                r.book.title.clone(),
                long(&r.entry.started_on),
                r.entry.finished_on.as_deref().map(long).unwrap_or_else(|| "reading".into()),
                format!("{} min", r.minutes),
            ]
        })
        .collect();
    if in_range.is_empty() {
        doc.muted("No books logged in this period.", 11.0);
    } else {
        doc.table(&["Title", "Started", "Finished", "Time"], &in_range, &[230.0, 90.0, 90.0, 94.0]);
    }

    // Attendance and hours.
    doc.heading("Attendance and hours", 18.0);
    let att = attendance::summary(pool, &actor.household_id, hh.tz(), student_id, from, to).await?;
    doc.text(
        &format!("{} school days · {:.1} hours of instruction recorded", att.days, att.minutes as f64 / 60.0),
        11.0,
        Font::Regular,
    );
    if !att.by_subject.is_empty() {
        let rows: Vec<Vec<String>> = att
            .by_subject
            .iter()
            .map(|(s, m)| vec![crate::compliance::coverage::label(s), format!("{:.1} h", *m as f64 / 60.0)])
            .collect();
        doc.table(&["Subject", "Hours"], &rows, &[250.0, 100.0]);
    }
    doc.muted("Built from completed calendar blocks.", 9.0);

    // Grades, if wanted.
    if opts.include_grades {
        doc.heading("Grades", 18.0);
        let mut rows = Vec::new();
        for c in courses::list(pool, &actor.household_id, Some(student_id)).await? {
            let gb = grading::store::gradebook(pool, &actor.household_id, &c.row.id, student_id).await?;
            rows.push(vec![c.row.title.clone(), gb.average.display.clone()]);
        }
        doc.table(&["Course", "Average"], &rows, &[250.0, 150.0]);
    }
    if !opts.progress.is_empty() {
        progress_section(&mut doc, pool, actor, student_id, &opts.progress, (from, to), hh.tz()).await?;
    }
    Ok(doc.finish())
}

/// Charts the guardian chose from Progress, each drawn as bars with its numbers in a table. Every
/// number comes from `analytics`, the same code the Progress page uses.
async fn progress_section(
    doc: &mut Doc,
    pool: &Pool,
    actor: &Actor,
    student_id: &str,
    charts: &[String],
    (from, to): (NaiveDate, NaiveDate),
    tz: chrono_tz::Tz,
) -> CoreResult<()> {
    use crate::analytics::{grades as g, habits as h, reading as r, textbooks as tb};
    let short = |d: NaiveDate| d.format("%b %-d").to_string();
    doc.heading("Progress", 18.0);
    doc.muted("Computed by Hearth from your own records. Minutes are approximate.", 9.0);
    for key in charts {
        match key.as_str() {
            "A1" => {
                let (books, _) = r::load(pool, student_id).await?;
                let a1 = r::days_to_finish(&books, Some(from));
                let shown: Vec<&r::FinishedBook> = a1.books.iter().filter(|b| b.finished_on <= to).collect();
                doc.text("Days to finish each book", 12.0, Font::Bold);
                if shown.is_empty() {
                    doc.muted("No books finished in this period.", 10.0);
                    continue;
                }
                let labels: Vec<String> = shown.iter().map(|b| b.title.clone()).collect();
                let values: Vec<f64> = shown.iter().map(|b| b.days as f64).collect();
                doc.bars(&labels, &values, 90.0);
                let rows: Vec<Vec<String>> = shown
                    .iter()
                    .map(|b| {
                        vec![
                            b.title.clone(),
                            b.finished_on.format("%b %-d, %Y").to_string(),
                            b.days.to_string(),
                            format!("{:.1}", b.rolling_median),
                        ]
                    })
                    .collect();
                doc.table(&["Book", "Finished", "Days", "Running median"], &rows, &[220.0, 110.0, 70.0, 104.0]);
            }
            "A2" => {
                let (_, sessions) = r::load(pool, student_id).await?;
                let p = r::pace(&sessions, to, r::PACE_WEEKS);
                doc.text(&format!("Reading pace ({} per week)", p.unit), 12.0, Font::Bold);
                let labels: Vec<String> = p.weeks.iter().map(|w| short(w.week_start)).collect();
                let values: Vec<f64> = p.weeks.iter().map(|w| w.value).collect();
                doc.bars(&labels, &values, 80.0);
                let rows: Vec<Vec<String>> = p
                    .weeks
                    .iter()
                    .map(|w| vec![format!("Week of {}", short(w.week_start)), format!("{}", w.value)])
                    .collect();
                doc.table(&["Week", &p.unit], &rows, &[200.0, 100.0]);
            }
            "B2" => {
                let ids: Vec<String> = sqlx::query_scalar(
                    "SELECT id FROM textbook WHERE student_id=? AND status IN ('in_use','finished') ORDER BY created_at",
                )
                .bind(student_id)
                .fetch_all(pool)
                .await?;
                for id in ids {
                    let b = tb::load(pool, &id, tz).await?;
                    let bu = tb::burn_up(&b, to);
                    doc.text(&format!("{}: plan vs actual", b.title), 12.0, Font::Bold);
                    let labels: Vec<String> = bu.weeks.iter().map(|w| short(*w)).collect();
                    let values: Vec<f64> = bu.done.iter().map(|d| *d as f64).collect();
                    doc.bars(&labels, &values, 80.0);
                    let rows: Vec<Vec<String>> = bu
                        .weeks
                        .iter()
                        .enumerate()
                        .map(|(i, w)| {
                            vec![format!("Week of {}", short(*w)), bu.planned[i].to_string(), bu.done[i].to_string()]
                        })
                        .collect();
                    doc.table(&["Week", "Planned", "Done"], &rows, &[200.0, 100.0, 100.0]);
                    if let Some(p) = &bu.projection {
                        doc.muted(&format!("Likely finish {} at the recent pace.", p.likely.format("%b %-d, %Y")), 9.5);
                    }
                }
            }
            "C1" => {
                let (items, _) = g::load(pool, student_id, tz).await?;
                let in_range: Vec<g::GradedItem> = items.into_iter().filter(|i| i.on >= from && i.on <= to).collect();
                let mut ids: Vec<String> = in_range.iter().map(|i| i.course_id.clone()).collect();
                ids.sort();
                ids.dedup();
                for id in ids {
                    let c = g::course_grades(&id, &in_range, None);
                    let title: Option<String> = sqlx::query_scalar("SELECT title FROM course WHERE id=?")
                        .bind(&id)
                        .fetch_optional(pool)
                        .await?;
                    doc.text(&format!("{}: grades over time", title.unwrap_or_else(|| id.clone())), 12.0, Font::Bold);
                    let labels: Vec<String> = c.items.iter().map(|i| short(i.on)).collect();
                    let values: Vec<f64> = c.items.iter().map(|i| i.percent.round()).collect();
                    doc.bars(&labels, &values, 80.0);
                    let rows: Vec<Vec<String>> = c
                        .items
                        .iter()
                        .map(|i| {
                            vec![
                                i.on.format("%b %-d").to_string(),
                                i.title.clone(),
                                format!("{:?}", i.kind).to_lowercase(),
                                format!("{:.0}%{}", i.percent, if i.mapped { " (level)" } else { "" }),
                            ]
                        })
                        .collect();
                    doc.table(&["Date", "Work", "Kind", "Score"], &rows, &[70.0, 250.0, 80.0, 104.0]);
                }
            }
            "D1" => {
                let occs = h::load(pool, &actor.household_id, student_id, from, to, tz, chrono::Utc::now()).await?;
                let subjects = h::adherence(&occs, from, to);
                doc.text("School hours per week: planned and done", 12.0, Font::Bold);
                if subjects.is_empty() {
                    doc.muted("No schedule in this period.", 10.0);
                    continue;
                }
                let n = subjects[0].weeks.len();
                let planned: Vec<f64> =
                    (0..n).map(|i| subjects.iter().map(|s| s.weeks[i].planned_hours).sum()).collect();
                let done: Vec<f64> = (0..n).map(|i| subjects.iter().map(|s| s.weeks[i].done_hours).sum()).collect();
                let labels: Vec<String> = subjects[0].weeks.iter().map(|w| short(w.week_start)).collect();
                doc.bars(&labels, &done, 80.0);
                let rows: Vec<Vec<String>> = (0..n)
                    .map(|i| {
                        vec![format!("Week of {}", labels[i]), format!("{:.1}", planned[i]), format!("{:.1}", done[i])]
                    })
                    .collect();
                doc.table(&["Week", "Planned hours", "Done hours"], &rows, &[200.0, 120.0, 120.0]);
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::books::reading::StartInput;
    use crate::courses::SubjectInput;
    use crate::db::open_in_memory;
    use crate::portfolio::{StarInput, star};
    use crate::scheduler::testkit::week;

    #[tokio::test]
    async fn renders_from_a_fixture_household() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let dir = std::env::temp_dir().join(format!("hearth-pdf-{}", crate::ids::new_id()));
        let blobs = BlobStore::new(&dir);
        let today = NaiveDate::from_ymd_opt(2026, 11, 12).unwrap();
        let math = courses::create_subject(
            &pool,
            &w.actor,
            SubjectInput { name: "Mathematics".into(), compliance_subjects: vec!["mathematics".into()], area: None },
        )
        .await
        .unwrap();
        let book = books::create(
            &pool,
            &w.actor,
            books::BookInput { title: "Treasure Island".into(), kind: "reading".into(), ..Default::default() },
        )
        .await
        .unwrap();
        let entry = books::reading::start(
            &pool,
            &w.actor,
            StartInput {
                student_id: w.eli.clone(),
                book_id: book.id.clone(),
                started_on: "2026-11-02".into(),
                read_together: false,
            },
        )
        .await
        .unwrap();
        let png = include_bytes!("../../../../fixtures/uploads/tiny.png");
        let photo = crate::attachments::create(
            &pool,
            &blobs,
            &w.actor,
            "reading_entry",
            &entry.id,
            png,
            Some("image/png"),
            Some("page.png"),
        )
        .await
        .unwrap();
        star(
            &pool,
            &w.actor,
            StarInput {
                student_id: w.eli.clone(),
                source_type: "note".into(),
                subject_id: Some(math.id.clone()),
                on_date: Some("2026-11-05".into()),
                caption: Some("Long division, work shown".into()),
                ..Default::default()
            },
            today,
        )
        .await
        .unwrap();
        star(
            &pool,
            &w.actor,
            StarInput {
                student_id: w.eli.clone(),
                source_type: "attachment".into(),
                source_id: Some(photo.id.clone()),
                caption: Some("Map of the island".into()),
                ..Default::default()
            },
            today,
        )
        .await
        .unwrap();
        let progress = vec!["A1".to_string(), "A2".into(), "D1".into()];
        let opts = Options { term_id: None, include_grades: true, progress };
        let bytes = build(&pool, &blobs, &w.actor, &w.eli, &opts, today).await.unwrap();
        assert!(bytes.starts_with(b"%PDF"));
        let text = String::from_utf8_lossy(&bytes);
        // Strings with non-ASCII characters are written as hex.
        let hex = |s: &str| s.bytes().map(|b| format!("{b:02X}")).collect::<String>();
        for s in [
            "Portfolio",
            "Mathematics",
            "Long division, work shown",
            "Map of the island",
            "Reading log",
            "Treasure Island",
            "Attendance and hours",
            "Grades",
            "/Im0",
            "Progress",
            "Days to finish each book",
            "School hours per week: planned and done",
        ] {
            assert!(text.contains(s) || text.contains(&hex(s)), "missing {s}");
        }
        // Students cannot build it.
        let eli = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        assert!(build(&pool, &blobs, &eli, &w.eli, &opts, today).await.is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
