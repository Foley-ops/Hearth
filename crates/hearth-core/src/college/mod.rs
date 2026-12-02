//! College targets (COLLEGE_PREP §4; R30, R31). A target is a college the household is looking
//! at for one child, with the requirements the guardian copied from the college's own pages (the
//! C5 units by area, specific courses, tests, documents and notes), each with where they found it
//! and when they checked it. Hearth ships no college's requirements and fetches nothing.
//!
//! A link says a course, a transcript line or an external result counts toward a requirement row.
//! Results are read as id, test name and date only: no score column is ever selected here.

pub mod gaps;

use std::collections::HashSet;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::auth::Actor;
use crate::courses::areas::is_area;
use crate::db::Pool;
use crate::ids::new_id;
use crate::time::{now_iso, parse_date};
use crate::{CoreError, CoreResult, audit, students};

/// Kinds of requirement row: an area of the C5 table (with its lab row under Science), the total
/// academic units, a specific course, a test and a document.
pub const KINDS: [&str; 5] = ["area", "total", "course", "test", "document"];
/// A course row is required or recommended.
pub const COURSE_POLICIES: [&str; 2] = ["required", "recommended"];
/// A test row is required, optional or not considered.
pub const TEST_POLICIES: [&str; 3] = ["required", "optional", "not_considered"];
/// The units an area row of C5 (the Lab science row too) can hold.
pub const MAX_UNITS: f64 = 8.0;
/// The units the "Total academic units" row can hold: a real C5 total is often 16–24 (ADR-191).
pub const MAX_TOTAL_UNITS: f64 = 40.0;

/// The refusal for a target without a source address or date checked (UI_SPEC_ADDENDUM_2 §4).
pub const NEED_SOURCE: &str = "Add where you found this and when you checked it.";

#[derive(Debug, Clone, Serialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub id: String,
    pub student_id: String,
    pub name: String,
    pub entry_term: String,
    pub source_url: String,
    pub checked_on: String,
    pub cds_year: String,
    pub notes: String,
    pub position: i64,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Requirement {
    pub id: String,
    pub target_id: String,
    pub kind: String,
    pub area: Option<String>,
    /// "Lab science (of the science units)", the row under Science.
    pub lab: bool,
    /// The course, test or document's name as the guardian typed it.
    pub label: String,
    pub required_units: Option<f64>,
    pub recommended_units: Option<f64>,
    pub policy: Option<String>,
    /// A document the guardian ticked "Ready".
    pub ready: bool,
    pub note: String,
    /// The row's own source; none means the target's ("Same source").
    pub source_url: Option<String>,
    pub checked_on: Option<String>,
    pub position: i64,
}

/// A target with its requirement rows, in order.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TargetRecord {
    #[serde(flatten)]
    pub target: Target,
    pub requirements: Vec<Requirement>,
}

/// "Counts toward": exactly one of the three ids is set.
#[derive(Debug, Clone, Serialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    pub id: String,
    pub requirement_id: String,
    pub course_id: Option<String>,
    pub transcript_entry_id: Option<String>,
    pub external_result_id: Option<String>,
}

/// One of the child's external results as the targets see it: never a score.
#[derive(Debug, Clone, Serialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ResultRef {
    pub id: String,
    pub test_name: String,
    pub taken_on: String,
}

