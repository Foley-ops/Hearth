//! Package signatures (Plugin API v1 §10).
//!
//! `SIGNATURE` (at the package root) is JSON: `{ "alg": "ed25519", "publisher", "key", "sig" }`.
//! `key` is the publisher's base64 ed25519 public key and `sig` signs the package digest:
//! SHA-256 over `hearth-plugin-signature/1\n` followed by `<path>\0<sha256 hex>\n` for every
//! other file, sorted by path. Changing, adding or removing any file breaks the signature.
//!
//! Outcomes: **verified** (a key this Hearth trusts: the Hearth maintainers' key or one the
//! operator configured), **unknown key** (valid signature, but nobody vouches for the key), **unsigned**
//! (installs only with the guardian's override and a warning), **invalid** (never installs).

use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::package::{SIGNATURE_FILE, unzip};
use crate::{CoreError, CoreResult};

/// The Hearth maintainers' plugin key (development key until the key ceremony; DEFERRED.md).
const MAINTAINERS_KEY: &str = include_str!("../../../../packs/keys/maintainers.pub");
pub const MAINTAINERS: &str = "Hearth maintainers";

/// A publisher key this Hearth trusts (from configuration).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TrustedKey {
    pub name: String,
    /// Base64 ed25519 public key.
    pub key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct SignatureFile {
    alg: String,
    publisher: String,
    key: String,
    sig: String,
}

/// The digest a signature covers.
pub fn digest(files: &BTreeMap<String, Vec<u8>>) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"hearth-plugin-signature/1\n");
    for (path, bytes) in files.iter().filter(|(p, _)| p.as_str() != SIGNATURE_FILE) {
        let file_hash: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
        h.update(path.as_bytes());
        h.update([0u8]);
        h.update(file_hash.as_bytes());
        h.update(b"\n");
    }
    h.finalize().into()
}

fn parse_key(b64: &str) -> Option<VerifyingKey> {
    let bytes: [u8; 32] = STANDARD.decode(b64.trim()).ok()?.try_into().ok()?;
    VerifyingKey::from_bytes(&bytes).ok()
}

pub fn maintainers_key() -> String {
    MAINTAINERS_KEY.trim().to_string()
}

/// Sign a package: returns the package with `SIGNATURE` added (or replaced).
pub fn sign(package: &[u8], key: &SigningKey, publisher: &str) -> CoreResult<Vec<u8>> {
    let mut files = unzip(package)?;
    files.remove(SIGNATURE_FILE);
    let sig = key.sign(&digest(&files));
    let file = SignatureFile {
        alg: "ed25519".into(),
        publisher: publisher.trim().into(),
        key: STANDARD.encode(key.verifying_key().to_bytes()),
        sig: STANDARD.encode(sig.to_bytes()),
    };
    files.insert(SIGNATURE_FILE.into(), serde_json::to_vec_pretty(&file).map_err(CoreError::internal)?);
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    Ok(super::package::build(&refs))
}

/// Verify a package against the trusted keys. Never fails for an unsigned package: the status says so.
pub fn verify(package: &[u8], trusted: &[TrustedKey]) -> CoreResult<Value> {
    let files = unzip(package)?;
    let Some(raw) = files.get(SIGNATURE_FILE) else { return Ok(json!({ "status": "unsigned" })) };
    let invalid = |why: &str| json!({ "status": "invalid", "reason": why });
    let Ok(file) = serde_json::from_slice::<SignatureFile>(raw) else {
        return Ok(invalid("SIGNATURE is not readable"));
    };
    if file.alg != "ed25519" {
        return Ok(invalid("unknown signature algorithm"));
    }
    let Some(key) = parse_key(&file.key) else { return Ok(invalid("the signing key is not an ed25519 key")) };
    let Some(sig) = STANDARD.decode(file.sig.trim()).ok().and_then(|b| Signature::from_slice(&b).ok()) else {
        return Ok(invalid("the signature is not readable"));
    };
    if key.verify(&digest(&files), &sig).is_err() {
        return Ok(invalid("the package was changed after it was signed"));
    }
    // Only the bundled key is the maintainers' key; configured keys can never claim to be it.
    let maintainers = parse_key(&maintainers_key()).is_some_and(|k| k == key);
    let known = std::iter::once(TrustedKey { name: MAINTAINERS.into(), key: maintainers_key() })
        .chain(trusted.iter().cloned())
        .find(|t| parse_key(&t.key).is_some_and(|k| k == key));
    Ok(match known {
        Some(t) => json!({ "status": "verified", "publisher": t.name, "maintainers": maintainers, "key": file.key }),
        None => json!({ "status": "unknown_key", "publisher": file.publisher, "key": file.key }),
    })
}

