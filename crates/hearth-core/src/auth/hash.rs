//! argon2id hashing for guardian passwords and student PINs.

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};

use crate::{CoreError, CoreResult};

/// Hash a secret with argon2id and a random salt (PHC string).
pub fn hash(secret: &str) -> CoreResult<String> {
    let h: PasswordHash = Argon2::default().hash_password(secret.as_bytes()).map_err(CoreError::internal)?;
    Ok(h.to_string())
}

/// True when `secret` matches the stored PHC `hash`. Malformed hashes never verify.
pub fn verify(secret: &str, hash: &str) -> bool {
    PasswordHash::new(hash).map(|h| Argon2::default().verify_password(secret.as_bytes(), &h).is_ok()).unwrap_or(false)
}

/// PINs are 4–6 digits.
pub fn validate_pin(pin: &str) -> CoreResult<()> {
    if (4..=6).contains(&pin.len()) && pin.bytes().all(|b| b.is_ascii_digit()) {
        Ok(())
    } else {
        Err(CoreError::invalid("pin", "PIN must be 4 to 6 digits"))
    }
}

/// Guardian passwords need at least 8 characters.
pub fn validate_password(password: &str) -> CoreResult<()> {
    if password.chars().count() >= 8 {
        Ok(())
    } else {
        Err(CoreError::invalid("password", "Password must be at least 8 characters"))
    }
}

pub fn hash_pin(pin: &str) -> CoreResult<String> {
    validate_pin(pin)?;
    hash(pin)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_succeeds_and_fails() {
        let h = hash("correct horse").unwrap();
        assert!(h.starts_with("$argon2id$"));
        assert!(verify("correct horse", &h));
        assert!(!verify("wrong horse", &h));
        assert!(!verify("anything", "not-a-hash"));
    }

    #[test]
    fn pin_rules() {
        assert!(hash_pin("123").is_err());
        assert!(hash_pin("1234567").is_err());
        assert!(hash_pin("12a4").is_err());
        let h = hash_pin("2468").unwrap();
        assert!(verify("2468", &h));
        assert!(validate_pin("123456").is_ok());
        assert!(validate_password("short").is_err());
    }
}
