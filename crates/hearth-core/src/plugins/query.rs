//! `hearth_query` (Plugin API v1 §6): read-only, household-scoped views a plugin may read with a
//! `read:<entity>` capability. Each entity is a fixed SQL view with camelCase field names. Fields,
//! filters and limits are checked against that list, so a plugin can never reach a column or table
//! the view does not name: answer keys, credentials, settings, other households, community data and
//! other plugins' storage are not in any view.

use serde_json::Value;
use sqlx::AssertSqlSafe;

use crate::db::Pool;
use crate::{CoreError, CoreResult};

pub const DEFAULT_LIMIT: i64 = 100;
pub const MAX_LIMIT: i64 = 1000;

/// Entities only a guardian may read (co-teachers see neither compliance nor Progress in Hearth).
pub const GUARDIAN_ONLY: [&str; 2] = ["compliance", "progress"];

/// Grants through which a plugin can learn guardian-only data. A plugin holding one is opened and run
/// only by guardians, so it cannot pass that data to a co-teacher through its views, storage or actions.
pub const GUARDIAN_ONLY_GRANTS: [&str; 4] =
    ["read:compliance", "events:compliance.task_due", "read:progress", "events:progress.flag_raised"];

pub fn guardian_only_plugin(granted: &[String]) -> bool {
    granted.iter().any(|g| GUARDIAN_ONLY_GRANTS.contains(&g.as_str()))
}

/// One readable entity: its capability suffix, its view (bound once with the household id) and fields.
pub struct Entity {
    pub name: &'static str,
    sql: &'static str,
    pub fields: &'static [&'static str],
}

