//! `hearth-cli plugin …`: signing and checking plugin packages (Plugin API v1 §10, §11).

use std::path::Path;

use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::SigningKey;
use hearth_core::plugins::signing;

/// The header a printed plugin secret starts with.
pub const SECRET_HEADER: &str = "HEARTH-PLUGIN-SECRET-KEY";

/// Make a publisher key pair: writes `<name>.pub` into `dir` and returns the secret (print it once).
pub fn keygen(dir: &Path, name: &str, force: bool) -> Result<String> {
    let public = dir.join(format!("{name}.pub"));
    if public.exists() && !force {
        bail!(
            "{} exists; pass --force to replace it (packages signed with the old key stop verifying)",
            public.display()
        );
    }
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| anyhow::anyhow!("no randomness: {e}"))?;
    let sk = SigningKey::from_bytes(&seed);
    std::fs::create_dir_all(dir)?;
    std::fs::write(&public, STANDARD.encode(sk.verifying_key().to_bytes()) + "\n")?;
    Ok(format!("{SECRET_HEADER}:{}", STANDARD.encode(seed)))
}

/// Read a secret as printed by `keygen` (with or without the header).
pub fn signing_key(secret: &str) -> Result<SigningKey> {
    let b64 = secret.trim().strip_prefix(&format!("{SECRET_HEADER}:")).unwrap_or(secret.trim());
    let bytes = STANDARD.decode(b64).context("the plugin secret key is not base64")?;
    let seed: [u8; 32] = bytes.try_into().map_err(|_| anyhow::anyhow!("the plugin secret key must be 32 bytes"))?;
    Ok(SigningKey::from_bytes(&seed))
}

/// Sign a package file in place (or into `out`).
pub fn sign(package: &Path, out: Option<&Path>, secret: &str, publisher: &str) -> Result<()> {
    let bytes = std::fs::read(package).with_context(|| format!("read {}", package.display()))?;
    let signed = signing::sign(&bytes, &signing_key(secret)?, publisher).map_err(|e| anyhow::anyhow!("{e}"))?;
    std::fs::write(out.unwrap_or(package), signed)?;
    Ok(())
}

/// Check a package's signature; returns the status JSON (verified, unknown_key, unsigned, invalid).
pub fn verify(package: &Path) -> Result<serde_json::Value> {
    let bytes = std::fs::read(package).with_context(|| format!("read {}", package.display()))?;
    signing::verify(&bytes, &[]).map_err(|e| anyhow::anyhow!("{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keygen_sign_verify_and_tamper() {
        let dir = std::env::temp_dir().join(format!("hearth-plugin-cli-{}", hearth_core::ids::new_id()));
        let secret = keygen(&dir, "example-press", false).unwrap();
        assert!(keygen(&dir, "example-press", false).is_err(), "never silently replaces a key");
        let pkg = dir.join("x.hpack");
        std::fs::write(&pkg, hearth_core::plugins::package::build(&[("manifest.json", b"{}")])).unwrap();
        assert_eq!(verify(&pkg).unwrap()["status"], "unsigned");
        sign(&pkg, None, &secret, "Example Press").unwrap();
        let s = verify(&pkg).unwrap();
        assert_eq!((s["status"].as_str(), s["publisher"].as_str()), (Some("unknown_key"), Some("Example Press")));
        // Tamper with the signed package: verification fails.
        let mut files = hearth_core::plugins::package::unzip(&std::fs::read(&pkg).unwrap()).unwrap();
        files.insert("manifest.json".into(), b"{\"changed\":true}".to_vec());
        let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
        std::fs::write(&pkg, hearth_core::plugins::package::build(&refs)).unwrap();
        assert_eq!(verify(&pkg).unwrap()["status"], "invalid");
        let _ = std::fs::remove_dir_all(dir);
    }
}
