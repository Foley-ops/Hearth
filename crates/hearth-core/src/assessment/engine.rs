//! Fixed-form and branching delivery. A guardian assigns an installed pack to a student; the
//! student answers one section at a time in the portal. Multiple choice and numeric items score
//! themselves; short text, uploads and read-alouds wait for the parent. When every item in the
//! section has points, the section's `pass_if` picks the next section (or stops).

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::pack::{AssessmentPack, Item, ItemType, PackStatus, STOP};
use crate::auth::Actor;
use crate::db::Pool;
use crate::ids::new_id;
use crate::time::now_iso;
use crate::{CoreError, CoreResult, audit, students};

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    pub id: String,
    pub pack_id: String,
    pub version: String,
    pub title: String,
    pub subject: String,
    pub status: PackStatus,
    pub notice: Option<String>,
    pub grade_band: Vec<String>,
    pub sections: usize,
    pub items: usize,
    pub authors: Vec<String>,
}

#[derive(sqlx::FromRow)]
struct AssessmentRow {
    id: String,
    pack_json: String,
}

fn installed(id: String, p: &AssessmentPack) -> Installed {
    Installed {
        id,
        pack_id: p.id.clone(),
        version: p.version.clone(),
        title: p.title.clone(),
        subject: p.subject.clone(),
        status: p.status,
        notice: p.notice.clone(),
        grade_band: p.grade_band.clone(),
        sections: p.sections.len(),
        items: p.sections.iter().map(|s| s.items.len()).sum(),
        authors: p
            .authors
            .iter()
            .map(|a| match &a.credentials {
                Some(c) => format!("{}, {c}", a.name),
                None => a.name.clone(),
            })
            .collect(),
    }
}

fn status_str(s: PackStatus) -> &'static str {
    match s {
        PackStatus::Published => "published",
        PackStatus::Demo => "demo",
        PackStatus::Draft => "draft",
    }
}

/// Install (or upgrade in place) a validated pack for the household.
pub async fn install(
    pool: &Pool,
    actor: &Actor,
    pack: &AssessmentPack,
    source_pack_id: Option<&str>,
) -> CoreResult<Installed> {
    actor.require_guardian()?;
    super::pack::check(pack).map_err(|e| CoreError::invalid("pack", e.join("; ")))?;
    let existing: Option<(String, Option<String>, Option<String>)> =
        sqlx::query_as("SELECT id, source_pack_id, detached_from FROM assessment WHERE household_id=? AND pack_id=?")
            .bind(&actor.household_id)
            .bind(&pack.id)
            .fetch_optional(pool)
            .await?;
    // Plugin API v1 §4: a pack never overwrites another pack's assessment or one the guardian added.
    // The pack it was detached from (its uninstall kept a taken assessment) may take it back.
    if let Some((_, owner, detached)) = &existing
        && owner.as_deref() != source_pack_id
        && !(owner.is_none() && source_pack_id.is_some() && detached.as_deref() == source_pack_id)
    {
        return Err(CoreError::invalid(
            "pack",
            format!("The assessment {} is already installed from somewhere else; uninstall that first", pack.id),
        ));
    }
    let id = existing.map(|(id, _, _)| id).unwrap_or_else(new_id);
    let mut tx = pool.begin().await?;
    sqlx::query(
        "INSERT INTO assessment (id, household_id, pack_id, version, title, subject, status, pack_json, source_pack_id, installed_at)
         VALUES (?,?,?,?,?,?,?,?,?,?)
         ON CONFLICT(id) DO UPDATE SET version=excluded.version, title=excluded.title, subject=excluded.subject,
           status=excluded.status, pack_json=excluded.pack_json, source_pack_id=excluded.source_pack_id, detached_from=NULL",
    )
    .bind(&id)
    .bind(&actor.household_id)
    .bind(&pack.id)
    .bind(&pack.version)
    .bind(&pack.title)
    .bind(&pack.subject)
    .bind(status_str(pack.status))
    .bind(serde_json::to_string(pack).map_err(|e| CoreError::Internal(e.to_string()))?)
    .bind(source_pack_id)
    .bind(now_iso())
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM assessment_item WHERE assessment_id=?").bind(&id).execute(&mut *tx).await?;
    let mut pos = 0i64;
    for s in &pack.sections {
        for it in &s.items {
            sqlx::query(
                "INSERT INTO assessment_item (assessment_id, section_id, item_id, position, kind, points, skills_json) VALUES (?,?,?,?,?,?,?)",
            )
            .bind(&id)
            .bind(&s.id)
            .bind(&it.id)
            .bind(pos)
            .bind(json!(it.kind).as_str().unwrap_or_default().to_string())
            .bind(i64::from(it.points))
            .bind(json!(it.skills).to_string())
            .execute(&mut *tx)
            .await?;
            pos += 1;
        }
    }
    tx.commit().await?;
    audit::record(pool, Some(actor), "assessment.install", &id, json!({ "packId": pack.id })).await?;
    Ok(installed(id, pack))
}