const ENTITIES: &[Entity] = &[
    Entity {
        name: "students",
        sql: "SELECT id, display_name AS displayName, grade_label AS gradeLabel, color, archived
              FROM student WHERE household_id = ?1",
        fields: &["id", "displayName", "gradeLabel", "color", "archived"],
    },
    Entity {
        name: "schedule",
        sql: "SELECT b.id, b.title, b.category_id AS categoryId, b.start_at AS startAt, b.duration_min AS durationMin,
                     b.rrule, b.timezone, b.lesson_id AS lessonId, b.assignment_id AS assignmentId, b.status, b.notes,
                     b.source, b.source_pack_id AS sourcePackId
              FROM schedule_block b WHERE b.household_id = ?1 AND b.deleted_at IS NULL",
        fields: &[
            "id", "title", "categoryId", "startAt", "durationMin", "rrule", "timezone", "lessonId", "assignmentId", "status",
            "notes", "source", "sourcePackId",
        ],
    },
    Entity {
        name: "courses",
        sql: "SELECT c.id, c.title, c.subject_id AS subjectId, c.grade_band AS gradeBand, c.grading_scheme AS gradingScheme,
                     c.textbook_id AS textbookId, c.source_pack_id AS sourcePackId
              FROM course c WHERE c.household_id = ?1",
        fields: &["id", "title", "subjectId", "gradeBand", "gradingScheme", "textbookId", "sourcePackId"],
    },
    Entity {
        name: "assignments",
        sql: "SELECT a.id, a.course_id AS courseId, a.student_id AS studentId, a.lesson_id AS lessonId, a.title,
                     a.answer_mode AS answerMode, a.grading_mode AS gradingMode, a.category, a.points_possible AS pointsPossible,
                     a.due_date AS dueDate, a.status, a.created_at AS createdAt
              FROM assignment a JOIN student s ON s.id = a.student_id WHERE s.household_id = ?1",
        fields: &[
            "id", "courseId", "studentId", "lessonId", "title", "answerMode", "gradingMode", "category", "pointsPossible",
            "dueDate", "status", "createdAt",
        ],
    },
    Entity {
        name: "submissions",
        sql: "SELECT x.id, x.assignment_id AS assignmentId, x.student_id AS studentId, x.text_body AS textBody, x.status,
                     x.submitted_at AS submittedAt
              FROM submission x JOIN student s ON s.id = x.student_id WHERE s.household_id = ?1",
        fields: &["id", "assignmentId", "studentId", "textBody", "status", "submittedAt"],
    },
    Entity {
        name: "grades",
        sql: "SELECT g.id, g.assignment_id AS assignmentId, g.student_id AS studentId, g.score, g.max_score AS maxScore,
                     g.mastery_level AS masteryLevel, g.complete, g.feedback, g.graded_at AS gradedAt, a.course_id AS courseId
              FROM grade g JOIN student s ON s.id = g.student_id JOIN assignment a ON a.id = g.assignment_id
              WHERE s.household_id = ?1",
        fields: &["id", "assignmentId", "studentId", "score", "maxScore", "masteryLevel", "complete", "feedback", "gradedAt", "courseId"],
    },
    Entity {
        name: "reading",
        sql: "SELECT rs.id, re.id AS entryId, re.student_id AS studentId, b.title AS bookTitle, rs.on_date AS onDate,
                     rs.minutes, rs.pages, rs.chapters, re.status AS entryStatus, re.started_on AS startedOn,
                     re.finished_on AS finishedOn
              FROM reading_session rs JOIN reading_entry re ON re.id = rs.reading_entry_id
              JOIN book b ON b.id = re.book_id JOIN student s ON s.id = re.student_id WHERE s.household_id = ?1",
        fields: &[
            "id", "entryId", "studentId", "bookTitle", "onDate", "minutes", "pages", "chapters", "entryStatus", "startedOn",
            "finishedOn",
        ],
    },
    Entity {
        name: "textbooks",
        sql: "SELECT t.id, t.book_id AS bookId, b.title, t.student_id AS studentId, t.course_id AS courseId, t.status,
                     t.started_on AS startedOn, t.finished_on AS finishedOn, t.pace_units_per_week AS paceUnitsPerWeek
              FROM textbook t JOIN book b ON b.id = t.book_id JOIN student s ON s.id = t.student_id WHERE s.household_id = ?1",
        fields: &["id", "bookId", "title", "studentId", "courseId", "status", "startedOn", "finishedOn", "paceUnitsPerWeek"],
    },
    Entity {
        // Progress flags (PROGRESS_ANALYTICS §4): what each rule found, in words, and where the
        // guardian left it. The numbers behind a flag stay in Hearth's own Progress page.
        name: "progress",
        sql: "SELECT f.id, f.student_id AS studentId, f.rule, json_extract(f.flag_json, '$.metric') AS metric,
                     json_extract(f.flag_json, '$.subject') AS subject, json_extract(f.flag_json, '$.title') AS title,
                     json_extract(f.flag_json, '$.detail') AS detail, json_extract(f.flag_json, '$.ruleText') AS ruleText,
                     json_extract(f.flag_json, '$.from') AS fromDate, json_extract(f.flag_json, '$.to') AS toDate,
                     f.status, f.raised_at AS raisedAt
              FROM progress_flag f WHERE f.household_id = ?1",
        fields: &[
            "id", "studentId", "rule", "metric", "subject", "title", "detail", "ruleText", "fromDate", "toDate", "status",
            "raisedAt",
        ],
    },
    Entity {
        name: "compliance",
        sql: "SELECT t.id, t.requirement_id AS requirementId, r.title, t.student_id AS studentId, t.due_on AS dueOn, t.status,
                     t.completed_at AS completedAt
              FROM compliance_task t JOIN requirement r ON r.id = t.requirement_id WHERE t.household_id = ?1",
        fields: &["id", "requirementId", "title", "studentId", "dueOn", "status", "completedAt"],
    },
    Entity {
        name: "portfolio",
        sql: "SELECT p.id, p.student_id AS studentId, p.term_id AS termId, p.subject_id AS subjectId, p.on_date AS onDate,
                     p.source_type AS sourceType, p.source_id AS sourceId, p.caption
              FROM portfolio_item p JOIN student s ON s.id = p.student_id WHERE s.household_id = ?1",
        fields: &["id", "studentId", "termId", "subjectId", "onDate", "sourceType", "sourceId", "caption"],
    },
];

pub fn entity(name: &str) -> Option<&'static Entity> {
    ENTITIES.iter().find(|e| e.name == name)
}

fn bad(msg: impl Into<String>) -> CoreError {
    CoreError::invalid("query", msg)
}

enum Bind {
    Text(String),
    Int(i64),
    Real(f64),
}

