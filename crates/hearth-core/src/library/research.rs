//! Research pack (`hearth-research/1`): studies about homeschooling with an honest evidence label
//! (peer-reviewed journal, government report, advocacy organization) and design. Only verified
//! entries ship; `hearth-cli research add --doi` drafts new ones from OpenAlex for a maintainer.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::db::Pool;
use crate::{CoreError, CoreResult};

pub const FORMAT: &str = "hearth-research/1";
pub const BUILTIN: &str = include_str!("../../../../packs/research/core.json");
pub const EVIDENCE: [&str; 3] = ["Peer-reviewed journal", "Government report", "Advocacy organization"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ResearchPack {
    pub format: String,
    pub id: String,
    pub version: String,
    pub title: String,
    pub categories: Vec<String>,
    pub studies: Vec<StudyInput>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StudyInput {
    pub id: String,
    pub title: String,
    pub authors: String,
    #[serde(default)]
    pub venue: Option<String>,
    #[serde(default)]
    pub year: Option<i64>,
    pub evidence: String,
    #[serde(default)]
    pub design: Option<String>,
    pub categories: Vec<String>,
    pub summary: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub doi: Option<String>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Study {
    pub id: String,
    pub pack_id: String,
    pub title: String,
    pub authors: String,
    pub venue: Option<String>,
    pub year: Option<i64>,
    pub evidence_label: String,
    pub design: Option<String>,
    pub categories_json: String,
    pub summary: String,
    pub url: Option<String>,
    pub doi: Option<String>,
}

pub fn parse(json: &str) -> CoreResult<ResearchPack> {
    let p: ResearchPack =
        serde_json::from_str(json).map_err(|e| CoreError::invalid("pack", format!("Not a research pack: {e}")))?;
    if p.format != FORMAT {
        return Err(CoreError::invalid("pack", format!("Unknown format {}", p.format)));
    }
    for s in &p.studies {
        if !EVIDENCE.contains(&s.evidence.as_str()) {
            return Err(CoreError::invalid("pack", format!("{}: unverified evidence label '{}'", s.id, s.evidence)));
        }
        if s.summary.trim().is_empty() {
            return Err(CoreError::invalid("pack", format!("{}: needs a plain-language summary", s.id)));
        }
        if let Some(c) = s.categories.iter().find(|c| !p.categories.contains(c)) {
            return Err(CoreError::invalid("pack", format!("{}: unknown category {c}", s.id)));
        }
    }
    Ok(p)
}

/// Load a research pack: a built-in one (`owner` None, shared by every household) or a plugin's,
/// into the installing household's catalog (ADR-177). Another household's rows are never replaced.
pub async fn load(pool: &Pool, p: &ResearchPack, owner: Option<&crate::plugins::Owner<'_>>) -> CoreResult<()> {
    // A plugin's studies come as '<plugin id>#research' and get namespaced ids (Plugin API v1 §4).
    let pack_id = owner.map(|o| o.sub_pack("research")).unwrap_or_else(|| p.id.clone());
    let household = owner.map(|o| o.household);
    let mut tx = pool.begin().await?;
    let n = sqlx::query(
        "INSERT INTO pack (id, kind, version, title, manifest_json, enabled, installed_at, household_id)
         VALUES (?1,'research',?2,?3,?4,1,?5,?6)
         ON CONFLICT(id) DO UPDATE SET version=?2, title=?3, manifest_json=?4, household_id=?6
         WHERE pack.household_id IS NOT DISTINCT FROM ?6 OR (pack.household_id IS NULL AND instr(pack.id, '#') > 0)",
    )
    .bind(&pack_id)
    .bind(&p.version)
    .bind(&p.title)
    .bind(serde_json::json!({ "format": p.format, "categories": p.categories }).to_string())
    .bind(crate::time::now_iso())
    .bind(household)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if n == 0 {
        return Err(CoreError::Conflict(format!("{pack_id} is already in use")));
    }
    sqlx::query("DELETE FROM study WHERE pack_id=?").bind(&pack_id).execute(&mut *tx).await?;
    for s in &p.studies {
        sqlx::query(
            "INSERT INTO study (id, pack_id, title, authors, venue, year, evidence_label, design, categories_json, summary, url, doi, source_pack_id, household_id)
             VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
        )
        .bind(match owner {
            Some(o) => o.id("study", &s.id),
            None => format!("{}:{}", p.id, s.id),
        })
        .bind(&pack_id)
        .bind(&s.title)
        .bind(&s.authors)
        .bind(&s.venue)
        .bind(s.year)
        .bind(&s.evidence)
        .bind(&s.design)
        .bind(serde_json::to_string(&s.categories).map_err(CoreError::internal)?)
        .bind(&s.summary)
        .bind(&s.url)
        .bind(&s.doi)
        .bind(owner.map(|o| o.plugin))
        .bind(household)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

pub async fn ensure_builtin(pool: &Pool) -> CoreResult<()> {
    load(pool, &parse(BUILTIN)?, None).await
}

/// The category list from the research packs a household sees (in pack order) and their studies
/// (ADR-177): the shared built-in pack and its own plugins' packs while it has them enabled.
pub async fn studies(pool: &Pool, household_id: &str) -> CoreResult<(Vec<String>, Vec<Study>)> {
    let manifests: Vec<String> = sqlx::query_scalar(
        "SELECT manifest_json FROM pack WHERE kind='research' AND enabled=1
         AND (household_id IS NULL OR household_id = ?1)
         AND (instr(id, '#') = 0 OR substr(id, 1, instr(id, '#') - 1) IN
              (SELECT plugin_id FROM active_install WHERE household_id = ?1))
         ORDER BY installed_at, id",
    )
    .bind(household_id)
    .fetch_all(pool)
    .await?;
    let mut cats: Vec<String> = Vec::new();
    for m in manifests {
        let v: Value = serde_json::from_str(&m).unwrap_or(Value::Null);
        for c in v.get("categories").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            if !cats.iter().any(|x| x == c) {
                cats.push(c.to_string());
            }
        }
    }
    let list =
        sqlx::query_as(
            "SELECT s.* FROM study s JOIN pack p ON p.id = s.pack_id WHERE p.enabled = 1
             AND (s.household_id IS NULL OR s.household_id = ?1)
             AND (s.source_pack_id IS NULL OR s.source_pack_id IN (SELECT plugin_id FROM active_install WHERE household_id = ?1))
             ORDER BY s.rowid",
        )
            .bind(household_id)
            .fetch_all(pool)
            .await?;
    Ok((cats, list))
}

/// Draft a study from an OpenAlex work record. The evidence label and summary are left for a
/// maintainer to fill in after reading the paper; drafts never pass `parse` until they do.
pub fn draft_from_openalex(work: &Value) -> CoreResult<StudyInput> {
    let title = work
        .get("display_name")
        .and_then(Value::as_str)
        .ok_or_else(|| CoreError::invalid("doi", "OpenAlex returned no title"))?;
    let authors: Vec<&str> = work
        .get("authorships")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|a| a.pointer("/author/display_name").and_then(Value::as_str))
        .collect();
    let authors = match authors.as_slice() {
        [] => String::new(),
        [one] => one.to_string(),
        [a, b] => format!("{a} & {b}"),
        [a, ..] => format!("{a} et al."),
    };
    let doi = work.get("doi").and_then(Value::as_str).map(|d| d.trim_start_matches("https://doi.org/").to_string());
    let slug: String =
        title.to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric() || *c == ' ').collect::<String>();
    let year = work.get("publication_year").and_then(Value::as_i64);
    Ok(StudyInput {
        id: format!("{}-{}", slug.split_whitespace().take(4).collect::<Vec<_>>().join("-"), year.unwrap_or(0)),
        title: title.to_string(),
        authors,
        venue: work.pointer("/primary_location/source/display_name").and_then(Value::as_str).map(str::to_string),
        year,
        evidence: "UNVERIFIED: set to Peer-reviewed journal, Government report or Advocacy organization".into(),
        design: None,
        categories: vec![],
        summary: String::new(),
        url: work.pointer("/primary_location/landing_page_url").and_then(Value::as_str).map(str::to_string),
        doi,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::open_in_memory;

    #[tokio::test]
    async fn exactly_the_four_verified_studies() {
        let pool = open_in_memory().await.unwrap();
        let (cats, list) = studies(&pool, "h").await.unwrap();
        assert_eq!(cats.len(), 9);
        assert_eq!(cats[0], "Overviews & reviews");
        let titles: Vec<_> = list.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Homeschooling: An Updated Comprehensive Survey of the Research",
                "Homeschooling: A Comprehensive Survey of the Research",
                "Homeschooling in the United States: 2003",
                "Homeschooling growing: Multiple data points show increase 2012 to 2016 and later"
            ]
        );
        assert_eq!(list[3].evidence_label, "Advocacy organization");
        assert!(list.iter().all(|s| s.url.is_none() && s.doi.is_none()), "no invented links");
    }

    #[test]
    fn openalex_drafts_need_a_maintainer() {
        let work: Value = serde_json::from_str(
            &std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/openalex/work.json"))
                .unwrap(),
        )
        .unwrap();
        let d = draft_from_openalex(&work).unwrap();
        assert_eq!(d.authors, "A. Example & B. Sample");
        assert_eq!(
            (d.venue.as_deref(), d.year, d.doi.as_deref()),
            (Some("Journal of Examples"), Some(2021), Some("10.0000/example.0001"))
        );
        assert!(d.summary.is_empty() && d.evidence.starts_with("UNVERIFIED"));
        // A pack with the draft in it is refused until the maintainer finishes it.
        let mut pack = parse(BUILTIN).unwrap();
        pack.studies.push(d);
        assert!(parse(&serde_json::to_string(&pack).unwrap()).is_err());
    }
}
