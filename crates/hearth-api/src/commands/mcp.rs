//! The commands connected AI apps call over MCP (AI_INTEGRATION §3.4). Each is a guardian-only
//! wrapper with an MCP annotation and an allow-listed output, so existing UI commands are never
//! exposed as they are. Only connected apps reach these (see the gate in `Registry::call`).
//! Handlers arrive with the MCP steps (S305 read tools and resources, S307 draft tools).

use hearth_core::ai::DataClass::{self, D0, D1, D2};
use hearth_core::mcp::Scope;
use hearth_core::{CoreError, CoreResult};
use serde_json::Value;

use crate::registry::{Ctx, Mcp, McpKind, MinRole, Registry};

/// Not built yet: the handler arrives in a later MCP step.
async fn pending(_ctx: Ctx, _v: Value) -> CoreResult<Value> {
    Err(CoreError::Unavailable("Not built yet".into()))
}

struct Entry {
    command: &'static str,
    kind: McpKind,
    scope: Scope,
    data_class: Option<DataClass>,
    name: &'static str,
    title: &'static str,
    description: &'static str,
    input_schema: &'static str,
}

const fn tool(
    command: &'static str,
    scope: Scope,
    data_class: Option<DataClass>,
    name: &'static str,
    title: &'static str,
    description: &'static str,
    input_schema: &'static str,
) -> Entry {
    Entry { command, kind: McpKind::Tool, scope, data_class, name, title, description, input_schema }
}

const fn resource(
    command: &'static str,
    data_class: DataClass,
    name: &'static str,
    title: &'static str,
    description: &'static str,
    input_schema: &'static str,
) -> Entry {
    Entry {
        command,
        kind: McpKind::Resource,
        scope: Scope::Read,
        data_class: Some(data_class),
        name,
        title,
        description,
        input_schema,
    }
}

