//! The household: name, jurisdiction, time zone and school-day hours.

use serde::{Deserialize, Serialize};

use crate::db::Pool;
use crate::ids::new_id;
use crate::time::{now_iso, parse_hm, parse_tz};
use crate::{CoreError, CoreResult};

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Household {
    pub id: String,
    pub name: String,
    pub jurisdiction_id: String,
    pub timezone: String,
    pub day_start: String,
    pub day_end: String,
    pub created_at: String,
    pub updated_at: String,
}

impl Household {
    pub fn tz(&self) -> chrono_tz::Tz {
        parse_tz(&self.timezone).unwrap_or(chrono_tz::UTC)
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HouseholdPatch {
    pub name: Option<String>,
    pub jurisdiction_id: Option<String>,
    pub timezone: Option<String>,
    pub day_start: Option<String>,
    pub day_end: Option<String>,
}

fn validate_name(name: &str) -> CoreResult<()> {
    if name.trim().is_empty() {
        return Err(CoreError::invalid("name", "Name is required"));
    }
    Ok(())
}

pub async fn create(pool: &Pool, name: &str, jurisdiction_id: &str, timezone: &str) -> CoreResult<Household> {
    validate_name(name)?;
    parse_tz(timezone)?;
    let id = new_id();
    let now = now_iso();
    sqlx::query("INSERT INTO household (id,name,jurisdiction_id,timezone,created_at,updated_at) VALUES (?,?,?,?,?,?)")
        .bind(&id)
        .bind(name.trim())
        .bind(jurisdiction_id)
        .bind(timezone)
        .bind(&now)
        .bind(&now)
        .execute(pool)
        .await?;
    crate::categories::seed_defaults(pool, &id).await?;
    get(pool, &id).await
}

pub async fn get(pool: &Pool, id: &str) -> CoreResult<Household> {
    sqlx::query_as("SELECT * FROM household WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| CoreError::not_found("household"))
}

/// Every household (background jobs that run once per household).
pub async fn all(pool: &Pool) -> CoreResult<Vec<Household>> {
    Ok(sqlx::query_as("SELECT * FROM household ORDER BY created_at, id").fetch_all(pool).await?)
}

/// The single household on a desktop/self-hosted install, if set up.
pub async fn first(pool: &Pool) -> CoreResult<Option<Household>> {
    Ok(sqlx::query_as("SELECT * FROM household ORDER BY created_at LIMIT 1").fetch_optional(pool).await?)
}

pub async fn update(pool: &Pool, id: &str, patch: HouseholdPatch) -> CoreResult<Household> {
    let mut h = get(pool, id).await?;
    if let Some(n) = patch.name {
        validate_name(&n)?;
        h.name = n.trim().to_string();
    }
    if let Some(j) = patch.jurisdiction_id {
        h.jurisdiction_id = j;
    }
    if let Some(tz) = patch.timezone {
        parse_tz(&tz)?;
        h.timezone = tz;
    }
    if let Some(s) = patch.day_start {
        parse_hm(&s)?;
        h.day_start = s;
    }
    if let Some(e) = patch.day_end {
        parse_hm(&e)?;
        h.day_end = e;
    }
    if parse_hm(&h.day_end)? <= parse_hm(&h.day_start)? {
        return Err(CoreError::invalid("dayEnd", "Day end must be after day start"));
    }
    sqlx::query(
        "UPDATE household SET name=?, jurisdiction_id=?, timezone=?, day_start=?, day_end=?, updated_at=? WHERE id=?",
    )
    .bind(&h.name)
    .bind(&h.jurisdiction_id)
    .bind(&h.timezone)
    .bind(&h.day_start)
    .bind(&h.day_end)
    .bind(now_iso())
    .bind(id)
    .execute(pool)
    .await?;
    get(pool, id).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;

    #[tokio::test]
    async fn create_get_update() {
        let pool = open_in_memory().await.unwrap();
        let h = create(&pool, "Demo Homeschool", "US-TX", "America/Chicago").await.unwrap();
        assert_eq!(h.day_start, "08:00");
        assert_eq!(get(&pool, &h.id).await.unwrap(), h);
        let u = update(
            &pool,
            &h.id,
            HouseholdPatch { name: Some("Foley Home".into()), day_end: Some("15:30".into()), ..Default::default() },
        )
        .await
        .unwrap();
        assert_eq!(u.name, "Foley Home");
        assert_eq!(u.day_end, "15:30");
        let other = create(&pool, "Other Home", "US-TX", "UTC").await.unwrap();
        let ids: Vec<String> = all(&pool).await.unwrap().into_iter().map(|h| h.id).collect();
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&h.id) && ids.contains(&other.id));
        assert!(matches!(get(&pool, "missing").await, Err(CoreError::NotFound(_))));
    }

    #[tokio::test]
    async fn invalid_timezone() {
        let pool = open_in_memory().await.unwrap();
        assert!(matches!(create(&pool, "H", "US-TX", "Nowhere/Town").await, Err(CoreError::Invalid { .. })));
        let h = create(&pool, "H", "US-TX", "America/Chicago").await.unwrap();
        let r = update(&pool, &h.id, HouseholdPatch { timezone: Some("Bad/Zone".into()), ..Default::default() }).await;
        assert!(matches!(r, Err(CoreError::Invalid { .. })));
    }
}