fn bind_of(v: &Value) -> CoreResult<Bind> {
    match v {
        Value::String(s) => Ok(Bind::Text(s.clone())),
        Value::Bool(b) => Ok(Bind::Int(*b as i64)),
        Value::Number(n) => Ok(n.as_i64().map(Bind::Int).unwrap_or_else(|| Bind::Real(n.as_f64().unwrap_or(0.0)))),
        _ => Err(bad("filter values are strings, numbers or booleans")),
    }
}

/// `{ entity, filter?, fields?, limit? }` → `{ rows }`. `filter` maps a field to a value (equal), to
/// `null` (is empty), or to `{ "gte"?, "lte"?, "in"? }`.
pub async fn run(pool: &Pool, household_id: &str, input: &Value) -> CoreResult<Value> {
    let name = input["entity"].as_str().ok_or_else(|| bad("entity is required"))?;
    let e = entity(name).ok_or_else(|| bad(format!("{name} cannot be read")))?;
    let known = |f: &str| -> CoreResult<&'static str> {
        e.fields.iter().copied().find(|k| *k == f).ok_or_else(|| bad(format!("{name} has no field {f}")))
    };
    let fields: Vec<&str> = match &input["fields"] {
        Value::Null => e.fields.to_vec(),
        Value::Array(a) if !a.is_empty() => {
            a.iter().map(|f| known(f.as_str().unwrap_or(""))).collect::<CoreResult<Vec<_>>>()?
        }
        _ => return Err(bad("fields is a non-empty list of field names")),
    };
    let limit = match &input["limit"] {
        Value::Null => DEFAULT_LIMIT,
        v => v.as_i64().filter(|n| *n > 0).ok_or_else(|| bad("limit is a positive number"))?.min(MAX_LIMIT),
    };
    let mut wheres = Vec::new();
    let mut binds = Vec::new();
    match &input["filter"] {
        Value::Null => {}
        Value::Object(m) => {
            for (f, v) in m {
                let col = known(f)?;
                match v {
                    Value::Null => wheres.push(format!("\"{col}\" IS NULL")),
                    Value::Object(ops) => {
                        for (op, x) in ops {
                            match op.as_str() {
                                "gte" | "lte" => {
                                    let cmp = if op == "gte" { ">=" } else { "<=" };
                                    wheres.push(format!("\"{col}\" {cmp} ?{}", binds.len() + 2));
                                    binds.push(bind_of(x)?);
                                }
                                "in" => {
                                    let xs = x.as_array().filter(|a| !a.is_empty() && a.len() <= MAX_LIMIT as usize);
                                    let xs = xs.ok_or_else(|| bad("in takes a non-empty list"))?;
                                    let marks: Vec<String> =
                                        (0..xs.len()).map(|i| format!("?{}", binds.len() + 2 + i)).collect();
                                    wheres.push(format!("\"{col}\" IN ({})", marks.join(",")));
                                    for x in xs {
                                        binds.push(bind_of(x)?);
                                    }
                                }
                                other => return Err(bad(format!("unknown filter operator {other}"))),
                            }
                        }
                    }
                    v => {
                        wheres.push(format!("\"{col}\" = ?{}", binds.len() + 2));
                        binds.push(bind_of(v)?);
                    }
                }
            }
        }
        _ => return Err(bad("filter is an object")),
    }
    let object = fields.iter().map(|f| format!("'{f}', \"{f}\"")).collect::<Vec<_>>().join(", ");
    let filter = if wheres.is_empty() { String::new() } else { format!(" WHERE {}", wheres.join(" AND ")) };
    // The household id is ?1 inside the view; filter binds are numbered ?2, ?3, … after it.
    let sql = format!("SELECT json_object({object}) FROM ({}) q{filter} ORDER BY q.id LIMIT {limit}", e.sql);
    let mut q = sqlx::query_scalar::<_, String>(AssertSqlSafe(sql)).bind(household_id.to_string());
    for b in binds {
        q = match b {
            Bind::Text(s) => q.bind(s),
            Bind::Int(i) => q.bind(i),
            Bind::Real(r) => q.bind(r),
        };
    }
    let rows: Vec<Value> =
        q.fetch_all(pool).await?.iter().map(|s| serde_json::from_str(s).unwrap_or(Value::Null)).collect();
    Ok(serde_json::json!({ "rows": rows }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;
    use serde_json::json;

    #[tokio::test]
    async fn every_view_runs_and_stays_in_the_household() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        for e in ENTITIES {
            run(&pool, &w.actor.household_id, &json!({ "entity": e.name }))
                .await
                .unwrap_or_else(|err| panic!("{}: {err}", e.name));
        }
        let mine = run(&pool, &w.actor.household_id, &json!({ "entity": "students", "fields": ["displayName"] }))
            .await
            .unwrap();
        assert!(!mine["rows"].as_array().unwrap().is_empty());
        assert_eq!(mine["rows"][0].as_object().unwrap().len(), 1, "only the asked-for fields");
        let other = run(&pool, "someone-else", &json!({ "entity": "students" })).await.unwrap();
        assert_eq!(other["rows"], json!([]));
    }

    /// Phase 21 gate: `read:progress` reads the household's flags in words.
    #[tokio::test]
    async fn progress_reads_flags() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let flag = json!({ "rule": "long_book", "metric": "A1", "subject": "e1", "title": "Book e took 40 days",
            "detail": "d", "ruleText": "r", "severity": 1, "numbers": {}, "thresholds": {}, "from": "2026-09-11", "to": "2026-10-20" });
        sqlx::query("INSERT INTO progress_flag (id, household_id, student_id, rule, fingerprint, flag_json, status, raised_at, updated_at)
                     VALUES ('f1', ?, ?, 'long_book', 'x', ?, 'active', '2026-11-12T00:00:00Z', '2026-11-12T00:00:00Z')")
            .bind(&w.actor.household_id)
            .bind(&w.eli)
            .bind(flag.to_string())
            .execute(&pool)
            .await
            .unwrap();
        let got = run(&pool, &w.actor.household_id, &json!({ "entity": "progress", "filter": { "studentId": w.eli } }))
            .await
            .unwrap();
        let row = &got["rows"][0];
        assert_eq!(
            (row["title"].as_str(), row["metric"].as_str(), row["toDate"].as_str()),
            (Some("Book e took 40 days"), Some("A1"), Some("2026-10-20"))
        );
        assert!(GUARDIAN_ONLY.contains(&"progress") && guardian_only_plugin(&["read:progress".into()]));
    }

    #[tokio::test]
    async fn filters_and_fields_are_checked() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let h = &w.actor.household_id;
        let one = run(&pool, h, &json!({ "entity": "students", "filter": { "id": w.eli }, "limit": 5 })).await.unwrap();
        assert_eq!(one["rows"].as_array().unwrap().len(), 1);
        let many = run(&pool, h, &json!({ "entity": "students", "filter": { "id": { "in": [w.eli, "nobody"] } } }))
            .await
            .unwrap();
        assert_eq!(many["rows"].as_array().unwrap().len(), 1);
        for bad in [
            json!({ "entity": "answer_key" }),
            json!({ "entity": "students", "fields": ["birthdate"] }),
            json!({ "entity": "students", "filter": { "household_id": "x" } }),
            json!({ "entity": "students", "filter": { "id": { "like": "%" } } }),
            json!({ "entity": "students", "fields": ["id\" FROM student --"] }),
        ] {
            assert!(run(&pool, h, &bad).await.is_err(), "{bad}");
        }
    }

    /// ADR-170: a plugin's `schedule` query never sees a deleted block kept for its history.
    #[tokio::test]
    async fn schedule_leaves_out_deleted_blocks() {
        use crate::scheduler::{blocks, ops};
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        let h = &w.actor.household_id;
        let b = blocks::create(
            &pool,
            &w.actor,
            blocks::NewBlock {
                title: "Piano".into(),
                category_id: w.cat_eli.clone(),
                start_at: "2026-11-10T15:00:00Z".into(),
                duration_min: 30,
                student_ids: vec![w.eli.clone()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let ids = || async {
            let got = run(&pool, h, &json!({ "entity": "schedule", "fields": ["id"] })).await.unwrap();
            got["rows"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap().to_string()).collect::<Vec<_>>()
        };
        assert!(ids().await.contains(&b.row.id));
        ops::set_status(&pool, &w.actor, &b.row.id, "2026-11-10T15:00:00Z", "done").await.unwrap();
        blocks::delete(&pool, &w.actor, &b.row.id).await.unwrap();
        let kept: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM schedule_block WHERE id=?")
            .bind(&b.row.id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(kept, 1, "kept as a tombstone");
        assert!(!ids().await.contains(&b.row.id));
    }
}
