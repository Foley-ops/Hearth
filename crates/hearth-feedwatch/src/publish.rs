//! Maintainer actions: approve a pending change into `published/<jurisdiction>.json`, sign it,
//! and verify a signed file. Nothing here fetches anything.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::{DateTime, Datelike, Utc};
use ed25519_dalek::Signer;
use hearth_core::programs::verify::{self, FORMAT, Feed};
use serde_json::{Value, json};

use crate::diff::{self, Pending};
use crate::keys;

pub fn published_path(feeds: &Path, jurisdiction: &str) -> PathBuf {
    feeds.join("published").join(format!("{}.json", jurisdiction.to_lowercase()))
}

/// `2027.3.20.1`; a second publish on the same day becomes `.2`.
pub fn next_version(current: Option<&str>, now: DateTime<Utc>) -> String {
    let day = format!("{}.{}.{}", now.year(), now.month(), now.day());
    match current.and_then(|c| c.strip_prefix(&format!("{day}."))).and_then(|n| n.parse::<u32>().ok()) {
        Some(n) => format!("{day}.{}", n + 1),
        None => format!("{day}.1"),
    }
}

fn short(s: &Option<String>) -> String {
    match s.as_deref().and_then(|x| DateTime::parse_from_rfc3339(x).ok()) {
        Some(d) => d.format("%b %-d, %Y").to_string(),
        None => s.clone().unwrap_or_else(|| "not set".into()),
    }
}

fn describe(p: &Pending) -> String {
    let cycle = p.cycle.replace('-', "–");
    let mut parts = Vec::new();
    if p.before.opens != p.after.opens {
        parts.push(match &p.before.opens {
            None => format!("{cycle} opens {}", short(&p.after.opens)),
            Some(_) => format!("{cycle} open moved from {} to {}", short(&p.before.opens), short(&p.after.opens)),
        });
    }
    if p.before.closes != p.after.closes {
        parts.push(match &p.before.closes {
            None => format!("{cycle} closes {}", short(&p.after.closes)),
            Some(_) => format!("{cycle} close changed from {} to {}", short(&p.before.closes), short(&p.after.closes)),
        });
    }
    parts.join("; ")
}

/// Merge pending change `id` into the published feed. Returns the published file.
pub fn approve(feeds: &Path, id: &str, by: &str, now: DateTime<Utc>) -> Result<PathBuf> {
    if by.trim().is_empty() {
        bail!("--by is required: say who checked this against the official page");
    }
    let pending_dir = feeds.join("pending");
    let p = diff::read_pending(&pending_dir, id)?;
    let path = published_path(feeds, &p.jurisdiction);
    let mut feed: Feed = match diff::read_published(feeds, &p.jurisdiction)? {
        Some(f) => f,
        None => Feed {
            format: FORMAT.into(),
            jurisdiction: p.jurisdiction.clone(),
            version: String::new(),
            generated_at: String::new(),
            windows: vec![],
        },
    };
    let pos = feed.windows.iter().position(|w| w.get("id").and_then(Value::as_str) == Some(p.window_id.as_str()));
    let w = match pos {
        Some(i) => &mut feed.windows[i],
        None => {
            feed.windows.push(json!({
                "id": p.window_id,
                "program": p.program,
                "cycle": format!("{} application", p.cycle),
                "status": "announced",
                "timezone": "America/Chicago",
                "projected": null,
                "official": null,
                "sources": [],
                "history": [],
                "watch": [],
                "links": {}
            }));
            feed.windows.last_mut().expect("just pushed")
        }
    };
    w["official"] = json!({ "opens": p.after.opens, "closes": p.after.closes });
    if w["status"] == "projected" {
        w["status"] = json!("announced");
    }
    let change = format!("{} (approved by {})", describe(&p), by.trim());
    let mut history = w["history"].as_array().cloned().unwrap_or_default();
    history.insert(0, json!({ "date": now.format("%Y-%m-%d").to_string(), "change": change }));
    w["history"] = Value::Array(history);
    for s in w["sources"].as_array_mut().into_iter().flatten() {
        if p.evidence.iter().any(|c| Some(c.source_url.as_str()) == s["url"].as_str()) {
            s["checked"] = json!(p.created_at);
            s["result"] = json!("Dates posted");
        }
    }
    feed.version = next_version(Some(&feed.version).filter(|v| !v.is_empty()).map(String::as_str), now);
    feed.generated_at = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    std::fs::create_dir_all(path.parent().expect("published dir"))?;
    std::fs::write(&path, serde_json::to_string_pretty(&feed)? + "\n")?;
    // Keep the reviewed proposal for the record.
    let done = pending_dir.join("approved");
    std::fs::create_dir_all(&done)?;
    std::fs::rename(pending_dir.join(format!("{id}.json")), done.join(format!("{id}.json")))?;
    Ok(path)
}

