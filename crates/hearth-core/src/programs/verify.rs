//! Program feed verification (PROJECT §B, "Program feed"): ed25519 over the exact file bytes, the
//! signature base64 in `<jurisdiction>.json.sig`, checked against `feeds/public.key` compiled in.
//! Unsigned, tampered, malformed or older-version feeds are rejected; the caller keeps its last good state.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const FORMAT: &str = "hearth-programs/1";

/// The feed publisher's public key (base64, 32 bytes).
const BUNDLED_KEY: &str = include_str!("../../../../feeds/public.key");

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Feed {
    pub format: String,
    pub jurisdiction: String,
    pub version: String,
    pub generated_at: String,
    #[serde(default)]
    pub windows: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeedError {
    Unsigned,
    BadSignature,
    Malformed(String),
    Older { have: String, got: String },
}

impl std::fmt::Display for FeedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FeedError::Unsigned => write!(f, "The feed has no signature"),
            FeedError::BadSignature => write!(f, "The feed signature does not match"),
            FeedError::Malformed(m) => write!(f, "The feed is not valid: {m}"),
            FeedError::Older { have, got } => write!(f, "The feed is older ({got}) than what we have ({have})"),
        }
    }
}

pub fn parse_key(b64: &str) -> Result<VerifyingKey, FeedError> {
    let bytes = STANDARD.decode(b64.trim()).map_err(|_| FeedError::Malformed("public key is not base64".into()))?;
    let arr: [u8; 32] = bytes.try_into().map_err(|_| FeedError::Malformed("public key must be 32 bytes".into()))?;
    VerifyingKey::from_bytes(&arr).map_err(|_| FeedError::Malformed("not an ed25519 public key".into()))
}

pub fn bundled_key() -> VerifyingKey {
    parse_key(BUNDLED_KEY).expect("feeds/public.key is a valid ed25519 key")
}

/// Compare dotted numeric versions ("2026.11.12.1"); non-numeric parts compare as text.
pub fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    let parts = |s: &str| s.split('.').map(|p| p.parse::<u64>().map_err(|_| p.to_string())).collect::<Vec<_>>();
    let (pa, pb) = (parts(a), parts(b));
    for i in 0..pa.len().max(pb.len()) {
        let ord = match (pa.get(i), pb.get(i)) {
            (Some(Ok(x)), Some(Ok(y))) => x.cmp(y),
            (Some(x), Some(y)) => format!("{x:?}").cmp(&format!("{y:?}")),
            (Some(_), None) => std::cmp::Ordering::Greater,
            (None, Some(_)) => std::cmp::Ordering::Less,
            (None, None) => std::cmp::Ordering::Equal,
        };
        if ord.is_ne() {
            return ord;
        }
    }
    std::cmp::Ordering::Equal
}

/// Verify `bytes` against `sig_b64` with `key`, parse it, and refuse anything older than `have`.
pub fn verify_with(
    key: &VerifyingKey,
    bytes: &[u8],
    sig_b64: Option<&str>,
    have: Option<&str>,
) -> Result<Feed, FeedError> {
    let sig_b64 = sig_b64.map(str::trim).filter(|s| !s.is_empty()).ok_or(FeedError::Unsigned)?;
    let raw = STANDARD.decode(sig_b64).map_err(|_| FeedError::BadSignature)?;
    let arr: [u8; 64] = raw.try_into().map_err(|_| FeedError::BadSignature)?;
    key.verify_strict(bytes, &Signature::from_bytes(&arr)).map_err(|_| FeedError::BadSignature)?;
    let feed: Feed = serde_json::from_slice(bytes).map_err(|e| FeedError::Malformed(e.to_string()))?;
    if feed.format != FORMAT {
        return Err(FeedError::Malformed(format!("unknown format {}", feed.format)));
    }
    if let Some(have) = have
        && compare_versions(&feed.version, have).is_lt()
    {
        return Err(FeedError::Older { have: have.to_string(), got: feed.version });
    }
    Ok(feed)
}

/// Verify with the bundled publisher key.
pub fn verify(bytes: &[u8], sig_b64: Option<&str>, have: Option<&str>) -> Result<Feed, FeedError> {
    verify_with(&bundled_key(), bytes, sig_b64, have)
}

#[cfg(test)]
pub(crate) mod testkey {
    //! A deterministic, test-only signing key for fixture feeds. Never used outside tests.
    use base64::Engine;
    use ed25519_dalek::{Signer, SigningKey};

    pub const SEED: [u8; 32] = [7; 32];

    pub fn signing() -> SigningKey {
        SigningKey::from_bytes(&SEED)
    }

