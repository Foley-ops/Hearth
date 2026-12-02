//! Attachments: uploaded files (photos, PDFs, audio) stored in the blob store and owned by a row.

use serde::Serialize;

use crate::auth::Actor;
use crate::blobs::BlobStore;
use crate::db::Pool;
use crate::ids::new_id;
use crate::time::now_iso;
use crate::{CoreError, CoreResult, audit};

/// Types the server accepts, after sniffing the bytes.
pub const ALLOWED_MIME: [&str; 9] = [
    "image/jpeg",
    "image/png",
    "image/webp",
    "image/heic",
    "application/pdf",
    "audio/webm",
    "audio/mp4",
    "audio/mpeg",
    "text/plain",
];

#[derive(Debug, Clone, Serialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub id: String,
    pub household_id: String,
    pub owner_type: String,
    pub owner_id: String,
    pub blob_hash: String,
    pub mime: String,
    pub bytes: i64,
    pub original_name: Option<String>,
    pub created_at: String,
}

/// Decide the real content type from the bytes. `declared` only disambiguates containers
/// (WebM/MP4 audio) and plain text, which has no magic number.
pub fn sniff(bytes: &[u8], declared: Option<&str>) -> CoreResult<&'static str> {
    let declared = declared.unwrap_or("").split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let reject = || CoreError::invalid("file", "This kind of file can't be uploaded");
    if let Some(kind) = infer::get(bytes) {
        let m = kind.mime_type();
        return Ok(match m {
            "image/jpeg" => "image/jpeg",
            "image/png" => "image/png",
            "image/webp" => "image/webp",
            "image/heif" | "image/heic" => "image/heic",
            "application/pdf" => "application/pdf",
            "audio/mpeg" => "audio/mpeg",
            "video/webm" | "audio/webm" => "audio/webm",
            "video/mp4" | "audio/m4a" | "audio/mp4" | "audio/x-m4a" if declared.starts_with("audio/") => "audio/mp4",
            _ => return Err(reject()),
        });
    }
    if declared == "text/plain" && std::str::from_utf8(bytes).is_ok() && !bytes.contains(&0) {
        return Ok("text/plain");
    }
    Err(reject())
}

/// Owner types students may attach to (ownership is verified per type).
const STUDENT_OWNER_TYPES: [&str; 4] = ["submission", "submission_answer", "reading_entry", "assessment_attempt"];

/// The high-school record's owner types (COLLEGE_PREP §3.3): only a guardian uploads or deletes
/// their files; any adult of the household lists and opens them; students never reach them.
const GUARDIAN_OWNER_TYPES: [&str; 2] = ["course", "transcript_entry"];

/// Uploading to or deleting from a record owner type takes a guardian.
fn check_change(actor: &Actor, owner_type: &str) -> CoreResult<()> {
    if GUARDIAN_OWNER_TYPES.contains(&owner_type) {
        actor.require_guardian()?;
    }
    Ok(())
}

/// Verify the actor may attach files to (or read files of) `owner_type/owner_id`.
pub async fn check_owner(pool: &Pool, actor: &Actor, owner_type: &str, owner_id: &str) -> CoreResult<()> {
    if !actor.is_student() {
        return check_household(pool, actor, owner_type, owner_id).await;
    }
    if !STUDENT_OWNER_TYPES.contains(&owner_type) {
        return Err(CoreError::forbidden("students can only attach files to their own work"));
    }
    let sql = match owner_type {
        "submission" => "SELECT student_id FROM submission WHERE id=?",
        "submission_answer" => {
            "SELECT s.student_id FROM submission_answer a JOIN submission s ON s.id=a.submission_id WHERE a.id=?"
        }
        "assessment_attempt" => "SELECT student_id FROM assessment_attempt WHERE id=?",
        _ => "SELECT student_id FROM reading_entry WHERE id=?",
    };
    let owner: Option<String> = sqlx::query_scalar(sql).bind(owner_id).fetch_optional(pool).await?;
    match owner {
        Some(s) if actor.student_id.as_deref() == Some(s.as_str()) => Ok(()),
        _ => Err(CoreError::forbidden("students can only attach files to their own work")),
    }
}

