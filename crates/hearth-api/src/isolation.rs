//! Hosted-mode isolation suite (S228). Two households share one database. Every registered
//! command is run by household B's guardian and by B's student, with payloads naming household
//! A's records (the authorization matrix payloads, filled with A's ids). Each call must either
//! fail or return nothing of A's, and must not change or delete any of A's rows.

use std::collections::BTreeSet;

use serde_json::Value;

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
        k.eli_check.clone(),
        k.eli_attempt.clone(),
        k.eli_block.clone(),
        k.june_block.clone(),
        k.eli_item1.clone(),
        k.eli_tutor.clone(),
        k.june_tutor.clone(),
    ];
    v.extend(["\"Eli\"", "\"June\"", "Demo Homeschool"].map(String::from));
    v
}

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
            let b = other_household(&k).await;
            let actor = if who == "B guardian" { b.guardian.clone() } else { b.student.clone() };
            let markers = a_markers(&k);
            // The ids (every marker but the three names at the end) mark A's rows.
            let ids = markers.len() - 3;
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
        // Whole-database and shared-catalog features belong to the operator.
        for cmd in ["backup.now", "import.preview", "pack.install", "calendar.connect", "calendar.sync"] {
            let r = k.as_actor(&k.guardian, cmd, json!({})).await;
            assert!(matches!(r, Err(hearth_core::CoreError::Forbidden(_))), "{cmd}: {r:?}");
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
