//! Subjects (mapped to a jurisdiction's compliance subjects) and courses with their grading
//! scheme and enrollments.

pub mod areas;

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::json;

use crate::auth::Actor;
use crate::db::Pool;
use crate::ids::new_id;
use crate::time::now_iso;
use crate::{CoreError, CoreResult, audit};

pub const SCHEMES: [&str; 5] = ["weighted", "points", "letter", "mastery4", "complete"];

/// A course's or transcript line's level (COLLEGE_PREP §3.1): the guardian's choice, never inferred
/// from a title.
pub const LEVELS: [&str; 6] = ["standard", "honors", "ap", "ib", "college", "other"];

/// Character limits of the record texts (COLLEGE_PREP §3.1, §3.2).
pub const DESCRIPTION_MAX: usize = 4_000;
pub const SYLLABUS_MAX: usize = 20_000;
pub const MATERIALS_MAX: usize = 4_000;

/// A field that may be left out (`None`, keep the stored value), sent as null (`Some(None)`, clear
/// it) or set (`Some(Some(v))`).
pub(crate) fn present<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}

/// Refuses a level outside [`LEVELS`].
pub(crate) fn check_level(level: Option<&str>) -> CoreResult<()> {
    match level {
        Some(l) if !LEVELS.contains(&l) => Err(CoreError::invalid("level", "Unknown level")),
        _ => Ok(()),
    }
}

