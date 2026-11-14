//! Context builders the communication features share (S338, completed in S339): a student, their
//! term, their courses, starred work samples, finished books and attendance, as a prompt may carry
//! them. Everything here reads through household-scoped hearth-core functions as `ctx.actor()`,
//! hands out refs instead of ids, and sends only code-computed numbers: never sensitive notes,
//! comments, feedback, final grades or birthdates. A sample starred from a quick note (or a photo
//! attached to one) is never read: its caption is the note.

use chrono::{NaiveDate, Utc};
use hearth_core::analytics::Range;
use hearth_core::analytics::summary;
use hearth_core::books::{self, textbooks};
use hearth_core::courses::Course;
use hearth_core::grading::store::{self, Grade, GradebookRow};
use hearth_core::portfolio::{self, Item};
use hearth_core::students::{self, Student};
use hearth_core::submissions::plain_work;
use hearth_core::time::{format_date, parse_date};
use hearth_core::{CoreError, CoreResult, attachments, attendance as days, courses, household, submissions, terms};
use serde_json::{Value, json};

use super::Refs;
use super::common::{self, cut};
use crate::Ctx;

/// The most flags and courses `progress_brief` (and `course_record` callers) send (input schemas:
/// `maxItems`).
pub const MAX_FLAGS: usize = 3;
pub const MAX_COURSES: usize = 12;
/// The most graded items, textbook titles and finished books one record sends.
pub const MAX_GRADED: usize = 12;
pub const MAX_TEXTBOOKS: usize = 4;
pub const MAX_READING: usize = 20;
/// How much of a sample's typed work is sent (student work, D2).
pub const SAMPLE_TEXT: usize = 600;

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

/// How much a course record carries: `Planning` (D1) has no scores and no student work;
/// `Performance` (D2) adds the average to date and the graded work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Depth {
    Planning,
    Performance,
}

/// The term a report is about (`terms::pick`, the report card's rule: the given term, else the one
/// containing today, else the first): its id and name, and the days written about, from its start
/// to its end or today, whichever is earlier.
#[derive(Debug, Clone)]
pub(crate) struct TermScope {
    pub id: String,
    pub name: String,
    pub from: NaiveDate,
    pub to: NaiveDate,
}

impl TermScope {
    /// As the prompt carries it: `{name, from, to}`.
    pub fn brief(&self) -> Value {
        json!({ "name": cut(self.name.trim(), 80), "from": format_date(self.from), "to": format_date(self.to) })
    }

    fn covers(&self, date: &str) -> bool {
        date.get(..10).and_then(|d| parse_date(d).ok()).is_some_and(|d| self.from <= d && d <= self.to)
    }
}

/// The household's term for `term_id` (another household's is NotFound) or, without one, the
/// report card's pick. No term at all is Invalid("termId", "Add a term first").
pub(crate) async fn term_scope(ctx: &Ctx, term_id: Option<&str>) -> CoreResult<TermScope> {
    let all = terms::list(ctx.pool(), &ctx.actor()?.household_id).await?;
    let today = common::local_today(ctx, Utc::now()).await?;
    let t = terms::pick(&all, term_id.map(str::trim).filter(|t| !t.is_empty()), today)?;
    let from = parse_date(&t.term.start_date)?;
    let to = parse_date(&t.term.end_date)?.min(today).max(from);
    Ok(TermScope { id: t.term.id.clone(), name: t.term.name.clone(), from, to })
}

/// A number as a person writes it: `5`, `2.5`.
fn num(x: f64) -> String {
    let r = (x * 100.0).round() / 100.0;
    if r.fract() == 0.0 { format!("{r:.0}") } else { format!("{r}") }
}

/// A grade as the gradebook shows it, written by code: "5 / 6", "mastery 3", "complete",
/// "not yet". Never the feedback or who graded.
fn result(g: &Grade, points: Option<f64>) -> Option<String> {
    if let Some(score) = g.score {
        return Some(match g.max_score.or(points) {
            Some(max) => format!("{} / {}", num(score), num(max)),
            None => num(score),
        });
    }
    if let Some(level) = g.mastery_level {
        return Some(format!("mastery {level}"));
    }
    g.complete.map(|c| if c { "complete" } else { "not yet" }.to_string())
}

