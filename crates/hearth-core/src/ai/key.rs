//! An API key in memory. It never prints, serializes or clones itself, its memory is cleared when
//! it is dropped, and only code in `crate::ai` (the adapters and the secret stores) and the calendar
//! accounts (`crate::calendar`, ADR-177) read it.

use zeroize::Zeroizing;

use crate::{CoreError, CoreResult};

pub struct ApiKey(Zeroizing<String>);

impl ApiKey {
    /// Trims the key, and refuses an empty one, one over 4 KB, or one with control characters.
    pub fn new(s: impl Into<String>) -> CoreResult<Self> {
        // The incoming string is cleared too when it is dropped.
        let raw = Zeroizing::new(s.into());
        let s = raw.trim();
        if s.is_empty() || s.len() > 4096 || s.chars().any(char::is_control) {
            return Err(CoreError::invalid("apiKey", "That doesn't look like an API key"));
        }
        Ok(ApiKey(Zeroizing::new(s.to_string())))
    }

    /// Only the AI adapters and secret stores (`crate::ai`) and the calendar accounts, which keep
    /// their tokens in the same store (`crate::calendar`, ADR-177), read it.
    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ApiKey(***)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_never_print() {
        let k = ApiKey::new("  sk-test-SENTINEL  ").unwrap();
        assert_eq!(k.expose(), "sk-test-SENTINEL");
        assert_eq!(format!("{k:?}"), "ApiKey(***)");
        assert!(ApiKey::new(" ").is_err() && ApiKey::new("a\nb").is_err() && ApiKey::new("x".repeat(5000)).is_err());
    }
}
