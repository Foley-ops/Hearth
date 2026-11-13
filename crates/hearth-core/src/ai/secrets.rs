//! Where API keys live (AI_INTEGRATION §7): the OS keychain on the desktop (`hearth-desktop`),
//! and an encrypted file on servers. Never the database, config files, logs, exports or backups.
//!
//! [`FileSecrets`] keeps `<data_dir>/secrets/ai.json`: each key sealed with XChaCha20-Poly1305
//! under a master key, with the household and reference as associated data, so a sealed key moved
//! to another household's entry does not open. The master key comes from the environment variable
//! `HEARTH_SECRETS_KEY` (base64, 32 bytes). Without it, on a desktop or self-hosted server, it is
//! created once in `<data_dir>/secrets/master.key`; a hosted server must set the variable.
//! This protects keys in exports, backups and copies of the database. It does not protect a stolen
//! disk when the master key sits beside the data; full-disk encryption does that.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use sha2::Digest;
use zeroize::Zeroizing;

use super::key::ApiKey;
use crate::{CoreError, CoreResult};

/// The environment variable that holds a server's master key.
pub const MASTER_KEY_ENV: &str = "HEARTH_SECRETS_KEY";

#[async_trait::async_trait]
pub trait SecretStore: Send + Sync {
    /// `keychain`, `encrypted_file` or `memory` (Settings → AI says where keys are kept).
    fn kind(&self) -> &'static str;
    async fn put(&self, household_id: &str, secret_ref: &str, key: ApiKey) -> CoreResult<()>;
    async fn get(&self, household_id: &str, secret_ref: &str) -> CoreResult<Option<ApiKey>>;
    async fn delete(&self, household_id: &str, secret_ref: &str) -> CoreResult<()>;
}

fn entry(household_id: &str, secret_ref: &str) -> String {
    format!("{household_id}/{secret_ref}")
}

/// Keys in memory, for tests.
#[derive(Default)]
pub struct MemorySecrets(std::sync::Mutex<HashMap<String, Zeroizing<String>>>);

#[async_trait::async_trait]
impl SecretStore for MemorySecrets {
    fn kind(&self) -> &'static str {
        "memory"
    }

    async fn put(&self, household_id: &str, secret_ref: &str, key: ApiKey) -> CoreResult<()> {
        self.0
            .lock()
            .expect("secrets")
            .insert(entry(household_id, secret_ref), Zeroizing::new(key.expose().to_string()));
        Ok(())
    }

    async fn get(&self, household_id: &str, secret_ref: &str) -> CoreResult<Option<ApiKey>> {
        let k = self.0.lock().expect("secrets").get(&entry(household_id, secret_ref)).map(|s| s.to_string());
        k.map(ApiKey::new).transpose()
    }

    async fn delete(&self, household_id: &str, secret_ref: &str) -> CoreResult<()> {
        self.0.lock().expect("secrets").remove(&entry(household_id, secret_ref));
        Ok(())
    }
}

#[derive(Default, Serialize, Deserialize)]
struct SealedFile {
    /// The first 8 hex digits of the master key's SHA-256, to say clearly when it changed.
    kid: String,
    entries: BTreeMap<String, String>,
}

/// Keys sealed in a file beside the data.
pub struct FileSecrets {
    dir: PathBuf,
    hosted: bool,
    env_key: Option<Zeroizing<Vec<u8>>>,
    lock: tokio::sync::Mutex<()>,
}

impl FileSecrets {
    /// Nothing is written until the first key is saved.
    pub fn new(data_dir: &Path, hosted: bool) -> Self {
        let env_key = std::env::var(MASTER_KEY_ENV).ok().map(|v| Zeroizing::new(v.trim().as_bytes().to_vec()));
        FileSecrets::with_env_key(data_dir, hosted, env_key)
    }

    fn with_env_key(data_dir: &Path, hosted: bool, env_key: Option<Zeroizing<Vec<u8>>>) -> Self {
        FileSecrets { dir: data_dir.join("secrets"), hosted, env_key, lock: tokio::sync::Mutex::new(()) }
    }

    fn file(&self) -> PathBuf {
        self.dir.join("ai.json")
    }

