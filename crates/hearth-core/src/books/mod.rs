//! Books: free-reading books and textbooks share one catalog row per household.

pub mod checks;
pub mod isbn;
pub mod openlibrary;
pub mod pack;
pub mod projection;
pub mod reading;
pub mod structure;
pub mod textbooks;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::auth::Actor;
use crate::db::Pool;
use crate::ids::new_id;
use crate::time::now_iso;
use crate::{CoreError, CoreResult, audit};

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Book {
    pub id: String,
    pub household_id: String,
    pub isbn: Option<String>,
    pub title: String,
    pub authors: Option<String>,
    pub publisher: Option<String>,
    pub pages: Option<i64>,
    pub kind: String,
    pub cover_attachment_id: Option<String>,
    pub openlibrary_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BookInput {
    pub title: String,
    pub isbn: Option<String>,
    pub authors: Option<String>,
    pub publisher: Option<String>,
    pub pages: Option<i64>,
    /// `reading` or `textbook`.
    pub kind: String,
    pub openlibrary_id: Option<String>,
}

fn validate(b: &BookInput) -> CoreResult<Option<String>> {
    if b.title.trim().is_empty() {
        return Err(CoreError::invalid("title", "Title is required"));
    }
    if !["reading", "textbook"].contains(&b.kind.as_str()) {
        return Err(CoreError::invalid("kind", "Pick reading or textbook"));
    }
    if b.pages.is_some_and(|p| p <= 0) {
        return Err(CoreError::invalid("pages", "Pages must be more than zero"));
    }
    b.isbn.as_deref().filter(|s| !s.trim().is_empty()).map(isbn::normalize).transpose()
}

pub async fn create(pool: &Pool, actor: &Actor, b: BookInput) -> CoreResult<Book> {
    let isbn = validate(&b)?;
    let id = new_id();
    let now = now_iso();
    sqlx::query(
        "INSERT INTO book (id,household_id,isbn,title,authors,publisher,pages,kind,openlibrary_id,created_at,updated_at) VALUES (?,?,?,?,?,?,?,?,?,?,?)",
    )
    .bind(&id)
    .bind(&actor.household_id)
    .bind(&isbn)
    .bind(b.title.trim())
    .bind(&b.authors)
    .bind(&b.publisher)
    .bind(b.pages)
    .bind(&b.kind)
    .bind(&b.openlibrary_id)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await?;
    audit::record(pool, Some(actor), "book.create", &id, json!({ "title": b.title })).await?;
    get(pool, &actor.household_id, &id).await
}

pub async fn update(pool: &Pool, actor: &Actor, id: &str, b: BookInput) -> CoreResult<Book> {
    get(pool, &actor.household_id, id).await?;
    let isbn = validate(&b)?;
    sqlx::query("UPDATE book SET isbn=?, title=?, authors=?, publisher=?, pages=?, kind=?, openlibrary_id=?, updated_at=? WHERE id=?")
        .bind(&isbn)
        .bind(b.title.trim())
        .bind(&b.authors)
        .bind(&b.publisher)
        .bind(b.pages)
        .bind(&b.kind)
        .bind(&b.openlibrary_id)
        .bind(now_iso())
        .bind(id)
        .execute(pool)
        .await?;
    audit::record(pool, Some(actor), "book.update", id, json!({})).await?;
    get(pool, &actor.household_id, id).await
}

pub async fn get(pool: &Pool, household_id: &str, id: &str) -> CoreResult<Book> {
    sqlx::query_as("SELECT * FROM book WHERE id=? AND household_id=?")
        .bind(id)
        .bind(household_id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("book"))
}

pub async fn list(pool: &Pool, household_id: &str, kind: Option<&str>) -> CoreResult<Vec<Book>> {
    Ok(sqlx::query_as("SELECT * FROM book WHERE household_id=?1 AND (?2 IS NULL OR kind=?2) ORDER BY title")
        .bind(household_id)
        .bind(kind)
        .fetch_all(pool)
        .await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;
    use crate::testutil;

    #[tokio::test]
    async fn crud_normalizes_isbn() {
        let pool = open_in_memory().await.unwrap();
        let (h, a) = testutil::guardian(&pool).await;
        let b = create(
            &pool,
            &a,
            BookInput {
                title: "Prealgebra".into(),
                isbn: Some("978-1-934124-21-5".into()),
                kind: "textbook".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(b.isbn.as_deref(), Some("9781934124215"));
        assert!(
            create(
                &pool,
                &a,
                BookInput { title: "X".into(), isbn: Some("123".into()), kind: "reading".into(), ..Default::default() }
            )
            .await
            .is_err()
        );
        let u = update(
            &pool,
            &a,
            &b.id,
            BookInput {
                title: "Prealgebra (2nd ed.)".into(),
                kind: "textbook".into(),
                pages: Some(704),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(u.pages, Some(704));
        assert_eq!(list(&pool, &h.id, Some("textbook")).await.unwrap().len(), 1);
        assert!(list(&pool, &h.id, Some("reading")).await.unwrap().is_empty());
    }
}
