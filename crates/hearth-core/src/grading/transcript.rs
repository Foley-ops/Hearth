//! Transcript: courses, final grades and credits by school year, and its PDF. Lines are filled
//! from the gradebook (current average, no credits) and the guardian sets the final grade and
//! credits; Hearth never decides credits on its own.
//!
//! Each line also carries the high-school record (COLLEGE_PREP §3.1): area, level, where it was
//! taken, "counts for high school", "completed", the college-prep tag, "lab science" and the
//! description, syllabus and materials texts. Every one of them is the guardian's entry.

use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::auth::Actor;
use crate::courses::areas::is_area;
use crate::courses::{check_level, check_texts, present};
use crate::db::Pool;
use crate::ids::new_id;
use crate::pdf::{Doc, Font};
use crate::time::now_iso;
use crate::{CoreError, CoreResult, attachments, audit, courses, household, students};

/// Where a course was taken (COLLEGE_PREP §3.1): Home, Co-op, Online, Dual enrollment, Other.
pub const PLACES: [&str; 5] = ["home", "coop", "online", "dual_enrollment", "other"];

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
    /// An area key (`courses::areas`), or none ("No area").
    pub area: Option<String>,
    /// One of `courses::LEVELS`, or none.
    pub level: Option<String>,
    /// One of [`PLACES`], or none.
    pub where_taken: Option<String>,
    /// The co-op, online school or college's name.
    pub provider: String,
    /// "Counts for high school": ticked by the guardian, never decided by grade or date.
    pub counts_for_hs: bool,
    /// "Completed"; a line "Add this year's courses" adds starts in progress.
    pub completed: bool,
    pub college_prep: bool,
    /// "Lab science".
    pub is_lab: bool,
    pub description: String,
    pub syllabus: String,
    pub materials: String,
}

/// A line to add or edit. Every record field is an `Option` (COLLEGE_PREP §3.1): on insert an
/// absent field takes the column default; on update an absent field keeps the stored value, so a
/// caller that sends only a grade and credits never wipes a syllabus.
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
    /// Null clears the area.
    #[serde(default, deserialize_with = "present")]
    pub area: Option<Option<String>>,
    /// Null clears the level.
    #[serde(default, deserialize_with = "present")]
    pub level: Option<Option<String>>,
    /// Null clears where it was taken.
    #[serde(default, deserialize_with = "present")]
    pub where_taken: Option<Option<String>>,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub counts_for_hs: Option<bool>,
    #[serde(default)]
    pub completed: Option<bool>,
    #[serde(default)]
    pub college_prep: Option<bool>,
    #[serde(default)]
    pub is_lab: Option<bool>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub syllabus: Option<String>,
    #[serde(default)]
    pub materials: Option<String>,
}

/// Refuses an unknown area, level or place and a text over its limit.
fn validate_record(e: &EntryInput) -> CoreResult<()> {
    if let Some(Some(a)) = &e.area
        && !is_area(a)
    {
        return Err(CoreError::invalid("area", "Unknown area"));
    }
    check_level(e.level.as_ref().and_then(|l| l.as_deref()))?;
    if let Some(Some(w)) = &e.where_taken
        && !PLACES.contains(&w.as_str())
    {
        return Err(CoreError::invalid("whereTaken", "Unknown place"));
    }
    check_texts(e.description.as_deref(), e.syllabus.as_deref(), e.materials.as_deref())
}

/// Portable SQL (ADR-178).
const LIST_SQL: &str = "SELECT id, student_id, course_id, school_year, grade_label, title, final_grade, credits, notes,
     area, level, where_taken, provider, counts_for_hs, completed, college_prep, is_lab, description, syllabus, materials
     FROM transcript_entry WHERE student_id=$1 ORDER BY school_year, title";
const ENTRY_SQL: &str = "SELECT id, student_id, course_id, school_year, grade_label, title, final_grade, credits, notes,
     area, level, where_taken, provider, counts_for_hs, completed, college_prep, is_lab, description, syllabus, materials
     FROM transcript_entry WHERE id=$1 AND household_id=$2";
pub(crate) const UPDATE_ENTRY_SQL: &str =
    "UPDATE transcript_entry SET school_year=$1, grade_label=$2, title=$3, final_grade=$4, credits=$5, notes=$6,
     area=$7, level=$8, where_taken=$9, provider=$10, counts_for_hs=$11, completed=$12, college_prep=$13, is_lab=$14,
     description=$15, syllabus=$16, materials=$17
     WHERE id=$18 AND household_id=$19 AND student_id=$20";
pub(crate) const INSERT_ENTRY_SQL: &str = "INSERT INTO transcript_entry (id, household_id, student_id, school_year, grade_label, title, final_grade, credits, notes, created_at,
     area, level, where_taken, provider, counts_for_hs, completed, college_prep, is_lab, description, syllabus, materials)
     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21)";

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
    Ok(sqlx::query_as(LIST_SQL).bind(student_id).fetch_all(pool).await?)
}

const FILE_COUNTS_SQL: &str = "SELECT t.id, COUNT(a.id) FROM transcript_entry t
     JOIN attachment a ON a.household_id = t.household_id
      AND ((a.owner_type = 'transcript_entry' AND a.owner_id = t.id)
        OR (a.owner_type = 'course' AND a.owner_id = t.course_id))
     WHERE t.student_id = $1 AND t.household_id = $2
     GROUP BY t.id";

/// The number of files each of a student's lines shows in its Files list: its own and, through
/// its course, the course's (COLLEGE_PREP §3.3). Lines with no files are left out. For the
/// record's "2 files" markers; any adult, like listing the files.
pub async fn file_counts(
    pool: &Pool,
    actor: &Actor,
    student_id: &str,
) -> CoreResult<std::collections::BTreeMap<String, i64>> {
    actor.require_adult()?;
    students::get_in(pool, actor, student_id).await?;
    let rows: Vec<(String, i64)> =
        sqlx::query_as(FILE_COUNTS_SQL).bind(student_id).bind(&actor.household_id).fetch_all(pool).await?;
    Ok(rows.into_iter().collect())
}

/// One area's high-school credits (COLLEGE_PREP §3.5), as the guardian entered them.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AreaCredits {
    /// An area key, or none ("No area").
    pub area: Option<String>,
    /// Credits of completed lines.
    pub earned: f64,
    /// Credits of lines not yet completed.
    pub in_progress: f64,
    /// Science only: the part of `earned` from "Lab science" lines.
    pub lab_earned: Option<f64>,
    /// Science only: the part of `in_progress` from "Lab science" lines.
    pub lab_in_progress: Option<f64>,
}

/// The "High-school credits by area" totals (COLLEGE_PREP §3.5): sums of the guardian's credits,
/// never awarded or converted by Hearth.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CreditsByArea {
    /// Areas with a high-school line, in vocabulary order; "No area" last.
    pub areas: Vec<AreaCredits>,
    pub total_earned: f64,
    pub total_in_progress: f64,
    /// Lines left unticked for high school, which count nowhere above.
    pub not_high_school: usize,
}

/// Credits by area over the lines ticked "Counts for high school" (pure, COLLEGE_PREP §3.5).
pub fn credits_by_area(lines: &[Entry]) -> CreditsByArea {
    let hs: Vec<&Entry> = lines.iter().filter(|l| l.counts_for_hs).collect();
    let keys = crate::courses::areas::AREAS.iter().map(|(k, _)| Some(*k)).chain(std::iter::once(None));
    let mut areas = vec![];
    for key in keys {
        let these: Vec<&&Entry> = hs.iter().filter(|l| l.area.as_deref() == key).collect();
        if these.is_empty() {
            continue;
        }
        let sum = |done: bool, lab_only: bool| -> f64 {
            these.iter().filter(|l| l.completed == done && (!lab_only || l.is_lab)).map(|l| l.credits).sum()
        };
        let science = key == Some("science");
        areas.push(AreaCredits {
            area: key.map(str::to_string),
            earned: sum(true, false),
            in_progress: sum(false, false),
            lab_earned: science.then(|| sum(true, true)),
            lab_in_progress: science.then(|| sum(false, true)),
        });
    }
    CreditsByArea {
        total_earned: hs.iter().filter(|l| l.completed).map(|l| l.credits).sum(),
        total_in_progress: hs.iter().filter(|l| !l.completed).map(|l| l.credits).sum(),
        not_high_school: lines.len() - hs.len(),
        areas,
    }
}

/// A student's GPA and grading scale (COLLEGE_PREP §3.4): text exactly as the guardian typed it.
/// Hearth never parses a final grade or computes anything from these.
#[derive(Debug, Clone, Default, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    pub gpa: String,
    pub gpa_scale: String,
    pub grading_scale: String,
}

/// `transcript.setMeta`'s input.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetaInput {
    pub student_id: String,
    #[serde(flatten)]
    pub meta: Meta,
}

/// Portable SQL (ADR-178).
const META_SQL: &str =
    "SELECT gpa, gpa_scale, grading_scale FROM transcript_meta WHERE student_id=$1 AND household_id=$2";
const SET_META_SQL: &str =
    "INSERT INTO transcript_meta (student_id, household_id, gpa, gpa_scale, grading_scale, updated_at)
     VALUES ($1,$2,$3,$4,$5,$6)
     ON CONFLICT (student_id) DO UPDATE SET gpa=excluded.gpa, gpa_scale=excluded.gpa_scale,
     grading_scale=excluded.grading_scale, updated_at=excluded.updated_at";

/// The student's GPA and grading scale, or none when the guardian never entered them. Any adult.
pub async fn meta(pool: &Pool, actor: &Actor, student_id: &str) -> CoreResult<Option<Meta>> {
    actor.require_adult()?;
    students::get_in(pool, actor, student_id).await?;
    Ok(sqlx::query_as(META_SQL).bind(student_id).bind(&actor.household_id).fetch_optional(pool).await?)
}

/// Store the GPA, its scale and the grading scale exactly as typed (no trimming, no parsing).
pub async fn set_meta(pool: &Pool, actor: &Actor, input: MetaInput) -> CoreResult<Meta> {
    actor.require_guardian()?;
    students::get_in(pool, actor, &input.student_id).await?;
    let m = &input.meta;
    sqlx::query(SET_META_SQL)
        .bind(&input.student_id)
        .bind(&actor.household_id)
        .bind(&m.gpa)
        .bind(&m.gpa_scale)
        .bind(&m.grading_scale)
        .bind(now_iso())
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "transcript.setMeta", &input.student_id, serde_json::json!({})).await?;
    meta(pool, actor, &input.student_id).await?.ok_or_else(|| CoreError::not_found("transcript meta"))
}

/// What `transcript.list` returns: the lines, each line's file count, the credits by area and the
/// GPA and grading scale (null until the guardian enters them).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    pub current_year: String,
    pub entries: Vec<Entry>,
    pub file_counts: std::collections::BTreeMap<String, i64>,
    pub credits_by_area: CreditsByArea,
    pub meta: Option<Meta>,
}

pub async fn listing(pool: &Pool, actor: &Actor, student_id: &str, today: NaiveDate) -> CoreResult<Listing> {
    let entries = list(pool, actor, student_id).await?;
    Ok(Listing {
        current_year: school_year_of(today),
        file_counts: file_counts(pool, actor, student_id).await?,
        credits_by_area: credits_by_area(&entries),
        meta: meta(pool, actor, student_id).await?,
        entries,
    })
}

