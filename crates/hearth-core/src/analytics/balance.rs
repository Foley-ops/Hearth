//! Subject balance (COLLEGE_PREP §2, R28): for one child and one school year (August–July), what
//! was done in each subject area. Facts only: courses, lessons done, assignments done, linked time
//! and the guardian's credits per area, with the evidence behind every number.
//!
//! It is built **only on what already links to a subject** (ADR-187): a course gets its area
//! through its subject; lessons, assignments and done schedule blocks reach an area only through a
//! course. Block categories carry no subject, so a block in a category called "Math" with no lesson
//! or assignment counts in no area; its learning minutes are reported apart as "not linked".
//!
//! There is no target, threshold, severity or flag anywhere in these types, and this is not a
//! Progress metric: no `METRICS` id, no snapshot and no rule in `flags.rs`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;

use super::habits::LEARNING_KINDS;
use crate::auth::Actor;
use crate::courses::areas::{AREAS, area_label, is_area};
use crate::db::Pool;
use crate::grading::transcript::school_year_of;
use crate::{CoreError, CoreResult, household, students, time};

/// A course of the household, with its subject and the subject's area (the guardian's choice).
#[derive(Debug, Clone, PartialEq)]
pub struct CourseFact {
    pub id: String,
    pub title: String,
    /// The subject's name, when the course has a subject.
    pub subject: Option<String>,
    /// The subject's area key, when the guardian set one.
    pub area: Option<String>,
    /// The child is enrolled in the course now.
    pub enrolled: bool,
    /// The course carries the college-prep tag (COLLEGE_PREP §4.5), shown as a badge only.
    pub college_prep: bool,
}

/// A lesson the child finished, or an assignment the child first turned in, on a household date.
#[derive(Debug, Clone, PartialEq)]
pub struct DoneFact {
    pub id: String,
    pub course_id: String,
    pub title: String,
    pub on: NaiveDate,
}

/// A done schedule-block occurrence in the child's lane, on a household date.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockFact {
    pub block_id: String,
    pub title: String,
    /// The block's category label (shown nowhere in an area; categories carry no subject).
    pub category: String,
    /// The category kind is one of `habits::LEARNING_KINDS`.
    pub learning: bool,
    pub on: NaiveDate,
    pub minutes: i64,
    /// The course of the lesson or assignment the block is linked to, or `None` when the block has
    /// no lesson and no assignment.
    pub course_id: Option<String>,
}

/// A transcript line of the child: the guardian's credits.
#[derive(Debug, Clone, PartialEq)]
pub struct LineFact {
    pub id: String,
    pub course_id: Option<String>,
    pub title: String,
    pub school_year: String,
    pub area: Option<String>,
    pub credits: f64,
}

/// Everything [`balance`] reads, already narrowed to one child.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BalanceInput {
    /// The school year today is in (enrollment counts only for it).
    pub current_year: String,
    pub courses: Vec<CourseFact>,
    /// Lessons with status `done`, dated by their last change.
    pub lessons: Vec<DoneFact>,
    /// Assignments dated by their first `submitted` or `graded` event.
    pub assignments: Vec<DoneFact>,
    /// Done occurrences only.
    pub blocks: Vec<BlockFact>,
    pub lines: Vec<LineFact>,
}

/// A course counted in an area.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseRef {
    pub id: String,
    pub title: String,
    pub subject: Option<String>,
    /// The course carries the college-prep tag: the table and the evidence drawer show the badge.
    pub college_prep: bool,
}

/// What a piece of evidence is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceKind {
    Course,
    Lesson,
    Assignment,
    Time,
    Line,
}

/// One thing counted in an area, with its date and amount.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Evidence {
    pub kind: EvidenceKind,
    pub id: String,
    pub title: String,
    /// The course it was counted through (none for a transcript line with no course).
    pub course_id: Option<String>,
    /// The course's subject (course evidence only).
    pub subject: Option<String>,
    /// Course evidence: the child is enrolled in it.
    pub enrolled: bool,
    pub on: Option<NaiveDate>,
    pub minutes: Option<i64>,
    pub credits: Option<f64>,
}