/// Adults: the owner record must belong to the actor's household (hosted mode shares a database).
async fn check_household(pool: &Pool, actor: &Actor, owner_type: &str, owner_id: &str) -> CoreResult<()> {
    let sql = match owner_type {
        "note" | "external_result" | "assessment_attempt" | "compliance_task" | "book" => {
            format!("SELECT household_id FROM {owner_type} WHERE id=?")
        }
        "submission" | "reading_entry" | "textbook" => {
            format!("SELECT st.household_id FROM {owner_type} x JOIN student st ON st.id=x.student_id WHERE x.id=?")
        }
        "submission_answer" => {
            "SELECT st.household_id FROM submission_answer a JOIN submission x ON x.id=a.submission_id
             JOIN student st ON st.id=x.student_id WHERE a.id=?"
                .into()
        }
        "comment" => "SELECT u.household_id FROM comment c JOIN app_user u ON u.id=c.author_id WHERE c.id=?".into(),
        "course" | "transcript_entry" => format!("SELECT household_id FROM {owner_type} WHERE id=$1"),
        _ => return Err(CoreError::invalid("ownerType", "Files cannot be attached to that")),
    };
    let h: Option<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql)).bind(owner_id).fetch_optional(pool).await?;
    match h {
        Some(h) if h == actor.household_id => Ok(()),
        _ => Err(CoreError::not_found("attachment owner")),
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn create(
    pool: &Pool,
    blobs: &BlobStore,
    actor: &Actor,
    owner_type: &str,
    owner_id: &str,
    bytes: &[u8],
    declared_mime: Option<&str>,
    original_name: Option<&str>,
) -> CoreResult<Attachment> {
    if owner_type.trim().is_empty() || owner_id.trim().is_empty() {
        return Err(CoreError::invalid("owner", "ownerType and ownerId are required"));
    }
    check_owner(pool, actor, owner_type, owner_id).await?;
    check_change(actor, owner_type)?;
    let mime = sniff(bytes, declared_mime)?;
    let hash = blobs.put(bytes)?;
    let id = new_id();
    sqlx::query("INSERT INTO attachment (id,household_id,owner_type,owner_id,blob_hash,mime,bytes,original_name,created_at) VALUES (?,?,?,?,?,?,?,?,?)")
        .bind(&id)
        .bind(&actor.household_id)
        .bind(owner_type)
        .bind(owner_id)
        .bind(&hash)
        .bind(mime)
        .bind(bytes.len() as i64)
        .bind(original_name)
        .bind(now_iso())
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "attachment.create", &id, serde_json::json!({ "ownerType": owner_type })).await?;
    get(pool, actor, &id).await
}