/// The install-time check: invalid never installs; unsigned needs the guardian's override.
pub fn check(
    _loaded: &super::install::Loaded,
    package: &[u8],
    allow_unsigned: bool,
    trusted: &[TrustedKey],
) -> CoreResult<Value> {
    let status = verify(package, trusted)?;
    match status["status"].as_str() {
        Some("invalid") => Err(CoreError::invalid(
            "signature",
            format!(
                "This package's signature does not check out ({}). It will not be installed.",
                status["reason"].as_str().unwrap_or("")
            ),
        )),
        // field "unsigned": the client may ask the guardian and retry with the override.
        Some("unsigned") if !allow_unsigned => Err(CoreError::invalid(
            "unsigned",
            "This package is not signed, so Hearth cannot tell who made it or whether it was changed. Install it only if you trust where it came from.",
        )),
        _ => Ok(status),
    }
}

/// Is this status a signature by the Hearth maintainers' key? (Plugin compliance packs are
/// trusted only then, PLUGIN_API §5.)
pub fn by_maintainers(status: &Value) -> bool {
    status["status"] == "verified" && status["maintainers"] == true
}

/// A key pair for tests (deterministic, never used to sign anything shipped).
#[cfg(any(test, feature = "testkit"))]
pub fn test_key() -> SigningKey {
    SigningKey::from_bytes(&[9u8; 32])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkg() -> Vec<u8> {
        super::super::package::build(&[("manifest.json", b"{}"), ("content/courses.json", b"{\"courses\":[]}")])
    }

    #[test]
    fn signed_packages_verify_and_tampering_fails() {
        let key = test_key();
        let signed = sign(&pkg(), &key, "Example Press").unwrap();
        let s = verify(&signed, &[]).unwrap();
        assert_eq!((s["status"].as_str(), s["publisher"].as_str()), (Some("unknown_key"), Some("Example Press")));
        let trusted = [TrustedKey {
            name: "Example Press (checked)".into(),
            key: STANDARD.encode(key.verifying_key().to_bytes()),
        }];
        let s = verify(&signed, &trusted).unwrap();
        assert_eq!(
            (s["status"].as_str(), s["publisher"].as_str()),
            (Some("verified"), Some("Example Press (checked)"))
        );
        assert!(!by_maintainers(&s));
        let pretend = [TrustedKey { name: MAINTAINERS.into(), key: STANDARD.encode(key.verifying_key().to_bytes()) }];
        assert!(
            !by_maintainers(&verify(&signed, &pretend).unwrap()),
            "a configured key cannot pose as the maintainers"
        );

        // Tamper: change a file, add a file, drop a file. Each breaks the signature.
        let mut files = unzip(&signed).unwrap();
        files.insert("content/courses.json".into(), b"{\"courses\":[1]}".to_vec());
        let rebuild = |f: &BTreeMap<String, Vec<u8>>| {
            let refs: Vec<(&str, &[u8])> = f.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
            super::super::package::build(&refs)
        };
        assert_eq!(verify(&rebuild(&files), &[]).unwrap()["status"], "invalid");
        let mut added = unzip(&signed).unwrap();
        added.insert("plugin.wasm".into(), b"\0asm".to_vec());
        assert_eq!(verify(&rebuild(&added), &[]).unwrap()["status"], "invalid");
        let mut dropped = unzip(&signed).unwrap();
        dropped.remove("content/courses.json");
        assert_eq!(verify(&rebuild(&dropped), &[]).unwrap()["status"], "invalid");
        let mut garbled = unzip(&signed).unwrap();
        garbled.insert(SIGNATURE_FILE.into(), b"not json".to_vec());
        assert_eq!(verify(&rebuild(&garbled), &[]).unwrap()["status"], "invalid");
        assert_eq!(verify(&pkg(), &[]).unwrap()["status"], "unsigned");
        // Re-signing replaces the old signature.
        let again = sign(&signed, &key, "Example Press").unwrap();
        assert_eq!(verify(&again, &trusted).unwrap()["status"], "verified");
    }

    #[test]
    fn the_maintainers_key_is_bundled() {
        assert!(parse_key(&maintainers_key()).is_some());
    }
}
