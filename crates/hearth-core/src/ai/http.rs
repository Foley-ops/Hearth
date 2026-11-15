//! HTTP plumbing shared by the adapters: clients, status mapping, redaction and an idle timeout.

use std::sync::Arc;
use std::time::Duration;

use super::Locality;
use super::key::ApiKey;
use super::provider::{AiError, from_status};
use crate::egress::{self, Resolve};
use crate::{CoreError, CoreResult};

/// Bytes with no new data before a stream counts as stalled.
pub(in crate::ai) const IDLE: Duration = Duration::from_secs(30);
/// The most a reply may be.
pub(in crate::ai) const MAX_BODY: usize = 8 * 1024 * 1024;

/// A client for one locality. Redirects are never followed (a provider URL is exactly what the
/// guardian entered). A local provider ignores proxy settings, so it stays on this computer or
/// network; a cloud provider is reached over HTTPS only.
pub(in crate::ai) fn client(locality: Locality) -> reqwest::Client {
    builder(locality).build().unwrap_or_default()
}

fn builder(locality: Locality) -> reqwest::ClientBuilder {
    let b =
        reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).connect_timeout(Duration::from_secs(5));
    match locality {
        Locality::Local => b.no_proxy(),
        Locality::Cloud => b.https_only(true),
    }
}

/// A hosted Hearth's client for the provider at `base` (always Cloud): it refuses a base URL that
/// is a literal non-public address, and looks the host up through `resolver` on every connection,
/// dropping every non-public answer, so a name that changes its answer after the check still
/// reaches only public addresses (ADR-160).
pub(in crate::ai) fn public_client(base: &reqwest::Url, resolver: Arc<dyn Resolve>) -> CoreResult<reqwest::Client> {
    if base.scheme() != "https" || !egress::public_url(base) {
        return Err(CoreError::invalid("baseUrl", "On a hosted Hearth, AI providers must be public services"));
    }
    egress::public_only(builder(Locality::Cloud), resolver).build().map_err(CoreError::internal)
}

/// A test client: plain HTTP to the fake server, whatever the locality.
#[cfg(test)]
pub(in crate::ai) fn test_client() -> reqwest::Client {
    reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).no_proxy().build().unwrap()
}

/// Remove the key, and anything that looks like a credential, from text a provider sent back; cut
/// it to 300 characters. Error bodies sometimes echo the request's headers.
pub(in crate::ai) fn redact(text: &str, key: Option<&ApiKey>) -> String {
    let mut s = text.to_string();
    if let Some(k) = key {
        s = s.replace(k.expose(), "[redacted]");
    }
    let creds = regex::Regex::new(r"(?i)(bearer\s+|x-api-key[\x22':\s]+)[^\s\x22',]+|sk-[A-Za-z0-9_\-]{6,}")
        .expect("credential pattern");
    let s = creds.replace_all(&s, |c: &regex::Captures| match c.get(1) {
        Some(prefix) => format!("{}[redacted]", prefix.as_str()),
        None => "[redacted]".to_string(),
    });
    s.chars().take(300).collect()
}

/// An error reply as an `AiError`, with its body redacted.
pub(in crate::ai) async fn error_of(res: reqwest::Response, key: Option<&ApiKey>) -> AiError {
    let status = res.status().as_u16();
    let retry_after = res
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(Duration::from_secs);
    // At most 64 KB, and never waiting long for an error body.
    let mut res = res;
    let body = read_capped(&mut res, 64 * 1024, Duration::from_secs(5), false).await.unwrap_or_default();
    let body = String::from_utf8_lossy(&body).into_owned();
    // Use the provider's own message when it sends one.
    let message = serde_json::from_str::<serde_json::Value>(&body)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().or(v["message"].as_str()).map(String::from))
        .unwrap_or(body);
    from_status(status, &redact(&message, key), retry_after)
}

/// Read a body piece by piece, under the idle timeout, up to `max` bytes. With `strict`, a longer
/// body is an error; otherwise the first `max` bytes are kept and the rest is not read.
pub(in crate::ai) async fn read_capped(
    res: &mut reqwest::Response,
    max: usize,
    idle: Duration,
    strict: bool,
) -> Result<Vec<u8>, AiError> {
    let mut buf = Vec::new();
    while let Some(c) = next_chunk(res, idle).await? {
        buf.extend_from_slice(&c);
        if buf.len() > max {
            if strict {
                return Err(AiError::Malformed("the reply is too large".into()));
            }
            buf.truncate(max);
            break;
        }
    }
    Ok(buf)
}

/// Redact any text a provider put in an error (it may echo headers).
pub(in crate::ai) fn redact_error(e: AiError, key: Option<&ApiKey>) -> AiError {
    match e {
        AiError::BadRequest(m) => AiError::BadRequest(redact(&m, key)),
        AiError::Refused(m) => AiError::Refused(redact(&m, key)),
        AiError::Malformed(m) => AiError::Malformed(redact(&m, key)),
        AiError::Unreachable(m) => AiError::Unreachable(redact(&m, key)),
        AiError::ModelUnavailable(m) => AiError::ModelUnavailable(redact(&m, key)),
        other => other,
    }
}

/// A send failure in plain words (never the URL's query or headers).
pub(in crate::ai) fn send_error(e: reqwest::Error) -> AiError {
    if e.is_timeout() {
        AiError::Timeout
    } else if egress::is_not_public(&e) {
        AiError::Unreachable("the provider's address is not on the public internet".into())
    } else if e.is_connect() {
        AiError::Unreachable("could not connect".into())
    } else if e.is_redirect() || e.status().is_some_and(|s| s.is_redirection()) {
        AiError::BadRequest("the provider tried to redirect".into())
    } else {
        AiError::Unreachable("the request failed".into())
    }
}

/// The next piece of a streamed body, or `Timeout` when nothing arrives for `idle`.
pub(in crate::ai) async fn next_chunk(res: &mut reqwest::Response, idle: Duration) -> Result<Option<Vec<u8>>, AiError> {
    match tokio::time::timeout(idle, res.chunk()).await {
        Err(_) => Err(AiError::Timeout),
        Ok(Err(_)) => Err(AiError::Unreachable("the reply was cut off".into())),
        Ok(Ok(c)) => Ok(c.map(|b| b.to_vec())),
    }
}

/// Run a whole call under the request's timeout.
pub(in crate::ai) async fn within<T>(
    timeout: Duration,
    f: impl std::future::Future<Output = Result<T, AiError>>,
) -> Result<T, AiError> {
    tokio::time::timeout(timeout, f).await.unwrap_or(Err(AiError::Timeout))
}

/// The host name of a base URL, lower-case.
pub(in crate::ai) fn host_of(url: &reqwest::Url) -> String {
    url.host_str().unwrap_or("").to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redaction_removes_keys_and_credentials() {
        let k = ApiKey::new("custom-key-1234").unwrap();
        let s = redact(
            "bad key custom-key-1234; header Authorization: Bearer sk-live-abcdef123 and x-api-key: zzz999",
            Some(&k),
        );
        assert!(!s.contains("custom-key-1234") && !s.contains("sk-live") && !s.contains("zzz999"), "{s}");
        assert!(s.contains("Bearer [redacted]"));
        assert_eq!(redact(&"x".repeat(500), None).len(), 300);
    }
}
