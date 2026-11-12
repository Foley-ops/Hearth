//! Documents filled from household data (PROJECT §8.12). Templates come from the jurisdiction pack;
//! anything Hearth does not know stays as a bracketed placeholder for the guardian to fill in.
//! Markdown for now; PDF rendering arrives with the export work.

use chrono::NaiveDate;
use serde::Serialize;

use crate::auth::Actor;
use crate::db::Pool;
use crate::time::parse_date;
use crate::{CoreError, CoreResult, students};

/// Templates shipped with the built-in packs: (jurisdiction, requirement key, markdown).
const TEMPLATES: &[(&str, &str, &str)] = &[(
    "US-TX",
    "tx-withdrawal-letter",
    include_str!("../../../../packs/compliance/us-tx/templates/tx-withdrawal-letter.md"),
)];

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Document {
    pub requirement_key: String,
    pub title: String,
    pub markdown: String,
    pub note: String,
}

/// Replace `{{name}}` from `vars`; unknown names become `[NAME]` so nothing is silently dropped.
pub fn render(template: &str, vars: &[(&str, String)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(i) = rest.find("{{") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        let Some(j) = after.find("}}") else {
            out.push_str(&rest[i..]);
            return out;
        };
        let key = after[..j].trim();
        match vars.iter().find(|(k, _)| *k == key) {
            Some((_, v)) => out.push_str(v),
            None => out.push_str(&format!("[{}]", key.replace('_', " ").to_uppercase())),
        }
        rest = &after[j + 2..];
    }
    out.push_str(rest);
    out
}

/// "August 14, 2026".
pub fn long_date(d: NaiveDate) -> String {
    d.format("%B %-d, %Y").to_string()
}

/// "5th grade" → "grade 5"; anything else is kept as written.
fn grade_phrase(label: &str) -> String {
    let digits: String = label.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() { label.to_string() } else { format!("grade {digits}") }
}

/// "A", "A and B", "A, B and C".
fn join(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

/// Fill the withdrawal letter for the household's previously enrolled students (or one student).
pub async fn withdrawal_letter(
    pool: &Pool,
    actor: &Actor,
    student_id: Option<&str>,
    today: NaiveDate,
) -> CoreResult<Document> {
    actor.require_adult()?;
    let jurisdiction: String = sqlx::query_scalar("SELECT jurisdiction_id FROM household WHERE id=?")
        .bind(&actor.household_id)
        .fetch_one(pool)
        .await?;
    let (_, key, template) = TEMPLATES
        .iter()
        .find(|(j, _, _)| *j == jurisdiction)
        .ok_or_else(|| CoreError::not_found("withdrawal letter template for this jurisdiction"))?;
    let kids: Vec<_> = students::list(pool, &actor.household_id, false)
        .await?
        .into_iter()
        .filter(|k| k.previously_enrolled && student_id.is_none_or(|s| s == k.id))
        .collect();
    if kids.is_empty() {
        return Err(CoreError::invalid("studentId", "No student is marked as previously enrolled in a public school"));
    }
    let names: Vec<String> = kids
        .iter()
        .map(|k| match &k.grade_label {
            Some(g) if !g.trim().is_empty() => format!("{} [LAST NAME] ({})", k.display_name, grade_phrase(g)),
            _ => format!("{} [LAST NAME]", k.display_name),
        })
        .collect();
    let start = kids
        .iter()
        .filter_map(|k| k.homeschool_start.as_deref().and_then(|d| parse_date(d).ok()))
        .min()
        .map(long_date)
        .unwrap_or_else(|| "[START DATE]".into());
    let markdown = render(template, &[("date", long_date(today)), ("students", join(&names)), ("start", start)]);
    Ok(Document {
        requirement_key: key.to_string(),
        title: "Withdrawal letter".into(),
        markdown,
        note: "Filled from household data. Template comes from the Texas pack and is not legal advice.".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::scheduler::testkit::week;
    use crate::students::StudentPatch;

    #[test]
    fn placeholders_stay_visible() {
        assert_eq!(
            render("Hi {{name}}, {{ unknown_thing }}.", &[("name", "June".into())]),
            "Hi June, [UNKNOWN THING]."
        );
        assert_eq!(join(&["A".into(), "B".into(), "C".into()]), "A, B and C");
        assert_eq!(grade_phrase("5th grade"), "grade 5");
        assert_eq!(grade_phrase("Kindergarten"), "Kindergarten");
    }

    #[tokio::test]
    async fn withdrawal_letter_snapshot() {
        let pool = open_in_memory().await.unwrap();
        let w = week(&pool).await;
        sqlx::query("UPDATE household SET jurisdiction_id='US-TX'").execute(&pool).await.unwrap();
        for (id, grade) in [(&w.eli, "5th grade"), (&w.june, "1st grade")] {
            let patch = StudentPatch {
                grade_label: Some(Some(grade.into())),
                previously_enrolled: Some(true),
                homeschool_start: Some(Some("2026-08-17".into())),
                ..Default::default()
            };
            students::update(&pool, &w.actor, id, patch).await.unwrap();
        }
        let today = NaiveDate::from_ymd_opt(2026, 8, 14).unwrap();
        let doc = withdrawal_letter(&pool, &w.actor, None, today).await.unwrap();
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/documents/tx-withdrawal-letter.snapshot.md");
        if std::env::var("UPDATE_DOCUMENT_SNAPSHOT").is_ok() {
            std::fs::write(path, &doc.markdown).unwrap();
        }
        let expected = std::fs::read_to_string(path).expect("snapshot (UPDATE_DOCUMENT_SNAPSHOT=1 to create)");
        assert_eq!(doc.markdown.replace("\r\n", "\n"), expected.replace("\r\n", "\n"));
        assert!(doc.markdown.contains("withdrawing Eli [LAST NAME] (grade 5) and June [LAST NAME] (grade 1)"));
        assert!(doc.markdown.contains("Beginning August 17, 2026"));

        let one = withdrawal_letter(&pool, &w.actor, Some(&w.june), today).await.unwrap();
        assert!(one.markdown.contains("withdrawing June [LAST NAME] (grade 1) from"));
        let june = crate::auth::Actor {
            role: crate::auth::Role::Student,
            student_id: Some(w.june.clone()),
            ..w.actor.clone()
        };
        assert!(withdrawal_letter(&pool, &june, None, today).await.is_err());
    }
}

/// The letter as a printable PDF (serif body, blank lines between paragraphs, the note at the foot).
pub fn letter_pdf(doc: &Document) -> Vec<u8> {
    use crate::pdf::{Doc, Font};
    let mut pdf = Doc::new(&doc.title);
    pdf.space(36.0);
    for para in doc.markdown.split("\n\n") {
        pdf.text(para, 12.0, Font::Serif);
        pdf.space(10.0);
    }
    pdf.space(24.0);
    pdf.muted(&doc.note, 8.5);
    pdf.finish()
}

#[cfg(test)]
mod pdf_tests {
    use super::*;

    #[test]
    fn letter_pdf_has_the_letter() {
        let d = Document {
            requirement_key: "tx-withdrawal-letter".into(),
            title: "Withdrawal letter".into(),
            markdown: "August 14, 2026\n\n[PRINCIPAL NAME], Principal\n[SCHOOL NAME]\n\nDear [PRINCIPAL NAME],".into(),
            note: "Filled from household data.".into(),
        };
        let bytes = letter_pdf(&d);
        assert!(bytes.starts_with(b"%PDF"));
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("(Dear [PRINCIPAL NAME],)") && text.contains("/Times-Roman"));
    }
}