/// On content-pack uninstall: drop its assessments nobody has taken; keep (and detach) ones with
/// attempts, because those are a student's records.
pub async fn remove_from_source(pool: &Pool, household_id: &str, source_pack_id: &str) -> CoreResult<()> {
    sqlx::query(
        "DELETE FROM assessment_item WHERE assessment_id IN (SELECT id FROM assessment WHERE household_id=? AND source_pack_id=?
           AND id NOT IN (SELECT assessment_id FROM assessment_attempt))",
    )
    .bind(household_id)
    .bind(source_pack_id)
    .execute(pool)
    .await?;
    sqlx::query(
        "DELETE FROM assessment WHERE household_id=? AND source_pack_id=? AND id NOT IN (SELECT assessment_id FROM assessment_attempt)",
    )
    .bind(household_id)
    .bind(source_pack_id)
    .execute(pool)
    .await?;
    sqlx::query("UPDATE assessment SET detached_from=source_pack_id, source_pack_id=NULL WHERE household_id=? AND source_pack_id=?")
        .bind(household_id)
        .bind(source_pack_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Installed assessments to give (a disabled content pack hides its own).
pub async fn list(pool: &Pool, actor: &Actor) -> CoreResult<Vec<Installed>> {
    actor.require_adult()?;
    let rows: Vec<AssessmentRow> = sqlx::query_as(
        "SELECT id, pack_json FROM assessment WHERE household_id=?
             AND (source_pack_id IS NULL OR source_pack_id IN
                  (SELECT plugin_id FROM active_install i WHERE i.household_id = assessment.household_id)) ORDER BY title",
    )
    .bind(&actor.household_id)
    .fetch_all(pool)
    .await?;
    rows.into_iter().map(|r| Ok(installed(r.id, &parse_pack(&r.pack_json)?))).collect()
}

fn parse_pack(s: &str) -> CoreResult<AssessmentPack> {
    serde_json::from_str(s).map_err(|e| CoreError::Internal(format!("stored pack: {e}")))
}

pub(crate) async fn load_pack(pool: &Pool, household_id: &str, id: &str) -> CoreResult<AssessmentPack> {
    let json: Option<String> = sqlx::query_scalar("SELECT pack_json FROM assessment WHERE id=? AND household_id=?")
        .bind(id)
        .bind(household_id)
        .fetch_optional(pool)
        .await?;
    parse_pack(&json.ok_or_else(|| CoreError::not_found("assessment"))?)
}

/// One finished section on an attempt's path.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SectionResult {
    pub section: String,
    pub passed: bool,
    pub correct: u32,
    pub of: u32,
    pub earned: f64,
    pub possible: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AttemptView {
    pub id: String,
    pub assessment_id: String,
    pub title: String,
    pub student_id: String,
    pub status: String,
    pub current_section: Option<String>,
    pub path: Vec<SectionResult>,
    pub demo: bool,
    pub notice: Option<String>,
    pub started_at: String,
    pub finished_at: Option<String>,
    /// Adaptive (IRT) delivery: one item at a time until the estimate is precise enough.
    pub adaptive: bool,
    /// Adaptive attempts: `{ theta, se, items }`.
    pub ability: Option<Value>,
    /// The pack's subject.
    pub subject: String,
    /// The student portal may offer "Hear it" while she takes it: not on a reading or ELA check,
    /// whose questions would be read to her (S352, ADR-152).
    pub read_aloud: bool,
}

/// Whether read-aloud stays on during an assessment of `subject`: off for reading and ELA.
pub fn read_aloud_allowed(subject: &str) -> bool {
    let s = subject.trim().to_lowercase().replace(['_', '-', '/', '&', ','], " ");
    let words: Vec<&str> = s.split_whitespace().collect();
    let reading = ["reading", "ela", "english", "phonics", "literacy"];
    !(words.iter().any(|w| reading.contains(w)) || s.contains("language arts"))
}

/// `current_section` of an adaptive attempt.
pub const ADAPTIVE: &str = "adaptive";

#[derive(sqlx::FromRow)]
pub(crate) struct AttemptRow {
    pub id: String,
    pub assessment_id: String,
    pub student_id: String,
    pub status: String,
    pub current_section: Option<String>,
    pub path_json: String,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub ability_json: Option<String>,
}

impl AttemptRow {
    pub(crate) fn path(&self) -> Vec<SectionResult> {
        serde_json::from_str(&self.path_json).unwrap_or_default()
    }
    fn view(&self, pack: &AssessmentPack) -> AttemptView {
        AttemptView {
            id: self.id.clone(),
            assessment_id: self.assessment_id.clone(),
            title: pack.title.clone(),
            student_id: self.student_id.clone(),
            status: self.status.clone(),
            current_section: self.current_section.clone(),
            path: self.path(),
            demo: pack.status == PackStatus::Demo,
            notice: pack.notice.clone(),
            started_at: self.started_at.clone(),
            finished_at: self.finished_at.clone(),
            adaptive: self.current_section.as_deref() == Some(ADAPTIVE) || self.ability_json.is_some(),
            ability: self.ability_json.as_deref().and_then(|a| serde_json::from_str(a).ok()),
            subject: pack.subject.clone(),
            read_aloud: read_aloud_allowed(&pack.subject),
        }
    }
}

const ATTEMPT_COLS: &str =
    "id, assessment_id, student_id, status, current_section, path_json, started_at, finished_at, ability_json";

/// The attempt, if the actor may see it: adults in the household, or the student it belongs to.
pub(crate) async fn get_attempt(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<AttemptRow> {
    let row: AttemptRow = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ATTEMPT_COLS} FROM assessment_attempt WHERE id=? AND household_id=?"
    )))
    .bind(id)
    .bind(&actor.household_id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| CoreError::not_found("attempt"))?;
    if actor.is_student() && actor.student_id.as_deref() != Some(row.student_id.as_str()) {
        return Err(CoreError::forbidden("this assessment belongs to another student"));
    }
    Ok(row)
}