/// Every annotated command (AI_INTEGRATION §3.4: 16 tools and 4 resources).
const ENTRIES: &[Entry] = &[
    tool(
        "mcp.tool.listStudents",
        Scope::Read,
        Some(D1),
        "hearth_list_students",
        "List students",
        "Lists the household's students. Shares: student names, ages, grade levels and courses.",
        include_str!("mcp/schemas/hearth_list_students.input.json"),
    ),
    tool(
        "mcp.tool.getSchedule",
        Scope::Read,
        Some(D1),
        "hearth_get_schedule",
        "Get the schedule",
        "Gets the scheduled blocks for a date range, for everyone or one student. Shares: block titles, times, categories and which students each block is for.",
        include_str!("mcp/schemas/hearth_get_schedule.input.json"),
    ),
    tool(
        "mcp.tool.getTextbookStructure",
        Scope::Read,
        Some(D1),
        "hearth_get_textbook_structure",
        "Get a textbook's structure",
        "Gets a textbook's chapters, sections, page ranges and problem numbers. Never the book's text or answer keys. Shares: the book's title and structure.",
        include_str!("mcp/schemas/hearth_get_textbook_structure.input.json"),
    ),
    tool(
        "mcp.tool.listAssignments",
        Scope::Read,
        Some(D2),
        "hearth_list_assignments",
        "List assignments",
        "Lists assignments, optionally for one student, course, status or due-date range. Shares: assignment titles, courses, due dates and status.",
        include_str!("mcp/schemas/hearth_list_assignments.input.json"),
    ),
    tool(
        "mcp.tool.getGradebook",
        Scope::Read,
        Some(D2),
        "hearth_get_gradebook",
        "Get the gradebook",
        "Gets a student's grades: per-course averages and graded items. Shares: grades and scores.",
        include_str!("mcp/schemas/hearth_get_gradebook.input.json"),
    ),
    tool(
        "mcp.tool.getReadingLog",
        Scope::Read,
        Some(D2),
        "hearth_get_reading_log",
        "Get the reading log",
        "Gets a student's reading log for a date range. Shares: book titles, reading dates and session lengths.",
        include_str!("mcp/schemas/hearth_get_reading_log.input.json"),
    ),
    tool(
        "mcp.tool.getProgress",
        Scope::Read,
        Some(D2),
        "hearth_get_progress",
        "Get progress",
        "Gets a student's computed progress metrics and flags for the last four weeks, the term or the year. Shares: progress metrics and flags.",
        include_str!("mcp/schemas/hearth_get_progress.input.json"),
    ),
    tool(
        "mcp.tool.getCompliance",
        Scope::Read,
        Some(D1),
        "hearth_get_compliance",
        "Get compliance",
        "Gets the household's compliance requirements, tasks and program windows, each with its source. Shares: requirement and task status and program dates.",
        include_str!("mcp/schemas/hearth_get_compliance.input.json"),
    ),
    tool(
        "mcp.tool.searchLibrary",
        Scope::Read,
        Some(D0),
        "hearth_search_library",
        "Search the library",
        "Searches Hearth's library of materials and research entries. Shares: no household data.",
        include_str!("mcp/schemas/hearth_search_library.input.json"),
    ),
    tool(
        "mcp.tool.draftAssignments",
        Scope::Draft,
        Some(D1),
        "hearth_draft_assignments",
        "Draft assignments",
        "Proposes assignments from a textbook's sections and a template. They wait in the guardian's AI drafts inbox; nothing is assigned until the guardian accepts. Shares: the draft's id and status.",
        include_str!("mcp/schemas/hearth_draft_assignments.input.json"),
    ),
    tool(
        "mcp.tool.draftScheduleChange",
        Scope::Draft,
        Some(D1),
        "hearth_draft_schedule_change",
        "Draft a schedule change",
        "Proposes added, moved or changed schedule blocks, shown to the guardian as a diff. Nothing changes until the guardian accepts. Shares: the draft's id and status.",
        include_str!("mcp/schemas/hearth_draft_schedule_change.input.json"),
    ),
    tool(
        "mcp.tool.draftMessage",
        Scope::Draft,
        Some(D2),
        "hearth_draft_message",
        "Draft a message",
        "Saves an email, letter or note as a draft for the guardian. Nothing is sent. Shares: the draft's id and status.",
        include_str!("mcp/schemas/hearth_draft_message.input.json"),
    ),
    tool(
        "mcp.tool.draftFeedback",
        Scope::Draft,
        Some(D2),
        "hearth_draft_feedback",
        "Draft feedback",
        "Proposes feedback and a suggested score for a submission. The student sees nothing until the guardian accepts. Shares: the draft's id and status.",
        include_str!("mcp/schemas/hearth_draft_feedback.input.json"),
    ),
    tool(
        "mcp.tool.draftReportComments",
        Scope::Draft,
        Some(D2),
        "hearth_draft_report_comments",
        "Draft report comments",
        "Proposes term comments for a student, one per course, for the guardian to accept. Shares: the draft's id and status.",
        include_str!("mcp/schemas/hearth_draft_report_comments.input.json"),
    ),
    tool(
        "mcp.tool.draftPlan",
        Scope::Draft,
        Some(D1),
        "hearth_draft_plan",
        "Draft a plan",
        "Proposes a syllabus, unit study or project plan, with optional milestones and lessons, for the guardian to accept. Shares: the draft's id and status.",
        include_str!("mcp/schemas/hearth_draft_plan.input.json"),
    ),
    tool(
        "mcp.tool.applyDraft",
        Scope::Admin,
        None,
        "hearth_apply_draft",
        "Check an applied draft",
        "Reports whether the guardian accepted a draft this app proposed; accepted drafts are applied in Hearth when the guardian accepts them. Never applies anything itself. Shares: the draft's status only.",
        include_str!("mcp/schemas/hearth_apply_draft.input.json"),
    ),
    resource(
        "mcp.resource.studentSummary",
        D1,
        "hearth://students/{id}/summary",
        "Student summary",
        "A student's summary. Shares: the student's name, age, grade level and courses.",
        include_str!("mcp/schemas/resource_student_summary.input.json"),
    ),
    resource(
        "mcp.resource.textbookStructure",
        D1,
        "hearth://textbooks/{id}/structure",
        "Textbook structure",
        "A textbook's chapters, sections, page ranges and problem numbers. Never the book's text or answer keys. Shares: the book's title and structure.",
        include_str!("mcp/schemas/resource_textbook_structure.input.json"),
    ),
    resource(
        "mcp.resource.progress",
        D2,
        "hearth://progress/{studentId}/{range}",
        "Progress",
        "A student's computed progress metrics and flags for weeks4, term or year. Shares: progress metrics and flags.",
        include_str!("mcp/schemas/resource_progress.input.json"),
    ),
    resource(
        "mcp.resource.compliance",
        D1,
        "hearth://compliance/{jurisdiction}",
        "Compliance",
        "The household's compliance requirements, tasks and program windows, each with its source. Shares: requirement and task status and program dates.",
        include_str!("mcp/schemas/resource_compliance.input.json"),
    ),
];

pub fn register(r: &mut Registry) {
    for e in ENTRIES {
        let mcp = Mcp {
            expose: true,
            kind: e.kind,
            scope: e.scope,
            data_class: e.data_class,
            // Read scope never writes; draft tools write drafts; apply only reports (ADR-102).
            read_only: e.scope != Scope::Draft,
            name: e.name,
            title: e.title,
            description: e.description,
            input_schema: e.input_schema,
        };
        r.add_mcp(e.command, MinRole::Guardian, mcp, pending);
    }
}

#[cfg(test)]
mod tests {
    use hearth_core::auth::Actor;
    use hearth_core::mcp::{Caller, Transport};
    use serde_json::json;