/// What `college.list` returns for one child.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    pub targets: Vec<TargetRecord>,
    pub links: Vec<Link>,
    pub results: Vec<ResultRef>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetInput {
    /// Present to edit a target; absent to add one.
    pub id: Option<String>,
    pub student_id: String,
    pub name: String,
    #[serde(default)]
    pub entry_term: String,
    #[serde(default)]
    pub source_url: String,
    #[serde(default)]
    pub checked_on: String,
    #[serde(default)]
    pub cds_year: String,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequirementInput {
    /// Present to keep a row (and its links); absent to add one.
    pub id: Option<String>,
    pub kind: String,
    pub area: Option<String>,
    #[serde(default)]
    pub lab: bool,
    #[serde(default)]
    pub label: String,
    pub required_units: Option<f64>,
    pub recommended_units: Option<f64>,
    pub policy: Option<String>,
    #[serde(default)]
    pub ready: bool,
    #[serde(default)]
    pub note: String,
    pub source_url: Option<String>,
    pub checked_on: Option<String>,
}

/// `college.save`: a target and all of its rows. Rows sent with an id are kept (with their
/// links); rows of the target not sent are deleted (with theirs).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveInput {
    pub target: TargetInput,
    #[serde(default)]
    pub requirements: Vec<RequirementInput>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkInput {
    pub requirement_id: String,
    pub course_id: Option<String>,
    pub transcript_entry_id: Option<String>,
    pub external_result_id: Option<String>,
}

/// Portable SQL (ADR-178).
const TARGETS_SQL: &str =
    "SELECT id, student_id, name, entry_term, source_url, checked_on, cds_year, notes, position, updated_at
     FROM college_target WHERE student_id=$1 AND household_id=$2 ORDER BY position, created_at, id";
const TARGET_SQL: &str =
    "SELECT id, student_id, name, entry_term, source_url, checked_on, cds_year, notes, position, updated_at
     FROM college_target WHERE id=$1 AND household_id=$2";
const REQUIREMENTS_SQL: &str =
    "SELECT r.id, r.target_id, r.kind, r.area, r.lab, r.label, r.required_units, r.recommended_units,
     r.policy, r.ready, r.note, r.source_url, r.checked_on, r.position
     FROM college_requirement r JOIN college_target t ON t.id=r.target_id
     WHERE t.student_id=$1 AND t.household_id=$2 ORDER BY r.target_id, r.position, r.id";
const LINKS_SQL: &str = "SELECT l.id, l.requirement_id, l.course_id, l.transcript_entry_id, l.external_result_id
     FROM college_link l JOIN college_requirement r ON r.id=l.requirement_id JOIN college_target t ON t.id=r.target_id
     WHERE t.student_id=$1 AND t.household_id=$2 ORDER BY t.position, r.position, l.id";
/// The child's results for the "Link a result" select: id, test name and date, nothing else.
pub(crate) const RESULTS_SQL: &str = "SELECT id, test_name, taken_on FROM external_result
     WHERE student_id=$1 AND household_id=$2 ORDER BY taken_on DESC, test_name, id";
const NEXT_POSITION_SQL: &str =
    "SELECT COALESCE(MAX(position) + 1, 0) FROM college_target WHERE student_id=$1 AND household_id=$2";
const INSERT_TARGET_SQL: &str =
    "INSERT INTO college_target (id, household_id, student_id, name, entry_term, source_url, checked_on,
     cds_year, notes, position, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$11)";
const UPDATE_TARGET_SQL: &str =
    "UPDATE college_target SET name=$1, entry_term=$2, source_url=$3, checked_on=$4, cds_year=$5,
     notes=$6, updated_at=$7 WHERE id=$8 AND household_id=$9";
const ROW_KINDS_SQL: &str = "SELECT id, kind FROM college_requirement WHERE target_id=$1 AND household_id=$2";
const DELETE_ROW_SQL: &str = "DELETE FROM college_requirement WHERE id=$1 AND target_id=$2";
pub(crate) const INSERT_ROW_SQL: &str =
    "INSERT INTO college_requirement (id, household_id, target_id, kind, area, lab, label,
     required_units, recommended_units, policy, ready, note, source_url, checked_on, position)
     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15)";
const UPDATE_ROW_SQL: &str = "UPDATE college_requirement SET area=$1, lab=$2, label=$3, required_units=$4,
     recommended_units=$5, policy=$6, ready=$7, note=$8, source_url=$9, checked_on=$10, position=$11
     WHERE id=$12 AND target_id=$13";
const DELETE_TARGET_SQL: &str = "DELETE FROM college_target WHERE id=$1 AND household_id=$2";
const REQUIREMENT_OWNER_SQL: &str = "SELECT r.kind, t.student_id FROM college_requirement r
     JOIN college_target t ON t.id=r.target_id WHERE r.id=$1 AND r.household_id=$2 AND t.household_id=$2";
const OWN_LINE_SQL: &str = "SELECT COUNT(*) FROM transcript_entry WHERE id=$1 AND household_id=$2 AND student_id=$3";
const OWN_COURSE_SQL: &str = "SELECT COUNT(*) FROM course c JOIN enrollment e ON e.course_id=c.id
     WHERE c.id=$1 AND c.household_id=$2 AND e.student_id=$3";