pub async fn assign(pool: &Pool, actor: &Actor, assessment_id: &str, student_id: &str) -> CoreResult<AttemptView> {
    actor.require_adult()?;
    students::get_in(pool, actor, student_id).await?;
    let pack = load_pack(pool, &actor.household_id, assessment_id).await?;
    let id = new_id();
    sqlx::query(
        "INSERT INTO assessment_attempt (id, household_id, assessment_id, student_id, status, current_section, assigned_by, started_at)
         VALUES (?,?,?,?,'in_progress',?,?,?)",
    )
    .bind(&id)
    .bind(&actor.household_id)
    .bind(assessment_id)
    .bind(student_id)
    .bind(if pack.adaptive_enabled() { ADAPTIVE } else { pack.sections[0].id.as_str() })
    .bind(&actor.user_id)
    .bind(now_iso())
    .execute(pool)
    .await?;
    audit::record(pool, Some(actor), "assessment.assign", &id, json!({ "studentId": student_id })).await?;
    Ok(get_attempt(pool, actor, &id).await?.view(&pack))
}

/// Attempts, newest first. Students only ever get their own.
pub async fn attempts(pool: &Pool, actor: &Actor, student_id: Option<&str>) -> CoreResult<Vec<AttemptView>> {
    let student = if actor.is_student() { actor.student_id.as_deref() } else { student_id };
    let rows: Vec<AttemptRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {ATTEMPT_COLS} FROM assessment_attempt WHERE household_id=? AND (? IS NULL OR student_id=?)
         ORDER BY started_at DESC, id"
    )))
    .bind(&actor.household_id)
    .bind(student)
    .bind(student)
    .fetch_all(pool)
    .await?;
    let mut out = Vec::new();
    for r in rows {
        let pack = load_pack(pool, &actor.household_id, &r.assessment_id).await?;
        out.push(r.view(&pack));
    }
    Ok(out)
}

