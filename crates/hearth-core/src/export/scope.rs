//! Which rows of each table belong to a household. The exporter (and hosted-mode deletion) use
//! these rules; a test fails if a table exists without one, so a new table can never leak.

/// Catalog tables shared by every household on this Hearth (no household data in them).
pub const SHARED: [&str; 10] = [
    "assignment_template",
    "jurisdiction",
    "pack",
    "plugin_definition",
    "program_window",
    "program_window_history",
    "program_window_source",
    "requirement",
    "resource",
    "study",
];

const STUDENTS: &str = "(SELECT id FROM student WHERE household_id=?1)";
const COURSES: &str = "(SELECT id FROM course WHERE household_id=?1)";

/// The `WHERE` clause (with `?1` = household id) selecting a household's rows of `table`, or
/// `None` for a shared catalog table. `has_household_id` says whether the table has the column.
pub fn rule(table: &str, has_household_id: bool) -> Result<Option<String>, String> {
    if SHARED.contains(&table) {
        return Ok(None);
    }
    if table == "audit_log" {
        // Rows from before audit_log had household_id are matched by their user.
        return Ok(Some("(household_id=?1 OR user_id IN (SELECT id FROM app_user WHERE household_id=?1))".into()));
    }
    if has_household_id {
        return Ok(Some("household_id=?1".into()));
    }
    let w = match table {
        "household" => "id=?1".to_string(),
        "assessment_item" => "assessment_id IN (SELECT id FROM assessment WHERE household_id=?1)".into(),
        "assessment_response" => "attempt_id IN (SELECT id FROM assessment_attempt WHERE household_id=?1)".into(),
        "assignment" | "grade" | "submission" | "enrollment" | "textbook" | "reading_entry" | "portfolio_item"
        | "assignment_event" | "work_time" | "item_attempt" | "structure_event" | "metric_snapshot"
        | "ai_student_setting" | "tutor_session" | "tutor_hint" => {
            format!("student_id IN {STUDENTS}")
        }
        "ai_model" => "provider_id IN (SELECT id FROM ai_provider WHERE household_id=?1)".into(),
        "assignment_item" => format!("assignment_id IN (SELECT id FROM assignment WHERE student_id IN {STUDENTS})"),
        "block_exception" | "block_lane" | "block_status_event" => {
            "block_id IN (SELECT id FROM schedule_block WHERE household_id=?1)".into()
        }
        "comment" => "author_id IN (SELECT id FROM app_user WHERE household_id=?1)".into(),
        "comprehension_check" | "reading_session" => {
            format!("reading_entry_id IN (SELECT id FROM reading_entry WHERE student_id IN {STUDENTS})")
        }
        "course_resource" | "unit" => format!("course_id IN {COURSES}"),
        "external_event" => "calendar_link_id IN (SELECT id FROM calendar_link WHERE household_id=?1)".into(),
        "lesson" => format!("unit_id IN (SELECT id FROM unit WHERE course_id IN {COURSES})"),
        "rhythm_block" => "rhythm_id IN (SELECT id FROM rhythm WHERE household_id=?1)".into(),
        // Settings are keyed per household where they are household data (e.g. community_session:<id>).
        "setting" => "instr(key, ?1) > 0".into(),
        "structure_node" => format!("textbook_id IN (SELECT id FROM textbook WHERE student_id IN {STUDENTS})"),
        "submission_answer" => format!("submission_id IN (SELECT id FROM submission WHERE student_id IN {STUDENTS})"),
        "term_break" => "term_id IN (SELECT id FROM term WHERE household_id=?1)".into(),
        other => return Err(format!("table {other} has no household scope rule (add one in export/scope.rs)")),
    };
    Ok(Some(w))
}
