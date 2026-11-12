//! The one error type every core service returns.

use serde_json::{Value, json};

/// Errors from core services. Codes match PROJECT §B4.
#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("not found: {0}")]
    NotFound(String),
    #[error("forbidden: {0}")]
    Forbidden(String),
    #[error("invalid {field}: {message}")]
    Invalid { field: String, message: String },
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("unavailable: {0}")]
    Unavailable(String),
    #[error("internal error: {0}")]
    Internal(String),
}

pub type CoreResult<T> = Result<T, CoreError>;

impl CoreError {
    /// Stable error code string used by the API.
    pub fn code(&self) -> &'static str {
        match self {
            CoreError::NotFound(_) => "not_found",
            CoreError::Forbidden(_) => "forbidden",
            CoreError::Invalid { .. } => "invalid",
            CoreError::Conflict(_) => "conflict",
            CoreError::Unavailable(_) => "unavailable",
            CoreError::Internal(_) => "internal",
        }
    }

    /// HTTP status used by the server for this error.
    pub fn http_status(&self) -> u16 {
        match self {
            CoreError::NotFound(_) => 404,
            CoreError::Forbidden(_) => 403,
            CoreError::Invalid { .. } => 422,
            CoreError::Conflict(_) => 409,
            CoreError::Unavailable(_) => 503,
            CoreError::Internal(_) => 500,
        }
    }

    pub fn invalid(field: impl Into<String>, message: impl Into<String>) -> Self {
        CoreError::Invalid { field: field.into(), message: message.into() }
    }

    pub fn not_found(what: impl Into<String>) -> Self {
        CoreError::NotFound(what.into())
    }

    pub fn forbidden(why: impl Into<String>) -> Self {
        CoreError::Forbidden(why.into())
    }

    pub fn internal(e: impl std::fmt::Display) -> Self {
        CoreError::Internal(e.to_string())
    }

    /// JSON body `{"error": {code, message, details}}`.
    pub fn to_json(&self) -> Value {
        let details = match self {
            CoreError::Invalid { field, .. } => json!({ "field": field }),
            _ => json!({}),
        };
        let message = match self {
            CoreError::Internal(_) => "internal error".to_string(),
            CoreError::Invalid { message, .. } => message.clone(),
            CoreError::NotFound(m) => format!("not found: {m}"),
            CoreError::Forbidden(m) | CoreError::Conflict(m) | CoreError::Unavailable(m) => m.clone(),
        };
        json!({ "error": { "code": self.code(), "message": message, "details": details } })
    }
}

impl From<serde_json::Error> for CoreError {
    fn from(e: serde_json::Error) -> Self {
        CoreError::invalid("payload", e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes() {
        let cases = [
            (CoreError::not_found("x"), "not_found", 404),
            (CoreError::forbidden("x"), "forbidden", 403),
            (CoreError::invalid("f", "m"), "invalid", 422),
            (CoreError::Conflict("x".into()), "conflict", 409),
            (CoreError::Unavailable("x".into()), "unavailable", 503),
            (CoreError::internal("x"), "internal", 500),
        ];
        for (e, code, status) in cases {
            assert_eq!(e.code(), code);
            assert_eq!(e.http_status(), status);
            assert_eq!(e.to_json()["error"]["code"], code);
        }
    }
}