/// An item as the student sees it: no answer, tolerance or rubric.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ItemView {
    pub id: String,
    pub kind: ItemType,
    pub prompt: String,
    pub choices: Vec<String>,
    pub passage: Option<String>,
    pub answered: bool,
    pub response: Option<Value>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SectionView {
    pub id: String,
    pub title: Option<String>,
    pub number: usize,
    pub items: Vec<ItemView>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Delivery {
    pub attempt: AttemptView,
    /// The section to answer now; `None` when waiting for the parent or finished.
    pub section: Option<SectionView>,
}

#[derive(sqlx::FromRow)]
pub(crate) struct ResponseRow {
    pub item_id: String,
    pub section_id: String,
    pub response_json: String,
    pub points: Option<f64>,
    pub correct: Option<bool>,
}

pub(crate) async fn responses(pool: &Pool, attempt_id: &str) -> CoreResult<Vec<ResponseRow>> {
    Ok(sqlx::query_as(
        "SELECT item_id, section_id, response_json, points, correct FROM assessment_response WHERE attempt_id=?",
    )
    .bind(attempt_id)
    .fetch_all(pool)
    .await?)
}

async fn delivery(pool: &Pool, row: AttemptRow, pack: &AssessmentPack) -> CoreResult<Delivery> {
    let section = match (&row.status[..], &row.current_section) {
        ("in_progress", Some(sid)) if sid == ADAPTIVE => {
            let rs = responses(pool, &row.id).await?;
            next_adaptive(pack, &rs).map(|it| SectionView {
                id: ADAPTIVE.to_string(),
                title: None,
                number: rs.len() + 1,
                items: vec![ItemView {
                    id: it.id.clone(),
                    kind: it.kind,
                    prompt: it.prompt.clone(),
                    choices: it.choices.clone(),
                    passage: it.passage.clone(),
                    answered: false,
                    response: None,
                }],
            })
        }
        ("in_progress", Some(sid)) => {
            let rs = responses(pool, &row.id).await?;
            let (n, s) = pack
                .sections
                .iter()
                .enumerate()
                .find(|(_, s)| &s.id == sid)
                .ok_or_else(|| CoreError::Internal("attempt points at a missing section".into()))?;
            Some(SectionView {
                id: s.id.clone(),
                title: s.title.clone(),
                number: n + 1,
                items: s
                    .items
                    .iter()
                    .map(|it| {
                        let r = rs.iter().find(|r| r.item_id == it.id);
                        ItemView {
                            id: it.id.clone(),
                            kind: it.kind,
                            prompt: it.prompt.clone(),
                            choices: it.choices.clone(),
                            passage: it.passage.clone(),
                            answered: r.is_some(),
                            response: r.and_then(|r| serde_json::from_str(&r.response_json).ok()),
                        }
                    })
                    .collect(),
            })
        }
        _ => None,
    };
    Ok(Delivery { attempt: row.view(pack), section })
}

pub async fn current(pool: &Pool, actor: &Actor, attempt_id: &str) -> CoreResult<Delivery> {
    let row = get_attempt(pool, actor, attempt_id).await?;
    let pack = load_pack(pool, &actor.household_id, &row.assessment_id).await?;
    delivery(pool, row, &pack).await
}

/// Check a response's shape and, for self-scoring items, score it: (stored json, points, correct).
fn grade(it: &Item, r: &Value) -> CoreResult<(Value, Option<f64>, Option<bool>)> {
    let bad = |m: &str| CoreError::invalid("response", m);
    let full = f64::from(it.points);
    Ok(match it.kind {
        ItemType::MultipleChoice => {
            let c = r["choice"].as_u64().filter(|c| (*c as usize) < it.choices.len()).ok_or_else(|| bad("Pick one"))?;
            let ok = it.answer == Some(c as f64);
            (json!({ "choice": c }), Some(if ok { full } else { 0.0 }), Some(ok))
        }
        ItemType::Numeric => {
            let v = r["value"].as_f64().ok_or_else(|| bad("Enter a number"))?;
            let ok = it.answer.is_some_and(|a| (v - a).abs() <= it.tolerance.unwrap_or(0.0) + 1e-9);
            (json!({ "value": v }), Some(if ok { full } else { 0.0 }), Some(ok))
        }
        ItemType::ShortText => {
            let t =
                r["text"].as_str().map(str::trim).filter(|t| !t.is_empty()).ok_or_else(|| bad("Write an answer"))?;
            (json!({ "text": t.chars().take(4000).collect::<String>() }), None, None)
        }
        ItemType::Upload => {
            let a = r["attachmentId"].as_str().ok_or_else(|| bad("Add a file"))?;
            (json!({ "attachmentId": a }), None, None)
        }
        ItemType::ReadAloud => (json!({ "done": true }), None, None),
    })
}

/// Record (or change) an answer to an item in the current section. The student who owns the
/// attempt answers; an adult may enter answers for them.
pub async fn respond(pool: &Pool, actor: &Actor, attempt_id: &str, item_id: &str, r: Value) -> CoreResult<Delivery> {
    let row = get_attempt(pool, actor, attempt_id).await?;
    let pack = load_pack(pool, &actor.household_id, &row.assessment_id).await?;
    if row.status != "in_progress" {
        return Err(CoreError::invalid("attempt", "This section is closed"));
    }
    let sid = row.current_section.clone().unwrap_or_default();
    if sid == ADAPTIVE {
        return respond_adaptive(pool, actor, row, &pack, item_id, r).await;
    }
    let (section, it) = pack
        .item(item_id)
        .filter(|(s, _)| s.id == sid)
        .ok_or_else(|| CoreError::invalid("itemId", "Not in this section"))?;
    let (stored, points, correct) = grade(it, &r)?;
    if it.kind == ItemType::Upload {
        let a = stored["attachmentId"].as_str().unwrap_or_default();
        let owner: Option<String> = sqlx::query_scalar(
            "SELECT id FROM attachment WHERE id=? AND household_id=? AND owner_type='assessment_attempt' AND owner_id=?",
        )
        .bind(a)
        .bind(&actor.household_id)
        .bind(attempt_id)
        .fetch_optional(pool)
        .await?;
        owner.ok_or_else(|| CoreError::invalid("response", "Upload the file to this assessment first"))?;
    }
    sqlx::query(
        "INSERT INTO assessment_response (id, attempt_id, section_id, item_id, response_json, points, correct, created_at)
         VALUES (?,?,?,?,?,?,?,?)
         ON CONFLICT(attempt_id, item_id) DO UPDATE SET response_json=excluded.response_json, points=excluded.points,
           correct=excluded.correct, created_at=excluded.created_at",
    )
    .bind(new_id())
    .bind(attempt_id)
    .bind(&section.id)
    .bind(item_id)
    .bind(stored.to_string())
    .bind(points)
    .bind(correct)
    .bind(now_iso())
    .execute(pool)
    .await?;
    advance(pool, attempt_id, &pack).await?;
    current(pool, actor, attempt_id).await
}

/// The current ability estimate from an adaptive attempt's responses.
pub(crate) fn ability(pack: &AssessmentPack, rs: &[ResponseRow]) -> super::irt::Estimate {
    let model = pack.adaptive.map(|a| a.model).unwrap_or(super::irt::Model::Rasch);
    let answered: Vec<(super::irt::Params, bool)> = rs
        .iter()
        .filter_map(|r| pack.item(&r.item_id).and_then(|(_, it)| it.irt).map(|p| (p, r.correct == Some(true))))
        .collect();
    super::irt::estimate(model, &answered)
}

/// The most informative unanswered item, unless the stop rule says the test is over.
fn next_adaptive<'a>(pack: &'a AssessmentPack, rs: &[ResponseRow]) -> Option<&'a Item> {
    let ad = pack.adaptive?;
    let items: Vec<&Item> = pack.items().collect();
    let used: Vec<bool> = items.iter().map(|it| rs.iter().any(|r| r.item_id == it.id)).collect();
    let est = ability(pack, rs);
    if ad.stop_rule().done(rs.len(), est, used.iter().filter(|u| !**u).count()) {
        return None;
    }
    let bank: Vec<super::irt::Params> =
        items.iter().map(|it| it.irt.unwrap_or(super::irt::Params { a: None, b: 0.0 })).collect();
    super::irt::next_item(ad.model, &bank, &used, est.theta).map(|i| items[i])
}