    /// The master key, creating it (desktop or self-hosted only) when `create` is set.
    fn master(&self, create: bool) -> CoreResult<Option<Zeroizing<Vec<u8>>>> {
        if let Some(b64) = &self.env_key {
            let k = base64::engine::general_purpose::STANDARD
                .decode(b64.as_slice())
                .ok()
                .filter(|k| k.len() == 32)
                .ok_or_else(|| CoreError::Unavailable(format!("{MASTER_KEY_ENV} must be 32 bytes in base64")))?;
            return Ok(Some(Zeroizing::new(k)));
        }
        if self.hosted {
            return if create {
                Err(CoreError::Unavailable(format!("Set {MASTER_KEY_ENV} on this server to store AI keys")))
            } else {
                Ok(None)
            };
        }
        let path = self.dir.join("master.key");
        match std::fs::read(&path) {
            Ok(k) if k.len() == 32 => Ok(Some(Zeroizing::new(k))),
            Ok(_) => Err(CoreError::Unavailable(
                "The AI secret key file is damaged; enter the keys again in Settings → AI".into(),
            )),
            Err(_) if create => {
                let mut k = Zeroizing::new(vec![0u8; 32]);
                getrandom::fill(&mut k).map_err(CoreError::internal)?;
                std::fs::create_dir_all(&self.dir).map_err(CoreError::internal)?;
                write_private(&path, &k)?;
                Ok(Some(k))
            }
            Err(_) => Ok(None),
        }
    }

    fn load(&self) -> CoreResult<SealedFile> {
        match std::fs::read(self.file()) {
            Ok(b) => {
                serde_json::from_slice(&b).map_err(|_| CoreError::Unavailable("The AI key file is damaged".into()))
            }
            Err(_) => Ok(SealedFile::default()),
        }
    }

    fn save(&self, f: &SealedFile) -> CoreResult<()> {
        std::fs::create_dir_all(&self.dir).map_err(CoreError::internal)?;
        let bytes = serde_json::to_vec_pretty(f).map_err(CoreError::internal)?;
        write_private(&self.file(), &bytes)
    }
}

fn kid(master: &[u8]) -> String {
    hex::encode(sha2::Sha256::digest(master))[..8].to_string()
}

/// Write via a temporary file and a rename, readable only by this user on Unix.
fn write_private(path: &Path, bytes: &[u8]) -> CoreResult<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(CoreError::internal)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600)).map_err(CoreError::internal)?;
    }
    std::fs::rename(&tmp, path).map_err(CoreError::internal)
}

const CHANGED: &str = "This key was saved with a different Hearth secret key; enter it again in Settings → AI";

