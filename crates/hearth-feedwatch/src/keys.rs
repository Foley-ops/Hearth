//! Feed signing keys and the guard that keeps secret keys out of the repository.
//!
//! `keygen` writes the public half to `feeds/public.key` (compiled into Hearth) and returns the
//! secret once, as `HEARTH-FEED-SECRET-KEY:<base64>`, for the maintainer to store as `HEARTH_FEED_SK`.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::SigningKey;
use regex::Regex;

/// The secret-key header, assembled at runtime so this source file never contains a real-looking key.
pub fn secret_header() -> String {
    ["HEARTH", "FEED", "SECRET", "KEY"].join("-")
}

/// Generate a key pair. Refuses to replace an existing `public.key` unless `force`.
pub fn keygen(feeds: &Path, force: bool) -> Result<String> {
    let public = feeds.join("public.key");
    if public.exists() && !force {
        bail!("{} exists; pass --force to replace it (installs will stop trusting the old key)", public.display());
    }
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| anyhow::anyhow!("no randomness: {e}"))?;
    let sk = SigningKey::from_bytes(&seed);
    std::fs::create_dir_all(feeds)?;
    std::fs::write(&public, STANDARD.encode(sk.verifying_key().to_bytes()) + "\n")?;
    Ok(format!("{}:{}", secret_header(), STANDARD.encode(seed)))
}

/// Read a secret as printed by `keygen` (with or without the header).
pub fn signing_key(secret: &str) -> Result<SigningKey> {
    let b64 = secret.trim().strip_prefix(&format!("{}:", secret_header())).unwrap_or(secret.trim());
    let bytes = STANDARD.decode(b64).context("HEARTH_FEED_SK is not base64")?;
    let seed: [u8; 32] = bytes.try_into().map_err(|_| anyhow::anyhow!("HEARTH_FEED_SK must be 32 bytes"))?;
    Ok(SigningKey::from_bytes(&seed))
}

/// Files under `root` (from `files`) that look like secret keys: `*.sk`, or content with the
/// feed secret header followed by a key, or a PEM/OpenSSH private key block.
pub fn scan(root: &Path, files: &[PathBuf]) -> Vec<PathBuf> {
    let header = Regex::new(&format!(r"{}:[A-Za-z0-9+/]{{43}}=", regex::escape(&secret_header()))).unwrap();
    let pem = ["-----BEGIN ", "PRIVATE KEY-----"].concat();
    let ssh = ["-----BEGIN OPENSSH ", "PRIVATE KEY-----"].concat();
    files
        .iter()
        .filter(|f| {
            if f.extension().is_some_and(|e| e == "sk") {
                return true;
            }
            match std::fs::read(root.join(f)) {
                Ok(bytes) => {
                    let text = String::from_utf8_lossy(&bytes);
                    header.is_match(&text) || text.contains(&pem) || text.contains(&ssh)
                }
                Err(_) => false,
            }
        })
        .cloned()
        .collect()
}

/// Files git tracks (or has staged) under `root`.
pub fn tracked_files(root: &Path) -> Result<Vec<PathBuf>> {
    let out = std::process::Command::new("git").arg("-C").arg(root).args(["ls-files", "-z"]).output()?;
    if !out.status.success() {
        bail!("git ls-files failed");
    }
    Ok(out
        .stdout
        .split(|b| *b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| PathBuf::from(String::from_utf8_lossy(s).to_string()))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, Verifier};

    fn temp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("hearth-keys-{}", hearth_core::ids::new_id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn keygen_writes_the_public_key_and_returns_the_secret_once() {
        let dir = temp();
        let secret = keygen(&dir, false).unwrap();
        assert!(secret.starts_with(&format!("{}:", secret_header())));
        let public = std::fs::read_to_string(dir.join("public.key")).unwrap();
        let vk = hearth_core::programs::verify::parse_key(&public).unwrap();
        let sk = signing_key(&secret).unwrap();
        assert_eq!(sk.verifying_key(), vk);
        let sig = sk.sign(b"feed bytes");
        assert!(vk.verify(b"feed bytes", &sig).is_ok());
        assert!(keygen(&dir, false).is_err(), "never silently replaces the public key");
        assert!(keygen(&dir, true).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn guard_catches_planted_secrets() {
        let dir = temp();
        let secret = keygen(&dir, false).unwrap();
        std::fs::write(dir.join("notes.txt"), format!("remember: {secret}\n")).unwrap();
        std::fs::write(dir.join("feed.sk"), "anything").unwrap();
        std::fs::write(dir.join("id"), ["-----BEGIN OPENSSH ", "PRIVATE KEY-----\nabc\n"].concat()).unwrap();
        std::fs::write(dir.join("clean.md"), format!("The header is {} followed by a key.", secret_header())).unwrap();
        let files: Vec<PathBuf> =
            ["notes.txt", "feed.sk", "id", "clean.md", "public.key"].iter().map(PathBuf::from).collect();
        let mut found = scan(&dir, &files);
        found.sort();
        assert_eq!(found, [PathBuf::from("feed.sk"), PathBuf::from("id"), PathBuf::from("notes.txt")]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The real repository never tracks a secret key.
    #[test]
    fn repository_has_no_committed_secrets() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(files) = tracked_files(&root) else { return };
        let found = scan(&root, &files);
        assert!(found.is_empty(), "secret key material is tracked by git: {found:?}");
    }
}