const OWN_RESULT_SQL: &str = "SELECT COUNT(*) FROM external_result WHERE id=$1 AND household_id=$2 AND student_id=$3";
/// One link per requirement and course, line or result: the partial unique indexes of 0049.
pub(crate) const INSERT_LINK_SQL: &str =
    "INSERT INTO college_link (id, household_id, requirement_id, course_id, transcript_entry_id,
     external_result_id) VALUES ($1,$2,$3,$4,$5,$6) ON CONFLICT DO NOTHING";
const FIND_LINK_SQL: &str =
    "SELECT id, requirement_id, course_id, transcript_entry_id, external_result_id FROM college_link
     WHERE requirement_id=$1 AND household_id=$2 AND (course_id=$3 OR transcript_entry_id=$4 OR external_result_id=$5)";
const DELETE_LINK_SQL: &str = "DELETE FROM college_link
     WHERE requirement_id=$1 AND household_id=$2 AND (course_id=$3 OR transcript_entry_id=$4 OR external_result_id=$5)";

/// A page address the guardian can open again: `http://` or `https://` and a host.
fn is_web_address(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    let rest = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://"));
    match rest {
        Some(r) => !r.is_empty() && !r.starts_with('/') && !r.chars().any(|c| c.is_whitespace() || c.is_control()),
        None => false,
    }
}

/// A source address and date checked: both present, the address a web page, the date a real
/// date that is not after `today`.
fn check_source(field: &str, url: &str, date: &str, today: NaiveDate) -> CoreResult<()> {
    if url.trim().is_empty() || date.trim().is_empty() {
        return Err(CoreError::invalid(field, NEED_SOURCE));
    }
    check_address(field, url)?;
    check_date(date, today)
}

fn check_address(field: &str, url: &str) -> CoreResult<()> {
    if !is_web_address(url.trim()) {
        return Err(CoreError::invalid(field, "Use the page's address, starting with http:// or https://."));
    }
    Ok(())
}

fn check_date(date: &str, today: NaiveDate) -> CoreResult<()> {
    let d = parse_date(date.trim()).map_err(|_| CoreError::invalid("checkedOn", "Use a date like 2026-11-30."))?;
    if d > today {
        return Err(CoreError::invalid("checkedOn", "The date checked can't be in the future."));
    }
    Ok(())
}

/// The most a row of `kind` can hold: 40 on the total row, 8 on an area or the Lab science row.
fn max_units(kind: &str) -> f64 {
    if kind == "total" { MAX_TOTAL_UNITS } else { MAX_UNITS }
}

/// Whether `u` is a whole number of half units (0, 0.5, 1, …), allowing for float rounding.
fn is_half_step(u: f64) -> bool {
    let twice = u * 2.0;
    (twice - twice.round()).abs() < 1e-9
}

/// Empty, or 0 to `max` in steps of 0.5 (COLLEGE_PREP §4.2).
fn check_units(v: Option<f64>, max: f64) -> CoreResult<()> {
    if let Some(u) = v
        && !(u.is_finite() && (0.0..=max).contains(&u) && is_half_step(u))
    {
        return Err(CoreError::invalid("units", format!("Units are between 0 and {max}, in steps of 0.5.")));
    }
    Ok(())
}

/// Whether an area or total row has nothing in it (the form leaves such rows out; so does save).
fn is_empty_units_row(r: &RequirementInput) -> bool {
    matches!(r.kind.as_str(), "area" | "total") && r.required_units.is_none() && r.recommended_units.is_none()
}