/// One area's facts for the school year.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AreaRow {
    pub area: String,
    pub label: String,
    pub courses: Vec<CourseRef>,
    pub lessons_done: i64,
    pub assignments_done: i64,
    pub minutes: i64,
    pub credits: f64,
    pub evidence: Vec<Evidence>,
}

/// A counted course whose subject has no area, or which has no subject.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoAreaCourse {
    pub id: String,
    pub title: String,
    pub subject: Option<String>,
    pub lessons_done: i64,
    pub assignments_done: i64,
    pub minutes: i64,
}

/// Courses that reach no area yet, and the subjects to set an area on.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoArea {
    /// Names of those courses' subjects, sorted.
    pub subjects: Vec<String>,
    pub courses: Vec<NoAreaCourse>,
}

/// Subject balance of one child for one school year.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Balance {
    pub school_year: String,
    /// Areas with anything this year, in vocabulary order (never by size).
    pub rows: Vec<AreaRow>,
    /// Keys of the areas with nothing this year, in vocabulary order.
    pub empty_areas: Vec<String>,
    pub no_area: NoArea,
    /// Done learning minutes of blocks with no lesson and no assignment.
    pub unlinked_minutes: i64,
}

#[derive(Default)]
struct Acc {
    courses: BTreeSet<String>,
    lessons: i64,
    assignments: i64,
    minutes: i64,
    credits: f64,
    evidence: Vec<Evidence>,
}

fn ev(kind: EvidenceKind, id: &str, title: &str, course_id: Option<&str>) -> Evidence {
    Evidence {
        kind,
        id: id.into(),
        title: title.into(),
        course_id: course_id.map(Into::into),
        subject: None,
        enrolled: false,
        on: None,
        minutes: None,
        credits: None,
    }
}