/// Adaptive: only the item Hearth chose may be answered, once; then re-estimate and maybe stop.
async fn respond_adaptive(
    pool: &Pool,
    actor: &Actor,
    row: AttemptRow,
    pack: &AssessmentPack,
    item_id: &str,
    r: Value,
) -> CoreResult<Delivery> {
    let rs = responses(pool, &row.id).await?;
    let it = next_adaptive(pack, &rs)
        .filter(|it| it.id == item_id)
        .ok_or_else(|| CoreError::invalid("itemId", "Answer the question on screen"))?;
    let (stored, points, correct) = grade(it, &r)?;
    sqlx::query(
        "INSERT INTO assessment_response (id, attempt_id, section_id, item_id, response_json, points, correct, created_at)
         VALUES (?,?,?,?,?,?,?,?)",
    )
    .bind(new_id())
    .bind(&row.id)
    .bind(ADAPTIVE)
    .bind(item_id)
    .bind(stored.to_string())
    .bind(points)
    .bind(correct)
    .bind(now_iso())
    .execute(pool)
    .await?;
    let rs = responses(pool, &row.id).await?;
    let est = ability(pack, &rs);
    let summary = json!({ "theta": est.theta, "se": est.se, "items": rs.len() }).to_string();
    if next_adaptive(pack, &rs).is_none() {
        sqlx::query(
            "UPDATE assessment_attempt SET status='complete', current_section=NULL, ability_json=?, finished_at=? WHERE id=?",
        )
        .bind(&summary)
        .bind(now_iso())
        .bind(&row.id)
        .execute(pool)
        .await?;
    } else {
        sqlx::query("UPDATE assessment_attempt SET ability_json=? WHERE id=?")
            .bind(&summary)
            .bind(&row.id)
            .execute(pool)
            .await?;
    }
    current(pool, actor, &row.id).await
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScoreInput {
    pub attempt_id: String,
    pub item_id: String,
    /// Points for short text and uploads (0 to the item's points).
    pub points: Option<f64>,
    /// Words correct per minute for a read-aloud.
    pub wcpm: Option<u32>,
}

/// The parent scores an item that waits for them.
pub async fn score(pool: &Pool, actor: &Actor, s: ScoreInput) -> CoreResult<AttemptView> {
    actor.require_adult()?;
    let row = get_attempt(pool, actor, &s.attempt_id).await?;
    let pack = load_pack(pool, &actor.household_id, &row.assessment_id).await?;
    let (_, it) = pack.item(&s.item_id).ok_or_else(|| CoreError::invalid("itemId", "Unknown item"))?;
    if it.kind.auto_scored() {
        return Err(CoreError::invalid("itemId", "Hearth scores this item itself"));
    }
    let existing: Option<String> =
        sqlx::query_scalar("SELECT response_json FROM assessment_response WHERE attempt_id=? AND item_id=?")
            .bind(&s.attempt_id)
            .bind(&s.item_id)
            .fetch_optional(pool)
            .await?;
    let mut stored: Value =
        serde_json::from_str(&existing.ok_or_else(|| CoreError::invalid("itemId", "Not answered yet"))?)
            .unwrap_or(json!({}));
    let full = f64::from(it.points);
    let (points, correct) = if it.kind == ItemType::ReadAloud {
        let w = s.wcpm.ok_or_else(|| CoreError::invalid("wcpm", "Enter words correct per minute"))?;
        stored["wcpm"] = json!(w);
        let ok = w >= it.target_wcpm.unwrap_or(u32::MAX);
        (if ok { full } else { 0.0 }, ok)
    } else {
        let p = s
            .points
            .filter(|p| (0.0..=full).contains(p))
            .ok_or_else(|| CoreError::invalid("points", format!("Give between 0 and {} points", it.points)))?;
        (p, p >= full)
    };
    sqlx::query(
        "UPDATE assessment_response SET response_json=?, points=?, correct=?, scored_by=?, scored_at=? WHERE attempt_id=? AND item_id=?",
    )
    .bind(stored.to_string())
    .bind(points)
    .bind(correct)
    .bind(&actor.user_id)
    .bind(now_iso())
    .bind(&s.attempt_id)
    .bind(&s.item_id)
    .execute(pool)
    .await?;
    audit::record(pool, Some(actor), "assessment.score", &s.attempt_id, json!({ "itemId": s.item_id })).await?;
    advance(pool, &s.attempt_id, &pack).await?;
    Ok(get_attempt(pool, actor, &s.attempt_id).await?.view(&pack))
}

/// Move the attempt on if its current section is fully answered (and scored).
async fn advance(pool: &Pool, attempt_id: &str, pack: &AssessmentPack) -> CoreResult<()> {
    loop {
        let row: AttemptRow =
            sqlx::query_as(sqlx::AssertSqlSafe(format!("SELECT {ATTEMPT_COLS} FROM assessment_attempt WHERE id=?")))
                .bind(attempt_id)
                .fetch_one(pool)
                .await?;
        let Some(sid) = row.current_section.clone().filter(|s| s != ADAPTIVE) else { return Ok(()) };
        let section = pack.section(&sid).ok_or_else(|| CoreError::Internal("missing section".into()))?;
        let rs = responses(pool, attempt_id).await?;
        let mine: Vec<&ResponseRow> = rs.iter().filter(|r| r.section_id == sid).collect();
        if mine.len() < section.items.len() {
            return Ok(());
        }
        if mine.iter().any(|r| r.points.is_none()) {
            sqlx::query("UPDATE assessment_attempt SET status='awaiting_scoring' WHERE id=?")
                .bind(attempt_id)
                .execute(pool)
                .await?;
            return Ok(());
        }
        let correct = mine.iter().filter(|r| r.correct == Some(true)).count() as u32;
        let earned: f64 = mine.iter().filter_map(|r| r.points).sum();
        let possible: f64 = section.items.iter().map(|i| f64::from(i.points)).sum();
        let passed = section.pass_rule().passes(correct, earned, possible);
        let mut path = row.path();
        path.push(SectionResult {
            section: sid.clone(),
            passed,
            correct,
            of: section.items.len() as u32,
            earned,
            possible,
        });
        let next = if passed { &section.route.on_pass } else { &section.route.on_fail };
        let path_json = serde_json::to_string(&path).map_err(|e| CoreError::Internal(e.to_string()))?;
        if next == STOP {
            sqlx::query(
                "UPDATE assessment_attempt SET status='complete', current_section=NULL, path_json=?, finished_at=? WHERE id=?",
            )
            .bind(path_json)
            .bind(now_iso())
            .bind(attempt_id)
            .execute(pool)
            .await?;
            return Ok(());
        }
        sqlx::query("UPDATE assessment_attempt SET status='in_progress', current_section=?, path_json=? WHERE id=?")
            .bind(next)
            .bind(path_json)
            .bind(attempt_id)
            .execute(pool)
            .await?;
        // Loop: the next section may already be complete (an adult re-scoring), so check again.
    }
}

#[cfg(test)]
pub(crate) mod tests {
    #[test]
    fn read_aloud_is_off_for_reading_checks() {
        for (subject, on) in [
            ("math", true),
            ("Science", true),
            ("reading", false),
            ("ELA", false),
            ("English language arts", false),
            ("early_reading", false),
            ("Relationships", true),
        ] {
            assert_eq!(super::read_aloud_allowed(subject), on, "{subject}");
        }
    }

    use super::*;
    use crate::assessment::pack::tests::fixture;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    pub async fn installed_fixture(pool: &Pool, actor: &Actor) -> String {
        install(pool, actor, &fixture(), None).await.unwrap().id
    }

    /// Gate 20: a pack never takes over an assessment that another pack or the guardian installed.
    #[tokio::test]
    async fn packs_cannot_take_over_each_others_assessments() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        install(&pool, &w.actor, &fixture(), Some("org.example.a")).await.unwrap();
        install(&pool, &w.actor, &fixture(), Some("org.example.a")).await.unwrap();
        assert!(install(&pool, &w.actor, &fixture(), Some("org.example.b")).await.is_err(), "another pack");
        assert!(install(&pool, &w.actor, &fixture(), None).await.is_err(), "by hand over a pack's");
        let owner: Option<String> =
            sqlx::query_scalar("SELECT source_pack_id FROM assessment").fetch_one(&pool).await.unwrap();
        assert_eq!(owner.as_deref(), Some("org.example.a"));
        // Detached from pack a (its uninstall kept it because it was taken): a may take it back,
        // b still may not.
        sqlx::query("INSERT INTO assessment_attempt (id, household_id, assessment_id, student_id, status, started_at) SELECT 'x', household_id, id, ?, 'in_progress', '2026-11-12' FROM assessment")
            .bind(&w.eli)
            .execute(&pool)
            .await
            .unwrap();
        remove_from_source(&pool, &w.actor.household_id, "org.example.a").await.unwrap();
        assert!(install(&pool, &w.actor, &fixture(), Some("org.example.b")).await.is_err());
        install(&pool, &w.actor, &fixture(), Some("org.example.a")).await.unwrap();
    }

    fn student(w: &crate::scheduler::testkit::Week, id: &str) -> Actor {
        Actor { role: crate::auth::Role::Student, student_id: Some(id.into()), ..w.actor.clone() }
    }

    /// Answers for section 1: `right` of the five correct.
    async fn answer_s1(pool: &Pool, a: &Actor, attempt: &str, right: usize) -> Delivery {
        let good = [
            ("s1-q1", json!({"choice": 1})),
            ("s1-q2", json!({"value": 13})),
            ("s1-q3", json!({"value": 9})),
            ("s1-q4", json!({"choice": 0})),
            ("s1-q5", json!({"value": 8})),
        ];
        let bad =
            [json!({"choice": 0}), json!({"value": 0}), json!({"value": 0}), json!({"choice": 1}), json!({"value": 0})];
        let mut last = None;
        for (i, (item, r)) in good.into_iter().enumerate() {
            let r = if i < right { r } else { bad[i].clone() };
            last = Some(respond(pool, a, attempt, item, r).await.unwrap());
        }
        last.unwrap()
    }

    #[tokio::test]
    async fn failing_section_one_stops() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let aid = installed_fixture(&pool, &w.actor).await;
        let at = assign(&pool, &w.actor, &aid, &w.eli).await.unwrap();
        let eli = student(&w, &w.eli);
        let d = current(&pool, &eli, &at.id).await.unwrap();
        let s = d.section.unwrap();
        assert_eq!((s.number, s.items.len()), (1, 5));
        let shown = serde_json::to_string(&s.items).unwrap();
        assert!(!shown.contains("\"answer\"") && !shown.contains("rubric"), "answers never reach the student");
        let d = answer_s1(&pool, &eli, &at.id, 3).await;
        assert_eq!(d.attempt.status, "complete");
        assert_eq!(d.attempt.path.len(), 1);
        assert!(!d.attempt.path[0].passed);
        assert_eq!(d.attempt.path[0].correct, 3);
    }

    #[tokio::test]
    async fn passing_branches_on_and_waits_for_the_parent() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let aid = installed_fixture(&pool, &w.actor).await;
        let at = assign(&pool, &w.actor, &aid, &w.eli).await.unwrap();
        let eli = student(&w, &w.eli);
        let d = answer_s1(&pool, &eli, &at.id, 4).await;
        assert_eq!(d.section.as_ref().map(|s| s.id.as_str()), Some("s2"));
        assert!(d.attempt.path[0].passed);
        respond(&pool, &eli, &at.id, "s2-q1", json!({"value": 7})).await.unwrap();
        respond(&pool, &eli, &at.id, "s2-q2", json!({"value": 14})).await.unwrap();
        // An item from another section is refused.
        assert!(respond(&pool, &eli, &at.id, "s3-q2", json!({})).await.is_err());
        let d = respond(&pool, &eli, &at.id, "s2-q3", json!({"text": "I made ten"})).await.unwrap();
        assert_eq!(d.attempt.status, "awaiting_scoring");
        assert!(d.section.is_none());
        // Students cannot score; parents cannot give more than the item is worth.
        let sc = ScoreInput { attempt_id: at.id.clone(), item_id: "s2-q3".into(), points: Some(2.0), wcpm: None };
        assert!(score(&pool, &eli, sc.clone()).await.is_err());
        assert!(score(&pool, &w.actor, ScoreInput { points: Some(3.0), ..sc.clone() }).await.is_err());
        let v = score(&pool, &w.actor, sc).await.unwrap();
        // 1 numeric right + short text full marks = 2 of 3 → pass → s3.
        assert_eq!((v.status.as_str(), v.current_section.as_deref()), ("in_progress", Some("s3")));
        // Section 3: upload + read-aloud, scored by percentage of points.
        let png = include_bytes!("../../../../fixtures/uploads/tiny.png");
        let dir = std::env::temp_dir().join(format!("hearth-asm-{}", new_id()));
        let blobs = crate::blobs::BlobStore::new(&dir);
        let june = student(&w, &w.june);
        assert!(
            crate::attachments::create(
                &pool,
                &blobs,
                &june,
                "assessment_attempt",
                &at.id,
                png,
                Some("image/png"),
                None
            )
            .await
            .is_err(),
            "a sibling cannot attach to Eli's assessment"
        );
        let f =
            crate::attachments::create(&pool, &blobs, &eli, "assessment_attempt", &at.id, png, Some("image/png"), None)
                .await
                .unwrap();
        respond(&pool, &eli, &at.id, "s3-q1", json!({"attachmentId": f.id})).await.unwrap();
        respond(&pool, &eli, &at.id, "s3-q2", json!({})).await.unwrap();
        let sc = |item: &str, points: Option<f64>, wcpm: Option<u32>| ScoreInput {
            attempt_id: at.id.clone(),
            item_id: item.into(),
            points,
            wcpm,
        };
        score(&pool, &w.actor, sc("s3-q1", Some(1.0), None)).await.unwrap();
        let v = score(&pool, &w.actor, sc("s3-q2", None, Some(31))).await.unwrap();
        // 1 of 2 points = 50% → passes ">=50%" → stop.
        assert_eq!(v.status, "complete");
        assert_eq!(v.path.iter().map(|p| p.passed).collect::<Vec<_>>(), [true, true, true]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn siblings_cannot_see_or_answer() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let aid = installed_fixture(&pool, &w.actor).await;
        let at = assign(&pool, &w.actor, &aid, &w.eli).await.unwrap();
        let june = student(&w, &w.june);
        assert!(matches!(current(&pool, &june, &at.id).await, Err(CoreError::Forbidden(_))));
        assert!(matches!(
            respond(&pool, &june, &at.id, "s1-q1", json!({"choice": 1})).await,
            Err(CoreError::Forbidden(_))
        ));
        assert!(attempts(&pool, &june, Some(&w.eli)).await.unwrap().is_empty());
        assert_eq!(attempts(&pool, &w.actor, None).await.unwrap().len(), 1);
        assert!(assign(&pool, &june, &aid, &w.june).await.is_err());
        assert_eq!(list(&pool, &w.actor).await.unwrap()[0].items, 10);
        // Reinstalling upgrades in place.
        assert_eq!(installed_fixture(&pool, &w.actor).await, aid);
    }
}