/// One course for one student. `Planning`: `{ref, title, subject, gradeBand, textbooks [title],
/// work {assigned, done}}`. `Performance` adds `averageToDate` (the number the gradebook card and
/// report card show; it covers all the course's graded work, not only the term's) and `graded`
/// (at most 12, newest first: `{title, category, result}`). With a scope, only work due in it (or
/// with no due date) is counted and listed.
pub(crate) async fn course_record(
    ctx: &Ctx,
    s: &Student,
    c: &Course,
    scope: Option<&TermScope>,
    depth: Depth,
    refs: &mut Refs,
) -> CoreResult<Value> {
    let actor = ctx.actor()?;
    let pool = ctx.pool();
    let hid = &actor.household_id;
    let subject = match &c.row.subject_id {
        Some(id) => cut(courses::get_subject(pool, hid, id).await?.name.trim(), 80),
        None => String::new(),
    };
    let books: Vec<String> = textbooks::list(pool, actor, Some(&s.id))
        .await?
        .into_iter()
        .filter(|t| t.row.course_id.as_deref() == Some(c.row.id.as_str()))
        .take(MAX_TEXTBOOKS)
        .map(|t| cut(t.book.title.trim(), 120))
        .collect();
    let gb = store::gradebook(pool, hid, &c.row.id, &s.id).await?;
    let rows: Vec<&GradebookRow> = gb
        .rows
        .iter()
        .filter(|r| match (scope, r.assignment.row.due_date.as_deref()) {
            (Some(sc), Some(due)) => sc.covers(due),
            _ => true,
        })
        .collect();
    let done = rows.iter().filter(|r| r.chip == "done").count();
    let mut v = json!({
        "ref": refs.add("c", &c.row.id),
        "title": cut(c.row.title.trim(), 120),
        "subject": subject,
        "gradeBand": cut(c.row.grade_band.as_deref().unwrap_or_default().trim(), 40),
        "textbooks": books,
        "work": { "assigned": rows.len(), "done": done },
    });
    if depth == Depth::Performance {
        let mut graded: Vec<(String, Value)> = rows
            .iter()
            .filter_map(|r| {
                let g = r.grade.as_ref()?;
                let res = result(g, r.assignment.row.points_possible)?;
                let when = r.assignment.row.due_date.clone().or(g.graded_at.clone()).unwrap_or_default();
                Some((
                    when,
                    json!({
                        "title": cut(r.assignment.row.title.trim(), 120),
                        "category": cut(r.assignment.row.category.as_deref().unwrap_or_default().trim(), 60),
                        "result": res,
                    }),
                ))
            })
            .collect();
        graded.sort_by(|a, b| b.0.cmp(&a.0));
        v["averageToDate"] = json!(cut(&gb.average.display, 40));
        v["graded"] = json!(graded.into_iter().take(MAX_GRADED).map(|(_, g)| g).collect::<Vec<_>>());
    }
    Ok(v)
}

/// Which starred samples [`samples`] sends, and what of each.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SampleOpts {
    /// Send the guardian's caption (`""` when none).
    pub with_captions: bool,
    /// Send the typed work (plain text, the first 600 characters; `""` for photos and files).
    pub with_text: bool,
    /// Only samples that have no caption yet.
    pub only_uncaptioned: bool,
    /// Only samples there is something to describe: a turned-in piece of work, or a photo or file
    /// attached to one (its assignment's title). Photos of reading and other attachments are left out.
    pub captionable_only: bool,
    pub max: usize,
}

/// One starred sample: what the prompt carries, and the portfolio item behind it (never sent).
#[derive(Debug, Clone)]
pub(crate) struct Sample {
    pub value: Value,
    pub item: Item,
    /// The work's title (the assignment's, or the book's), for the inbox.
    pub work: String,
}