#[async_trait::async_trait]
impl SecretStore for FileSecrets {
    fn kind(&self) -> &'static str {
        "encrypted_file"
    }

    async fn put(&self, household_id: &str, secret_ref: &str, key: ApiKey) -> CoreResult<()> {
        let _g = self.lock.lock().await;
        let master = self.master(true)?.expect("created");
        let mut f = self.load()?;
        let k = kid(&master);
        if f.kid.is_empty() || f.entries.is_empty() {
            f.kid = k;
        } else if f.kid != k {
            return Err(CoreError::Unavailable(CHANGED.into()));
        }
        let cipher = XChaCha20Poly1305::new_from_slice(&master).map_err(CoreError::internal)?;
        let mut nonce = [0u8; 24];
        getrandom::fill(&mut nonce).map_err(CoreError::internal)?;
        let name = entry(household_id, secret_ref);
        let sealed = cipher
            .encrypt(&XNonce::from(nonce), Payload { msg: key.expose().as_bytes(), aad: name.as_bytes() })
            .map_err(|_| CoreError::internal("could not seal the key"))?;
        let mut blob = nonce.to_vec();
        blob.extend_from_slice(&sealed);
        f.entries.insert(name, base64::engine::general_purpose::STANDARD.encode(blob));
        self.save(&f)
    }

    async fn get(&self, household_id: &str, secret_ref: &str) -> CoreResult<Option<ApiKey>> {
        let _g = self.lock.lock().await;
        let f = self.load()?;
        let name = entry(household_id, secret_ref);
        let Some(b64) = f.entries.get(&name) else { return Ok(None) };
        let Some(master) = self.master(false)? else { return Err(CoreError::Unavailable(CHANGED.into())) };
        if f.kid != kid(&master) {
            return Err(CoreError::Unavailable(CHANGED.into()));
        }
        let blob = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|_| CoreError::Unavailable(CHANGED.into()))?;
        if blob.len() < 24 {
            return Err(CoreError::Unavailable(CHANGED.into()));
        }
        let (nonce, sealed) = blob.split_at(24);
        let nonce = XNonce::try_from(nonce).map_err(|_| CoreError::Unavailable(CHANGED.into()))?;
        let cipher = XChaCha20Poly1305::new_from_slice(&master).map_err(CoreError::internal)?;
        let plain = Zeroizing::new(
            cipher
                .decrypt(&nonce, Payload { msg: sealed, aad: name.as_bytes() })
                .map_err(|_| CoreError::Unavailable(CHANGED.into()))?,
        );
        let s = String::from_utf8(plain.to_vec()).map_err(|_| CoreError::Unavailable(CHANGED.into()))?;
        ApiKey::new(s).map(Some)
    }

    async fn delete(&self, household_id: &str, secret_ref: &str) -> CoreResult<()> {
        let _g = self.lock.lock().await;
        let mut f = self.load()?;
        if f.entries.remove(&entry(household_id, secret_ref)).is_some() {
            self.save(&f)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> PathBuf {
        std::env::temp_dir().join(format!("hearth-secrets-{}", crate::ids::new_id()))
    }

    fn key(s: &str) -> ApiKey {
        ApiKey::new(s).unwrap()
    }

    #[tokio::test]
    async fn file_secrets_roundtrip() {
        let d = dir();
        let s = FileSecrets::with_env_key(&d, false, None);
        assert_eq!(s.get("h1", "ai_provider:p1").await.unwrap().map(|k| k.expose().to_string()), None);
        assert!(!d.join("secrets").exists(), "nothing on disk until a key is saved");
        s.put("h1", "ai_provider:p1", key("sk-test-SENTINEL-7f3a")).await.unwrap();
        assert_eq!(s.get("h1", "ai_provider:p1").await.unwrap().unwrap().expose(), "sk-test-SENTINEL-7f3a");
        let raw = std::fs::read_to_string(d.join("secrets/ai.json")).unwrap();
        assert!(!raw.contains("SENTINEL"), "sealed, not stored in plain text");
        // A new store over the same folder (an app restart) reads it with the saved master key.
        let again = FileSecrets::with_env_key(&d, false, None);
        assert_eq!(again.get("h1", "ai_provider:p1").await.unwrap().unwrap().expose(), "sk-test-SENTINEL-7f3a");
        again.delete("h1", "ai_provider:p1").await.unwrap();
        assert!(again.get("h1", "ai_provider:p1").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn aad_binds_household_and_ref() {
        let d = dir();
        let s = FileSecrets::with_env_key(&d, false, None);
        s.put("h1", "ai_provider:p1", key("sk-one-1234567")).await.unwrap();
        // Copy household 1's sealed key into household 2's entry: it does not open there.
        let path = d.join("secrets/ai.json");
        let mut f: SealedFile = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let sealed = f.entries["h1/ai_provider:p1"].clone();
        f.entries.insert("h2/ai_provider:p1".into(), sealed);
        std::fs::write(&path, serde_json::to_vec(&f).unwrap()).unwrap();
        assert!(matches!(s.get("h2", "ai_provider:p1").await, Err(CoreError::Unavailable(_))));
        assert_eq!(s.get("h1", "ai_provider:p1").await.unwrap().unwrap().expose(), "sk-one-1234567");
    }

    #[tokio::test]
    async fn wrong_master_key_gives_clear_message() {
        let d = dir();
        let k1 = base64::engine::general_purpose::STANDARD.encode([7u8; 32]);
        let k2 = base64::engine::general_purpose::STANDARD.encode([9u8; 32]);
        let s = FileSecrets::with_env_key(&d, true, Some(Zeroizing::new(k1.into_bytes())));
        s.put("h1", "ai_provider:p1", key("sk-one-1234567")).await.unwrap();
        assert!(!d.join("secrets/master.key").exists(), "the environment's key is never written down");
        let other = FileSecrets::with_env_key(&d, true, Some(Zeroizing::new(k2.into_bytes())));
        let Err(CoreError::Unavailable(m)) = other.get("h1", "ai_provider:p1").await else { panic!() };
        assert!(m.contains("different Hearth secret key"), "{m}");
        assert!(matches!(
            other.put("h1", "ai_provider:p2", key("sk-two-1234567")).await,
            Err(CoreError::Unavailable(_))
        ));
        let short = FileSecrets::with_env_key(&d, true, Some(Zeroizing::new(b"c2hvcnQ=".to_vec())));
        assert!(matches!(short.put("h1", "x", key("sk-x-1234567")).await, Err(CoreError::Unavailable(_))));
    }

    #[tokio::test]
    async fn hosted_without_env_refuses_put() {
        let d = dir();
        let s = FileSecrets::with_env_key(&d, true, None);
        let Err(CoreError::Unavailable(m)) = s.put("h1", "ai_provider:p1", key("sk-one-1234567")).await else {
            panic!()
        };
        assert!(m.contains(MASTER_KEY_ENV), "{m}");
        assert!(!d.join("secrets").exists());
    }

    #[tokio::test]
    async fn memory_secrets_roundtrip() {
        let s = MemorySecrets::default();
        s.put("h", "r", key("sk-mem-1234567")).await.unwrap();
        assert_eq!(s.get("h", "r").await.unwrap().unwrap().expose(), "sk-mem-1234567");
        assert!(s.get("h2", "r").await.unwrap().is_none());
        s.delete("h", "r").await.unwrap();
        assert!(s.get("h", "r").await.unwrap().is_none());
    }
}
