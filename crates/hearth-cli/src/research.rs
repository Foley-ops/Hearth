//! `hearth-cli research add --doi <doi>`: draft a study from OpenAlex for a maintainer to verify.
//! Drafts go to `packs/research/_drafts.json`, never straight into a shipped pack.

use std::path::Path;

use anyhow::{Context, Result};
use hearth_core::library::research::{StudyInput, draft_from_openalex};
use serde_json::Value;

/// Network fetch (maintainers only; tests use `add_from_work`).
pub async fn fetch_work(doi: &str) -> Result<Value> {
    let doi = doi.trim().trim_start_matches("https://doi.org/");
    let url = format!("https://api.openalex.org/works/doi:{doi}");
    let r = reqwest::Client::builder()
        .user_agent(concat!("hearth-cli/", env!("CARGO_PKG_VERSION"), " (research pack maintenance)"))
        .build()?
        .get(&url)
        .send()
        .await
        .with_context(|| format!("fetching {url}"))?;
    anyhow::ensure!(r.status().is_success(), "OpenAlex answered {}", r.status());
    Ok(r.json().await?)
}

/// Append a draft for `work` to the drafts file; returns the draft.
pub fn add_from_work(work: &Value, drafts: &Path) -> Result<StudyInput> {
    let d = draft_from_openalex(work)?;
    let mut list: Vec<StudyInput> = match std::fs::read_to_string(drafts) {
        Ok(t) => serde_json::from_str(&t).context("reading drafts")?,
        Err(_) => vec![],
    };
    list.retain(|x| x.doi != d.doi || d.doi.is_none());
    list.push(d.clone());
    std::fs::write(drafts, serde_json::to_string_pretty(&list)? + "\n")?;
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drafts_from_a_fixture_response() {
        let work: Value = serde_json::from_str(include_str!("../../../fixtures/openalex/work.json")).unwrap();
        let path = std::env::temp_dir().join(format!("hearth-drafts-{}.json", hearth_core::ids::new_id()));
        let d = add_from_work(&work, &path).unwrap();
        assert_eq!(d.doi.as_deref(), Some("10.0000/example.0001"));
        add_from_work(&work, &path).unwrap();
        let saved: Vec<StudyInput> = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved.len(), 1, "the same DOI is drafted once");
        let _ = std::fs::remove_file(path);
    }
}