async fn entry(pool: &Pool, household_id: &str, id: &str) -> CoreResult<Entry> {
    sqlx::query_as(ENTRY_SQL)
        .bind(id)
        .bind(household_id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("transcript line"))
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
    validate_record(&e)?;
    let provider = e.provider.as_deref().map(str::trim).map(str::to_string);
    let id = match &e.id {
        Some(id) => {
            // An absent record field keeps the stored value. So does an absent grade label: the
            // student's current label is never stamped on an existing line (COLLEGE_PREP §3).
            let stored = entry(pool, &actor.household_id, id).await?;
            if stored.student_id != e.student_id {
                return Err(CoreError::not_found("transcript line"));
            }
            sqlx::query(UPDATE_ENTRY_SQL)
                .bind(&year)
                .bind(e.grade_label.clone().or(stored.grade_label))
                .bind(title)
                .bind(e.final_grade.trim())
                .bind(e.credits)
                .bind(e.notes.trim())
                .bind(e.area.clone().unwrap_or(stored.area))
                .bind(e.level.clone().unwrap_or(stored.level))
                .bind(e.where_taken.clone().unwrap_or(stored.where_taken))
                .bind(provider.unwrap_or(stored.provider))
                .bind(i64::from(e.counts_for_hs.unwrap_or(stored.counts_for_hs)))
                .bind(i64::from(e.completed.unwrap_or(stored.completed)))
                .bind(i64::from(e.college_prep.unwrap_or(stored.college_prep)))
                .bind(i64::from(e.is_lab.unwrap_or(stored.is_lab)))
                .bind(e.description.clone().unwrap_or(stored.description))
                .bind(e.syllabus.clone().unwrap_or(stored.syllabus))
                .bind(e.materials.clone().unwrap_or(stored.materials))
                .bind(id)
                .bind(&actor.household_id)
                .bind(&e.student_id)
                .execute(pool)
                .await?;
            id.clone()
        }
        None => {
            // An absent record field takes the column default; an absent grade label, the
            // student's.
            let id = new_id();
            sqlx::query(INSERT_ENTRY_SQL)
                .bind(&id)
                .bind(&actor.household_id)
                .bind(&e.student_id)
                .bind(&year)
                .bind(e.grade_label.clone().or(student.grade_label.clone()))
                .bind(title)
                .bind(e.final_grade.trim())
                .bind(e.credits)
                .bind(e.notes.trim())
                .bind(now_iso())
                .bind(e.area.clone().flatten())
                .bind(e.level.clone().flatten())
                .bind(e.where_taken.clone().flatten())
                .bind(provider.unwrap_or_default())
                .bind(i64::from(e.counts_for_hs.unwrap_or(false)))
                .bind(i64::from(e.completed.unwrap_or(true)))
                .bind(i64::from(e.college_prep.unwrap_or(false)))
                .bind(i64::from(e.is_lab.unwrap_or(false)))
                .bind(e.description.as_deref().unwrap_or(""))
                .bind(e.syllabus.as_deref().unwrap_or(""))
                .bind(e.materials.as_deref().unwrap_or(""))
                .execute(pool)
                .await?;
            id
        }
    };
    audit::record(pool, Some(actor), "transcript.upsert", &id, serde_json::json!({})).await?;
    entry(pool, &actor.household_id, &id).await
}

/// Delete a line and its files' attachment rows (COLLEGE_PREP §3.3), each audited as
/// `attachments::delete` audits it. The blobs stay: they are content-addressed and may be shared,
/// as for every attachment.
pub async fn delete(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<()> {
    actor.require_guardian()?;
    let mut tx = pool.begin().await?;
    let files: Vec<String> = sqlx::query_scalar(
        "DELETE FROM attachment WHERE owner_type='transcript_entry' AND owner_id=$1 AND household_id=$2 RETURNING id",
    )
    .bind(id)
    .bind(&actor.household_id)
    .fetch_all(&mut *tx)
    .await?;
    for file in &files {
        audit::record_with(&mut *tx, Some(actor), "attachment.delete", file, serde_json::json!({})).await?;
    }
    sqlx::query("DELETE FROM transcript_entry WHERE id=$1 AND household_id=$2")
        .bind(id)
        .bind(&actor.household_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Portable SQL (ADR-178): runs unchanged on SQLite and, with `$n` placeholders, on Postgres.
pub(crate) const SEED_ENTRY_SQL: &str = "INSERT INTO transcript_entry (id, household_id, student_id, course_id, school_year, grade_label, title, final_grade, credits, created_at)
     VALUES (?,?,?,?,?,?,?,?,0,?) ON CONFLICT DO NOTHING";

/// The course's record fields copied into a line `SEED_ENTRY_SQL` just added, which starts in
/// progress (COLLEGE_PREP §3.2). Portable SQL (ADR-178).
pub(crate) const SEED_RECORD_SQL: &str = "UPDATE transcript_entry SET area=$1, level=$2, college_prep=$3, description=$4, syllabus=$5, materials=$6, completed=0
     WHERE id=$7";

/// Add a line for each of the student's courses not yet on the transcript for `year`, with the
/// gradebook average as the starting grade and 0 credits. A new line copies the course's area
/// (from its subject), level, college-prep tag, description, syllabus and materials and starts in
/// progress; a line that exists is never touched.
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
        let id = new_id();
        let added = sqlx::query(SEED_ENTRY_SQL)
            .bind(&id)
            .bind(&actor.household_id)
            .bind(student_id)
            .bind(&c.row.id)
            .bind(&year)
            .bind(&student.grade_label)
            .bind(&c.row.title)
            .bind(grade)
            .bind(now_iso())
            .execute(pool)
            .await?
            .rows_affected();
        if added == 1 {
            let record = courses::get(pool, actor, &c.row.id).await?;
            let area = match &c.row.subject_id {
                Some(s) => courses::get_subject(pool, &actor.household_id, s).await?.area,
                None => None,
            };
            sqlx::query(SEED_RECORD_SQL)
                .bind(area)
                .bind(&record.row.level)
                .bind(i64::from(record.row.college_prep))
                .bind(&record.description)
                .bind(&record.syllabus)
                .bind(&record.materials)
                .bind(&id)
                .execute(pool)
                .await?;
        }
    }
    list(pool, actor, student_id).await
}

fn credits(x: f64) -> String {
    let s = format!("{x:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// "1 credit", "1.5 credits".
fn credit_count(x: f64) -> String {
    format!("{} credit{}", credits(x), if x == 1.0 { "" } else { "s" })
}

/// The printed label of a level key (COLLEGE_PREP §3.1).
fn level_label(key: &str) -> &'static str {
    match key {
        "standard" => "Standard",
        "honors" => "Honors",
        "ap" => "AP",
        "ib" => "IB",
        "college" => "College",
        _ => "Other",
    }
}

/// The printed label of a place key (COLLEGE_PREP §3.1).
fn place_label(key: &str) -> &'static str {
    match key {
        "home" => "Home",
        "coop" => "Co-op",
        "online" => "Online",
        "dual_enrollment" => "Dual enrollment",
        _ => "Other",
    }
}

fn area_text(l: &Entry) -> String {
    l.area.as_deref().and_then(crate::courses::areas::area_label).unwrap_or_default().to_string()
}

fn level_text(l: &Entry) -> String {
    l.level.as_deref().map(level_label).unwrap_or_default().to_string()
}

/// Where a line was taken, with the provider's name for a line not taken at home; `sep` goes
/// between the two.
fn where_text(l: &Entry, sep: &str) -> String {
    match l.where_taken.as_deref() {
        None => String::new(),
        Some("home") => place_label("home").to_string(),
        Some(p) if l.provider.trim().is_empty() => place_label(p).to_string(),
        Some(p) => format!("{}{sep}{}", place_label(p), l.provider.trim()),
    }
}

/// The page header both PDFs share: household, document name, student, date prepared.
fn pdf_header(doc: &mut Doc, household: &str, name: &str, student: &students::Student, today: NaiveDate) {
    doc.text(household, 11.0, Font::Regular);
    doc.text(name, 24.0, Font::Bold);
    doc.space(4.0);
    let mut who = vec![student.display_name.clone()];
    if !student.birthdate.is_empty() {
        who.push(format!("Born {}", student.birthdate));
    }
    doc.text(&who.join(" · "), 13.0, Font::Regular);
    doc.muted(&format!("Prepared {}", today.format("%b %-d, %Y")), 10.0);
    doc.rule();
}

/// The transcript PDF with "High-school courses only" at its default: on when any line counts for
/// high school.
pub async fn pdf(pool: &Pool, actor: &Actor, student_id: &str, today: NaiveDate) -> CoreResult<Vec<u8>> {
    pdf_with(pool, actor, student_id, today, None).await
}

/// The transcript PDF (COLLEGE_PREP §3.6). `hs_only` leaves out lines not ticked "Counts for high
/// school"; `None` turns it on when any line counts. Credits are the guardian's: the total adds
/// only completed lines, in-progress credits print apart, and the GPA prints only as typed. The
/// college-prep tag and "Counts toward" are planning aids and never printed.
pub async fn pdf_with(
    pool: &Pool,
    actor: &Actor,
    student_id: &str,
    today: NaiveDate,
    hs_only: Option<bool>,
) -> CoreResult<Vec<u8>> {
    actor.require_adult()?;
    let student = students::get_in(pool, actor, student_id).await?;
    let hh = household::get(pool, &actor.household_id).await?;
    let all = list(pool, actor, student_id).await?;
    let hs_only = hs_only.unwrap_or_else(|| all.iter().any(|l| l.counts_for_hs));
    let lines: Vec<Entry> = all.into_iter().filter(|l| !hs_only || l.counts_for_hs).collect();
    let meta = meta(pool, actor, student_id).await?;
    let mut doc = Doc::new(&format!("{} · transcript", student.display_name));
    pdf_header(&mut doc, &hh.name, "Transcript", &student, today);
    if lines.is_empty() {
        doc.muted("No courses on the transcript yet.", 11.0);
    }
    let mut years: Vec<&str> = lines.iter().map(|l| l.school_year.as_str()).collect();
    years.dedup();
    let (mut total, mut in_progress) = (0.0, 0.0);
    for y in years {
        let these: Vec<&Entry> = lines.iter().filter(|l| l.school_year == y).collect();
        // An empty label (a past course added with none) leaves the year alone, with no " · ".
        let grade = these.iter().find_map(|l| l.grade_label.clone().filter(|g| !g.trim().is_empty()));
        doc.heading(
            &match grade {
                Some(g) => format!("{y} · {g}"),
                None => y.to_string(),
            },
            15.0,
        );
        let rows: Vec<Vec<String>> = these
            .iter()
            .map(|l| {
                vec![
                    l.title.clone(),
                    area_text(l),
                    level_text(l),
                    where_text(l, "\n"),
                    l.final_grade.clone(),
                    credits(l.credits),
                    if l.completed { String::new() } else { "In progress".into() },
                ]
            })
            .collect();
        doc.table_wrapped(
            &["Course", "Area", "Level", "Where", "Final grade", "Credits", "Status"],
            &rows,
            &[124.0, 76.0, 46.0, 107.0, 57.0, 40.0, 54.0],
        );
        let sum: f64 = these.iter().filter(|l| l.completed).map(|l| l.credits).sum();
        total += sum;
        in_progress += these.iter().filter(|l| !l.completed).map(|l| l.credits).sum::<f64>();
        doc.muted(&format!("Credits this year: {}", credits(sum)), 10.0);
        doc.space(6.0);
    }
    doc.rule();
    doc.text(&format!("Total credits: {}", credits(total)), 12.0, Font::Bold);
    if lines.iter().any(|l| !l.completed) {
        doc.text(&format!("In progress: {}", credit_count(in_progress)), 11.0, Font::Regular);
    }
    let by_area = credits_by_area(&lines);
    if !by_area.areas.is_empty() {
        doc.heading("Credits by area", 13.0);
        let rows: Vec<Vec<String>> = by_area
            .areas
            .iter()
            .map(|a| {
                let label = a.area.as_deref().and_then(crate::courses::areas::area_label).unwrap_or("No area");
                vec![label.to_string(), credits(a.earned)]
            })
            .collect();
        doc.table(&["Area", "Credits"], &rows, &[300.0, 94.0]);
    }
    if let Some(m) = &meta {
        if !m.gpa.trim().is_empty() {
            let gpa = if m.gpa_scale.trim().is_empty() {
                format!("GPA: {}, as reported by the home educator", m.gpa)
            } else {
                format!("GPA: {} ({}), as reported by the home educator", m.gpa, m.gpa_scale)
            };
            doc.text(&gpa, 11.0, Font::Regular);
        }
        if !m.grading_scale.trim().is_empty() {
            doc.text(&format!("Grading scale: {}", m.grading_scale), 11.0, Font::Regular);
        }
    }
    doc.space(36.0);
    doc.text("Guardian signature ______________________________     Date ____________", 11.0, Font::Regular);
    doc.space(8.0);
    doc.muted("Prepared by the parent or guardian as the student's home educator.", 9.0);
    Ok(doc.finish())
}

/// The course-descriptions PDF (COLLEGE_PREP §3.7): one section per line ticked "Counts for high
/// school", by year, with its facts, the guardian's description, materials and syllabus as plain
/// paragraphs, and the names of its files and its course's. A line with none of the three texts
/// prints "No description entered."
pub async fn descriptions_pdf(pool: &Pool, actor: &Actor, student_id: &str, today: NaiveDate) -> CoreResult<Vec<u8>> {
    actor.require_adult()?;
    let student = students::get_in(pool, actor, student_id).await?;
    let hh = household::get(pool, &actor.household_id).await?;
    let lines: Vec<Entry> = list(pool, actor, student_id).await?.into_iter().filter(|l| l.counts_for_hs).collect();
    let mut doc = Doc::new(&format!("{} · course descriptions", student.display_name));
    pdf_header(&mut doc, &hh.name, "Course descriptions", &student, today);
    if lines.is_empty() {
        doc.muted("No high-school courses on the transcript yet.", 11.0);
    }
    let mut years: Vec<&str> = lines.iter().map(|l| l.school_year.as_str()).collect();
    years.dedup();
    for y in years {
        doc.heading(y, 15.0);
        for l in lines.iter().filter(|l| l.school_year == y) {
            doc.heading(&l.title, 13.0);
            let facts: Vec<String> =
                [l.school_year.clone(), area_text(l), level_text(l), where_text(l, ", "), credit_count(l.credits)]
                    .into_iter()
                    .filter(|f| !f.is_empty())
                    .collect();
            doc.muted(&facts.join(" · "), 10.0);
            doc.space(4.0);
            let texts = [("Description", &l.description), ("Materials", &l.materials), ("Syllabus", &l.syllabus)];
            if texts.iter().all(|(_, t)| t.trim().is_empty()) {
                doc.muted("No description entered.", 10.5);
            }
            for (label, text) in texts.iter().filter(|(_, t)| !t.trim().is_empty()) {
                doc.text(label, 11.0, Font::Bold);
                doc.text(text, 10.5, Font::Regular);
                doc.space(4.0);
            }
            let mut files = attachments::list(pool, actor, "transcript_entry", &l.id).await?;
            if let Some(c) = &l.course_id {
                files.extend(attachments::list(pool, actor, "course", c).await?);
            }
            if !files.is_empty() {
                doc.text("Files", 11.0, Font::Bold);
                for f in files {
                    doc.text(
                        &format!("• {}", f.original_name.as_deref().unwrap_or("Unnamed file")),
                        10.5,
                        Font::Regular,
                    );
                }
            }
            doc.space(8.0);
        }
    }
    Ok(doc.finish())
}

/// The record's file format name, in `record.json`.
pub const RECORD_FORMAT: &str = "hearth-hs-record/1";

/// `record.csv`'s columns: the line's school year, title, final grade and credits, then every
/// §3.1 column (COLLEGE_PREP §3.7), named as the database names them.
pub const RECORD_CSV_COLUMNS: [&str; 15] = [
    "school_year",
    "title",
    "final_grade",
    "credits",
    "area",
    "level",
    "where_taken",
    "provider",
    "counts_for_hs",
    "completed",
    "college_prep",
    "is_lab",
    "description",
    "syllabus",
    "materials",
];

/// One path segment of the record zip (COLLEGE_PREP §3.7): `/`, `\`, control characters and the
/// characters Windows can't hold in a name become "-", `..` can't occur, a leading `.` becomes
/// "_", trailing dots and spaces go, and an empty name is "Unnamed".
fn zip_segment(s: &str) -> String {
    let mapped: String =
        s.chars()
            .map(|c| {
                if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                    '-'
                } else {
                    c
                }
            })
            .collect();
    let mut out = mapped;
    while out.contains("..") {
        out = out.replace("..", ".");
    }
    let mut out = out.trim().trim_end_matches(['.', ' ']).to_string();
    if out.starts_with('.') {
        out.replace_range(0..1, "_");
    }
    if out.is_empty() { "Unnamed".into() } else { out }
}