/// COLLEGE_PREP §4.2: a target needs a name, a source address and a date checked (not in the
/// future); every row's kind, area and policy are known ones; units are 0–8 (0–40 on the total
/// row) in steps of 0.5; a course, test or document row has a name; a row's own source, when it
/// has one, is a web address and a date.
pub fn validate(input: &SaveInput, today: NaiveDate) -> CoreResult<()> {
    let t = &input.target;
    if t.name.trim().is_empty() {
        return Err(CoreError::invalid("name", "Name the college."));
    }
    check_source("sourceUrl", &t.source_url, &t.checked_on, today)?;
    let mut areas = HashSet::new();
    for r in &input.requirements {
        if !KINDS.contains(&r.kind.as_str()) {
            return Err(CoreError::invalid("kind", "Unknown kind of requirement"));
        }
        check_units(r.required_units, max_units(&r.kind))?;
        check_units(r.recommended_units, max_units(&r.kind))?;
        match r.kind.as_str() {
            "area" => {
                let area = r.area.as_deref().unwrap_or_default();
                if !is_area(area) {
                    return Err(CoreError::invalid("area", "Unknown area"));
                }
                if r.lab && area != "science" {
                    return Err(CoreError::invalid("lab", "Lab science is a row under Science"));
                }
            }
            _ if r.area.is_some() || r.lab => {
                return Err(CoreError::invalid("area", "Only an area row has an area"));
            }
            _ => {}
        }
        if matches!(r.kind.as_str(), "area" | "total") && !is_empty_units_row(r) {
            let key = (r.kind.clone(), r.area.clone(), r.lab);
            if !areas.insert(key) {
                return Err(CoreError::invalid("area", "One row per area"));
            }
        }
        let policies: &[&str] = match r.kind.as_str() {
            "course" => &COURSE_POLICIES,
            "test" => &TEST_POLICIES,
            _ => &[],
        };
        match r.policy.as_deref() {
            Some(p) if !policies.contains(&p) => return Err(CoreError::invalid("policy", "Unknown policy")),
            None if !policies.is_empty() => return Err(CoreError::invalid("policy", "Choose a policy")),
            _ => {}
        }
        if matches!(r.kind.as_str(), "course" | "test" | "document") && r.label.trim().is_empty() {
            return Err(CoreError::invalid("label", "Name the course, test or document"));
        }
        let url = r.source_url.as_deref().map(str::trim).filter(|s| !s.is_empty());
        let date = r.checked_on.as_deref().map(str::trim).filter(|s| !s.is_empty());
        if let Some(u) = url {
            check_address("sourceUrl", u)?;
        }
        if let Some(d) = date {
            check_date(d, today)?;
        }
    }
    Ok(())
}