#[cfg(test)]
mod adaptive_tests {
    use super::*;
    use crate::assessment::irt::{Model, Params};
    use crate::assessment::pack::{AbilityBand, Adaptive, Author, Route, Scoring, Section, Skill};
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;

    /// 61 numeric items with Rasch difficulties from -3 to 3 (a synthetic calibrated bank).
    fn bank_pack(calibrated: bool) -> AssessmentPack {
        let items = (0..=60)
            .map(|i| Item {
                id: format!("q{i}"),
                kind: ItemType::Numeric,
                prompt: format!("{i} + 1 = ?"),
                choices: vec![],
                answer: Some(f64::from(i + 1)),
                tolerance: None,
                points: 1,
                skills: vec!["add".into()],
                standards: vec![],
                rubric: vec![],
                passage: None,
                target_wcpm: None,
                irt: (calibrated || i > 0).then(|| Params { a: None, b: -3.0 + f64::from(i) * 0.1 }),
            })
            .collect();
        AssessmentPack {
            id: "org.hearth.test.adaptive".into(),
            version: "1.0.0".into(),
            title: "Adaptive sample".into(),
            authors: vec![Author { name: "Hearth test suite".into(), credentials: None }],
            subject: "math".into(),
            grade_band: vec!["K".into(), "5".into()],
            status: PackStatus::Draft,
            notice: None,
            license: "CC0-1.0".into(),
            skills: vec![Skill { id: "add".into(), name: "Adding".into(), prerequisites: vec![] }],
            sections: vec![Section {
                id: "bank".into(),
                title: None,
                skill: "add".into(),
                items,
                route: Route { pass_if: ">=50%".into(), on_pass: STOP.into(), on_fail: STOP.into() },
            }],
            scoring: Scoring {
                report: "skills_profile".into(),
                placement_rule: "ability_band".into(),
                placements: Default::default(),
                none_passed: Some("Below the bank".into()),
                ability_bands: vec![
                    AbilityBand { min_theta: -1.0, label: "Middle".into() },
                    AbilityBand { min_theta: 1.0, label: "High".into() },
                ],
            },
            adaptive: Some(Adaptive { model: Model::Rasch, se_target: 0.35, min_items: 5, max_items: 40 }),
        }
    }