    use super::*;
    use crate::registry::is_community;
    use crate::testkit::Kit;

    fn snapshot(r: &Registry) -> String {
        let list: Vec<Value> = r
            .exposed()
            .into_iter()
            .map(|(_, m)| {
                json!({
                    "name": m.name,
                    "title": m.title,
                    "description": m.description,
                    "kind": m.kind.as_str(),
                    "scope": m.scope.as_str(),
                    "dataClass": m.data_class.map(|c| c.as_str()),
                    "readOnly": m.read_only,
                    "inputSchema": serde_json::from_str::<Value>(m.input_schema).unwrap(),
                })
            })
            .collect();
        serde_json::to_string_pretty(&list).unwrap() + "\n"
    }

    /// S303 Check: the exposed commands and their schemas, in a deterministic order, against the
    /// golden file. Regenerate with `UPDATE_MCP_SNAPSHOT=1 cargo test -p hearth-api exposed_commands`.
    #[test]
    fn exposed_commands_and_schemas_match_the_snapshot() {
        let r = crate::registry();
        let a: Vec<_> = r.exposed().into_iter().map(|(c, m)| (c, m.kind, m.name)).collect();
        let b: Vec<_> = r.exposed().into_iter().map(|(c, m)| (c, m.kind, m.name)).collect();
        assert_eq!(a, b, "exposed() must be deterministic");

        let tools: Vec<&str> =
            r.exposed().iter().filter(|(_, m)| m.kind == McpKind::Tool).map(|(_, m)| m.name).collect();
        assert_eq!(
            tools,
            [
                "hearth_apply_draft",
                "hearth_draft_assignments",
                "hearth_draft_feedback",
                "hearth_draft_message",
                "hearth_draft_plan",
                "hearth_draft_report_comments",
                "hearth_draft_schedule_change",
                "hearth_get_compliance",
                "hearth_get_gradebook",
                "hearth_get_progress",
                "hearth_get_reading_log",
                "hearth_get_schedule",
                "hearth_get_textbook_structure",
                "hearth_list_assignments",
                "hearth_list_students",
                "hearth_search_library",
            ]
        );
        let resources: Vec<&str> =
            r.exposed().iter().filter(|(_, m)| m.kind == McpKind::Resource).map(|(_, m)| m.name).collect();
        assert_eq!(
            resources,
            [
                "hearth://compliance/{jurisdiction}",
                "hearth://progress/{studentId}/{range}",
                "hearth://students/{id}/summary",
                "hearth://textbooks/{id}/structure",
            ]
        );
        // Tools come before resources.
        let kinds: Vec<McpKind> = r.exposed().iter().map(|(_, m)| m.kind).collect();
        assert!(kinds.windows(2).all(|w| w[0] <= w[1]));

        for (command, m) in r.exposed() {
            let schema: Value = serde_json::from_str(m.input_schema).unwrap_or_else(|e| panic!("{command}: {e}"));
            assert_eq!(schema["$schema"], "https://json-schema.org/draft/2020-12/schema", "{command}");
            assert_eq!(schema["type"], "object", "{command}");
            assert_eq!(schema["additionalProperties"], false, "{command}");
            hearth_core::ai::validate::compile(&schema).unwrap_or_else(|e| panic!("{command}: {e}"));
            assert_eq!(r.get(command).unwrap().min_role, MinRole::Guardian, "{command}");
            assert!(!is_community(command) && command.starts_with("mcp."), "{command}");
            assert_ne!(
                m.data_class,
                Some(hearth_core::ai::DataClass::D3),
                "{command}: sensitive notes never go to apps"
            );
            assert_eq!(m.data_class.is_none(), m.name == "hearth_apply_draft", "{command}");
            match m.scope {
                Scope::Read => assert!(m.read_only, "{command}"),
                Scope::Draft => assert!(!m.read_only, "{command}"),
                Scope::Admin => assert_eq!(m.name, "hearth_apply_draft", "{command}"),
            }
            if m.kind == McpKind::Resource {
                assert_eq!(m.scope, Scope::Read, "{command}");
                assert!(m.name.starts_with("hearth://"), "{command}");
                // The schema describes exactly the URI template's variables.
                let vars: Vec<&str> = m.name.split('{').skip(1).map(|s| s.split('}').next().unwrap()).collect();
                let mut props: Vec<&str> =
                    schema["properties"].as_object().unwrap().keys().map(|k| k.as_str()).collect();
                props.sort();
                let mut sorted = vars.clone();
                sorted.sort();
                assert_eq!(props, sorted, "{command}");
            }
            assert!(!m.title.is_empty(), "{command}");
            let shares = m.description.rsplit("Shares: ").next().unwrap();
            assert!(
                m.description.contains("Shares: ") && shares.len() > 5 && shares.ends_with('.'),
                "{command}: the description must end with what data it shares"
            );
            // Never answer keys or book text, whatever the description says elsewhere.
            assert!(!shares.contains("answer key"), "{command}");
        }

        // Only `mcp.tool.*` and `mcp.resource.*` carry an annotation: drafts, answer keys, auth,
        // backups and the community are never reachable by an app.
        for c in r.commands() {
            if c.mcp.is_some() {
                assert!(c.name.starts_with("mcp.tool.") || c.name.starts_with("mcp.resource."), "{}", c.name);
            }
        }
        for name in ["draft.accept", "answerKey.list", "answerKey.set", "auth.login", "backup.list", "student.list"] {
            assert!(r.get(name).is_some_and(|c| c.mcp.is_none()), "{name}");
        }
        assert_eq!(r.exposed().len(), 20);
        assert_eq!(r.by_mcp_name(McpKind::Tool, "hearth_list_students").map(|(c, _)| c), Some("mcp.tool.listStudents"));
        assert_eq!(
            r.by_mcp_name(McpKind::Resource, "hearth://progress/{studentId}/{range}").map(|(c, _)| c),
            Some("mcp.resource.progress")
        );
        assert!(r.by_mcp_name(McpKind::Resource, "hearth_list_students").is_none());
        assert!(r.by_mcp_name(McpKind::Tool, "hearth_nope").is_none());

        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/mcp/tools.snapshot.json");
        let got = snapshot(&r);
        if std::env::var("UPDATE_MCP_SNAPSHOT").is_ok() || !path.exists() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &got).unwrap();
        }
        let expected = std::fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
        assert_eq!(got, expected, "MCP tools changed: update fixtures/mcp/tools.snapshot.json");
    }

    fn caller(actor: &Actor, scope: Scope) -> Caller {
        Caller {
            connection_id: "conn".into(),
            app_name: "Test app".into(),
            scope,
            transport: Transport::Http,
            actor: actor.clone(),
        }
    }

    async fn as_app(k: &Kit, actor: &Actor, scope: Scope, command: &str) -> CoreResult<Value> {
        let mut ctx = Ctx::new(k.app.clone(), Some(actor.clone()), None);
        ctx.mcp = Some(caller(actor, scope));
        k.registry.call(ctx, command, json!({})).await
    }

    fn forbidden(r: &CoreResult<Value>) -> bool {
        matches!(r, Err(CoreError::Forbidden(_)))
    }

    #[tokio::test]
    async fn mcp_commands_need_a_connected_app_and_apps_reach_nothing_else() {
        let k = Kit::new().await;
        // The UI (no connected app) never reaches an MCP command, even as the guardian.
        for (command, _) in k.registry.exposed() {
            assert!(forbidden(&k.guardian(command, json!({})).await), "{command} from the UI");
        }
        // A connected app reaches no UI command, whatever its scope.
        for command in ["student.list", "draft.accept", "answerKey.list", "auth.me", "backup.list"] {
            assert!(forbidden(&as_app(&k, &k.guardian, Scope::Admin, command).await), "{command} from an app");
        }
        // Scope: a read app can't draft or apply; a draft app can't apply.
        assert!(forbidden(&as_app(&k, &k.guardian, Scope::Read, "mcp.tool.draftMessage").await));
        assert!(forbidden(&as_app(&k, &k.guardian, Scope::Read, "mcp.tool.applyDraft").await));
        assert!(forbidden(&as_app(&k, &k.guardian, Scope::Draft, "mcp.tool.applyDraft").await));
        // Within scope, the guardian's app gets through the gate (the handler is not built yet).
        let r = as_app(&k, &k.guardian, Scope::Read, "mcp.tool.listStudents").await;
        assert!(matches!(r, Err(CoreError::Unavailable(_))), "{r:?}");
        let r = as_app(&k, &k.guardian, Scope::Draft, "mcp.tool.draftMessage").await;
        assert!(matches!(r, Err(CoreError::Unavailable(_))), "{r:?}");
        // The role still applies: an app acting as a student or a co-teacher is refused.
        let eli = k.student_actor(&k.eli);
        for actor in [&eli, &k.coteacher] {
            for (command, _) in k.registry.exposed() {
                assert!(forbidden(&as_app(&k, actor, Scope::Admin, command).await), "{command} as {:?}", actor.role);
            }
        }
        // The context's actor must be the connection's own guardian: a student's connection is
        // refused even if the context carries a guardian.
        for (command, _) in k.registry.exposed() {
            let mut ctx = Ctx::new(k.app.clone(), Some(k.guardian.clone()), None);
            ctx.mcp = Some(caller(&eli, Scope::Admin));
            assert!(forbidden(&k.registry.call(ctx, command, json!({})).await), "{command} for a student's connection");
        }
    }
}
