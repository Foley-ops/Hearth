//! Compliance engine: jurisdiction packs, evaluation, coverage, documents.

pub mod coverage;
pub mod documents;
pub mod evaluate;
pub mod packs;

use serde::Serialize;

use crate::CoreResult;
use crate::db::Pool;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct JurisdictionOption {
    pub id: String,
    pub name: String,
}

/// Jurisdictions a household may pick: only verified packs. Until packs are loaded into the
/// database (compliance pack loader), the shipped verified Texas pack is the only option.
pub async fn selectable_jurisdictions(pool: &Pool) -> CoreResult<Vec<JurisdictionOption>> {
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT id, name FROM jurisdiction WHERE verified=1 ORDER BY name").fetch_all(pool).await?;
    if rows.is_empty() {
        return Ok(vec![JurisdictionOption { id: "US-TX".into(), name: "Texas".into() }]);
    }
    Ok(rows.into_iter().map(|(id, name)| JurisdictionOption { id, name }).collect())
}