    #[test]
    fn adaptive_needs_calibration_on_every_item() {
        assert!(bank_pack(true).adaptive_enabled());
        let uncalibrated = bank_pack(false);
        assert!(!uncalibrated.adaptive_enabled());
        let e = crate::assessment::pack::check(&uncalibrated).unwrap_err();
        assert!(e.iter().any(|x| x.contains("calibrated irt")), "{e:?}");
        let mut no_adaptive = bank_pack(true);
        no_adaptive.adaptive = None;
        no_adaptive.scoring.placement_rule = "highest_section_passed".into();
        assert!(!no_adaptive.adaptive_enabled(), "calibration alone does not switch it on");
        // The JSON Schema accepts the adaptive fields.
        crate::assessment::pack::validate_value(&serde_json::to_value(bank_pack(true)).unwrap()).unwrap();
    }

    /// A student who knows everything below difficulty `truth` ends near `truth`.
    #[tokio::test]
    async fn adaptive_attempt_estimates_ability_and_places() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let a = install(&pool, &w.actor, &bank_pack(true), None).await.unwrap();
        let eli = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        for truth in [-1.6, 0.4, 1.8] {
            let at = assign(&pool, &w.actor, &a.id, &w.eli).await.unwrap();
            assert!(at.adaptive);
            let mut asked = 0;
            loop {
                let d = current(&pool, &eli, &at.id).await.unwrap();
                let Some(s) = d.section else { break };
                assert_eq!(s.items.len(), 1, "one question at a time");
                let id = s.items[0].id.clone();
                let i: f64 = id[1..].parse().unwrap();
                if asked == 0 {
                    // Only the chosen question may be answered.
                    let other = if id == "q0" { "q1" } else { "q0" };
                    assert!(respond(&pool, &eli, &at.id, other, json!({"value": 1})).await.is_err());
                }
                let b = -3.0 + i * 0.1;
                let value = if b < truth { i + 1.0 } else { i + 2.0 };
                respond(&pool, &eli, &at.id, &id, json!({ "value": value })).await.unwrap();
                asked += 1;
                assert!(asked <= 40);
            }
            let r = crate::assessment::report::report(&pool, &w.actor, &at.id).await.unwrap();
            assert_eq!(r.attempt.status, "complete");
            let ab = r.attempt.ability.clone().unwrap();
            let theta = ab["theta"].as_f64().unwrap();
            assert!((theta - truth).abs() < 0.5, "truth {truth}, estimate {ab}");
            let want = if truth >= 1.0 {
                "High"
            } else if truth >= -1.0 {
                "Middle"
            } else {
                "Below the bank"
            };
            assert_eq!(r.placement.as_deref(), Some(want), "{ab}");
        }
    }
}