/// The balance for `year` (a label like "2026–27"). Pure: every number comes from `input`.
pub fn balance(input: &BalanceInput, year: &str) -> Balance {
    let in_year = |d: NaiveDate| school_year_of(d) == year;
    let courses: HashMap<&str, &CourseFact> = input.courses.iter().map(|c| (c.id.as_str(), c)).collect();
    let area_of = |c: &CourseFact| c.area.as_deref().filter(|a| is_area(a)).map(str::to_string);

    let mut areas: BTreeMap<String, Acc> = BTreeMap::new();
    let mut loose: BTreeMap<String, NoAreaCourse> = BTreeMap::new();
    // Courses with something counted this year, before the enrollment rule.
    let mut touched: HashSet<String> = HashSet::new();

    // A course's counts go to its area, or to "no area".
    let mut credit = |course_id: &str, f: &dyn Fn(&mut Acc, &mut NoAreaCourse)| -> bool {
        let Some(c) = courses.get(course_id) else { return false };
        let mut scratch_acc = Acc::default();
        let mut scratch_loose = NoAreaCourse {
            id: c.id.clone(),
            title: c.title.clone(),
            subject: c.subject.clone(),
            lessons_done: 0,
            assignments_done: 0,
            minutes: 0,
        };
        match area_of(c) {
            Some(a) => f(areas.entry(a).or_default(), &mut scratch_loose),
            None => f(&mut scratch_acc, loose.entry(c.id.clone()).or_insert(scratch_loose.clone())),
        }
        true
    };

    for l in input.lessons.iter().filter(|l| in_year(l.on)) {
        let mut e = ev(EvidenceKind::Lesson, &l.id, &l.title, Some(&l.course_id));
        e.on = Some(l.on);
        if credit(&l.course_id, &|acc, nc| {
            acc.lessons += 1;
            acc.evidence.push(e.clone());
            nc.lessons_done += 1;
        }) {
            touched.insert(l.course_id.clone());
        }
    }
    for a in input.assignments.iter().filter(|a| in_year(a.on)) {
        let mut e = ev(EvidenceKind::Assignment, &a.id, &a.title, Some(&a.course_id));
        e.on = Some(a.on);
        if credit(&a.course_id, &|acc, nc| {
            acc.assignments += 1;
            acc.evidence.push(e.clone());
            nc.assignments_done += 1;
        }) {
            touched.insert(a.course_id.clone());
        }
    }
    let mut unlinked_minutes = 0;
    for b in input.blocks.iter().filter(|b| in_year(b.on)) {
        match &b.course_id {
            Some(cid) => {
                let mut e = ev(EvidenceKind::Time, &b.block_id, &b.title, Some(cid));
                e.on = Some(b.on);
                e.minutes = Some(b.minutes);
                if credit(cid, &|acc, nc| {
                    acc.minutes += b.minutes;
                    acc.evidence.push(e.clone());
                    nc.minutes += b.minutes;
                }) {
                    touched.insert(cid.clone());
                }
            }
            // Categories carry no subject: unlinked time is never placed in an area.
            None if b.learning => unlinked_minutes += b.minutes,
            None => {}
        }
    }
    for line in input.lines.iter().filter(|l| l.school_year == year) {
        if let Some(cid) = &line.course_id
            && courses.contains_key(cid.as_str())
        {
            touched.insert(cid.clone());
        }
        if let Some(a) = line.area.as_deref().filter(|a| is_area(a)) {
            let mut e = ev(EvidenceKind::Line, &line.id, &line.title, line.course_id.as_deref());
            e.credits = Some(line.credits);
            let acc = areas.entry(a.to_string()).or_default();
            acc.credits += line.credits;
            acc.evidence.push(e);
        }
    }

    // Courses: enrolled (current school year only) or with something counted this year.
    let mut counted: Vec<&CourseFact> = input
        .courses
        .iter()
        .filter(|c| touched.contains(&c.id) || (c.enrolled && input.current_year == year))
        .collect();
    counted.sort_by(|a, b| a.title.cmp(&b.title).then(a.id.cmp(&b.id)));
    let mut no_area = NoArea::default();
    let mut subjects = BTreeSet::new();
    for c in counted {
        match area_of(c) {
            Some(a) => {
                let acc = areas.entry(a).or_default();
                acc.courses.insert(c.id.clone());
                let mut e = ev(EvidenceKind::Course, &c.id, &c.title, Some(&c.id));
                e.subject = c.subject.clone();
                e.enrolled = c.enrolled;
                acc.evidence.push(e);
            }
            None => {
                if let Some(s) = &c.subject {
                    subjects.insert(s.clone());
                }
                no_area.courses.push(loose.remove(&c.id).unwrap_or(NoAreaCourse {
                    id: c.id.clone(),
                    title: c.title.clone(),
                    subject: c.subject.clone(),
                    lessons_done: 0,
                    assignments_done: 0,
                    minutes: 0,
                }));
            }
        }
    }
    no_area.subjects = subjects.into_iter().collect();

    let mut rows = Vec::new();
    let mut empty_areas = Vec::new();
    for (key, label) in AREAS {
        let Some(mut acc) = areas.remove(*key).filter(|a| !a.evidence.is_empty()) else {
            empty_areas.push(key.to_string());
            continue;
        };
        // Courses first (by title), then each kind newest first.
        acc.evidence.sort_by(|a, b| {
            a.kind.cmp(&b.kind).then_with(|| {
                if a.kind == EvidenceKind::Course {
                    a.title.cmp(&b.title)
                } else {
                    b.on.cmp(&a.on).then(a.title.cmp(&b.title))
                }
            })
        });
        let courses = acc
            .evidence
            .iter()
            .filter(|e| e.kind == EvidenceKind::Course && acc.courses.contains(&e.id))
            .map(|e| CourseRef {
                id: e.id.clone(),
                title: e.title.clone(),
                subject: e.subject.clone(),
                college_prep: courses.get(e.id.as_str()).is_some_and(|c| c.college_prep),
            })
            .collect();
        rows.push(AreaRow {
            area: key.to_string(),
            label: area_label(key).unwrap_or(label).to_string(),
            courses,
            lessons_done: acc.lessons,
            assignments_done: acc.assignments,
            minutes: acc.minutes,
            credits: acc.credits,
            evidence: acc.evidence,
        });
    }
    Balance { school_year: year.to_string(), rows, empty_areas, no_area, unlinked_minutes }
}

