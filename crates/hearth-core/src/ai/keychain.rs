//! API keys in the operating system's keychain (desktop only, feature `keychain`): Windows
//! Credential Manager, the macOS keychain, or the Secret Service on Linux. Entries are under the
//! service `Hearth`, one per `<household>/<reference>`, created only when a key is saved.

use std::sync::OnceLock;

use super::key::ApiKey;
use super::secrets::SecretStore;
use crate::{CoreError, CoreResult};

const SERVICE: &str = "Hearth";

static INSTALLED: OnceLock<Result<(), String>> = OnceLock::new();

/// Make this OS's keychain the default store, once. An error (for example Linux without a Secret
/// Service) means keys go to the encrypted file instead.
pub fn install() -> Result<(), String> {
    INSTALLED.get_or_init(install_os).clone()
}

/// Whether [`install`] succeeded.
pub fn installed() -> bool {
    matches!(INSTALLED.get(), Some(Ok(())))
}

#[cfg(windows)]
fn install_os() -> Result<(), String> {
    let s = windows_native_keyring_store::Store::new().map_err(|e| e.to_string())?;
    keyring_core::set_default_store(s);
    Ok(())
}

#[cfg(target_os = "macos")]
fn install_os() -> Result<(), String> {
    let s = apple_native_keyring_store::keychain::Store::new().map_err(|e| e.to_string())?;
    keyring_core::set_default_store(s);
    Ok(())
}

#[cfg(target_os = "linux")]
fn install_os() -> Result<(), String> {
    let s = zbus_secret_service_keyring_store::Store::new().map_err(|e| e.to_string())?;
    keyring_core::set_default_store(s);
    Ok(())
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn install_os() -> Result<(), String> {
    Err("no keychain on this system".into())
}

/// Keys in the keychain.
pub struct KeychainSecrets;

/// An entry for this household's key. On Windows it is kept on this computer only: the default
/// (enterprise persistence) would roam with the user's profile to other machines.
fn entry(user: &str) -> keyring_core::Result<keyring_core::Entry> {
    #[cfg(windows)]
    {
        let local = std::collections::HashMap::from([("persistence", "Local")]);
        match keyring_core::Entry::new_with_modifiers(SERVICE, user, &local) {
            // Only a store without modifiers (the tests' mock) takes the plain entry.
            Err(keyring_core::Error::NotSupportedByStore(_)) => keyring_core::Entry::new(SERVICE, user),
            other => other,
        }
    }
    #[cfg(not(windows))]
    {
        keyring_core::Entry::new(SERVICE, user)
    }
}

fn unavailable(e: keyring_core::Error) -> CoreError {
    CoreError::Unavailable(format!("The system keychain could not be used: {e}"))
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> CoreResult<T> + Send + 'static) -> CoreResult<T> {
    tokio::task::spawn_blocking(f).await.map_err(CoreError::internal)?
}

#[async_trait::async_trait]
impl SecretStore for KeychainSecrets {
    fn kind(&self) -> &'static str {
        "keychain"
    }

    async fn put(&self, household_id: &str, secret_ref: &str, key: ApiKey) -> CoreResult<()> {
        let user = format!("{household_id}/{secret_ref}");
        blocking(move || {
            let e = entry(&user).map_err(unavailable)?;
            e.set_password(key.expose()).map_err(unavailable)
        })
        .await
    }

    async fn get(&self, household_id: &str, secret_ref: &str) -> CoreResult<Option<ApiKey>> {
        let user = format!("{household_id}/{secret_ref}");
        blocking(move || {
            let e = entry(&user).map_err(unavailable)?;
            match e.get_password() {
                Ok(p) => ApiKey::new(p).map(Some),
                Err(keyring_core::Error::NoEntry) => Ok(None),
                Err(e) => Err(unavailable(e)),
            }
        })
        .await
    }

    async fn delete(&self, household_id: &str, secret_ref: &str) -> CoreResult<()> {
        let user = format!("{household_id}/{secret_ref}");
        blocking(move || {
            let e = entry(&user).map_err(unavailable)?;
            match e.delete_credential() {
                Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
                Err(e) => Err(unavailable(e)),
            }
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The keychain logic over keyring-core's in-memory mock store (the real keychains are checked by
    /// hand: `real_keychain_roundtrip`).
    #[tokio::test]
    async fn keychain_roundtrip_with_mock_store() {
        keyring_core::set_default_store(keyring_core::mock::Store::new().unwrap());
        let s = KeychainSecrets;
        assert!(s.get("h1", "ai_provider:p1").await.unwrap().is_none());
        s.put("h1", "ai_provider:p1", ApiKey::new("sk-chain-1234567").unwrap()).await.unwrap();
        // The mock store finds the same credential through a fresh entry, like a real keychain.
        assert_eq!(s.get("h1", "ai_provider:p1").await.unwrap().unwrap().expose(), "sk-chain-1234567");
        assert!(s.get("h2", "ai_provider:p1").await.unwrap().is_none(), "another household's entry");
        s.delete("h1", "ai_provider:p1").await.unwrap();
        assert!(s.get("h1", "ai_provider:p1").await.unwrap().is_none());
        s.delete("h1", "ai_provider:p1").await.unwrap(); // deleting twice is fine
        assert_eq!(s.kind(), "keychain");
    }

    /// Run by hand on Windows, macOS and Linux: `cargo test -p hearth-core --features keychain -- --ignored real_keychain`.
    #[tokio::test]
    #[ignore]
    async fn real_keychain_roundtrip() {
        install().expect("a keychain");
        let s = KeychainSecrets;
        s.put("hearth-test", "roundtrip", ApiKey::new("sk-real-1234567").unwrap()).await.unwrap();
        assert_eq!(s.get("hearth-test", "roundtrip").await.unwrap().unwrap().expose(), "sk-real-1234567");
        s.delete("hearth-test", "roundtrip").await.unwrap();
        assert!(s.get("hearth-test", "roundtrip").await.unwrap().is_none());
    }
}