/// `name`, or `name (2)`, `name (3)` … (before the extension when `ext`) so that no two names in
/// `taken` match, ignoring case.
fn unique_name(name: String, taken: &mut std::collections::HashSet<String>, ext: bool) -> String {
    let (stem, suffix) = match name.rfind('.') {
        Some(i) if ext && i > 0 => (name[..i].to_string(), name[i..].to_string()),
        _ => (name.clone(), String::new()),
    };
    let mut candidate = name;
    let mut n = 2;
    while !taken.insert(candidate.to_lowercase()) {
        candidate = format!("{stem} ({n}){suffix}");
        n += 1;
    }
    candidate
}

/// A file's name in the zip when it was uploaded without one.
fn unnamed_file(mime: &str) -> String {
    let ext = match mime {
        "application/pdf" => "pdf",
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/webp" => "webp",
        "image/heic" => "heic",
        "audio/webm" => "webm",
        "audio/mp4" => "m4a",
        "audio/mpeg" => "mp3",
        "text/plain" => "txt",
        _ => "bin",
    };
    format!("Unnamed file.{ext}")
}

/// `record.csv` (RFC 4180): one row per line, the columns of [`RECORD_CSV_COLUMNS`].
fn record_csv(lines: &[Entry]) -> String {
    let flag = |b: bool| if b { "1" } else { "0" }.to_string();
    let mut out = RECORD_CSV_COLUMNS.join(",") + "\r\n";
    for l in lines {
        let row = [
            l.school_year.clone(),
            l.title.clone(),
            l.final_grade.clone(),
            credits(l.credits),
            l.area.clone().unwrap_or_default(),
            l.level.clone().unwrap_or_default(),
            l.where_taken.clone().unwrap_or_default(),
            l.provider.clone(),
            flag(l.counts_for_hs),
            flag(l.completed),
            flag(l.college_prep),
            flag(l.is_lab),
            l.description.clone(),
            l.syllabus.clone(),
            l.materials.clone(),
        ];
        let cells: Vec<String> =
            row.into_iter().map(|s| crate::export::csv::field(&serde_json::Value::String(s))).collect();
        out.push_str(&cells.join(","));
        out.push_str("\r\n");
    }
    out
}

