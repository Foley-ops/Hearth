//! `hearth-cli pack new-state <code> --name <name>`: an empty, unverified compliance pack for a
//! maintainer to research and fill in. It never contains requirements: those need a person.

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

pub fn state_skeleton(code: &str, name: &str) -> Result<String> {
    let code = code.trim().to_uppercase();
    let ok = code.len() == 5 && code.starts_with("US-") && code[3..].chars().all(|c| c.is_ascii_uppercase());
    if !ok {
        bail!("use a code like US-CA");
    }
    Ok(format!(
        "# {name} compliance pack: DRAFT.\n\
         # A maintainer must research the state's homeschool law, cite official sources, write each\n\
         # requirement, set last_verified, and only then set verified: true. Until then Hearth never\n\
         # offers this jurisdiction.\n\
         jurisdiction: {code}\n\
         name: {name}\n\
         version: 0.0.0\n\
         last_verified: 2026-11-12\n\
         verified: false\n\
         sources: []\n\
         requirements: []\n"
    ))
}

/// Write `<dir>/<code lowercased>/pack.yaml`; refuses to overwrite.
pub fn write_state(dir: &Path, code: &str, name: &str) -> Result<PathBuf> {
    let text = state_skeleton(code, name)?;
    let folder = dir.join(code.trim().to_lowercase());
    let file = folder.join("pack.yaml");
    if file.exists() {
        bail!("{} already exists", file.display());
    }
    std::fs::create_dir_all(&folder)?;
    std::fs::write(&file, text)?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skeletons_are_empty_unverified_drafts() {
        let t = state_skeleton("us-ca", "California").unwrap();
        let p = hearth_core::compliance::packs::parse(&t).unwrap();
        assert!(!p.verified && p.requirements.is_empty() && p.sources.is_empty());
        assert_eq!(p.jurisdiction, "US-CA");
        assert!(state_skeleton("California", "x").is_err());
    }
}
