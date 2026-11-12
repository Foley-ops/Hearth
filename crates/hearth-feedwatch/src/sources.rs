//! Watched sources (`feeds/sources/*.yaml`, PROJECT §B9).

use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Pattern {
    pub name: String,
    pub regex: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Extract {
    pub kind: String,
    #[serde(default)]
    pub patterns: Vec<Pattern>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Source {
    pub url: String,
    #[serde(default)]
    pub name: Option<String>,
    pub role: String,
    pub extract: Extract,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Program {
    /// `us-tx/tefa`.
    pub program: String,
    #[serde(default)]
    pub name: Option<String>,
    pub jurisdiction: String,
    pub cycle_hint: String,
    #[serde(default = "default_tz")]
    pub timezone: String,
    pub sources: Vec<Source>,
    #[serde(default)]
    pub schedule: Option<String>,
}

fn default_tz() -> String {
    "America/Chicago".into()
}

impl Program {
    /// `us-tx/tefa` → `us-tx-tefa` (file-safe).
    pub fn slug(&self) -> String {
        self.program.replace('/', "-")
    }
}

pub fn parse(yaml: &str) -> Result<Program> {
    let p: Program = serde_yaml_ng::from_str(yaml).context("not a valid source file")?;
    if !p.program.contains('/') {
        bail!("program must look like us-tx/tefa");
    }
    if p.sources.is_empty() {
        bail!("{}: no sources", p.program);
    }
    for s in &p.sources {
        if !s.url.starts_with("https://") && !s.url.starts_with("http://127.0.0.1") {
            bail!("{}: sources must be https ({})", p.program, s.url);
        }
        if s.extract.kind != "html_text" {
            bail!("{}: unknown extract kind {}", p.program, s.extract.kind);
        }
        for pat in &s.extract.patterns {
            regex::Regex::new(&pat.regex).with_context(|| format!("{}: bad pattern {}", p.program, pat.name))?;
        }
    }
    Ok(p)
}

/// Every `*.yaml` in `dir`, sorted by file name.
pub fn load_dir(dir: &Path) -> Result<Vec<Program>> {
    let mut paths: Vec<_> = std::fs::read_dir(dir)
        .with_context(|| format!("reading {}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "yaml" || x == "yml"))
        .collect();
    paths.sort();
    paths.iter().map(|p| parse(&std::fs::read_to_string(p)?).with_context(|| p.display().to_string())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn repo_sources() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../feeds/sources")
    }

    #[test]
    fn parses_the_tefa_source_file() {
        let all = load_dir(&repo_sources()).unwrap();
        let tefa = all.iter().find(|p| p.program == "us-tx/tefa").unwrap();
        assert_eq!(tefa.jurisdiction, "US-TX");
        assert_eq!(tefa.cycle_hint, "2027-28");
        assert_eq!(tefa.slug(), "us-tx-tefa");
        assert_eq!(tefa.sources.len(), 2);
        assert_eq!(tefa.sources[0].role, "primary");
        assert_eq!(tefa.sources[0].extract.patterns[0].name, "window");
        assert_eq!(tefa.schedule.as_deref(), Some("0 */6 * * *"));
    }

    #[test]
    fn rejects_bad_sources() {
        assert!(parse("program: x\njurisdiction: US-TX\ncycle_hint: '1'\nsources: []").is_err());
        let bad_re = "program: a/b\njurisdiction: US-TX\ncycle_hint: '1'\nsources:\n  - url: https://x.org\n    role: primary\n    extract: { kind: html_text, patterns: [{ name: w, regex: '(' }] }";
        assert!(parse(bad_re).is_err());
    }
}