/// "2026–27" (or "2026-27") to the school year's label and its first and last day.
pub fn parse_year(y: &str) -> CoreResult<(String, NaiveDate, NaiveDate)> {
    let bad = || CoreError::invalid("schoolYear", "Use a school year like 2026–27");
    let y = y.trim().replace('-', "–");
    let start: i32 = y.get(0..4).and_then(|s| s.parse().ok()).ok_or_else(bad)?;
    let first = NaiveDate::from_ymd_opt(start, 8, 1).ok_or_else(bad)?;
    let last = NaiveDate::from_ymd_opt(start + 1, 7, 31).ok_or_else(bad)?;
    let label = school_year_of(first);
    if y != label {
        return Err(bad());
    }
    Ok((label, first, last))
}

/// Portable SQL (ADR-178): `$N` placeholders only.
const COURSES_SQL: &str =
    "SELECT c.id, c.title, s.name, s.area, c.college_prep FROM course c LEFT JOIN subject s ON s.id = c.subject_id
     WHERE c.household_id = $1";
const ENROLLED_SQL: &str = "SELECT course_id FROM enrollment WHERE student_id = $1";
const LESSONS_SQL: &str = "SELECT l.id, u.course_id, l.title, l.student_id, l.status, l.updated_at
     FROM lesson l JOIN unit u ON u.id = l.unit_id JOIN course c ON c.id = u.course_id
     WHERE c.household_id = $1";
const ASSIGNMENTS_SQL: &str = "SELECT id, course_id FROM assignment WHERE student_id = $1";
const FIRST_TURNED_IN_SQL: &str = "SELECT a.id, a.course_id, a.title, MIN(e.at)
     FROM assignment a JOIN assignment_event e ON e.assignment_id = a.id AND e.student_id = a.student_id
     WHERE a.student_id = $1 AND e.kind IN ('submitted', 'graded')
     GROUP BY a.id, a.course_id, a.title";
const CATEGORIES_SQL: &str = "SELECT id, label, kind, student_id FROM block_category WHERE household_id = $1";
const LINES_SQL: &str = "SELECT id, course_id, title, school_year, area, credits FROM transcript_entry WHERE student_id = $1 AND school_year = $2";

fn local_day(iso: &str, tz: chrono_tz::Tz) -> Option<NaiveDate> {
    time::parse_iso(iso).ok().map(|t| time::local_date(t, tz))
}

