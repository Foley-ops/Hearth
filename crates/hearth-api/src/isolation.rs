//! Hosted-mode isolation suite (S228). Two households share one database. Every registered
//! command is run by household B's guardian and by B's student, with payloads naming household
//! A's records (the authorization matrix payloads, filled with A's ids). Each call must either
//! fail or return nothing of A's, and must not change or delete any of A's rows.
//!
//! Household A also has its own content pack and a connected CalDAV calendar with a link and a
//! synced event ([`seed_a`], ADR-177), so the pack and calendar commands are tried against real
//! rows of A's, not just refused.

use std::collections::BTreeSet;

use base64::Engine;
use serde_json::{Value, json};

use crate::matrix::{ROWS, fill};
use crate::testkit::Kit;

/// Household B: its own guardian and one student, in the same database as A.
pub struct Other {
    pub guardian: hearth_core::auth::Actor,
    pub student: hearth_core::auth::Actor,
    pub household_id: String,
}

pub async fn other_household(k: &Kit) -> Other {
    let (h, g) = hearth_core::auth::users::signup_guardian(
        &k.app.pool,
        hearth_core::auth::users::SetupGuardian {
            guardian_name: "Ada".into(),
            login: "ada".into(),
            password: "another long password".into(),
            household_name: "Other Homeschool".into(),
            jurisdiction_id: "US-TX".into(),
            timezone: "America/Chicago".into(),
        },
    )
    .await
    .unwrap();
    let guardian = g.actor().unwrap();
    let zed = hearth_core::students::create(
        &k.app.pool,
        &guardian,
        hearth_core::students::NewStudent {
            display_name: "Zed".into(),
            birthdate: "2016-04-01".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let student = hearth_core::auth::Actor {
        role: hearth_core::auth::Role::Student,
        student_id: Some(zed.id.clone()),
        ..guardian.clone()
    };
    Other { guardian, student, household_id: h.id }
}

/// Household A's content pack, calendar link and synced event.
pub const A_PACK: &str = "org.example.a-only";
pub const A_CAL_LINK: &str = "a-only-calendar-link";
pub const A_CAL_EVENT: &str = "a-only-calendar-event";
/// A's CalDAV app password, kept in the secret store.
pub const A_CAL_PASSWORD: &str = "a-only-app-password";
/// Every name in A's pack and calendar starts with this.
pub const A_NAME: &str = "A-only";

/// A content pack with one of everything a hosted household may install: a course, a template,
/// a resource, a study, a block category, calendar overlay dates and a report layout.
pub fn a_pack() -> Vec<u8> {
    pack_named(A_NAME)
}

/// [`a_pack`] (the same plugin id and keys) with names that start `name` instead: another
/// household's copy of the same plugin.
pub fn pack_named(name: &str) -> Vec<u8> {
    let manifest = json!({ "api": "1", "id": A_PACK, "name": "A-only pack", "version": "1.0.0", "kind": "content",
        "authors": [{ "name": "Example" }], "license": "CC0-1.0", "description": "A-only test pack.",
        "provides": { "courses": "content/courses.json", "templates": "content/templates/",
            "resources": "content/resources.json", "studies": "content/studies.json",
            "calendar_overlay": "content/overlay.ics", "block_categories": "content/categories.json",
            "report_layouts": "content/reports/" } });
    let files = [
        ("manifest.json", manifest.to_string()),
        (
            "content/courses.json",
            json!({ "courses": [{ "key": "a-only-course", "title": "A-only nature course", "grading_scheme": "complete",
                "units": [{ "title": "A-only unit", "lessons": [{ "title": "A-only leaf walk" }] }] }] })
            .to_string(),
        ),
        (
            "content/templates/a-only.json",
            json!({ "key": "a-only-journal", "name": "A-only journal", "applies_to": ["section"],
                "steps": [{ "id": "go", "label": "A-only step" }], "answer_modes": ["typed"] })
            .to_string(),
        ),
        (
            "content/resources.json",
            json!({ "resources": [{ "key": "a-only-guide", "name": "A-only field guide",
                "url": "https://example.org/a-only", "description": "A-only description.", "cost": "Free" }] })
            .to_string(),
        ),
        (
            "content/studies.json",
            json!({ "studies": [{ "key": "a-only-study", "title": "A-only study", "authors": "Smith", "year": 2020,
                "evidence_label": "peer_reviewed_journal", "categories": ["A-only research"], "summary": "A-only summary." }] })
            .to_string(),
        ),
        (
            "content/overlay.ics",
            "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a-only-day\r\nSUMMARY:A-only field day\r\nDTSTART:20261111T150000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n".into(),
        ),
        (
            "content/categories.json",
            json!({ "categories": [{ "key": "a-only-category", "label": "A-only category", "kind": "academic",
                "color_bg": "#eef2ff", "color_fg": "#3730a3", "compliance_subjects": [] }] })
            .to_string(),
        ),
        (
            "content/reports/a-only.json",
            json!({ "ui": "1", "title": "A-only report", "blocks": [{ "type": "stat", "label": "A-only", "value": "1" }] })
                .to_string(),
        ),
    ];
    let texts: Vec<(&str, String)> = files.iter().map(|(n, t)| (*n, t.replace(A_NAME, name))).collect();
    let refs: Vec<(&str, &[u8])> = texts.iter().map(|(n, t)| (*n, t.as_bytes())).collect();
    hearth_core::plugins::package::build(&refs)
}

/// Install [`a_pack`] for `actor`'s household through the command, as a guardian would.
pub async fn install_a_pack(k: &Kit, actor: &hearth_core::auth::Actor) {
    install_pack(k, actor, &a_pack()).await;
}

/// Install a package for `actor`'s household through the command.
pub async fn install_pack(k: &Kit, actor: &hearth_core::auth::Actor, bytes: &[u8]) {
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    k.as_actor(actor, "pack.install", json!({ "dataBase64": data, "allowUnsigned": true })).await.unwrap();
}

/// Household A's own pack, and a connected CalDAV account (its password in the secret store)
/// with a link and one synced event.
pub async fn seed_a(k: &Kit) {
    install_a_pack(k, &k.guardian).await;
    let h = &k.guardian.household_id;
    hearth_core::calendar::accounts::save(
        &k.app.pool,
        k.app.secrets.as_ref(),
        h,
        "caldav",
        &hearth_core::calendar::accounts::Account {
            caldav_url: Some("https://dav.example/a-only/".into()),
            caldav_user: Some("a-only-user".into()),
            caldav_password: Some(A_CAL_PASSWORD.into()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let cfg =
        json!({ "calendarId": "https://dav.example/a-only/family/", "calendarName": "A-only family", "push": false });
    sqlx::query("INSERT INTO calendar_link (id, household_id, provider, config_json) VALUES (?,?,'caldav',?)")
        .bind(A_CAL_LINK)
        .bind(h)
        .bind(cfg.to_string())
        .execute(&k.app.pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO external_event (id, calendar_link_id, external_id, etag, title, start_at, end_at)
         VALUES (?,?,'/a-only/family/dentist.ics','e1','A-only dentist','2026-11-12T19:30:00Z','2026-11-12T20:30:00Z')",
    )
    .bind(A_CAL_EVENT)
    .bind(A_CAL_LINK)
    .execute(&k.app.pool)
    .await
    .unwrap();
}

/// Every row of every table, as JSON strings (volatile bookkeeping tables left out).
pub async fn dump(pool: &hearth_core::db::Pool) -> BTreeSet<String> {
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE '_sqlx%'
         AND name NOT IN ('audit_log','session','login_attempt')",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    let mut out = BTreeSet::new();
    for t in tables {
        let cols: Vec<String> =
            sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT name FROM pragma_table_info('{t}')")))
                .fetch_all(pool)
                .await
                .unwrap();
        let pairs: Vec<String> = cols.iter().map(|c| format!("'{c}', \"{c}\"")).collect();
        let rows: Vec<String> =
            sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT json_object({}) FROM \"{t}\"", pairs.join(", "))))
                .fetch_all(pool)
                .await
                .unwrap();
        out.extend(rows.into_iter().map(|r| format!("{t}:{r}")));
    }
    out
}

fn a_markers(k: &Kit) -> Vec<String> {
    let mut v = vec![
        k.guardian.household_id.clone(),
        k.eli.clone(),
        k.june.clone(),
        k.course.clone(),
        k.unit.clone(),
        k.eli_lesson.clone(),
        k.eli_assignment.clone(),
        k.eli_textbook.clone(),
        k.eli_node.clone(),
        k.eli_reading.clone(),
        k.book.clone(),
        k.eli_submission.clone(),
        k.eli_attachment.clone(),
        k.eli_line.clone(),
        k.eli_target.clone(),
        k.eli_req.clone(),
        k.eli_check.clone(),
        k.eli_attempt.clone(),
        k.eli_block.clone(),
        k.june_block.clone(),
        k.eli_item1.clone(),
        k.eli_tutor.clone(),
        k.june_tutor.clone(),
        A_CAL_LINK.into(),
        A_CAL_EVENT.into(),
    ];
    v.extend(NAMES.map(String::from));
    v
}

/// The markers that are names (the rest are ids that mark A's rows).
const NAMES: [&str; 8] = [
    "\"Eli\"",
    "\"June\"",
    "Demo Homeschool",
    A_NAME,
    A_CAL_PASSWORD,
    crate::testkit::MATH5_SYLLABUS,
    crate::testkit::ELI_GOAL_COLLEGES,
    crate::testkit::ELI_GOAL_AFTER_SCHOOL,
];

/// Runs the whole suite; returns readable violations.
pub async fn run() -> Vec<String> {
    let mut bad = Vec::new();
    for (cmd, payload, _) in ROWS {
        // Signing in as someone else is not a cross-household read.
        if cmd.starts_with("auth.") {
            continue;
        }
        for who in ["B guardian", "B student"] {
            let k = Kit::with_config(|c| c.server.hosted = true).await;
            seed_a(&k).await;
            let b = other_household(&k).await;
            // B has its own copy of A's plugin, so the household (not only the switches) has to
            // keep A's rows out of B's reads and writes.
            install_pack(&k, &b.guardian, &pack_named("B-own")).await;
            let actor = if who == "B guardian" { b.guardian.clone() } else { b.student.clone() };
            let markers = a_markers(&k);
            // The ids (every marker but the names at the end) mark A's rows.
            let ids = markers.len() - NAMES.len();
            let before = dump(&k.app.pool).await;
            let out = k.as_actor(&actor, cmd, fill(&k, payload)).await;
            if let Ok(v) = &out {
                let text = match v {
                    Value::Object(m) if m.contains_key("dataBase64") => {
                        // Files (exports, PDFs): look inside the decoded bytes too.
                        use base64::Engine;
                        let raw = base64::engine::general_purpose::STANDARD
                            .decode(m["dataBase64"].as_str().unwrap_or_default())
                            .unwrap_or_default();
                        format!("{v}{}", String::from_utf8_lossy(&unzip_all(&raw)))
                    }
                    _ => v.to_string(),
                };
                if let Some(m) = markers.iter().find(|m| text.contains(m.as_str())) {
                    bad.push(format!("{cmd} as {who} returned household A's {m}"));
                }
            }
            let after = dump(&k.app.pool).await;
            for gone in before.difference(&after) {
                let a_row = markers.iter().take(ids).any(|m| gone.contains(m.as_str()));
                if a_row && !gone.contains(&b.household_id) {
                    bad.push(format!("{cmd} as {who} changed or deleted A's row {}", &gone[..gone.len().min(120)]));
                    break;
                }
            }
            // A's calendar password lives outside the database.
            let secret = k.app.secrets.get(&k.guardian.household_id, "calendar:caldav:password#0").await;
            if !matches!(secret, Ok(Some(_))) {
                bad.push(format!("{cmd} as {who} removed A's calendar password"));
            }
        }
    }
    bad
}

/// The concatenated contents of every file in a zip (or the bytes themselves if not a zip).
fn unzip_all(bytes: &[u8]) -> Vec<u8> {
    use std::io::Read;
    let Ok(mut z) = zip::ZipArchive::new(std::io::Cursor::new(bytes)) else { return bytes.to_vec() };
    let mut out = Vec::new();
    for i in 0..z.len() {
        if let Ok(mut f) = z.by_index(i) {
            let _ = f.read_to_end(&mut out);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Hosted sign-up, per-household student sign-in codes and operator-only features.
    #[tokio::test]
    async fn hosted_signup_codes_and_operator_features() {
        let k = Kit::with_config(|c| c.server.hosted = true).await;
        let anon = k.as_anon("auth.status", json!({})).await.unwrap();
        assert_eq!((anon["hosted"].as_bool(), anon["setupNeeded"].as_bool()), (Some(true), Some(false)));
        assert_eq!(anon["studentTiles"], json!([]), "no code, no tiles");
        let signup = json!({ "guardianName": "Bo", "login": "bo", "password": "a long password too", "householdName": "Bo Home", "jurisdictionId": "US-TX", "timezone": "America/Chicago" });
        k.as_anon("auth.signup", signup.clone()).await.unwrap();
        assert!(k.as_anon("auth.signup", signup).await.is_err(), "logins are unique");
        assert!(k.as_anon("auth.setupGuardian", json!({})).await.is_err());
        // Student tiles only through the household's own code.
        k.guardian("student.setPin", json!({ "id": k.eli, "pin": "1111" })).await.unwrap();
        let code = k.as_actor(&k.guardian, "household.signinCode", json!({})).await.unwrap()["code"]
            .as_str()
            .unwrap()
            .to_string();
        let st = k.as_anon("auth.status", json!({ "household": code })).await.unwrap();
        assert_eq!(st["studentTiles"].as_array().unwrap().len(), 2);
        assert_eq!(st["householdName"], "Demo Homeschool");
        let b = other_household(&k).await;
        let theirs = hearth_core::auth::users::signin_code(&k.app.pool, &b.guardian, false).await.unwrap();
        let other = k.as_anon("auth.status", json!({ "household": theirs })).await.unwrap();
        assert!(!other.to_string().contains(&k.eli), "another household's code never shows Eli");
        let wrong =
            k.as_anon("auth.loginStudentPin", json!({ "studentId": k.eli, "pin": "1111", "household": theirs })).await;
        assert!(wrong.is_err());
        let none = k.as_anon("auth.loginStudentPin", json!({ "studentId": k.eli, "pin": "1111" })).await;
        assert!(none.is_err());
        k.as_anon("auth.loginStudentPin", json!({ "studentId": k.eli, "pin": "1111", "household": code }))
            .await
            .unwrap();
        // Features that act on every household on the server belong to the operator, and say why.
        for cmd in ["backup.now", "backup.list", "import.preview", "import.apply", "plugin.setKillSwitch"] {
            let r = k.as_actor(&k.guardian, cmd, json!({})).await;
            assert!(
                matches!(&r, Err(hearth_core::CoreError::Forbidden(m)) if m.contains("server operator") && m.contains("every household")),
                "{cmd}: {r:?}"
            );
        }
        // Content packs, plugin settings and calendar accounts are the household's own (ADR-177):
        // these reach their handlers (and fail there on an empty payload).
        for cmd in
            ["pack.install", "pack.preview", "pack.uninstall", "plugin.setConfig", "calendar.connect", "calendar.sync"]
        {
            let r = k.as_actor(&k.guardian, cmd, json!({})).await;
            assert!(!matches!(&r, Err(hearth_core::CoreError::Forbidden(_))), "{cmd}: {r:?}");
        }
        // Blobs live in the household's own folder.
        assert!(k.app.blobs_for(&k.guardian.household_id).get("0".repeat(64).as_str()).is_err());
        let desktop = Kit::new().await;
        assert!(desktop.as_anon("auth.signup", json!({})).await.is_err(), "no sign-up on a desktop Hearth");
    }

    #[tokio::test]
    async fn no_cross_household_reads_or_writes() {
        let bad = run().await;
        assert!(bad.is_empty(), "household isolation violations ({}):\n{}", bad.len(), bad.join("\n"));
    }
}