/// `Ok(None)` for a record that is gone (a starred submission deleted since), so one stale star
/// doesn't block the rest.
fn found<T>(r: CoreResult<T>) -> CoreResult<Option<T>> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(CoreError::NotFound(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// The student's starred samples in the term, newest first: `{ref "p<n>", kind (submission, photo
/// or file), subject, date, work, caption?, text?}`. Never a sample starred from a quick note, and
/// never a photo attached to a note (its caption or photo may be private); for a photo of reading,
/// only the book's title.
pub(crate) async fn samples(
    ctx: &Ctx,
    s: &Student,
    scope: &TermScope,
    o: SampleOpts,
    refs: &mut Refs,
) -> CoreResult<Vec<Sample>> {
    let actor = ctx.actor()?;
    let pool = ctx.pool();
    let filter = portfolio::Filter { term_id: Some(scope.id.clone()), subject_id: None };
    let mut out = vec![];
    for it in portfolio::list(pool, actor, &s.id, &filter).await? {
        if out.len() >= o.max {
            break;
        }
        let captioned = it.caption.as_deref().is_some_and(|c| !c.trim().is_empty());
        if it.source_type == "note" || (o.only_uncaptioned && captioned) {
            continue;
        }
        let (kind, work, text) = match it.source_type.as_str() {
            "submission" => {
                let Some(d) = found(submissions::get(pool, actor, &it.source_id).await)? else { continue };
                let text = plain_work(d.submission.text_body.as_deref().unwrap_or_default());
                ("submission", d.assignment.row.title, text)
            }
            "attachment" => {
                let Some(a) = found(attachments::get(pool, actor, &it.source_id).await)? else { continue };
                let kind = if a.mime.starts_with("image/") { "photo" } else { "file" };
                let work = match a.owner_type.as_str() {
                    "submission" => match found(submissions::get(pool, actor, &a.owner_id).await)? {
                        Some(d) => d.assignment.row.title,
                        None => continue,
                    },
                    "reading_entry" if !o.captionable_only => {
                        let Some(e) = found(books::reading::get_entry(pool, actor, &a.owner_id).await)? else {
                            continue;
                        };
                        books::get(pool, &actor.household_id, &e.book_id).await?.title
                    }
                    // A quick note's photo (it may be private), or anything else: never sent.
                    _ => continue,
                };
                (kind, work, String::new())
            }
            _ => continue,
        };
        let mut v = json!({
            "ref": refs.add("p", &it.id),
            "kind": kind,
            "subject": cut(it.subject_name.as_deref().unwrap_or_default().trim(), 80),
            "date": cut(&it.on_date, 10),
            "work": cut(work.trim(), 120),
        });
        if o.with_captions {
            v["caption"] = json!(cut(it.caption.as_deref().unwrap_or_default().trim(), 300));
        }
        if o.with_text {
            v["text"] = json!(cut(&text, SAMPLE_TEXT));
        }
        out.push(Sample { value: v, work: cut(work.trim(), 120), item: it });
    }
    Ok(out)
}

/// Books the student finished in the term: `[{title, authors, daysToFinish?}]`. Never the reading
/// entry's notes or its comprehension checks.
pub(crate) async fn reading_done(ctx: &Ctx, s: &Student, scope: &TermScope) -> CoreResult<Vec<Value>> {
    let list = books::reading::list(ctx.pool(), ctx.actor()?, &s.id).await?;
    Ok(list
        .into_iter()
        .filter(|e| e.entry.status == "finished" && e.entry.finished_on.as_deref().is_some_and(|d| scope.covers(d)))
        .take(MAX_READING)
        .map(|e| {
            let mut v = json!({
                "title": cut(e.book.title.trim(), 120),
                "authors": cut(e.book.authors.as_deref().unwrap_or_default().trim(), 120),
            });
            if let Some(n) = e.days_to_finish {
                v["daysToFinish"] = json!(n);
            }
            v
        })
        .collect())
}

/// School days and hours recorded in the term (`attendance::summary`, the report card's numbers),
/// as strings: `{days: "12", hours: "30.5"}`.
pub(crate) async fn attendance(ctx: &Ctx, s: &Student, scope: &TermScope) -> CoreResult<Value> {
    let hid = &ctx.actor()?.household_id;
    let tz = household::get(ctx.pool(), hid).await?.tz();
    let a = days::summary(ctx.pool(), hid, tz, &s.id, scope.from, scope.to).await?;
    Ok(json!({ "days": a.days.to_string(), "hours": format!("{:.1}", a.minutes as f64 / 60.0) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grades_read_as_the_gradebook_shows_them() {
        let g = |score, max, mastery, complete| Grade {
            id: "g".into(),
            assignment_id: "a".into(),
            student_id: "s".into(),
            score,
            max_score: max,
            mastery_level: mastery,
            complete,
            feedback: Some("private".into()),
            graded_by: Some("someone".into()),
            graded_at: None,
        };
        assert_eq!(result(&g(Some(5.0), None, None, None), Some(6.0)).as_deref(), Some("5 / 6"));
        assert_eq!(result(&g(Some(17.5), Some(20.0), None, None), None).as_deref(), Some("17.5 / 20"));
        assert_eq!(result(&g(Some(4.0), None, None, None), None).as_deref(), Some("4"));
        assert_eq!(result(&g(None, None, Some(3), None), None).as_deref(), Some("mastery 3"));
        assert_eq!(result(&g(None, None, None, Some(false)), None).as_deref(), Some("not yet"));
        assert_eq!(result(&g(None, None, None, None), None), None);
    }
}