/// The target (with its rows) or NotFound.
pub async fn get(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<TargetRecord> {
    actor.require_guardian()?;
    let target: Target = sqlx::query_as(TARGET_SQL)
        .bind(id)
        .bind(&actor.household_id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("college target"))?;
    let rows: Vec<Requirement> =
        sqlx::query_as(REQUIREMENTS_SQL).bind(&target.student_id).bind(&actor.household_id).fetch_all(pool).await?;
    let requirements = rows.into_iter().filter(|r| r.target_id == target.id).collect();
    Ok(TargetRecord { target, requirements })
}

/// The child's targets with their rows, the links on them and the child's results (id, test name
/// and date only).
pub async fn list(pool: &Pool, actor: &Actor, student_id: &str) -> CoreResult<Listing> {
    actor.require_guardian()?;
    students::get_in(pool, actor, student_id).await?;
    let hh = &actor.household_id;
    let targets: Vec<Target> = sqlx::query_as(TARGETS_SQL).bind(student_id).bind(hh).fetch_all(pool).await?;
    let rows: Vec<Requirement> = sqlx::query_as(REQUIREMENTS_SQL).bind(student_id).bind(hh).fetch_all(pool).await?;
    let links: Vec<Link> = sqlx::query_as(LINKS_SQL).bind(student_id).bind(hh).fetch_all(pool).await?;
    let results: Vec<ResultRef> = sqlx::query_as(RESULTS_SQL).bind(student_id).bind(hh).fetch_all(pool).await?;
    let targets = targets
        .into_iter()
        .map(|target| {
            let requirements = rows.iter().filter(|r| r.target_id == target.id).cloned().collect();
            TargetRecord { target, requirements }
        })
        .collect();
    Ok(Listing { targets, links, results })
}

fn trimmed_opt(s: &Option<String>) -> Option<String> {
    s.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(String::from)
}

/// Adds or edits a target and replaces its rows: rows sent with an id are updated in place and
/// keep their links; rows of the target that weren't sent go, with their links; rows without an
/// id are added. Area and total rows with both columns empty are not saved.
pub async fn save(pool: &Pool, actor: &Actor, input: SaveInput, today: NaiveDate) -> CoreResult<TargetRecord> {
    actor.require_guardian()?;
    let t = &input.target;
    students::get_in(pool, actor, &t.student_id).await?;
    validate(&input, today)?;
    let hh = &actor.household_id;
    let now = now_iso();
    let mut tx = pool.begin().await?;
    let id = match &t.id {
        Some(id) => {
            let stored: Option<(String,)> =
                sqlx::query_as("SELECT student_id FROM college_target WHERE id=$1 AND household_id=$2")
                    .bind(id)
                    .bind(hh)
                    .fetch_optional(&mut *tx)
                    .await?;
            match stored {
                None => return Err(CoreError::not_found("college target")),
                Some((s,)) if s != t.student_id => {
                    return Err(CoreError::invalid("studentId", "A target stays with its child"));
                }
                Some(_) => {}
            }
            sqlx::query(UPDATE_TARGET_SQL)
                .bind(t.name.trim())
                .bind(t.entry_term.trim())
                .bind(t.source_url.trim())
                .bind(t.checked_on.trim())
                .bind(t.cds_year.trim())
                .bind(&t.notes)
                .bind(&now)
                .bind(id)
                .bind(hh)
                .execute(&mut *tx)
                .await?;
            id.clone()
        }
        None => {
            let id = new_id();
            let position: i64 =
                sqlx::query_scalar(NEXT_POSITION_SQL).bind(&t.student_id).bind(hh).fetch_one(&mut *tx).await?;
            sqlx::query(INSERT_TARGET_SQL)
                .bind(&id)
                .bind(hh)
                .bind(&t.student_id)
                .bind(t.name.trim())
                .bind(t.entry_term.trim())
                .bind(t.source_url.trim())
                .bind(t.checked_on.trim())
                .bind(t.cds_year.trim())
                .bind(&t.notes)
                .bind(position)
                .bind(&now)
                .execute(&mut *tx)
                .await?;
            id
        }
    };
    let stored: Vec<(String, String)> = sqlx::query_as(ROW_KINDS_SQL).bind(&id).bind(hh).fetch_all(&mut *tx).await?;
    let rows: Vec<&RequirementInput> = input.requirements.iter().filter(|r| !is_empty_units_row(r)).collect();
    let mut kept = HashSet::new();
    for r in &rows {
        if let Some(rid) = &r.id {
            match stored.iter().find(|(s, _)| s == rid) {
                None => return Err(CoreError::invalid("requirements", "Unknown requirement row")),
                Some((_, kind)) if *kind != r.kind => {
                    return Err(CoreError::invalid("kind", "A row keeps its kind"));
                }
                Some(_) => {}
            }
            if !kept.insert(rid.clone()) {
                return Err(CoreError::invalid("requirements", "A row is sent once"));
            }
        }
    }
    for (rid, _) in &stored {
        if !kept.contains(rid) {
            sqlx::query(DELETE_ROW_SQL).bind(rid).bind(&id).execute(&mut *tx).await?;
        }
    }
    for (pos, r) in rows.iter().enumerate() {
        let area = if r.kind == "area" { r.area.clone() } else { None };
        let label = r.label.trim();
        let (url, date) = (trimmed_opt(&r.source_url), trimmed_opt(&r.checked_on));
        match &r.id {
            Some(rid) => {
                sqlx::query(UPDATE_ROW_SQL)
                    .bind(&area)
                    .bind(i64::from(r.lab))
                    .bind(label)
                    .bind(r.required_units)
                    .bind(r.recommended_units)
                    .bind(&r.policy)
                    .bind(i64::from(r.ready))
                    .bind(&r.note)
                    .bind(&url)
                    .bind(&date)
                    .bind(pos as i64)
                    .bind(rid)
                    .bind(&id)
                    .execute(&mut *tx)
                    .await?;
            }
            None => {
                sqlx::query(INSERT_ROW_SQL)
                    .bind(new_id())
                    .bind(hh)
                    .bind(&id)
                    .bind(&r.kind)
                    .bind(&area)
                    .bind(i64::from(r.lab))
                    .bind(label)
                    .bind(r.required_units)
                    .bind(r.recommended_units)
                    .bind(&r.policy)
                    .bind(i64::from(r.ready))
                    .bind(&r.note)
                    .bind(&url)
                    .bind(&date)
                    .bind(pos as i64)
                    .execute(&mut *tx)
                    .await?;
            }
        }
    }
    audit::record_with(&mut *tx, Some(actor), "college.save", &id, serde_json::json!({ "rows": rows.len() })).await?;
    tx.commit().await?;
    get(pool, actor, &id).await
}

/// Deletes a target with its rows and their links.
pub async fn delete(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<()> {
    actor.require_guardian()?;
    let n = sqlx::query(DELETE_TARGET_SQL).bind(id).bind(&actor.household_id).execute(pool).await?.rows_affected();
    if n == 0 {
        return Err(CoreError::not_found("college target"));
    }
    audit::record(pool, Some(actor), "college.delete", id, serde_json::json!({})).await
}

/// The one id a link names, refused unless exactly one is given.
fn one_id(l: &LinkInput) -> CoreResult<(Option<String>, Option<String>, Option<String>)> {
    let (c, t, r) =
        (trimmed_opt(&l.course_id), trimmed_opt(&l.transcript_entry_id), trimmed_opt(&l.external_result_id));
    let n = [&c, &t, &r].iter().filter(|x| x.is_some()).count();
    if n != 1 {
        return Err(CoreError::invalid("link", "Link exactly one course, transcript line or result"));
    }
    Ok((c, t, r))
}

/// The requirement row's kind and its target's child, or NotFound outside the household.
async fn requirement_owner(pool: &Pool, actor: &Actor, requirement_id: &str) -> CoreResult<(String, String)> {
    sqlx::query_as(REQUIREMENT_OWNER_SQL)
        .bind(requirement_id)
        .bind(&actor.household_id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("requirement"))
}

/// "Counts toward": links a requirement row to one of the target's child's transcript lines, a
/// course that child is enrolled in, or (for a test row) one of the child's results. Linking the
/// same thing twice leaves one link.
pub async fn link(pool: &Pool, actor: &Actor, input: LinkInput) -> CoreResult<Link> {
    actor.require_guardian()?;
    let (course, line, result) = one_id(&input)?;
    let (kind, student) = requirement_owner(pool, actor, &input.requirement_id).await?;
    let hh = &actor.household_id;
    let (sql, id, what) = match (&course, &line, &result) {
        (Some(c), _, _) => (OWN_COURSE_SQL, c, "course"),
        (_, Some(l), _) => (OWN_LINE_SQL, l, "transcript line"),
        (_, _, Some(r)) => (OWN_RESULT_SQL, r, "result"),
        _ => unreachable!("one_id gives one id"),
    };
    let own: i64 = sqlx::query_scalar(sql).bind(id).bind(hh).bind(&student).fetch_one(pool).await?;
    if own == 0 {
        return Err(CoreError::not_found(what));
    }
    let fits = if result.is_some() { kind == "test" } else { matches!(kind.as_str(), "area" | "course") };
    if !fits {
        return Err(CoreError::invalid(
            "requirementId",
            "A result counts toward a test row; a course or line toward an area or course row",
        ));
    }
    let n = sqlx::query(INSERT_LINK_SQL)
        .bind(new_id())
        .bind(hh)
        .bind(&input.requirement_id)
        .bind(&course)
        .bind(&line)
        .bind(&result)
        .execute(pool)
        .await?
        .rows_affected();
    if n > 0 {
        audit::record(pool, Some(actor), "college.link", &input.requirement_id, serde_json::json!({ "what": what }))
            .await?;
    }
    sqlx::query_as(FIND_LINK_SQL)
        .bind(&input.requirement_id)
        .bind(hh)
        .bind(&course)
        .bind(&line)
        .bind(&result)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("link"))
}

/// Removes the link between a requirement row and a course, line or result; returns how many
/// links went (0 or 1).
pub async fn unlink(pool: &Pool, actor: &Actor, input: LinkInput) -> CoreResult<u64> {
    actor.require_guardian()?;
    let (course, line, result) = one_id(&input)?;
    requirement_owner(pool, actor, &input.requirement_id).await?;
    let n = sqlx::query(DELETE_LINK_SQL)
        .bind(&input.requirement_id)
        .bind(&actor.household_id)
        .bind(&course)
        .bind(&line)
        .bind(&result)
        .execute(pool)
        .await?
        .rows_affected();
    if n > 0 {
        audit::record(pool, Some(actor), "college.unlink", &input.requirement_id, serde_json::json!({})).await?;
    }
    Ok(n)
}

/// The household's links to courses, with the row and its target, for the "Counts toward" chips.
const COURSE_LINKS_SQL: &str =
    "SELECT l.course_id, t.student_id, l.requirement_id, t.name AS target, r.kind, r.area, r.lab, r.label
     FROM college_link l JOIN college_requirement r ON r.id=l.requirement_id JOIN college_target t ON t.id=r.target_id
     WHERE l.household_id=$1 AND t.household_id=$1 AND l.course_id IS NOT NULL
     ORDER BY l.course_id, t.student_id, t.position, r.position, l.id";

#[derive(sqlx::FromRow)]
struct CourseLinkRow {
    course_id: String,
    student_id: String,
    requirement_id: String,
    target: String,
    kind: String,
    area: Option<String>,
    lab: bool,
    label: String,
}

/// One "Counts toward" link from a requirement row to a course (COLLEGE_PREP §4.5): the course, the
/// target's child, the row, and the chip's words ("<target> · <row>").
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CourseLink {
    pub course_id: String,
    pub student_id: String,
    pub requirement_id: String,
    /// The target's college name.
    pub target: String,
    /// The row's name: the area's label, "Lab science" or the course name as typed.
    pub row: String,
}

/// `college.courseLinks`: every link from a requirement row to a course in the household, with its
/// child, target and row, for the chips on course lists (guardians only).
pub async fn course_links(pool: &Pool, actor: &Actor) -> CoreResult<Vec<CourseLink>> {
    actor.require_guardian()?;
    let rows: Vec<CourseLinkRow> = sqlx::query_as(COURSE_LINKS_SQL).bind(&actor.household_id).fetch_all(pool).await?;
    Ok(rows
        .into_iter()
        .map(|r| CourseLink {
            row: gaps::label_of(&r.kind, r.area.as_deref(), r.lab, &r.label),
            course_id: r.course_id,
            student_id: r.student_id,
            requirement_id: r.requirement_id,
            target: r.target,
        })
        .collect())
}

/// The child's transcript lines as the gap view reads them (COLLEGE_PREP §4.3).
const GAP_LINES_SQL: &str = "SELECT id, title, school_year, area, credits, completed, is_lab, course_id, counts_for_hs
     FROM transcript_entry WHERE student_id=$1 AND household_id=$2 ORDER BY school_year, title, id";
/// The links on the child's targets, with a linked course's title.
const GAP_LINKS_SQL: &str = "SELECT l.requirement_id, l.course_id, c.title AS course_title, l.transcript_entry_id,
     l.external_result_id FROM college_link l JOIN college_requirement r ON r.id=l.requirement_id
     JOIN college_target t ON t.id=r.target_id LEFT JOIN course c ON c.id=l.course_id
     WHERE t.student_id=$1 AND t.household_id=$2 ORDER BY r.position, l.id";

/// What `college.gaps` returns: the gap view of each of the child's targets, in order.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GapView {
    pub targets: Vec<gaps::TargetGaps>,
}

/// `college.gaps`: reads the child's lines, targets, links and results (id, test name and date;
/// never a score) and runs [`gaps::gaps`] for each target.
pub async fn gap_view(pool: &Pool, actor: &Actor, student_id: &str, today: NaiveDate) -> CoreResult<GapView> {
    let listing = list(pool, actor, student_id).await?;
    let hh = &actor.household_id;
    let lines: Vec<gaps::LineFact> = sqlx::query_as(GAP_LINES_SQL).bind(student_id).bind(hh).fetch_all(pool).await?;
    let links: Vec<gaps::LinkFact> = sqlx::query_as(GAP_LINKS_SQL).bind(student_id).bind(hh).fetch_all(pool).await?;
    let targets = listing.targets.iter().map(|t| gaps::gaps(&lines, &links, &listing.results, t, today)).collect();
    Ok(GapView { targets })
}

#[cfg(test)]
mod tests;
