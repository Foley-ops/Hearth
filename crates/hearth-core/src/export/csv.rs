//! CSV export: one RFC 4180 file per table, in a zip.

use std::io::{Cursor, Write};

use serde_json::Value;
use zip::write::SimpleFileOptions;

use super::columns;
use crate::auth::Actor;
use crate::db::Pool;
use crate::{CoreError, CoreResult};

/// Quote a field when it holds a comma, quote or line break.
pub fn field(v: &Value) -> String {
    let s = match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s }
}

pub async fn csv_zip(pool: &Pool, actor: &Actor) -> CoreResult<Vec<u8>> {
    actor.require_guardian()?;
    let snap = super::snapshot_household(pool, &actor.household_id).await?;
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (table, rows) in &snap.tables {
        let cols = columns(pool, table).await?;
        let mut out = cols.join(",") + "\r\n";
        for r in rows {
            let line: Vec<String> = cols.iter().map(|c| field(r.get(c).unwrap_or(&Value::Null))).collect();
            out.push_str(&line.join(","));
            out.push_str("\r\n");
        }
        zip.start_file(format!("{table}.csv"), opts).map_err(CoreError::internal)?;
        zip.write_all(out.as_bytes()).map_err(CoreError::internal)?;
    }
    Ok(zip.finish().map_err(CoreError::internal)?.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;
    use std::io::Read;

    #[tokio::test]
    async fn one_csv_per_table() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        sqlx::query("UPDATE student SET grade_label='5th, \"advanced\"' WHERE id=?")
            .bind(&w.eli)
            .execute(&pool)
            .await
            .unwrap();
        let bytes = csv_zip(&pool, &w.actor).await.unwrap();
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut s = String::new();
        zip.by_name("student.csv").unwrap().read_to_string(&mut s).unwrap();
        let lines: Vec<&str> = s.split("\r\n").filter(|l| !l.is_empty()).collect();
        assert_eq!(lines.len(), 3, "header + Eli + June");
        assert!(lines[0].starts_with("id,household_id,display_name,birthdate,grade_label"));
        assert!(s.contains("\"5th, \"\"advanced\"\"\""));
        assert!(zip.by_name("household.csv").is_ok());
        assert!(zip.by_name("session.csv").is_err());
        let eli = Actor { role: crate::auth::Role::Student, student_id: Some(w.eli.clone()), ..w.actor.clone() };
        assert!(csv_zip(&pool, &eli).await.is_err());
    }
}