/// Refuses a description, syllabus or materials text over its limit (counted in characters).
pub(crate) fn check_texts(
    description: Option<&str>,
    syllabus: Option<&str>,
    materials: Option<&str>,
) -> CoreResult<()> {
    for (field, text, max) in [
        ("description", description, DESCRIPTION_MAX),
        ("syllabus", syllabus, SYLLABUS_MAX),
        ("materials", materials, MATERIALS_MAX),
    ] {
        if text.is_some_and(|t| t.chars().count() > max) {
            return Err(CoreError::invalid(field, format!("Keep this under {max} characters")));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Subject {
    pub id: String,
    pub household_id: String,
    pub name: String,
    pub compliance_subjects_json: String,
    /// One of `areas::AREAS`, set by the guardian; `None` until then (COLLEGE_PREP §2.1).
    pub area: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CourseRow {
    pub id: String,
    pub household_id: String,
    pub subject_id: Option<String>,
    pub title: String,
    pub grade_band: Option<String>,
    pub grading_scheme: String,
    pub weights_json: String,
    pub textbook_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    /// The R31 college-prep tag (COLLEGE_PREP §4.5).
    pub college_prep: bool,
    /// One of [`LEVELS`], or none.
    pub level: Option<String>,
}

/// A course with its record texts (COLLEGE_PREP §3.2), for the course dialog only: list rows never
/// carry the three texts.
#[derive(Debug, Clone, Serialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CourseRecord {
    #[serde(flatten)]
    #[sqlx(flatten)]
    pub row: CourseRow,
    pub description: String,
    pub syllabus: String,
    pub materials: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Course {
    #[serde(flatten)]
    pub row: CourseRow,
    pub weights: BTreeMap<String, f64>,
    pub student_ids: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubjectInput {
    pub name: String,
    #[serde(default)]
    pub compliance_subjects: Vec<String>,
    /// An area key from `areas::AREAS`, or `None` for no area. The whole subject is sent on update,
    /// so an absent area means "No area".
    #[serde(default)]
    pub area: Option<String>,
}

fn validate_subject(s: &SubjectInput) -> CoreResult<()> {
    if s.name.trim().is_empty() {
        return Err(CoreError::invalid("name", "Name is required"));
    }
    if let Some(a) = &s.area
        && !areas::is_area(a)
    {
        return Err(CoreError::invalid("area", "Unknown area"));
    }
    Ok(())
}

/// Portable SQL (ADR-178).
pub(crate) const SUBJECT_INSERT_SQL: &str =
    "INSERT INTO subject (id,household_id,name,compliance_subjects_json,area) VALUES ($1,$2,$3,$4,$5)";
pub(crate) const SUBJECT_UPDATE_SQL: &str =
    "UPDATE subject SET name=$1, compliance_subjects_json=$2, area=$3 WHERE id=$4 AND household_id=$5";

pub async fn create_subject(pool: &Pool, actor: &Actor, s: SubjectInput) -> CoreResult<Subject> {
    validate_subject(&s)?;
    let id = new_id();
    sqlx::query(SUBJECT_INSERT_SQL)
        .bind(&id)
        .bind(&actor.household_id)
        .bind(s.name.trim())
        .bind(json!(s.compliance_subjects).to_string())
        .bind(&s.area)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "subject.create", &id, json!({})).await?;
    get_subject(pool, &actor.household_id, &id).await
}

pub async fn update_subject(pool: &Pool, actor: &Actor, id: &str, s: SubjectInput) -> CoreResult<Subject> {
    get_subject(pool, &actor.household_id, id).await?;
    validate_subject(&s)?;
    sqlx::query(SUBJECT_UPDATE_SQL)
        .bind(s.name.trim())
        .bind(json!(s.compliance_subjects).to_string())
        .bind(&s.area)
        .bind(id)
        .bind(&actor.household_id)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "subject.update", id, json!({})).await?;
    get_subject(pool, &actor.household_id, id).await
}

pub async fn get_subject(pool: &Pool, household_id: &str, id: &str) -> CoreResult<Subject> {
    sqlx::query_as("SELECT * FROM subject WHERE id=$1 AND household_id=$2")
        .bind(id)
        .bind(household_id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("subject"))
}

pub async fn list_subjects(pool: &Pool, household_id: &str) -> CoreResult<Vec<Subject>> {
    Ok(sqlx::query_as("SELECT * FROM subject WHERE household_id=$1 ORDER BY name")
        .bind(household_id)
        .fetch_all(pool)
        .await?)
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseInput {
    pub title: String,
    pub subject_id: Option<String>,
    pub grade_band: Option<String>,
    pub grading_scheme: String,
    #[serde(default)]
    pub weights: BTreeMap<String, f64>,
    pub textbook_id: Option<String>,
    #[serde(default)]
    pub student_ids: Vec<String>,
    /// The record fields: on create an absent field takes the column default; on update it keeps
    /// the stored value (COLLEGE_PREP §3.2).
    #[serde(default)]
    pub college_prep: Option<bool>,
    /// Null clears the level.
    #[serde(default, deserialize_with = "present")]
    pub level: Option<Option<String>>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub syllabus: Option<String>,
    #[serde(default)]
    pub materials: Option<String>,
}

fn validate(c: &CourseInput) -> CoreResult<()> {
    if c.title.trim().is_empty() {
        return Err(CoreError::invalid("title", "Title is required"));
    }
    check_level(c.level.as_ref().and_then(|l| l.as_deref()))?;
    check_texts(c.description.as_deref(), c.syllabus.as_deref(), c.materials.as_deref())?;
    if !SCHEMES.contains(&c.grading_scheme.as_str()) {
        return Err(CoreError::invalid("gradingScheme", "Unknown grading scheme"));
    }
    if c.grading_scheme == "weighted" {
        if c.weights.is_empty() || c.weights.values().any(|w| *w < 0.0) {
            return Err(CoreError::invalid("weights", "Add category weights for a weighted course"));
        }
        let sum: f64 = c.weights.values().sum();
        if (sum - 100.0).abs() > 0.001 {
            return Err(CoreError::invalid("weights", format!("Weights must add up to 100 (now {sum})")));
        }
    }
    Ok(())
}

async fn check_refs(pool: &Pool, household_id: &str, c: &CourseInput) -> CoreResult<()> {
    if let Some(s) = &c.subject_id {
        get_subject(pool, household_id, s).await.map_err(|_| CoreError::invalid("subjectId", "Unknown subject"))?;
    }
    for sid in &c.student_ids {
        crate::students::get(pool, sid)
            .await
            .ok()
            .filter(|s| s.household_id == household_id)
            .ok_or_else(|| CoreError::invalid("studentIds", "Unknown student"))?;
    }
    Ok(())
}

/// Portable SQL (ADR-178): runs unchanged on SQLite and, with `$n` placeholders, on Postgres.
pub(crate) const ENROLL_SQL: &str =
    "INSERT INTO enrollment (course_id, student_id) VALUES (?,?) ON CONFLICT DO NOTHING";

pub async fn set_enrollment(pool: &Pool, course_id: &str, student_ids: &[String]) -> CoreResult<()> {
    sqlx::query("DELETE FROM enrollment WHERE course_id=?").bind(course_id).execute(pool).await?;
    for sid in student_ids {
        sqlx::query(ENROLL_SQL).bind(course_id).bind(sid).execute(pool).await?;
    }
    Ok(())
}

pub async fn create(pool: &Pool, actor: &Actor, c: CourseInput) -> CoreResult<Course> {
    validate(&c)?;
    check_refs(pool, &actor.household_id, &c).await?;
    let id = new_id();
    let now = now_iso();
    sqlx::query(COURSE_INSERT_SQL)
        .bind(&id)
        .bind(&actor.household_id)
        .bind(&c.subject_id)
        .bind(c.title.trim())
        .bind(&c.grade_band)
        .bind(&c.grading_scheme)
        .bind(json!(c.weights).to_string())
        .bind(&c.textbook_id)
        .bind(&now)
        .bind(&now)
        .bind(i64::from(c.college_prep.unwrap_or(false)))
        .bind(c.level.clone().flatten())
        .bind(c.description.as_deref().unwrap_or(""))
        .bind(c.syllabus.as_deref().unwrap_or(""))
        .bind(c.materials.as_deref().unwrap_or(""))
        .execute(pool)
        .await?;
    set_enrollment(pool, &id, &c.student_ids).await?;
    audit::record(pool, Some(actor), "course.create", &id, json!({ "title": c.title })).await?;
    find(pool, &actor.household_id, &id).await
}

pub async fn update(pool: &Pool, actor: &Actor, id: &str, c: CourseInput) -> CoreResult<Course> {
    let stored = record(pool, &actor.household_id, id).await?;
    validate(&c)?;
    check_refs(pool, &actor.household_id, &c).await?;
    sqlx::query(COURSE_UPDATE_SQL)
        .bind(&c.subject_id)
        .bind(c.title.trim())
        .bind(&c.grade_band)
        .bind(&c.grading_scheme)
        .bind(json!(c.weights).to_string())
        .bind(&c.textbook_id)
        .bind(now_iso())
        .bind(i64::from(c.college_prep.unwrap_or(stored.row.college_prep)))
        .bind(c.level.clone().unwrap_or(stored.row.level))
        .bind(c.description.unwrap_or(stored.description))
        .bind(c.syllabus.unwrap_or(stored.syllabus))
        .bind(c.materials.unwrap_or(stored.materials))
        .bind(id)
        .bind(&actor.household_id)
        .execute(pool)
        .await?;
    set_enrollment(pool, id, &c.student_ids).await?;
    audit::record(pool, Some(actor), "course.update", id, json!({})).await?;
    find(pool, &actor.household_id, id).await
}

pub async fn enroll(pool: &Pool, actor: &Actor, id: &str, student_ids: &[String]) -> CoreResult<Course> {
    let c = find(pool, &actor.household_id, id).await?;
    let input = CourseInput { student_ids: student_ids.to_vec(), ..Default::default() };
    check_refs(pool, &actor.household_id, &input).await?;
    set_enrollment(pool, &c.row.id, student_ids).await?;
    audit::record(pool, Some(actor), "course.enroll", id, json!({ "studentIds": student_ids })).await?;
    find(pool, &actor.household_id, id).await
}

/// Portable SQL (ADR-178).
pub(crate) const COURSE_INSERT_SQL: &str = "INSERT INTO course (id,household_id,subject_id,title,grade_band,grading_scheme,weights_json,textbook_id,created_at,updated_at,college_prep,level,description,syllabus,materials)
     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15)";
pub(crate) const COURSE_UPDATE_SQL: &str = "UPDATE course SET subject_id=$1, title=$2, grade_band=$3, grading_scheme=$4, weights_json=$5, textbook_id=$6, updated_at=$7,
     college_prep=$8, level=$9, description=$10, syllabus=$11, materials=$12 WHERE id=$13 AND household_id=$14";
const COURSE_RECORD_SQL: &str = "SELECT * FROM course WHERE id=$1 AND household_id=$2";

async fn record(pool: &Pool, household_id: &str, id: &str) -> CoreResult<CourseRecord> {
    sqlx::query_as(COURSE_RECORD_SQL)
        .bind(id)
        .bind(household_id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("course"))
}

/// A course with its description, syllabus and materials, for the course dialog (`course.get`,
/// guardians only; COLLEGE_PREP §3.2).
pub async fn get(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<CourseRecord> {
    actor.require_guardian()?;
    record(pool, &actor.household_id, id).await
}

/// A course of the household as list rows carry it: the row, its weights and enrollments, no
/// record texts.
pub async fn find(pool: &Pool, household_id: &str, id: &str) -> CoreResult<Course> {
    let row: CourseRow = sqlx::query_as("SELECT * FROM course WHERE id=$1 AND household_id=$2")
        .bind(id)
        .bind(household_id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("course"))?;
    let student_ids = sqlx::query_scalar("SELECT student_id FROM enrollment WHERE course_id=? ORDER BY rowid")
        .bind(id)
        .fetch_all(pool)
        .await?;
    let weights = serde_json::from_str(&row.weights_json).unwrap_or_default();
    Ok(Course { row, weights, student_ids })
}

/// Courses of a household, optionally only those a student is enrolled in.
pub async fn list(pool: &Pool, household_id: &str, student_id: Option<&str>) -> CoreResult<Vec<Course>> {
    let ids: Vec<String> = match student_id {
        Some(s) => {
            sqlx::query_scalar(
                "SELECT c.id FROM course c JOIN enrollment e ON e.course_id=c.id WHERE c.household_id=? AND e.student_id=? ORDER BY c.title",
            )
            .bind(household_id)
            .bind(s)
            .fetch_all(pool)
            .await?
        }
        None => sqlx::query_scalar("SELECT id FROM course WHERE household_id=? ORDER BY title").bind(household_id).fetch_all(pool).await?,
    };
    let mut out = Vec::new();
    for id in ids {
        out.push(find(pool, household_id, &id).await?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    #[tokio::test]
    async fn courses_subjects_enrollment_and_weights() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let math = create_subject(
            &pool,
            &w.actor,
            SubjectInput { name: "Mathematics".into(), compliance_subjects: vec!["mathematics".into()], area: None },
        )
        .await
        .unwrap();
        let bad = CourseInput {
            title: "Math 5".into(),
            subject_id: Some(math.id.clone()),
            grading_scheme: "weighted".into(),
            weights: BTreeMap::from([("Test".into(), 40.0), ("Practice".into(), 30.0), ("Project".into(), 20.0)]),
            student_ids: vec![w.eli.clone()],
            ..Default::default()
        };
        assert!(matches!(create(&pool, &w.actor, bad.clone()).await, Err(CoreError::Invalid { .. })));
        let mut good = bad.clone();
        good.weights.insert("Project".into(), 30.0);
        let c = create(&pool, &w.actor, good).await.unwrap();
        assert_eq!(c.student_ids, vec![w.eli.clone()]);
        assert_eq!(c.weights.values().sum::<f64>(), 100.0);
        let c = enroll(&pool, &w.actor, &c.row.id, &[w.eli.clone(), w.june.clone()]).await.unwrap();
        assert_eq!(c.student_ids.len(), 2);
        assert_eq!(list(&pool, &w.actor.household_id, Some(&w.june)).await.unwrap().len(), 1);
        let unknown = CourseInput { title: "X".into(), grading_scheme: "vibes".into(), ..Default::default() };
        assert!(create(&pool, &w.actor, unknown).await.is_err());
    }

    /// COLLEGE_PREP §2.1: a subject's area is stored as picked, cleared with no area, and anything
    /// outside the ten keys is refused on create and on update without touching the stored row.
    #[tokio::test]
    async fn subject_area_round_trip_and_unknown_refused() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let plain =
            create_subject(&pool, &w.actor, SubjectInput { name: "Latin".into(), ..Default::default() }).await.unwrap();
        assert_eq!(plain.area, None, "no area unless the guardian picks one");
        let math = create_subject(
            &pool,
            &w.actor,
            SubjectInput {
                name: "Mathematics".into(),
                compliance_subjects: vec!["mathematics".into()],
                area: Some("mathematics".into()),
            },
        )
        .await
        .unwrap();
        assert_eq!(math.area.as_deref(), Some("mathematics"));
        assert_eq!(
            get_subject(&pool, &w.actor.household_id, &math.id).await.unwrap().area.as_deref(),
            Some("mathematics")
        );
        let json = serde_json::to_value(&math).unwrap();
        assert_eq!(json["area"], "mathematics");
        // Over the wire: camelCase input with an area.
        let input: SubjectInput =
            serde_json::from_value(serde_json::json!({ "name": "Mathematics", "area": "science" })).unwrap();
        let moved = update_subject(&pool, &w.actor, &math.id, input).await.unwrap();
        assert_eq!(moved.area.as_deref(), Some("science"));
        // Refused: unknown keys, labels instead of keys, and the empty string.
        for bad in ["math", "Math", "history", "", "ncaa_core"] {
            let r = create_subject(
                &pool,
                &w.actor,
                SubjectInput { name: "X".into(), area: Some(bad.into()), ..Default::default() },
            )
            .await;
            assert!(matches!(r, Err(CoreError::Invalid { ref field, .. }) if field == "area"), "{bad}: {r:?}");
            let r = update_subject(
                &pool,
                &w.actor,
                &math.id,
                SubjectInput { name: "Mathematics".into(), area: Some(bad.into()), ..Default::default() },
            )
            .await;
            assert!(matches!(r, Err(CoreError::Invalid { ref field, .. }) if field == "area"), "{bad}: {r:?}");
        }
        assert_eq!(list_subjects(&pool, &w.actor.household_id).await.unwrap().len(), 2, "nothing created");
        assert_eq!(get_subject(&pool, &w.actor.household_id, &math.id).await.unwrap().area.as_deref(), Some("science"));
        // The database refuses an unknown key too.
        let raw = sqlx::query("UPDATE subject SET area='math' WHERE id=$1").bind(&math.id).execute(&pool).await;
        assert!(raw.is_err(), "the CHECK constraint holds");
        // Clearing: the whole subject is sent, so no area means none.
        let cleared = update_subject(
            &pool,
            &w.actor,
            &math.id,
            SubjectInput { name: "Mathematics".into(), compliance_subjects: vec!["mathematics".into()], area: None },
        )
        .await
        .unwrap();
        assert_eq!(cleared.area, None);
        assert_eq!(cleared.compliance_subjects_json, r#"["mathematics"]"#);
    }

    /// COLLEGE_PREP §3.2: a course's level (fixed vocabulary), college-prep tag and record texts
    /// round-trip; list rows carry the tag and level but never the three texts, which only
    /// `get` returns; an update that leaves them out keeps them; the limits are 4,000 / 20,000 /
    /// 4,000 characters.
    #[tokio::test]
    async fn course_record_fields_round_trip_and_limits() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let plain = create(
            &pool,
            &w.actor,
            CourseInput { title: "Art".into(), grading_scheme: "complete".into(), ..Default::default() },
        )
        .await
        .unwrap();
        assert!(!plain.row.college_prep);
        assert_eq!(plain.row.level, None);
        let texts = |r: &CourseRecord| (r.description.clone(), r.syllabus.clone(), r.materials.clone());
        assert_eq!(texts(&get(&pool, &w.actor, &plain.row.id).await.unwrap()), Default::default());

        let input: CourseInput = serde_json::from_value(serde_json::json!({
            "title": "Chemistry", "gradingScheme": "points", "studentIds": [w.eli],
            "collegePrep": true, "level": "ap",
            "description": "Atoms to reactions.", "syllabus": "Unit 1\nUnit 2", "materials": "Zumdahl\nGoggles",
        }))
        .unwrap();
        let chem = create(&pool, &w.actor, input).await.unwrap();
        assert!(chem.row.college_prep);
        assert_eq!(chem.row.level.as_deref(), Some("ap"));
        let rec = get(&pool, &w.actor, &chem.row.id).await.unwrap();
        assert_eq!(rec.row, chem.row);
        assert_eq!(texts(&rec), ("Atoms to reactions.".into(), "Unit 1\nUnit 2".into(), "Zumdahl\nGoggles".into()));
        let json = serde_json::to_value(&rec).unwrap();
        assert_eq!((json["collegePrep"].clone(), json["level"].clone()), (true.into(), "ap".into()));
        assert_eq!(json["syllabus"], "Unit 1\nUnit 2");

        // List rows (Today, Gradebook, Lessons, the student portal) carry no long texts.
        let rows = list(&pool, &w.actor.household_id, None).await.unwrap();
        assert_eq!(rows.len(), 2);
        for row in &rows {
            let v = serde_json::to_value(row).unwrap();
            for key in ["description", "syllabus", "materials"] {
                assert!(v.get(key).is_none(), "{key} in a list row: {v}");
            }
            assert!(v.get("collegePrep").is_some() && v.get("level").is_some(), "{v}");
        }
        assert!(!serde_json::to_string(&rows).unwrap().contains("Atoms to reactions"));

        // An update that sends none of the record fields keeps them all.
        let keep: CourseInput = serde_json::from_value(serde_json::json!({
            "title": "Chemistry I", "gradingScheme": "points", "studentIds": [w.eli],
        }))
        .unwrap();
        let kept = update(&pool, &w.actor, &chem.row.id, keep).await.unwrap();
        assert_eq!(kept.row.title, "Chemistry I");
        assert!(kept.row.college_prep);
        assert_eq!(kept.row.level.as_deref(), Some("ap"));
        assert_eq!(texts(&get(&pool, &w.actor, &chem.row.id).await.unwrap()), texts(&rec));
        // Null clears the level; sent fields replace; the rest stay.
        let change: CourseInput = serde_json::from_value(serde_json::json!({
            "title": "Chemistry I", "gradingScheme": "points", "studentIds": [w.eli],
            "level": null, "collegePrep": false, "syllabus": "",
        }))
        .unwrap();
        let changed = update(&pool, &w.actor, &chem.row.id, change).await.unwrap();
        assert_eq!((changed.row.level, changed.row.college_prep), (None, false));
        let rec = get(&pool, &w.actor, &chem.row.id).await.unwrap();
        assert_eq!(texts(&rec), ("Atoms to reactions.".into(), String::new(), "Zumdahl\nGoggles".into()));

        // The level vocabulary, on create and update; nothing is written when refused.
        for l in LEVELS {
            let c = CourseInput { level: Some(Some(l.into())), ..plain_input() };
            assert_eq!(update(&pool, &w.actor, &plain.row.id, c).await.unwrap().row.level.as_deref(), Some(l));
        }
        for bad in ["AP", "Honors", "honours", "weighted", ""] {
            let c = CourseInput { level: Some(Some(bad.into())), ..plain_input() };
            let r = create(&pool, &w.actor, c.clone()).await;
            assert!(matches!(r, Err(CoreError::Invalid { ref field, .. }) if field == "level"), "{bad}: {r:?}");
            let r = update(&pool, &w.actor, &plain.row.id, c).await;
            assert!(matches!(r, Err(CoreError::Invalid { ref field, .. }) if field == "level"), "{bad}: {r:?}");
        }
        let raw = sqlx::query("UPDATE course SET level='AP' WHERE id=$1").bind(&plain.row.id).execute(&pool).await;
        assert!(raw.is_err(), "the CHECK constraint holds");

        // Limits, in characters.
        let at = |n: usize| "ü".repeat(n);
        let full = CourseInput {
            description: Some(at(DESCRIPTION_MAX)),
            syllabus: Some(at(SYLLABUS_MAX)),
            materials: Some(at(MATERIALS_MAX)),
            ..plain_input()
        };
        assert_eq!((DESCRIPTION_MAX, SYLLABUS_MAX, MATERIALS_MAX), (4_000, 20_000, 4_000));
        update(&pool, &w.actor, &plain.row.id, full).await.unwrap();
        let before = get(&pool, &w.actor, &plain.row.id).await.unwrap();
        assert_eq!(before.syllabus.chars().count(), 20_000);
        for (field, c) in [
            ("description", CourseInput { description: Some(at(4_001)), ..plain_input() }),
            ("syllabus", CourseInput { syllabus: Some(at(20_001)), ..plain_input() }),
            ("materials", CourseInput { materials: Some(at(4_001)), ..plain_input() }),
        ] {
            let r = create(&pool, &w.actor, c.clone()).await;
            assert!(matches!(r, Err(CoreError::Invalid { field: ref f, .. }) if f == field), "{field}: {r:?}");
            let r = update(&pool, &w.actor, &plain.row.id, c).await;
            assert!(matches!(r, Err(CoreError::Invalid { field: ref f, .. }) if f == field), "{field}: {r:?}");
        }
        assert_eq!(get(&pool, &w.actor, &plain.row.id).await.unwrap(), before, "nothing written");
        assert_eq!(list(&pool, &w.actor.household_id, None).await.unwrap().len(), 2, "nothing created");

        // `get` is the guardian's; another household's course is not found.
        for role in [crate::auth::Role::Coteacher, crate::auth::Role::Student] {
            let a = Actor { role, student_id: Some(w.eli.clone()), ..w.actor.clone() };
            assert!(matches!(get(&pool, &a, &chem.row.id).await, Err(CoreError::Forbidden(_))), "{role:?}");
        }
        let (_, other) = crate::testutil::guardian(&pool).await;
        assert!(matches!(get(&pool, &other, &chem.row.id).await, Err(CoreError::NotFound(_))));
    }

    fn plain_input() -> CourseInput {
        CourseInput { title: "Art".into(), grading_scheme: "complete".into(), ..Default::default() }
    }
}