/// Sign `file` with the secret from `HEARTH_FEED_SK`; writes `<file>.sig`.
pub fn sign(file: &Path, secret: &str) -> Result<PathBuf> {
    let sk = keys::signing_key(secret)?;
    let bytes = std::fs::read(file).with_context(|| file.display().to_string())?;
    let sig_path = PathBuf::from(format!("{}.sig", file.display()));
    std::fs::write(&sig_path, STANDARD.encode(sk.sign(&bytes).to_bytes()))?;
    Ok(sig_path)
}

/// Verify `file` against `<file>.sig` with the key in `public_key_file`.
pub fn verify_file(file: &Path, public_key_file: &Path) -> Result<Feed> {
    let key = verify::parse_key(&std::fs::read_to_string(public_key_file)?).map_err(|e| anyhow::anyhow!("{e}"))?;
    let bytes = std::fs::read(file)?;
    let sig = std::fs::read_to_string(format!("{}.sig", file.display())).ok();
    verify::verify_with(&key, &bytes, sig.as_deref(), None).map_err(|e| anyhow::anyhow!("{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extract::candidates;
    use crate::sources::load_dir;

    fn repo(p: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(p)
    }

    /// A feeds dir with the announced fixture published and the extension page proposed.
    pub(crate) fn setup() -> (PathBuf, String) {
        let feeds = std::env::temp_dir().join(format!("hearth-feeds-{}", hearth_core::ids::new_id()));
        std::fs::create_dir_all(feeds.join("published")).unwrap();
        std::fs::copy(repo("fixtures/feeds/us-tx.announced.json"), feeds.join("published/us-tx.json")).unwrap();
        let tefa = load_dir(&repo("feeds/sources")).unwrap().into_iter().find(|p| p.program == "us-tx/tefa").unwrap();
        let html = std::fs::read_to_string(repo("fixtures/html/tefa-extended.html")).unwrap();
        let found = candidates(&tefa.sources[0], &html);
        let published = diff::read_published(&feeds, "US-TX").unwrap();
        let p = diff::propose(&tefa, published.as_ref(), &found, "2027-03-20T14:00:00Z").unwrap();
        diff::write_pending(&feeds.join("pending"), &p).unwrap();
        (feeds, p.id)
    }

    #[test]
    fn versions() {
        let now: DateTime<Utc> = "2027-03-20T15:00:00Z".parse().unwrap();
        assert_eq!(next_version(None, now), "2027.3.20.1");
        assert_eq!(next_version(Some("2027.1.20.1"), now), "2027.3.20.1");
        assert_eq!(next_version(Some("2027.3.20.1"), now), "2027.3.20.2");
    }

    #[test]
    fn approve_sign_verify() {
        let (feeds, id) = setup();
        let now: DateTime<Utc> = "2027-03-20T15:00:00Z".parse().unwrap();
        assert!(approve(&feeds, &id, " ", now).is_err(), "a reviewer name is required");
        let path = approve(&feeds, &id, "Sam", now).unwrap();
        let feed: Feed = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(feed.version, "2027.3.20.1");
        let w = &feed.windows[0];
        assert_eq!(w["official"]["closes"], "2027-04-13T23:59:00-05:00");
        assert_eq!(w["official"]["opens"], "2027-02-03T09:00:00-06:00");
        assert_eq!(
            w["history"][0]["change"],
            "2027–28 close changed from Mar 30, 2027 to Apr 13, 2027 (approved by Sam)"
        );
        assert_eq!(w["history"].as_array().unwrap().len(), 3);
        assert!(feeds.join(format!("pending/approved/{id}.json")).exists());
        assert!(!feeds.join(format!("pending/{id}.json")).exists());

        let secret = keys::keygen(&feeds, false).unwrap();
        sign(&path, &secret).unwrap();
        let ok = verify_file(&path, &feeds.join("public.key")).unwrap();
        assert_eq!(ok.version, "2027.3.20.1");
        // Any change after signing fails verification.
        let mut bytes = std::fs::read(&path).unwrap();
        bytes.push(b' ');
        std::fs::write(&path, bytes).unwrap();
        assert!(verify_file(&path, &feeds.join("public.key")).unwrap_err().to_string().contains("signature"));
        let _ = std::fs::remove_dir_all(feeds);
    }
}