/// An attachment the actor may see.
pub async fn get(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<Attachment> {
    let a: Attachment = sqlx::query_as("SELECT * FROM attachment WHERE id=? AND household_id=?")
        .bind(id)
        .bind(&actor.household_id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("attachment"))?;
    check_owner(pool, actor, &a.owner_type, &a.owner_id).await?;
    Ok(a)
}

pub async fn list(pool: &Pool, actor: &Actor, owner_type: &str, owner_id: &str) -> CoreResult<Vec<Attachment>> {
    check_owner(pool, actor, owner_type, owner_id).await?;
    Ok(sqlx::query_as(
        "SELECT * FROM attachment WHERE household_id=? AND owner_type=? AND owner_id=? ORDER BY created_at, id",
    )
    .bind(&actor.household_id)
    .bind(owner_type)
    .bind(owner_id)
    .fetch_all(pool)
    .await?)
}

pub async fn delete(pool: &Pool, actor: &Actor, id: &str) -> CoreResult<()> {
    let a = get(pool, actor, id).await?;
    check_change(actor, &a.owner_type)?;
    sqlx::query("DELETE FROM attachment WHERE id=?").bind(&a.id).execute(pool).await?;
    audit::record(pool, Some(actor), "attachment.delete", id, serde_json::json!({})).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffing() {
        let png = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/uploads/tiny.png")).unwrap();
        assert_eq!(sniff(&png, Some("image/png")).unwrap(), "image/png");
        assert_eq!(sniff(&png, None).unwrap(), "image/png");
        let pdf = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/uploads/tiny.pdf")).unwrap();
        assert_eq!(sniff(&pdf, None).unwrap(), "application/pdf");
        let exe = b"MZ\x90\x00\x03\x00\x00\x00\x04\x00\x00\x00\xff\xff\x00\x00";
        assert!(sniff(exe, Some("image/png")).is_err(), "an .exe disguised as .png is rejected");
        assert_eq!(sniff(b"my narration", Some("text/plain")).unwrap(), "text/plain");
        assert!(sniff(b"my narration", Some("image/png")).is_err());
    }

    /// COLLEGE_PREP §3.3: files on a transcript line or a course are the guardian's to add and
    /// remove; a co-teacher lists them, a student is refused, another household finds nothing.
    #[tokio::test]
    async fn course_and_transcript_files_are_the_guardians() {
        use crate::auth::Role;
        let pool = crate::db::open_in_memory().await.unwrap();
        let w = crate::scheduler::testkit::week(&pool).await;
        let dir = std::env::temp_dir().join(format!("hearth-att-{}", new_id()));
        let blobs = BlobStore::new(&dir);
        let pdf = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/uploads/tiny.pdf")).unwrap();
        let course = crate::courses::create(
            &pool,
            &w.actor,
            crate::courses::CourseInput {
                title: "Biology".into(),
                grading_scheme: "points".into(),
                student_ids: vec![w.eli.clone()],
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .row
        .id;
        let line = crate::grading::transcript::upsert(
            &pool,
            &w.actor,
            crate::grading::transcript::EntryInput {
                student_id: w.eli.clone(),
                school_year: "2025–26".into(),
                title: "Algebra I".into(),
                counts_for_hs: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .id;
        let owners = [("transcript_entry", line.as_str()), ("course", course.as_str())];

        // The guardian uploads tiny.pdf to the line and to the course.
        let mut files = vec![];
        for (t, id) in owners {
            let a = create(&pool, &blobs, &w.actor, t, id, &pdf, Some("application/pdf"), Some("syllabus.pdf"))
                .await
                .unwrap();
            assert_eq!((a.owner_type.as_str(), a.owner_id.as_str(), a.mime.as_str()), (t, id, "application/pdf"));
            files.push(a);
        }

        // A co-teacher lists and opens them but can't upload or delete.
        let co = Actor { user_id: "co".into(), role: Role::Coteacher, ..w.actor.clone() };
        for ((t, id), f) in owners.iter().zip(&files) {
            assert_eq!(list(&pool, &co, t, id).await.unwrap(), vec![f.clone()]);
            assert_eq!(get(&pool, &co, &f.id).await.unwrap(), *f);
            let up = create(&pool, &blobs, &co, t, id, &pdf, Some("application/pdf"), None).await;
            assert!(matches!(up, Err(CoreError::Forbidden(_))), "co-teacher upload to {t}: {up:?}");
            let del = delete(&pool, &co, &f.id).await;
            assert!(matches!(del, Err(CoreError::Forbidden(_))), "co-teacher delete on {t}: {del:?}");
        }

        // Eli is refused everything, even though the line is his.
        let eli = Actor { role: Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        for ((t, id), f) in owners.iter().zip(&files) {
            let up = create(&pool, &blobs, &eli, t, id, &pdf, Some("application/pdf"), None).await;
            assert!(matches!(up, Err(CoreError::Forbidden(_))), "Eli upload to {t}: {up:?}");
            let ls = list(&pool, &eli, t, id).await;
            assert!(matches!(ls, Err(CoreError::Forbidden(_))), "Eli list on {t}: {ls:?}");
            let one = get(&pool, &eli, &f.id).await;
            assert!(matches!(one, Err(CoreError::Forbidden(_))), "Eli open on {t}: {one:?}");
            let del = delete(&pool, &eli, &f.id).await;
            assert!(matches!(del, Err(CoreError::Forbidden(_))), "Eli delete on {t}: {del:?}");
        }

        // Household B's guardian finds nothing.
        let (_, b) = crate::testutil::guardian(&pool).await;
        for ((t, id), f) in owners.iter().zip(&files) {
            let up = create(&pool, &blobs, &b, t, id, &pdf, Some("application/pdf"), None).await;
            assert!(matches!(up, Err(CoreError::NotFound(_))), "B upload to {t}: {up:?}");
            let ls = list(&pool, &b, t, id).await;
            assert!(matches!(ls, Err(CoreError::NotFound(_))), "B list on {t}: {ls:?}");
            let del = delete(&pool, &b, &f.id).await;
            assert!(matches!(del, Err(CoreError::NotFound(_))), "B delete on {t}: {del:?}");
        }

        // Nothing above removed or added a file; the guardian deletes them.
        for ((t, id), f) in owners.iter().zip(&files) {
            assert_eq!(list(&pool, &w.actor, t, id).await.unwrap(), vec![f.clone()]);
            delete(&pool, &w.actor, &f.id).await.unwrap();
            assert!(list(&pool, &w.actor, t, id).await.unwrap().is_empty());
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