    pub fn sign(bytes: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(signing().sign(bytes).to_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/../../fixtures/feeds/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }
    fn sig(name: &str) -> String {
        String::from_utf8(fixture(&format!("{name}.sig"))).unwrap()
    }

    /// Regenerate the signed fixtures with `UPDATE_FEED_FIXTURES=1` (test key only).
    #[test]
    fn fixtures_are_signed_by_the_test_key() {
        let dir = format!("{}/../../fixtures/feeds", env!("CARGO_MANIFEST_DIR"));
        if std::env::var("UPDATE_FEED_FIXTURES").is_ok() {
            for name in [
                "us-tx.valid.json",
                "us-tx.older.json",
                "us-tx.newer.json",
                "us-tx.projected.json",
                "us-tx.announced.json",
                "us-tx.open.json",
                "us-tx.closed.json",
            ] {
                let bytes = std::fs::read(format!("{dir}/{name}")).unwrap();
                std::fs::write(format!("{dir}/{name}.sig"), testkey::sign(&bytes)).unwrap();
            }
            let pk = base64::engine::general_purpose::STANDARD.encode(testkey::signing().verifying_key().to_bytes());
            std::fs::write(format!("{dir}/test.pub"), pk).unwrap();
        }
        assert_eq!(
            parse_key(&String::from_utf8(fixture("test.pub")).unwrap()).unwrap(),
            testkey::signing().verifying_key()
        );
    }

    #[test]
    fn valid_tampered_unsigned_older() {
        let key = testkey::signing().verifying_key();
        let valid = fixture("us-tx.valid.json");
        let feed = verify_with(&key, &valid, Some(&sig("us-tx.valid.json")), None).unwrap();
        assert_eq!((feed.jurisdiction.as_str(), feed.version.as_str()), ("US-TX", "2026.11.12.1"));
        assert_eq!(feed.windows[0]["id"], "us-tx/tefa/2027-28");

        // Tampered: the valid signature over changed bytes.
        let tampered = fixture("us-tx.tampered.json");
        assert_ne!(tampered, valid);
        assert_eq!(verify_with(&key, &tampered, Some(&sig("us-tx.valid.json")), None), Err(FeedError::BadSignature));
        // Unsigned.
        assert_eq!(verify_with(&key, &valid, None, None), Err(FeedError::Unsigned));
        assert_eq!(verify_with(&key, &valid, Some("  "), None), Err(FeedError::Unsigned));
        // Signed by someone else: the bundled (publisher) key does not accept test-key signatures.
        assert_eq!(verify(&valid, Some(&sig("us-tx.valid.json")), None), Err(FeedError::BadSignature));
        // Older than what we have.
        let older = fixture("us-tx.older.json");
        let err = verify_with(&key, &older, Some(&sig("us-tx.older.json")), Some("2026.11.12.1")).unwrap_err();
        assert_eq!(err, FeedError::Older { have: "2026.11.12.1".into(), got: "2026.11.2.1".into() });
        // Same or newer is fine.
        assert!(verify_with(&key, &valid, Some(&sig("us-tx.valid.json")), Some("2026.11.12.1")).is_ok());
        let newer = fixture("us-tx.newer.json");
        assert!(verify_with(&key, &newer, Some(&sig("us-tx.newer.json")), Some("2026.11.12.1")).is_ok());
    }

    /// The UI/e2e fixtures (S159): four window states, all signed by the test key. The projected one
    /// reflects what was known on 2026-11-12.
    #[test]
    fn state_fixtures_verify() {
        let key = testkey::signing().verifying_key();
        for (name, status) in [
            ("us-tx.projected.json", "projected"),
            ("us-tx.announced.json", "announced"),
            ("us-tx.open.json", "open"),
            ("us-tx.closed.json", "closed"),
        ] {
            let feed = verify_with(&key, &fixture(name), Some(&sig(name)), None).unwrap();
            assert_eq!(feed.windows[0]["status"], status, "{name}");
        }
        let p = verify_with(&key, &fixture("us-tx.projected.json"), Some(&sig("us-tx.projected.json")), None).unwrap();
        let w = &p.windows[0];
        assert!(w["official"].is_null(), "2027–28 dates not announced");
        assert_eq!(w["projected"]["label"], "early February 2027");
        assert_eq!(w["projected"]["basis"], "2026-27 window opened 2026-02-04");
        assert!(w["history"][0]["change"].as_str().unwrap().contains("extended from Mar 17 to Mar 31"));
        assert_eq!(w["watch"][0]["from"], "2027-01-12");
        assert_eq!(w["watch"][0]["to"], "2027-05-31");
    }

    #[test]
    fn versions_compare_numerically() {
        use std::cmp::Ordering::*;
        assert_eq!(compare_versions("2026.11.12.1", "2026.11.2.1"), Greater);
        assert_eq!(compare_versions("2026.11.12", "2026.11.12.1"), Less);
        assert_eq!(compare_versions("2026.11.12.1", "2026.11.12.1"), Equal);
    }

    #[test]
    fn bundled_key_parses() {
        let _ = bundled_key();
    }
}
