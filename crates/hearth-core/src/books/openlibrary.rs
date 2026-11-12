//! Book lookup by ISBN through Open Library. Only metadata (title, authors, publisher, pages)
//! is read. Any failure means "fill it in by hand"; the app never depends on the network.

use std::path::PathBuf;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;

use super::BookInput;
use super::isbn;
use crate::{CoreError, CoreResult};

#[async_trait]
pub trait OpenLibraryClient: Send + Sync {
    /// Raw `api/books?jscmd=data` JSON for one ISBN-13, or `None` when unknown.
    async fn fetch(&self, isbn13: &str) -> CoreResult<Option<Value>>;
}

/// Parse an `api/books?bibkeys=ISBN:…&format=json&jscmd=data` response.
pub fn parse(isbn13: &str, v: &Value) -> Option<BookInput> {
    let entry = v.get(format!("ISBN:{isbn13}"))?;
    let names = |key: &str| {
        entry
            .get(key)
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|x| x.get("name").and_then(Value::as_str)).collect::<Vec<_>>().join(", "))
    };
    Some(BookInput {
        title: entry.get("title")?.as_str()?.to_string(),
        isbn: Some(isbn13.to_string()),
        authors: names("authors").filter(|s| !s.is_empty()),
        publisher: names("publishers").filter(|s| !s.is_empty()),
        pages: entry.get("number_of_pages").and_then(Value::as_i64),
        kind: "reading".into(),
        openlibrary_id: entry.get("key").and_then(Value::as_str).map(|k| k.trim_start_matches("/books/").to_string()),
    })
}

/// Look up an ISBN; `Ok(None)` when not found or the service is unreachable.
pub async fn lookup(client: &dyn OpenLibraryClient, raw_isbn: &str) -> CoreResult<Option<BookInput>> {
    let isbn13 = isbn::normalize(raw_isbn)?;
    match client.fetch(&isbn13).await {
        Ok(Some(v)) => Ok(parse(&isbn13, &v)),
        Ok(None) => Ok(None),
        Err(e) => {
            tracing::info!("Open Library lookup failed, falling back to manual entry: {e}");
            Ok(None)
        }
    }
}

/// The real client (HTTPS, 10 s timeout, identifying user agent).
pub struct HttpOpenLibrary {
    http: reqwest::Client,
    base: String,
}

impl HttpOpenLibrary {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .user_agent(concat!("Hearth/", env!("CARGO_PKG_VERSION"), " (homeschool app; book lookup)"))
            .build()
            .expect("http client");
        Self { http, base: "https://openlibrary.org".into() }
    }
}

impl Default for HttpOpenLibrary {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl OpenLibraryClient for HttpOpenLibrary {
    async fn fetch(&self, isbn13: &str) -> CoreResult<Option<Value>> {
        let url = format!("{}/api/books?bibkeys=ISBN:{isbn13}&format=json&jscmd=data", self.base);
        let r = self.http.get(url).send().await.map_err(|e| CoreError::Unavailable(e.to_string()))?;
        if !r.status().is_success() {
            return Ok(None);
        }
        let v: Value = r.json().await.map_err(|e| CoreError::Unavailable(e.to_string()))?;
        Ok(v.as_object().is_some_and(|o| !o.is_empty()).then_some(v))
    }
}

/// Test/offline client: reads `<dir>/<isbn13>.json`; missing file = not found.
pub struct FixtureOpenLibrary {
    pub dir: PathBuf,
}

impl FixtureOpenLibrary {
    /// `fixtures/openlibrary` in this repository.
    pub fn repo() -> Self {
        Self { dir: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/openlibrary") }
    }
}

#[async_trait]
impl OpenLibraryClient for FixtureOpenLibrary {
    async fn fetch(&self, isbn13: &str) -> CoreResult<Option<Value>> {
        let path = self.dir.join(format!("{isbn13}.json"));
        match std::fs::read_to_string(path) {
            Ok(s) => Ok(Some(serde_json::from_str(&s).map_err(CoreError::internal)?)),
            Err(_) => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Failing;
    #[async_trait]
    impl OpenLibraryClient for Failing {
        async fn fetch(&self, _: &str) -> CoreResult<Option<Value>> {
            Err(CoreError::Unavailable("offline".into()))
        }
    }

    #[tokio::test]
    async fn lookup_with_fixture_and_fallbacks() {
        let c = FixtureOpenLibrary::repo();
        let b = lookup(&c, "978-1-934124-21-5").await.unwrap().unwrap();
        assert_eq!(b.title, "Prealgebra");
        assert_eq!(b.authors.as_deref(), Some("Richard Rusczyk, David Patrick, Ravi Boppana"));
        assert_eq!(b.publisher.as_deref(), Some("AoPS Inc."));
        assert_eq!(b.pages, Some(704));
        assert_eq!(b.openlibrary_id.as_deref(), Some("OL00000000M"));
        // Unknown ISBN and network failure both fall back to manual entry.
        assert!(lookup(&c, "9780306406157").await.unwrap().is_none());
        assert!(lookup(&Failing, "9780306406157").await.unwrap().is_none());
        // A malformed ISBN is a validation error, not a lookup.
        assert!(lookup(&c, "123").await.is_err());
    }
}