/// Load one child's facts and compute the balance for `year` (the current school year when
/// `None`). Guardians only. Every timestamp becomes a date in the household's time zone first.
pub async fn load(
    pool: &Pool,
    actor: &Actor,
    student_id: &str,
    year: Option<&str>,
    now: DateTime<Utc>,
) -> CoreResult<Balance> {
    actor.require_guardian()?;
    students::get_in(pool, actor, student_id).await?;
    let hid = actor.household_id.as_str();
    let tz = household::get(pool, hid).await?.tz();
    let current_year = school_year_of(time::local_date(now, tz));
    let (year, first, last) = parse_year(year.unwrap_or(&current_year))?;

    let enrolled: HashSet<String> =
        sqlx::query_scalar(ENROLLED_SQL).bind(student_id).fetch_all(pool).await?.into_iter().collect();
    let courses: Vec<CourseFact> =
        sqlx::query_as::<_, (String, String, Option<String>, Option<String>, bool)>(COURSES_SQL)
            .bind(hid)
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(|(id, title, subject, area, college_prep)| CourseFact {
                enrolled: enrolled.contains(&id),
                id,
                title,
                subject,
                area,
                college_prep,
            })
            .collect();

    // The child's lessons: their own, and a course's shared lessons when the child is enrolled.
    let lesson_rows = sqlx::query_as::<_, (String, String, String, Option<String>, String, String)>(LESSONS_SQL)
        .bind(hid)
        .fetch_all(pool)
        .await?;
    let mut lesson_course: HashMap<String, String> = HashMap::new();
    let mut lessons = Vec::new();
    for (id, course_id, title, sid, status, updated_at) in lesson_rows {
        let mine = match sid.as_deref() {
            Some(s) => s == student_id,
            None => enrolled.contains(&course_id),
        };
        if !mine {
            continue;
        }
        lesson_course.insert(id.clone(), course_id.clone());
        if status == "done"
            && let Some(on) = local_day(&updated_at, tz)
        {
            lessons.push(DoneFact { id, course_id, title, on });
        }
    }

    let assignment_course: HashMap<String, String> = sqlx::query_as::<_, (String, String)>(ASSIGNMENTS_SQL)
        .bind(student_id)
        .fetch_all(pool)
        .await?
        .into_iter()
        .collect();
    let assignments = sqlx::query_as::<_, (String, String, String, Option<String>)>(FIRST_TURNED_IN_SQL)
        .bind(student_id)
        .fetch_all(pool)
        .await?
        .into_iter()
        .filter_map(|(id, course_id, title, at)| {
            Some(DoneFact { id, course_id, title, on: local_day(at.as_deref()?, tz)? })
        })
        .collect();

    let cats: HashMap<String, (String, String, Option<String>)> =
        sqlx::query_as::<_, (String, String, String, Option<String>)>(CATEGORIES_SQL)
            .bind(hid)
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(|(id, label, kind, sid)| (id, (label, kind, sid)))
            .collect();
    let from = time::local_to_utc(first.and_hms_opt(0, 0, 0).unwrap_or_default(), tz);
    let to = time::local_to_utc((last + chrono::Duration::days(1)).and_hms_opt(0, 0, 0).unwrap_or_default(), tz);
    // Deleted blocks keep their done history (ADR-170).
    let mut blocks = Vec::new();
    for o in crate::scheduler::expand::history_occurrences(pool, hid, from, to).await? {
        if o.status != "done" {
            continue;
        }
        let (label, kind, cat_student) = match o.category_id.as_deref().and_then(|c| cats.get(c)) {
            Some((l, k, s)) => (l.clone(), k.clone(), s.clone()),
            None => (String::new(), String::new(), None),
        };
        let lane =
            o.student_ids.iter().any(|s| s == student_id) || o.together || cat_student.as_deref() == Some(student_id);
        if !lane {
            continue;
        }
        let linked = o.lesson_id.is_some() || o.assignment_id.is_some();
        let course_id = o
            .lesson_id
            .as_ref()
            .and_then(|l| lesson_course.get(l))
            .or_else(|| o.assignment_id.as_ref().and_then(|a| assignment_course.get(a)))
            .cloned();
        // Linked to someone else's lesson or assignment: not this child's time, linked or not.
        if linked && course_id.is_none() {
            continue;
        }
        let Some(on) = local_day(&o.start, tz) else { continue };
        blocks.push(BlockFact {
            block_id: o.block_id,
            title: o.title,
            category: label,
            learning: LEARNING_KINDS.contains(&kind.as_str()),
            on,
            minutes: o.duration_min,
            course_id,
        });
    }

    // A line's credits count in the area the guardian gave the line (COLLEGE_PREP §3.1).
    let lines = sqlx::query_as::<_, (String, Option<String>, String, String, Option<String>, f64)>(LINES_SQL)
        .bind(student_id)
        .bind(&year)
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|(id, course_id, title, school_year, area, credits)| LineFact {
            id,
            course_id,
            title,
            school_year,
            area,
            credits,
        })
        .collect();

    let input = BalanceInput { current_year, courses, lessons, assignments, blocks, lines };
    Ok(balance(&input, &year))
}

#[cfg(test)]
mod tests;