/// The high-school record zip (COLLEGE_PREP §3.7), meant for a college: `transcript.pdf` (with
/// "High-school courses only" as chosen), `course-descriptions.pdf`, `record.json`, `record.csv`
/// and `files/<year> <title>/<original name>` for every file of each line and of its course. Paths
/// are sanitized and a repeated name gets " (2)". Any adult of the household.
pub async fn export_zip(
    pool: &Pool,
    blobs: &crate::blobs::BlobStore,
    actor: &Actor,
    student_id: &str,
    today: NaiveDate,
    hs_only: Option<bool>,
) -> CoreResult<Vec<u8>> {
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    actor.require_adult()?;
    let student = students::get_in(pool, actor, student_id).await?;
    let lines = list(pool, actor, student_id).await?;
    let transcript = pdf_with(pool, actor, student_id, today, hs_only).await?;
    let descriptions = descriptions_pdf(pool, actor, student_id, today).await?;
    let record = serde_json::json!({
        "format": RECORD_FORMAT,
        "student": {
            "name": student.display_name,
            "birthdate": student.birthdate,
            "gradeLabel": student.grade_label,
        },
        "meta": meta(pool, actor, student_id).await?,
        "lines": lines,
        "creditsByArea": credits_by_area(&lines).areas,
    });
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let json = serde_json::to_vec_pretty(&record).map_err(CoreError::internal)?;
    let csv = record_csv(&lines);
    for (name, bytes) in [
        ("transcript.pdf", transcript.as_slice()),
        ("course-descriptions.pdf", descriptions.as_slice()),
        ("record.json", json.as_slice()),
        ("record.csv", csv.as_bytes()),
    ] {
        zip.start_file(name, opts).map_err(CoreError::internal)?;
        zip.write_all(bytes).map_err(CoreError::internal)?;
    }
    let mut folders = std::collections::HashSet::new();
    for l in &lines {
        let mut files = attachments::list(pool, actor, "transcript_entry", &l.id).await?;
        if let Some(c) = &l.course_id {
            files.extend(attachments::list(pool, actor, "course", c).await?);
        }
        if files.is_empty() {
            continue;
        }
        let folder = unique_name(zip_segment(&format!("{} {}", l.school_year, l.title)), &mut folders, false);
        let mut names = std::collections::HashSet::new();
        for f in files {
            let original = f.original_name.clone().unwrap_or_else(|| unnamed_file(&f.mime));
            let name = unique_name(zip_segment(&original), &mut names, true);
            zip.start_file(format!("files/{folder}/{name}"), opts).map_err(CoreError::internal)?;
            zip.write_all(&blobs.get(&f.blob_hash)?).map_err(CoreError::internal)?;
        }
    }
    Ok(zip.finish().map_err(CoreError::internal)?.into_inner())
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
                completed: Some(true),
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

    const Y: &str = "2026–27";

    /// A Biology course in a Science subject, honors, tagged college prep, with all three texts,
    /// Eli enrolled.
    async fn biology(pool: &Pool, w: &crate::scheduler::testkit::Week) -> String {
        let science = courses::create_subject(
            pool,
            &w.actor,
            courses::SubjectInput { name: "Science".into(), area: Some("science".into()), ..Default::default() },
        )
        .await
        .unwrap();
        courses::create(
            pool,
            &w.actor,
            CourseInput {
                title: "Biology".into(),
                subject_id: Some(science.id),
                grading_scheme: "points".into(),
                student_ids: vec![w.eli.clone()],
                college_prep: Some(true),
                level: Some(Some("honors".into())),
                description: Some("Cells, genetics and ecology.".into()),
                syllabus: Some("Unit 1: cells\nUnit 2: genetics, \"Mendel\"".into()),
                materials: Some("Miller & Levine Biology\nMicroscope".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .row
        .id
    }

    fn line(w: &crate::scheduler::testkit::Week, title: &str) -> EntryInput {
        EntryInput { student_id: w.eli.clone(), school_year: Y.into(), title: title.into(), ..Default::default() }
    }

    /// COLLEGE_PREP §3.2: "Add this year's courses" copies the course's area (from its subject),
    /// level, college-prep tag and the three texts into a new line, which starts in progress with
    /// 0 credits.
    #[tokio::test]
    async fn fill_copies_course_record_fields() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let bio = biology(&pool, &w).await;
        // A course with no subject: no area, defaults elsewhere.
        courses::create(
            &pool,
            &w.actor,
            CourseInput {
                title: "Art".into(),
                grading_scheme: "complete".into(),
                student_ids: vec![w.eli.clone()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let filled = fill_from_gradebook(&pool, &w.actor, &w.eli, Y).await.unwrap();
        assert_eq!(filled.len(), 2);
        let b = filled.iter().find(|l| l.title == "Biology").unwrap();
        assert_eq!(b.course_id.as_deref(), Some(bio.as_str()));
        assert_eq!(b.area.as_deref(), Some("science"));
        assert_eq!(b.level.as_deref(), Some("honors"));
        assert!(b.college_prep);
        assert_eq!(b.description, "Cells, genetics and ecology.");
        assert_eq!(b.syllabus, "Unit 1: cells\nUnit 2: genetics, \"Mendel\"");
        assert_eq!(b.materials, "Miller & Levine Biology\nMicroscope");
        assert!(!b.completed, "a filled line starts in progress");
        assert_eq!(b.credits, 0.0, "Hearth never decides credits");
        // Not copied: the guardian ticks these by hand.
        assert!(!b.counts_for_hs);
        assert!(!b.is_lab);
        assert_eq!(b.where_taken, None);
        assert_eq!(b.provider, "");
        let a = filled.iter().find(|l| l.title == "Art").unwrap();
        assert_eq!((a.area.as_deref(), a.level.as_deref(), a.college_prep), (None, None, false));
        assert_eq!((a.description.as_str(), a.syllabus.as_str(), a.materials.as_str()), ("", "", ""));
        assert!(!a.completed);
        // The list returns the same fields.
        assert_eq!(list(&pool, &w.actor, &w.eli).await.unwrap(), filled);
        // Only Eli's courses: June gets nothing.
        assert!(fill_from_gradebook(&pool, &w.actor, &w.june, Y).await.unwrap().is_empty());
    }

    /// COLLEGE_PREP §3.2: a line that exists is never overwritten by a later fill, even after the
    /// course's record fields change.
    #[tokio::test]
    async fn fill_never_overwrites_a_line() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let bio = biology(&pool, &w).await;
        let first = fill_from_gradebook(&pool, &w.actor, &w.eli, Y).await.unwrap();
        let edited = upsert(
            &pool,
            &w.actor,
            EntryInput {
                id: Some(first[0].id.clone()),
                final_grade: "A-".into(),
                credits: 1.0,
                area: Some(Some("other".into())),
                level: Some(None),
                completed: Some(true),
                counts_for_hs: Some(true),
                college_prep: Some(false),
                description: Some("My own words.".into()),
                syllabus: Some(String::new()),
                ..line(&w, "Biology I")
            },
        )
        .await
        .unwrap();
        courses::update(
            &pool,
            &w.actor,
            &bio,
            CourseInput {
                title: "Biology".into(),
                grading_scheme: "points".into(),
                student_ids: vec![w.eli.clone()],
                level: Some(Some("ap".into())),
                college_prep: Some(true),
                description: Some("A new description".into()),
                syllabus: Some("A new syllabus".into()),
                materials: Some("New materials".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let again = fill_from_gradebook(&pool, &w.actor, &w.eli, Y).await.unwrap();
        assert_eq!(again, vec![edited.clone()], "the existing line is untouched");
        assert_eq!(again[0].area.as_deref(), Some("other"));
        assert_eq!(again[0].level, None);
        assert_eq!(again[0].description, "My own words.");
        assert_eq!(again[0].materials, "Miller & Levine Biology\nMicroscope", "kept from the first fill");
        assert!(again[0].completed);
        // A new year gets a new line with the course's current fields.
        let next = fill_from_gradebook(&pool, &w.actor, &w.eli, "2027–28").await.unwrap();
        let new = next.iter().find(|l| l.school_year == "2027–28").unwrap();
        assert_eq!(new.level.as_deref(), Some("ap"));
        assert_eq!(new.syllabus, "A new syllabus");
        assert!(!new.completed);
        assert_eq!(next.iter().find(|l| l.id == edited.id).unwrap(), &edited);
    }

    /// COLLEGE_PREP §3.1: on update an absent field keeps the stored value; on insert it takes the
    /// column default (`completed` defaults to 1). Null clears a nullable field.
    #[tokio::test]
    async fn upsert_keeps_fields_not_sent() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let full = upsert(
            &pool,
            &w.actor,
            EntryInput {
                credits: 1.0,
                area: Some(Some("science".into())),
                level: Some(Some("college".into())),
                where_taken: Some(Some("dual_enrollment".into())),
                provider: Some("  Austin Community College ".into()),
                counts_for_hs: Some(true),
                completed: Some(false),
                college_prep: Some(true),
                is_lab: Some(true),
                description: Some("Intro chemistry.".into()),
                syllabus: Some("Week 1: atoms".into()),
                materials: Some("OpenStax Chemistry".into()),
                ..line(&w, "Chemistry")
            },
        )
        .await
        .unwrap();
        assert_eq!(full.provider, "Austin Community College");
        assert!(!full.completed && full.counts_for_hs && full.college_prep && full.is_lab);
        // An edit sending only the final grade and credits, as the transcript table's grade cell does.
        let wire: EntryInput = serde_json::from_value(serde_json::json!({
            "id": full.id, "studentId": w.eli, "schoolYear": Y, "title": "Chemistry",
            "finalGrade": "B+", "credits": 1.5,
        }))
        .unwrap();
        let edited = upsert(&pool, &w.actor, wire).await.unwrap();
        assert_eq!(edited.final_grade, "B+");
        assert_eq!(edited.credits, 1.5);
        assert_eq!(
            Entry { final_grade: full.final_grade.clone(), credits: full.credits, ..edited.clone() },
            full,
            "every record field is kept"
        );
        assert_eq!(edited.syllabus, "Week 1: atoms");
        assert_eq!(edited.area.as_deref(), Some("science"));
        assert!(!edited.completed);
        // Null clears a nullable field; a sent flag or text replaces it; the rest stay.
        let wire: EntryInput = serde_json::from_value(serde_json::json!({
            "id": full.id, "studentId": w.eli, "schoolYear": Y, "title": "Chemistry",
            "finalGrade": "B+", "credits": 1.5, "area": null, "whereTaken": null,
            "completed": true, "syllabus": "",
        }))
        .unwrap();
        let cleared = upsert(&pool, &w.actor, wire).await.unwrap();
        assert_eq!((cleared.area, cleared.where_taken), (None, None));
        assert!(cleared.completed);
        assert_eq!(cleared.syllabus, "");
        assert_eq!(cleared.level.as_deref(), Some("college"));
        assert_eq!(cleared.description, "Intro chemistry.");
        assert_eq!(cleared.provider, "Austin Community College");
        // An insert without `completed` (or any record field) stores the column defaults.
        let past: EntryInput = serde_json::from_value(serde_json::json!({
            "studentId": w.eli, "schoolYear": "2024-25", "title": "Algebra I", "finalGrade": "A", "credits": 1,
        }))
        .unwrap();
        let past = upsert(&pool, &w.actor, past).await.unwrap();
        assert!(past.completed, "a line added by hand is completed unless the guardian says otherwise");
        assert_eq!(past.course_id, None);
        assert_eq!(past.school_year, "2024–25");
        assert!(!past.counts_for_hs && !past.college_prep && !past.is_lab);
        assert_eq!((past.area, past.level, past.where_taken), (None, None, None));
        assert_eq!((past.provider.as_str(), past.description.as_str()), ("", ""));
        // Another student's id with this line's id is not this line.
        let june = EntryInput { id: Some(full.id.clone()), student_id: w.june.clone(), ..line(&w, "X") };
        assert!(matches!(upsert(&pool, &w.actor, june).await, Err(CoreError::NotFound(_))));
    }

    /// COLLEGE_PREP §3.1: area, level and place take only their vocabularies, on insert and on
    /// update, and nothing is written when one is refused.
    #[tokio::test]
    async fn unknown_level_place_or_area_refused() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let ok = upsert(&pool, &w.actor, line(&w, "Geometry")).await.unwrap();
        for (field, input) in [
            ("area", EntryInput { area: Some(Some("math".into())), ..line(&w, "A") }),
            ("area", EntryInput { area: Some(Some("Science".into())), ..line(&w, "A") }),
            ("area", EntryInput { area: Some(Some(String::new())), ..line(&w, "A") }),
            ("level", EntryInput { level: Some(Some("AP".into())), ..line(&w, "A") }),
            ("level", EntryInput { level: Some(Some("honours".into())), ..line(&w, "A") }),
            ("level", EntryInput { level: Some(Some("weighted".into())), ..line(&w, "A") }),
            ("whereTaken", EntryInput { where_taken: Some(Some("co-op".into())), ..line(&w, "A") }),
            ("whereTaken", EntryInput { where_taken: Some(Some("school".into())), ..line(&w, "A") }),
        ] {
            let r = upsert(&pool, &w.actor, input.clone()).await;
            assert!(matches!(r, Err(CoreError::Invalid { field: ref f, .. }) if f == field), "{field}: {r:?}");
            let r = upsert(&pool, &w.actor, EntryInput { id: Some(ok.id.clone()), ..input }).await;
            assert!(matches!(r, Err(CoreError::Invalid { field: ref f, .. }) if f == field), "{field}: {r:?}");
        }
        assert_eq!(list(&pool, &w.actor, &w.eli).await.unwrap(), vec![ok.clone()], "nothing written");
        // Every key of each vocabulary is taken.
        for (a, _) in crate::courses::areas::AREAS {
            let e = EntryInput { id: Some(ok.id.clone()), area: Some(Some(a.to_string())), ..line(&w, "Geometry") };
            assert_eq!(upsert(&pool, &w.actor, e).await.unwrap().area.as_deref(), Some(*a));
        }
        for l in courses::LEVELS {
            let e = EntryInput { id: Some(ok.id.clone()), level: Some(Some(l.into())), ..line(&w, "Geometry") };
            assert_eq!(upsert(&pool, &w.actor, e).await.unwrap().level.as_deref(), Some(l));
        }
        for p in PLACES {
            let e = EntryInput { id: Some(ok.id.clone()), where_taken: Some(Some(p.into())), ..line(&w, "Geometry") };
            assert_eq!(upsert(&pool, &w.actor, e).await.unwrap().where_taken.as_deref(), Some(p));
        }
        // The database refuses them too.
        for sql in [
            "UPDATE transcript_entry SET area='math' WHERE id=$1",
            "UPDATE transcript_entry SET level='AP' WHERE id=$1",
            "UPDATE transcript_entry SET where_taken='co-op' WHERE id=$1",
            "UPDATE transcript_entry SET completed=2 WHERE id=$1",
        ] {
            assert!(sqlx::query(sql).bind(&ok.id).execute(&pool).await.is_err(), "{sql}");
        }
    }

    /// COLLEGE_PREP §3.1: description and materials up to 4,000 characters, syllabus up to 20,000,
    /// counted in characters (not bytes).
    #[tokio::test]
    async fn text_limits() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let at = |n: usize| "é".repeat(n);
        let saved = upsert(
            &pool,
            &w.actor,
            EntryInput {
                description: Some(at(4_000)),
                syllabus: Some(at(20_000)),
                materials: Some(at(4_000)),
                ..line(&w, "French I")
            },
        )
        .await
        .unwrap();
        assert_eq!(saved.description.chars().count(), 4_000);
        assert_eq!(saved.syllabus.chars().count(), 20_000);
        assert_eq!(saved.materials.chars().count(), 4_000);
        for (field, input) in [
            ("description", EntryInput { description: Some(at(4_001)), ..line(&w, "French I") }),
            ("syllabus", EntryInput { syllabus: Some(at(20_001)), ..line(&w, "French I") }),
            ("materials", EntryInput { materials: Some(at(4_001)), ..line(&w, "French I") }),
        ] {
            let r = upsert(&pool, &w.actor, input.clone()).await;
            assert!(matches!(r, Err(CoreError::Invalid { field: ref f, .. }) if f == field), "{field}: {r:?}");
            let r = upsert(&pool, &w.actor, EntryInput { id: Some(saved.id.clone()), ..input }).await;
            assert!(matches!(r, Err(CoreError::Invalid { field: ref f, .. }) if f == field), "{field}: {r:?}");
        }
        assert_eq!(list(&pool, &w.actor, &w.eli).await.unwrap(), vec![saved]);
    }

    /// R29: credits are only what the guardian typed. A fill writes 0; an edit stores 1.5 exactly;
    /// a later fill, the PDF and the household export never change a stored credit.
    #[tokio::test]
    async fn credits_stay_the_guardians() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        biology(&pool, &w).await;
        let filled = fill_from_gradebook(&pool, &w.actor, &w.eli, Y).await.unwrap();
        assert_eq!(filled.iter().map(|l| l.credits).collect::<Vec<_>>(), [0.0]);
        let id = filled[0].id.clone();
        let edited = upsert(
            &pool,
            &w.actor,
            EntryInput { id: Some(id.clone()), credits: 1.5, completed: Some(true), ..line(&w, "Biology") },
        )
        .await
        .unwrap();
        assert_eq!(edited.credits, 1.5);
        let stored = || async {
            sqlx::query_scalar::<_, f64>("SELECT credits FROM transcript_entry WHERE id=$1")
                .bind(&id)
                .fetch_one(&pool)
                .await
                .unwrap()
        };
        assert_eq!(stored().await, 1.5);
        fill_from_gradebook(&pool, &w.actor, &w.eli, Y).await.unwrap();
        assert_eq!(stored().await, 1.5, "a later fill leaves it");
        let bytes = pdf(&pool, &w.actor, &w.eli, NaiveDate::from_ymd_opt(2026, 11, 12).unwrap()).await.unwrap();
        assert!(String::from_utf8_lossy(&bytes).contains("(1.5)"));
        assert_eq!(stored().await, 1.5, "the PDF leaves it");
        let snap = crate::export::snapshot_household(&pool, &w.actor.household_id).await.unwrap();
        let row = snap.tables["transcript_entry"].iter().find(|r| r["id"] == id.as_str()).unwrap();
        assert_eq!(row["credits"], 1.5);
        assert_eq!(stored().await, 1.5, "the export leaves it");
        // An edit that sends the same credits with other fields keeps them exactly.
        let again = upsert(
            &pool,
            &w.actor,
            EntryInput { id: Some(id.clone()), credits: 1.5, counts_for_hs: Some(true), ..line(&w, "Biology") },
        )
        .await
        .unwrap();
        assert_eq!(again.credits, 1.5);
        assert_eq!(stored().await, 1.5);
    }

    /// COLLEGE_PREP §3.3: deleting a line deletes its files' attachment rows (and only those), each
    /// with the `attachment.delete` audit row `attachments::delete` writes; no orphaned rows are left.
    #[tokio::test]
    async fn delete_removes_the_lines_files() {
        use crate::attachments;
        use crate::blobs::BlobStore;
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let dir = std::env::temp_dir().join(format!("hearth-line-files-{}", new_id()));
        let blobs = BlobStore::new(&dir);
        let pdf = include_bytes!("../../../../fixtures/uploads/tiny.pdf");
        let png = include_bytes!("../../../../fixtures/uploads/tiny.png");
        let doomed = upsert(&pool, &w.actor, line(&w, "Algebra I")).await.unwrap().id;
        let kept = upsert(&pool, &w.actor, line(&w, "Geometry")).await.unwrap().id;
        let course = biology(&pool, &w).await;
        let attach = |owner_type: &'static str, owner: String, bytes: &'static [u8], mime: &'static str| {
            let (pool, blobs, actor) = (pool.clone(), &blobs, w.actor.clone());
            async move {
                attachments::create(&pool, blobs, &actor, owner_type, &owner, bytes, Some(mime), Some("f"))
                    .await
                    .unwrap()
                    .id
            }
        };
        let mut doomed_files = [
            attach("transcript_entry", doomed.clone(), pdf, "application/pdf").await,
            attach("transcript_entry", doomed.clone(), png, "image/png").await,
        ];
        doomed_files.sort();
        let other_line_file = attach("transcript_entry", kept.clone(), pdf, "application/pdf").await;
        let course_file = attach("course", course.clone(), pdf, "application/pdf").await;
        let rows = |owner: String| {
            let pool = pool.clone();
            async move {
                sqlx::query_scalar::<_, String>("SELECT id FROM attachment WHERE owner_id=$1 ORDER BY id")
                    .bind(owner)
                    .fetch_all(&pool)
                    .await
                    .unwrap()
            }
        };
        assert_eq!(rows(doomed.clone()).await.len(), 2);
        let audited = || {
            let pool = pool.clone();
            async move {
                sqlx::query_as::<_, (String, Option<String>, String)>(
                    "SELECT target, user_id, detail_json FROM audit_log WHERE action='attachment.delete' ORDER BY target",
                )
                .fetch_all(&pool)
                .await
                .unwrap()
            }
        };

        // Household B can't delete A's line or its files.
        let (_, b) = crate::testutil::guardian(&pool).await;
        delete(&pool, &b, &doomed).await.unwrap();
        assert_eq!(rows(doomed.clone()).await.len(), 2, "another household's delete leaves the files");
        assert!(audited().await.is_empty(), "and audits no file");
        assert_eq!(list(&pool, &w.actor, &w.eli).await.unwrap().len(), 2);

        delete(&pool, &w.actor, &doomed).await.unwrap();
        assert!(rows(doomed.clone()).await.is_empty(), "the line's attachment rows are gone");
        // One `attachment.delete` row per file, as `attachments::delete` writes it.
        let want: Vec<_> =
            doomed_files.iter().map(|f| (f.clone(), Some(w.actor.user_id.clone()), "{}".to_string())).collect();
        assert_eq!(audited().await, want);
        let titles: Vec<String> = list(&pool, &w.actor, &w.eli).await.unwrap().into_iter().map(|l| l.title).collect();
        assert_eq!(titles, ["Geometry"]);
        // Other owners keep theirs; the shared blobs stay for them.
        assert_eq!(rows(kept).await, [other_line_file]);
        assert_eq!(rows(course).await, [course_file]);
        assert_eq!(blobs.get(&BlobStore::hash_of(pdf)).unwrap(), pdf);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The record's file markers count what a line's Files list shows: its own files and its
    /// course's, never another line's; any adult of the household, never a student or household B.
    #[tokio::test]
    async fn file_counts_cover_the_line_and_its_course() {
        use crate::attachments;
        use crate::blobs::BlobStore;
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let dir = std::env::temp_dir().join(format!("hearth-line-counts-{}", new_id()));
        let blobs = BlobStore::new(&dir);
        let pdf = include_bytes!("../../../../fixtures/uploads/tiny.pdf");
        let past = upsert(&pool, &w.actor, line(&w, "Algebra I")).await.unwrap().id;
        let bare = upsert(&pool, &w.actor, line(&w, "Geometry")).await.unwrap().id;
        let course = biology(&pool, &w).await;
        let filled = fill_from_gradebook(&pool, &w.actor, &w.eli, Y).await.unwrap();
        let bio_line = filled.iter().find(|l| l.course_id.as_deref() == Some(course.as_str())).unwrap().id.clone();
        for (owner_type, owner) in [
            ("transcript_entry", &past),
            ("transcript_entry", &past),
            ("course", &course),
            ("transcript_entry", &bio_line),
        ] {
            attachments::create(&pool, &blobs, &w.actor, owner_type, owner, pdf, Some("application/pdf"), Some("f"))
                .await
                .unwrap();
        }
        let counts = file_counts(&pool, &w.actor, &w.eli).await.unwrap();
        assert_eq!(counts.get(&past), Some(&2));
        assert_eq!(counts.get(&bio_line), Some(&2), "its own file and the course's");
        assert_eq!(counts.get(&bare), None, "a line with no files is left out");
        assert!(file_counts(&pool, &w.actor, &w.june).await.unwrap().is_empty());
        let eli = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        assert!(file_counts(&pool, &eli, &w.eli).await.is_err());
        let (_, b) = crate::testutil::guardian(&pool).await;
        assert!(file_counts(&pool, &b, &w.eli).await.is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A line for the pure credits-by-area tests.
    fn hs_line(title: &str, area: Option<&str>, credits: f64, hs: bool, completed: bool, lab: bool) -> Entry {
        Entry {
            id: title.into(),
            student_id: "s".into(),
            course_id: None,
            school_year: "2025–26".into(),
            grade_label: Some("9th grade".into()),
            title: title.into(),
            final_grade: String::new(),
            credits,
            notes: String::new(),
            area: area.map(str::to_string),
            level: None,
            where_taken: None,
            provider: String::new(),
            counts_for_hs: hs,
            completed,
            college_prep: false,
            is_lab: lab,
            description: String::new(),
            syllabus: String::new(),
            materials: String::new(),
        }
    }

    /// COLLEGE_PREP §3.5: only lines ticked "Counts for high school" count, whatever their grade;
    /// completed and in-progress credits stay apart; the lab subtotal comes only from lab lines.
    #[test]
    fn credits_by_area_counts_only_high_school_lines() {
        let mut algebra = hs_line("Algebra I", Some("mathematics"), 1.0, true, true, false);
        algebra.grade_label = Some("8th grade".into());
        algebra.school_year = "2024–25".into();
        let lines = vec![
            algebra,
            hs_line("Life Science", Some("science"), 1.0, false, true, true),
            hs_line("Geometry", Some("mathematics"), 1.0, true, false, false),
            hs_line("Biology", Some("science"), 1.0, true, true, true),
            hs_line("Physical Science", Some("science"), 0.5, true, true, false),
            hs_line("Chemistry", Some("science"), 1.0, true, false, true),
            hs_line("Earth Science", Some("science"), 0.25, true, false, false),
            hs_line("Logic", None, 0.5, true, true, false),
            hs_line("Spelling", Some("english"), 0.5, false, false, false),
        ];
        let c = credits_by_area(&lines);
        let areas: Vec<Option<&str>> = c.areas.iter().map(|a| a.area.as_deref()).collect();
        assert_eq!(areas, [Some("mathematics"), Some("science"), None], "vocabulary order, no area last");
        let math = &c.areas[0];
        assert_eq!((math.earned, math.in_progress), (1.0, 1.0), "8th-grade Algebra I counts; Geometry in progress");
        assert_eq!((math.lab_earned, math.lab_in_progress), (None, None), "lab only for Science");
        let sci = &c.areas[1];
        assert_eq!((sci.earned, sci.in_progress), (1.5, 1.25), "unticked Life Science is left out");
        assert_eq!((sci.lab_earned, sci.lab_in_progress), (Some(1.0), Some(1.0)), "only is_lab lines");
        assert_eq!((c.areas[2].earned, c.areas[2].in_progress), (0.5, 0.0));
        assert_eq!((c.total_earned, c.total_in_progress), (3.0, 2.25));
        assert_eq!(c.not_high_school, 2, "Life Science and Spelling aren't marked as high school");
        let none = credits_by_area(&[]);
        assert!(none.areas.is_empty());
        assert_eq!((none.total_earned, none.total_in_progress, none.not_high_school), (0.0, 0.0, 0));
    }

    /// COLLEGE_PREP §3.4: the GPA, its scale and the grading scale are stored and returned exactly as
    /// typed; with none entered nothing says "GPA", even when final grades are entered.
    #[tokio::test]
    async fn gpa_is_stored_as_typed() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let day = NaiveDate::from_ymd_opt(2026, 11, 12).unwrap();
        for (title, grade) in [("Algebra I", "93"), ("English 9", "A")] {
            let e =
                EntryInput { final_grade: grade.into(), credits: 1.0, counts_for_hs: Some(true), ..line(&w, title) };
            upsert(&pool, &w.actor, e).await.unwrap();
        }
        // No meta: neither `transcript.list` nor the PDF says GPA.
        let listing0 = serde_json::to_string(&listing(&pool, &w.actor, &w.eli, day).await.unwrap()).unwrap();
        assert!(listing0.contains("\"meta\":null"), "{listing0}");
        assert!(listing0.contains("\"creditsByArea\""));
        assert!(!listing0.to_lowercase().contains("gpa"), "{listing0}");
        let bytes = pdf(&pool, &w.actor, &w.eli, day).await.unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("(93)") && text.contains("(A)"));
        assert!(!text.to_lowercase().contains("gpa"));

        // `transcript.setMeta` takes this payload; `transcript.list` hands the text back unchanged.
        let typed = ["3.71", "unweighted, 4.0 scale", "A 90–100 · B 80–89"];
        let input: MetaInput = serde_json::from_value(serde_json::json!({
            "studentId": w.eli, "gpa": typed[0], "gpaScale": typed[1], "gradingScale": typed[2],
        }))
        .unwrap();
        let saved = set_meta(&pool, &w.actor, input).await.unwrap();
        assert_eq!([saved.gpa.as_str(), &saved.gpa_scale, &saved.grading_scale], typed);
        let v = serde_json::to_value(listing(&pool, &w.actor, &w.eli, day).await.unwrap()).unwrap();
        for (key, want) in ["gpa", "gpaScale", "gradingScale"].iter().zip(typed) {
            assert_eq!(v["meta"][key].as_str().unwrap().as_bytes(), want.as_bytes(), "{key}");
        }
        // Nothing is trimmed or reformatted, and a second save replaces the first.
        let spaced = MetaInput {
            student_id: w.eli.clone(),
            meta: Meta { gpa: " 3.50 weighted ".into(), gpa_scale: String::new(), grading_scale: "4.0".into() },
        };
        set_meta(&pool, &w.actor, spaced.clone()).await.unwrap();
        assert_eq!(meta(&pool, &w.actor, &w.eli).await.unwrap(), Some(spaced.meta));
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM transcript_meta").fetch_one(&pool).await.unwrap();
        assert_eq!(n, 1);
        // Final grades are never read into it.
        let v = serde_json::to_value(listing(&pool, &w.actor, &w.eli, day).await.unwrap()).unwrap();
        assert_eq!(v["meta"]["gpa"], " 3.50 weighted ");
        assert_eq!(meta(&pool, &w.actor, &w.june).await.unwrap(), None, "per student");

        // A co-teacher reads it but can't set it; a student and household B do neither.
        let co = Actor { role: crate::auth::Role::Coteacher, ..w.actor.clone() };
        assert!(meta(&pool, &co, &w.eli).await.unwrap().is_some());
        let again = || MetaInput { student_id: w.eli.clone(), meta: Meta::default() };
        assert!(matches!(set_meta(&pool, &co, again()).await, Err(CoreError::Forbidden(_))));
        let eli = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        assert!(meta(&pool, &eli, &w.eli).await.is_err());
        assert!(set_meta(&pool, &eli, again()).await.is_err());
        let (_, b) = crate::testutil::guardian(&pool).await;
        assert!(meta(&pool, &b, &w.eli).await.is_err());
        assert!(set_meta(&pool, &b, again()).await.is_err());
        assert_eq!(meta(&pool, &w.actor, &w.eli).await.unwrap().unwrap().gpa, " 3.50 weighted ");
    }

    fn day() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 11, 12).unwrap()
    }

    /// The strings a PDF shows, one `(…)` per shown string, in order. The content streams are
    /// uncompressed; a string with a byte outside ASCII is written in hex (`<…> Tj`), decoded here
    /// from WinAnsi.
    fn pdf_text(bytes: &[u8]) -> String {
        assert!(bytes.starts_with(b"%PDF"));
        let raw = String::from_utf8_lossy(bytes);
        let win_ansi = |b: u8| match b {
            0x96 => '–',
            0x97 => '—',
            0x95 => '•',
            0x91 => '‘',
            0x92 => '’',
            0x93 => '“',
            0x94 => '”',
            0x85 => '…',
            _ => b as char,
        };
        let mut out = vec![];
        for l in raw.lines().filter_map(|l| l.strip_suffix(" Tj")) {
            let shown = match l.strip_prefix('<').and_then(|h| h.strip_suffix('>')) {
                Some(hex) => (0..hex.len())
                    .step_by(2)
                    .map(|i| win_ansi(u8::from_str_radix(&hex[i..i + 2], 16).unwrap()))
                    .collect::<String>(),
                None => l
                    .strip_prefix('(')
                    .and_then(|s| s.strip_suffix(')'))
                    .unwrap_or(l)
                    .replace("\\(", "(")
                    .replace("\\)", ")"),
            };
            out.push(format!("({shown})"));
        }
        out.join("\n")
    }

    /// COLLEGE_PREP §3.6: each year's table has Area, Level, Where (with the provider) and Status;
    /// the credits-by-area table and the GPA as the guardian typed it follow the years.
    #[tokio::test]
    async fn pdf_v2_shows_area_level_place_and_guardian_gpa() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let hs = |title: &str| EntryInput { counts_for_hs: Some(true), credits: 1.0, ..line(&w, title) };
        upsert(
            &pool,
            &w.actor,
            EntryInput {
                area: Some(Some("social_studies".into())),
                level: Some(Some("college".into())),
                where_taken: Some(Some("dual_enrollment".into())),
                provider: Some("Lone Star College".into()),
                final_grade: "A".into(),
                ..hs("U.S. History")
            },
        )
        .await
        .unwrap();
        upsert(
            &pool,
            &w.actor,
            EntryInput {
                area: Some(Some("science".into())),
                level: Some(Some("honors".into())),
                where_taken: Some(Some("home".into())),
                provider: Some("Not printed for home".into()),
                is_lab: Some(true),
                final_grade: "B+".into(),
                ..hs("Biology")
            },
        )
        .await
        .unwrap();
        let before = pdf_text(&pdf(&pool, &w.actor, &w.eli, day()).await.unwrap());
        assert!(!before.contains("GPA"), "no GPA before the guardian enters one");
        let typed = MetaInput {
            student_id: w.eli.clone(),
            meta: Meta {
                gpa: "3.71".into(),
                gpa_scale: "unweighted, 4.0 scale".into(),
                grading_scale: "A 90-100, B 80-89".into(),
            },
        };
        set_meta(&pool, &w.actor, typed).await.unwrap();
        let text = pdf_text(&pdf(&pool, &w.actor, &w.eli, day()).await.unwrap());
        for s in [
            "(Course)",
            "(Area)",
            "(Level)",
            "(Where)",
            "(Final grade)",
            "(Credits)",
            "(Status)",
            "(U.S. History)",
            "(Social studies &)",
            "(history)",
            "(College)",
            "(Dual enrollment)",
            "(Lone Star College)",
            "(Science)",
            "(Honors)",
            "(Home)",
            "(Credits by area)",
            "(Total credits: 2)",
            "(GPA: 3.71 (unweighted, 4.0 scale), as reported by the home educator)",
            "(Grading scale: A 90-100, B 80-89)",
            "(Prepared by the parent or guardian as the student's home educator.)",
            "(Guardian signature",
        ] {
            assert!(text.contains(s), "missing {s}");
        }
        assert!(!text.contains("Not printed for home"), "a home line prints no provider");
        assert!(!text.contains("(In progress"), "every line is completed");
        // The credits-by-area table comes after the years and before the GPA.
        let at = |s: &str| text.find(s).unwrap();
        assert!(at("(Total credits: 2)") < at("(Credits by area)"));
        assert!(at("(Credits by area)") < at("(GPA: 3.71"));
        // A GPA with no scale prints without the brackets; an empty one prints nothing.
        let bare = Meta { gpa: "3.9".into(), ..Meta::default() };
        set_meta(&pool, &w.actor, MetaInput { student_id: w.eli.clone(), meta: bare }).await.unwrap();
        let text = pdf_text(&pdf(&pool, &w.actor, &w.eli, day()).await.unwrap());
        assert!(text.contains("(GPA: 3.9, as reported by the home educator)"));
        assert!(!text.contains("Grading scale"));
        set_meta(&pool, &w.actor, MetaInput { student_id: w.eli.clone(), meta: Meta::default() }).await.unwrap();
        assert!(!pdf_text(&pdf(&pool, &w.actor, &w.eli, day()).await.unwrap()).contains("GPA"));
    }

    /// COLLEGE_PREP §3: grade labels are the guardian's entry. A line sent with no label (the
    /// current year) still takes the student's; a past course sent with an empty one keeps it empty
    /// through edits, and the PDF heads its year with the year alone.
    #[tokio::test]
    async fn a_past_line_never_takes_the_current_grade_label() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        sqlx::query("UPDATE student SET grade_label='11th grade' WHERE id=$1")
            .bind(&w.eli)
            .execute(&pool)
            .await
            .unwrap();
        let current = upsert(&pool, &w.actor, line(&w, "Algebra II")).await.unwrap();
        assert_eq!(current.grade_label.as_deref(), Some("11th grade"), "the current year is unchanged");
        let past =
            EntryInput { school_year: "2024–25".into(), grade_label: Some(String::new()), ..line(&w, "English 9") };
        let past = upsert(&pool, &w.actor, past).await.unwrap();
        assert_eq!(past.grade_label.as_deref(), Some(""));
        let edit = EntryInput {
            id: Some(past.id.clone()),
            school_year: "2024–25".into(),
            grade_label: past.grade_label.clone(),
            final_grade: "A".into(),
            ..line(&w, "English 9")
        };
        assert_eq!(upsert(&pool, &w.actor, edit).await.unwrap().grade_label.as_deref(), Some(""));
        let text = pdf_text(&pdf(&pool, &w.actor, &w.eli, day()).await.unwrap());
        assert!(text.contains("(2026–27 · 11th grade)"), "{text}");
        assert!(text.contains("(2024–25)"), "{text}");
        assert!(!text.contains("(2024–25 ·"), "no dangling separator: {text}");
    }

    /// COLLEGE_PREP §3: a line added while the student had no grade label keeps none when it is
    /// edited later with no label sent (the inline grade, credits and tick edits, the drawer's
    /// Save), even after the student is given one.
    #[tokio::test]
    async fn an_edit_never_stamps_the_current_grade_label_on_an_unlabelled_line() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let set_label = |label: Option<&'static str>| {
            sqlx::query("UPDATE student SET grade_label=$1 WHERE id=$2").bind(label).bind(w.eli.clone()).execute(&pool)
        };
        set_label(None).await.unwrap();
        let past = EntryInput { school_year: "2024–25".into(), ..line(&w, "English 9") };
        let past = upsert(&pool, &w.actor, past).await.unwrap();
        assert_eq!(past.grade_label, None);
        set_label(Some("11th grade")).await.unwrap();
        let edit = EntryInput {
            id: Some(past.id.clone()),
            school_year: "2024–25".into(),
            grade_label: None,
            final_grade: "A".into(),
            ..line(&w, "English 9")
        };
        let edited = upsert(&pool, &w.actor, edit).await.unwrap();
        assert_eq!(edited.final_grade, "A");
        assert_eq!(edited.grade_label, None, "the stored label is kept");
        // A label sent with the edit is still the guardian's to set.
        let relabel = EntryInput {
            id: Some(past.id.clone()),
            school_year: "2024–25".into(),
            grade_label: Some("9th grade".into()),
            ..line(&w, "English 9")
        };
        assert_eq!(upsert(&pool, &w.actor, relabel).await.unwrap().grade_label.as_deref(), Some("9th grade"));
        // A new line still takes the student's label.
        assert_eq!(
            upsert(&pool, &w.actor, line(&w, "Algebra II")).await.unwrap().grade_label.as_deref(),
            Some("11th grade")
        );
    }

    /// COLLEGE_PREP §3.6: "High-school courses only" leaves out unticked lines; it is on by default
    /// when any line counts for high school and off when none does.
    #[tokio::test]
    async fn pdf_hs_only_leaves_out_unticked_lines() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        upsert(&pool, &w.actor, EntryInput { credits: 0.5, ..line(&w, "Life Science") }).await.unwrap();
        let none_ticked = pdf_text(&pdf(&pool, &w.actor, &w.eli, day()).await.unwrap());
        assert!(none_ticked.contains("(Life Science)"), "off by default when no line counts for high school");
        upsert(&pool, &w.actor, EntryInput { credits: 1.0, counts_for_hs: Some(true), ..line(&w, "Algebra I") })
            .await
            .unwrap();
        for (hs_only, life_science) in [(None, false), (Some(true), false), (Some(false), true)] {
            let text = pdf_text(&pdf_with(&pool, &w.actor, &w.eli, day(), hs_only).await.unwrap());
            assert!(text.contains("(Algebra I)"), "{hs_only:?}");
            assert_eq!(text.contains("(Life Science)"), life_science, "{hs_only:?}");
            let total = if life_science { "(Total credits: 1.5)" } else { "(Total credits: 1)" };
            assert!(text.contains(total), "{hs_only:?}: the total is of the printed lines");
        }
        // A student is refused whatever the option.
        let eli = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        assert!(pdf_with(&pool, &eli, &w.eli, day(), Some(false)).await.is_err());
    }

    /// COLLEGE_PREP §3.6: "Total credits" adds only completed lines; in-progress credits print on
    /// their own line and never join the total; the course title is unchanged and "In progress"
    /// is its own Status cell.
    #[tokio::test]
    async fn pdf_totals_count_only_completed_lines() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let hs = |title: &str, completed: bool, credits: f64| EntryInput {
            counts_for_hs: Some(true),
            completed: Some(completed),
            credits,
            ..line(&w, title)
        };
        upsert(&pool, &w.actor, hs("Algebra I", true, 1.0)).await.unwrap();
        upsert(&pool, &w.actor, hs("Geometry", false, 1.0)).await.unwrap();
        let text = pdf_text(&pdf(&pool, &w.actor, &w.eli, day()).await.unwrap());
        for s in
            ["(Total credits: 1)", "(In progress: 1 credit)", "(Geometry)", "(In progress)", "(Credits this year: 1)"]
        {
            assert!(text.contains(s), "missing {s}");
        }
        assert!(!text.contains("Total credits: 2"), "in-progress credits never join the total");
        assert!(!text.contains("Geometry (") && !text.contains("(Geometry ·"), "the title is unchanged");
        assert_eq!(text.matches("(In progress)").count(), 1, "one in-progress line");
        // The in-progress amount is the sum of every printed in-progress line.
        upsert(&pool, &w.actor, hs("Chemistry", false, 0.5)).await.unwrap();
        let text = pdf_text(&pdf(&pool, &w.actor, &w.eli, day()).await.unwrap());
        assert!(text.contains("(Total credits: 1)"));
        assert!(text.contains("(In progress: 1.5 credits)"));
        assert_eq!(text.matches("(In progress)").count(), 2);
        // With every line completed, no in-progress line at all.
        let all = list(&pool, &w.actor, &w.eli).await.unwrap();
        for l in all.iter().filter(|l| !l.completed) {
            let done =
                EntryInput { id: Some(l.id.clone()), completed: Some(true), ..hs(l.title.as_str(), true, l.credits) };
            upsert(&pool, &w.actor, done).await.unwrap();
        }
        let text = pdf_text(&pdf(&pool, &w.actor, &w.eli, day()).await.unwrap());
        assert!(text.contains("(Total credits: 2.5)"));
        assert!(!text.contains("In progress"));
    }

    /// COLLEGE_PREP §3.6: the college-prep tag and "Counts toward" are planning aids and never
    /// reach either PDF, even on a college-level dual-enrollment line from a tagged course.
    #[tokio::test]
    async fn pdf_never_prints_college_prep() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        biology(&pool, &w).await;
        let filled = fill_from_gradebook(&pool, &w.actor, &w.eli, Y).await.unwrap();
        assert!(filled[0].college_prep);
        let tick = EntryInput {
            id: Some(filled[0].id.clone()),
            counts_for_hs: Some(true),
            credits: 1.0,
            ..line(&w, "Biology")
        };
        upsert(&pool, &w.actor, tick).await.unwrap();
        let past = EntryInput {
            counts_for_hs: Some(true),
            college_prep: Some(true),
            level: Some(Some("college".into())),
            where_taken: Some(Some("dual_enrollment".into())),
            provider: Some("Lone Star College".into()),
            credits: 1.0,
            ..line(&w, "English Composition")
        };
        upsert(&pool, &w.actor, past).await.unwrap();
        for hs_only in [None, Some(false)] {
            let text = pdf_text(&pdf_with(&pool, &w.actor, &w.eli, day(), hs_only).await.unwrap());
            assert!(text.contains("(Biology)") && text.contains("(English Composition)") && text.contains("(College)"));
            let lower = text.to_lowercase();
            assert!(!lower.contains("college prep") && !lower.contains("college-prep"), "{hs_only:?}");
            assert!(!lower.contains("counts toward"), "{hs_only:?}");
        }
        let text = pdf_text(&descriptions_pdf(&pool, &w.actor, &w.eli, day()).await.unwrap()).to_lowercase();
        assert!(text.contains("(biology)"));
        assert!(!text.contains("college prep") && !text.contains("college-prep") && !text.contains("counts toward"));
    }

    /// COLLEGE_PREP §3.7: one section per high-school line with its title, facts, description,
    /// materials, syllabus and file names (its own and its course's); "No description entered."
    /// for a line with none of the three texts; unticked lines are left out.
    #[tokio::test]
    async fn descriptions_pdf_has_each_high_school_course() {
        use crate::blobs::BlobStore;
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let dir = std::env::temp_dir().join(format!("hearth-descriptions-{}", new_id()));
        let blobs = BlobStore::new(&dir);
        let tiny = include_bytes!("../../../../fixtures/uploads/tiny.pdf");
        let course = biology(&pool, &w).await;
        let filled = fill_from_gradebook(&pool, &w.actor, &w.eli, Y).await.unwrap();
        let bio = upsert(
            &pool,
            &w.actor,
            EntryInput {
                id: Some(filled[0].id.clone()),
                counts_for_hs: Some(true),
                is_lab: Some(true),
                credits: 1.0,
                ..line(&w, "Biology")
            },
        )
        .await
        .unwrap();
        let history = upsert(
            &pool,
            &w.actor,
            EntryInput {
                school_year: "2025–26".into(),
                counts_for_hs: Some(true),
                area: Some(Some("social_studies".into())),
                where_taken: Some(Some("coop".into())),
                provider: Some("Hill Country Co-op".into()),
                credits: 0.5,
                description: Some("Texas history from the missions to statehood.".into()),
                syllabus: Some("Week 1: the missions\nWeek 2: the republic".into()),
                ..line(&w, "Texas History")
            },
        )
        .await
        .unwrap();
        upsert(&pool, &w.actor, EntryInput { counts_for_hs: Some(true), credits: 1.0, ..line(&w, "Algebra I") })
            .await
            .unwrap();
        upsert(
            &pool,
            &w.actor,
            EntryInput { description: Some("Left out: not high school.".into()), ..line(&w, "Life Science") },
        )
        .await
        .unwrap();
        for (owner_type, owner, name) in [
            ("transcript_entry", &history.id, "map-project.pdf"),
            ("transcript_entry", &bio.id, "lab-report.pdf"),
            ("course", &course, "course-syllabus.pdf"),
        ] {
            attachments::create(&pool, &blobs, &w.actor, owner_type, owner, tiny, Some("application/pdf"), Some(name))
                .await
                .unwrap();
        }
        let text = pdf_text(&descriptions_pdf(&pool, &w.actor, &w.eli, day()).await.unwrap());
        for s in [
            "(Course descriptions)",
            "(Texas History)",
            "(Texas history from the missions to statehood.)",
            "(Week 1: the missions)",
            "(Week 2: the republic)",
            "(2025–26 · Social studies & history · Co-op, Hill Country Co-op · 0.5 credits)",
            "(Biology)",
            "(Cells, genetics and ecology.)",
            "(Unit 1: cells)",
            "(Miller & Levine Biology)",
            "(Microscope)",
            "(2026–27 · Science · Honors · 1 credit)",
            "(2026–27 · 1 credit)",
            "(Algebra I)",
            "(No description entered.)",
            "(• map-project.pdf)",
            "(• lab-report.pdf)",
            "(• course-syllabus.pdf)",
        ] {
            assert!(text.contains(s), "missing {s}");
        }
        assert_eq!(text.matches("(No description entered.)").count(), 1, "only Algebra I has no text");
        assert!(!text.contains("Life Science") && !text.contains("Left out"), "unticked lines are left out");
        // By year: 2025–26 before 2026–27.
        assert!(text.find("(Texas History)").unwrap() < text.find("(Biology)").unwrap());
        // Any adult; never a student or household B.
        let co = Actor { role: crate::auth::Role::Coteacher, ..w.actor.clone() };
        assert!(descriptions_pdf(&pool, &co, &w.eli, day()).await.is_ok());
        let eli = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        assert!(descriptions_pdf(&pool, &eli, &w.eli, day()).await.is_err());
        let (_, b) = crate::testutil::guardian(&pool).await;
        assert!(descriptions_pdf(&pool, &b, &w.eli, day()).await.is_err());
        // With no high-school line there is nothing to describe.
        let june = pdf_text(&descriptions_pdf(&pool, &w.actor, &w.june, day()).await.unwrap());
        assert!(june.contains("(No high-school courses on the transcript yet.)"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// RFC 4180 rows: quoted fields may hold commas, doubled quotes and line breaks.
    fn parse_csv(s: &str) -> Vec<Vec<String>> {
        let (mut rows, mut row, mut field) = (vec![], vec![], String::new());
        let mut chars = s.chars().peekable();
        let mut quoted = false;
        while let Some(c) = chars.next() {
            match (quoted, c) {
                (true, '"') if chars.peek() == Some(&'"') => {
                    chars.next();
                    field.push('"');
                }
                (true, '"') => quoted = false,
                (true, c) => field.push(c),
                (false, '"') => quoted = true,
                (false, ',') => row.push(std::mem::take(&mut field)),
                (false, '\r') if chars.peek() == Some(&'\n') => {
                    chars.next();
                    row.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut row));
                }
                (false, c) => field.push(c),
            }
        }
        assert!(field.is_empty() && row.is_empty(), "every row ends with CRLF");
        rows
    }

    /// COLLEGE_PREP §3.7: the record zip holds exactly the two PDFs, `record.json`, `record.csv`
    /// and `files/…`; the JSON has the format and every line; the CSV has every §3.1 column and a
    /// syllabus with a comma, a quote and a line break comes back unchanged; each file's bytes are
    /// the upload's; awkward titles and repeated names give safe, distinct paths. The college
    /// targets, their rows and links and the child's own goals are not part of the record: none of
    /// their text is inside.
    #[tokio::test]
    async fn record_export_zip() {
        use crate::blobs::BlobStore;
        use std::io::Read;
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let dir = std::env::temp_dir().join(format!("hearth-record-{}", new_id()));
        let blobs = BlobStore::new(&dir);
        let tiny = include_bytes!("../../../../fixtures/uploads/tiny.pdf");
        let course = biology(&pool, &w).await;
        let filled = fill_from_gradebook(&pool, &w.actor, &w.eli, Y).await.unwrap();
        let bio = upsert(
            &pool,
            &w.actor,
            EntryInput {
                id: Some(filled[0].id.clone()),
                counts_for_hs: Some(true),
                credits: 1.0,
                ..line(&w, "Biology")
            },
        )
        .await
        .unwrap();
        let syllabus = "Week 1: \"the missions\", forts\nWeek 2: the republic, 1836";
        let history = upsert(
            &pool,
            &w.actor,
            EntryInput {
                school_year: "2025–26".into(),
                counts_for_hs: Some(true),
                area: Some(Some("social_studies".into())),
                where_taken: Some(Some("coop".into())),
                provider: Some("Hill Country Co-op".into()),
                level: Some(Some("honors".into())),
                is_lab: Some(false),
                college_prep: Some(true),
                final_grade: "A".into(),
                credits: 0.5,
                description: Some("Texas, \"Lone Star\" history".into()),
                syllabus: Some(syllabus.into()),
                materials: Some("Atlas\nPrimary sources".into()),
                ..line(&w, "Texas History")
            },
        )
        .await
        .unwrap();
        let odd = |n: u32| EntryInput { counts_for_hs: Some(true), credits: f64::from(n), ..line(&w, "Bio/Chem ../x") };
        let odd1 = upsert(&pool, &w.actor, odd(1)).await.unwrap();
        let odd2 = upsert(&pool, &w.actor, odd(2)).await.unwrap();
        let unticked = upsert(&pool, &w.actor, line(&w, "Life Science")).await.unwrap();
        for (owner_type, owner, name) in [
            ("transcript_entry", &history.id, "map.pdf"),
            ("transcript_entry", &history.id, "../evil.pdf"),
            ("transcript_entry", &odd1.id, "notes.pdf"),
            ("transcript_entry", &odd1.id, "notes.pdf"),
            ("transcript_entry", &odd2.id, "notes.pdf"),
            ("transcript_entry", &bio.id, "lab.pdf"),
            ("course", &course, "lab.pdf"),
        ] {
            attachments::create(&pool, &blobs, &w.actor, owner_type, owner, tiny, Some("application/pdf"), Some(name))
                .await
                .unwrap();
        }
        // A college target with rows, and links from the history line and the Biology course.
        let target = crate::college::save(
            &pool,
            &w.actor,
            crate::college::SaveInput {
                target: crate::college::TargetInput {
                    student_id: w.eli.clone(),
                    name: "Zircon State University".into(),
                    entry_term: "Fall Quintember".into(),
                    source_url: "https://admissions.zircon.example/homeschool".into(),
                    checked_on: "2026-11-01".into(),
                    cds_year: "CDS Zircon".into(),
                    notes: "Zircon essay deadline".into(),
                    ..Default::default()
                },
                requirements: vec![
                    crate::college::RequirementInput {
                        kind: "area".into(),
                        area: Some("social_studies".into()),
                        required_units: Some(3.0),
                        note: "Zircon social studies note".into(),
                        ..Default::default()
                    },
                    crate::college::RequirementInput {
                        kind: "course".into(),
                        label: "Zircon Biology".into(),
                        policy: Some("required".into()),
                        source_url: Some("https://catalog.zircon.example/c5".into()),
                        ..Default::default()
                    },
                ],
            },
            day(),
        )
        .await
        .unwrap();
        let links = [
            crate::college::LinkInput {
                requirement_id: target.requirements[0].id.clone(),
                transcript_entry_id: Some(history.id.clone()),
                ..Default::default()
            },
            crate::college::LinkInput {
                requirement_id: target.requirements[1].id.clone(),
                course_id: Some(course.clone()),
                ..Default::default()
            },
        ];
        let mut college_marks = vec![target.target.id.clone(), "Zircon".into(), "Quintember".into()];
        for l in links {
            college_marks.push(crate::college::link(&pool, &w.actor, l).await.unwrap().id);
        }
        college_marks.extend(target.requirements.iter().map(|r| r.id.clone()));
        // Eli's own goals (S383) are his, read by the guardian only: never in the record.
        let eli =
            crate::auth::Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        let goal = crate::goals::GoalInput {
            colleges: "Quokka Polytechnic hopes".into(),
            after_school: "Wombat apprenticeship plans".into(),
        };
        crate::goals::set_mine(&pool, &eli, goal).await.unwrap();
        college_marks.extend(["Quokka".into(), "Wombat".into()]);
        let bytes = export_zip(&pool, &blobs, &w.actor, &w.eli, day(), Some(true)).await.unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        for i in 0..zip.len() {
            let mut f = zip.by_index(i).unwrap();
            let name = f.name().unwrap().into_owned();
            let mut raw = vec![];
            f.read_to_end(&mut raw).unwrap();
            let text =
                if raw.starts_with(b"%PDF") { pdf_text(&raw) } else { String::from_utf8_lossy(&raw).into_owned() };
            for m in &college_marks {
                assert!(!text.contains(m.as_str()) && !name.contains(m.as_str()), "{name} holds college data {m}");
            }
        }
        let names: Vec<String> = zip.file_names().map(|n| n.unwrap().into_owned()).collect();
        let mut top: Vec<&str> = names.iter().map(String::as_str).filter(|n| !n.starts_with("files/")).collect();
        top.sort();
        assert_eq!(top, ["course-descriptions.pdf", "record.csv", "record.json", "transcript.pdf"]);
        let mut files: Vec<&str> = names.iter().map(String::as_str).filter(|n| n.starts_with("files/")).collect();
        files.sort();
        let mut want = vec![
            "files/2025–26 Texas History/map.pdf",
            "files/2025–26 Texas History/_-evil.pdf",
            "files/2026–27 Bio-Chem .-x/notes.pdf",
            "files/2026–27 Bio-Chem .-x/notes (2).pdf",
            "files/2026–27 Bio-Chem .-x (2)/notes.pdf",
            "files/2026–27 Biology/lab.pdf",
            "files/2026–27 Biology/lab (2).pdf",
        ];
        want.sort();
        assert_eq!(files, want, "every file of each line and of its course, at a safe, distinct path");
        for n in &names {
            let parts: Vec<&str> = n.split('/').collect();
            assert!(!n.contains('\\') && !n.chars().any(char::is_control), "{n}");
            assert!(parts.iter().all(|p| !p.is_empty() && !p.starts_with('.') && *p != ".."), "{n}");
            assert!(!n.contains(".."), "{n}");
        }
        let mut read = |name: &str| {
            let mut out = vec![];
            zip.by_name(name).unwrap().read_to_end(&mut out).unwrap();
            out
        };
        for f in &want {
            assert_eq!(read(f), tiny, "{f} holds the uploaded bytes");
        }
        // transcript.pdf follows "High-school courses only"; the descriptions PDF is the high-school lines.
        let transcript = pdf_text(&read("transcript.pdf"));
        assert!(transcript.contains("(Transcript)") && transcript.contains("(Texas History)"));
        assert!(!transcript.contains("Life Science"), "hsOnly as chosen");
        let descriptions = pdf_text(&read("course-descriptions.pdf"));
        assert!(descriptions.contains("(Course descriptions)") && descriptions.contains("(• map.pdf)"));
        // record.json: the format, the student, every line and the credits by area.
        let json: serde_json::Value = serde_json::from_slice(&read("record.json")).unwrap();
        assert_eq!(json["format"], "hearth-hs-record/1");
        assert_eq!(json["student"]["name"], "Eli");
        let all = list(&pool, &w.actor, &w.eli).await.unwrap();
        let ids: Vec<&str> = json["lines"].as_array().unwrap().iter().map(|l| l["id"].as_str().unwrap()).collect();
        assert_eq!(ids.len(), all.len());
        for l in &all {
            assert!(ids.contains(&l.id.as_str()), "{} is in record.json", l.title);
        }
        assert!(ids.contains(&unticked.id.as_str()), "every line, with its counts-for-high-school flag");
        let h = json["lines"].as_array().unwrap().iter().find(|l| l["id"] == history.id.as_str()).unwrap();
        assert_eq!(h["syllabus"], syllabus);
        assert_eq!(h["whereTaken"], "coop");
        let areas = json["creditsByArea"].as_array().unwrap();
        let social = areas.iter().find(|a| a["area"] == "social_studies").unwrap();
        assert_eq!(social["earned"], 0.5);
        // record.csv: every §3.1 column, one row per line, long texts round-trip.
        let csv = String::from_utf8(read("record.csv")).unwrap();
        let rows = parse_csv(&csv);
        let header = &rows[0];
        for col in [
            "school_year",
            "title",
            "final_grade",
            "credits",
            "area",
            "level",
            "where_taken",
            "provider",
            "counts_for_hs",
            "completed",
            "college_prep",
            "is_lab",
            "description",
            "syllabus",
            "materials",
        ] {
            assert!(header.iter().any(|h| h == col), "CSV header has {col}");
        }
        assert_eq!(rows.len(), all.len() + 1, "one row per line");
        let col = |name: &str| header.iter().position(|h| h == name).unwrap();
        let row = rows.iter().find(|r| r[col("title")] == "Texas History").unwrap();
        assert_eq!(row.len(), header.len());
        assert_eq!(row[col("syllabus")], syllabus, "comma, quote and line break round-trip");
        assert_eq!(row[col("description")], "Texas, \"Lone Star\" history");
        assert_eq!(row[col("materials")], "Atlas\nPrimary sources");
        for (c, v) in [
            ("school_year", "2025–26"),
            ("final_grade", "A"),
            ("credits", "0.5"),
            ("area", "social_studies"),
            ("level", "honors"),
            ("where_taken", "coop"),
            ("provider", "Hill Country Co-op"),
            ("counts_for_hs", "1"),
            ("completed", "1"),
            ("college_prep", "1"),
            ("is_lab", "0"),
        ] {
            assert_eq!(row[col(c)], v, "{c}");
        }
        assert!(csv.contains("\"Week 1: \"\"the missions\"\", forts\nWeek 2: the republic, 1836\""), "quotes doubled");
        // Any adult; never a student or household B.
        let co = Actor { role: crate::auth::Role::Coteacher, ..w.actor.clone() };
        assert!(export_zip(&pool, &blobs, &co, &w.eli, day(), None).await.is_ok());
        let eli = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        assert!(export_zip(&pool, &blobs, &eli, &w.eli, day(), None).await.is_err());
        let (_, b) = crate::testutil::guardian(&pool).await;
        assert!(export_zip(&pool, &blobs, &b, &w.eli, day(), None).await.is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The record's documents are any adult's (matrix: `transcript.pdf`, `.descriptionsPdf` and
    /// `.export` A A D D). Each refuses a student by its own guard, before reading anything: with
    /// the pool closed, a student (the line's own or a sibling) gets Forbidden, not a database error.
    #[tokio::test]
    async fn record_documents_refuse_a_student_first() {
        use crate::auth::Role;
        use crate::blobs::BlobStore;
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let dir = std::env::temp_dir().join(format!("hearth-record-guard-{}", new_id()));
        let blobs = BlobStore::new(&dir);
        upsert(&pool, &w.actor, EntryInput { counts_for_hs: Some(true), credits: 1.0, ..line(&w, "Algebra I") })
            .await
            .unwrap();
        let co = Actor { role: Role::Coteacher, ..w.actor.clone() };
        assert!(export_zip(&pool, &blobs, &co, &w.eli, day(), None).await.is_ok());
        assert!(pdf_with(&pool, &co, &w.eli, day(), None).await.is_ok());
        assert!(descriptions_pdf(&pool, &co, &w.eli, day()).await.is_ok());
        pool.close().await;
        for (who, id) in [("own", &w.eli), ("sibling", &w.june)] {
            let s = Actor { role: Role::Student, student_id: Some(id.clone()), ..w.actor.clone() };
            let export = export_zip(&pool, &blobs, &s, &w.eli, day(), None).await;
            assert!(matches!(export, Err(CoreError::Forbidden(_))), "export, {who}: {export:?}");
            let transcript = pdf_with(&pool, &s, &w.eli, day(), None).await;
            assert!(matches!(transcript, Err(CoreError::Forbidden(_))), "pdf, {who}: {transcript:?}");
            let descriptions = descriptions_pdf(&pool, &s, &w.eli, day()).await;
            assert!(matches!(descriptions, Err(CoreError::Forbidden(_))), "descriptions, {who}: {descriptions:?}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn zip_segments_are_safe() {
        assert_eq!(zip_segment("Bio/Chem ../x"), "Bio-Chem .-x");
        assert_eq!(zip_segment("..\\..\\etc"), "_-.-etc");
        assert_eq!(zip_segment(".hidden.pdf"), "_hidden.pdf");
        assert_eq!(zip_segment("a\u{7}b\nc"), "a-b-c");
        assert_eq!(zip_segment("Biology: cells?"), "Biology- cells-");
        assert_eq!(zip_segment(" .. "), "Unnamed");
        let mut taken = std::collections::HashSet::new();
        assert_eq!(unique_name("notes.pdf".into(), &mut taken, true), "notes.pdf");
        assert_eq!(unique_name("Notes.pdf".into(), &mut taken, true), "Notes (2).pdf");
        assert_eq!(unique_name("notes.pdf".into(), &mut taken, true), "notes (3).pdf");
        assert_eq!(unique_name("2026–27 A.B".into(), &mut taken, false), "2026–27 A.B");
        assert_eq!(unique_name("2026–27 A.B".into(), &mut taken, false), "2026–27 A.B (2)");
    }
}
