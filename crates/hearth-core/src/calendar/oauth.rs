//! OAuth for desktop calendar adapters: PKCE (RFC 7636), a one-shot loopback listener for the
//! redirect (RFC 8252), and the token exchange. No client secret is ever needed or stored.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::{CoreError, CoreResult};

pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

pub fn challenge_for(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

pub fn pkce() -> Pkce {
    // 64 characters from two ULID pairs: well inside 43..=128 and unguessable.
    let verifier = format!("{}{}{}", crate::ids::new_id(), crate::ids::new_id(), &crate::ids::new_id()[..12]);
    Pkce { challenge: challenge_for(&verifier), verifier }
}

pub fn query_escape(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub fn authorize_url(base: &str, client_id: &str, redirect: &str, scope: &str, p: &Pkce, state: &str) -> String {
    format!(
        "{base}?response_type=code&client_id={}&redirect_uri={}&scope={}&code_challenge={}&code_challenge_method=S256&state={}&access_type=offline&prompt=consent",
        query_escape(client_id),
        query_escape(redirect),
        query_escape(scope),
        p.challenge,
        query_escape(state)
    )
}

/// Wait for one redirect on 127.0.0.1 and return the `code` (checking `state`).
pub struct Loopback {
    listener: tokio::net::TcpListener,
    pub redirect_uri: String,
}

impl Loopback {
    pub async fn bind() -> CoreResult<Self> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.map_err(CoreError::internal)?;
        let port = listener.local_addr().map_err(CoreError::internal)?.port();
        Ok(Self { listener, redirect_uri: format!("http://127.0.0.1:{port}/callback") })
    }

    pub async fn code(self, state: &str) -> CoreResult<String> {
        let (mut sock, _) = self.listener.accept().await.map_err(CoreError::internal)?;
        let mut buf = vec![0u8; 8192];
        let n = sock.read(&mut buf).await.map_err(CoreError::internal)?;
        let req = String::from_utf8_lossy(&buf[..n]).to_string();
        let path = req.split_whitespace().nth(1).unwrap_or("");
        let query = path.split_once('?').map(|x| x.1).unwrap_or("");
        let get = |k: &str| {
            query.split('&').find_map(|kv| kv.split_once('=').filter(|(a, _)| *a == k).map(|(_, v)| v.to_string()))
        };
        let ok = get("state").as_deref() == Some(state) && get("code").is_some();
        let body = if ok {
            "<!doctype html><title>Hearth</title><p>Connected. You can close this window and go back to Hearth.</p>"
        } else {
            "<!doctype html><title>Hearth</title><p>Something went wrong. Go back to Hearth and try again.</p>"
        };
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = sock.write_all(resp.as_bytes()).await;
        if !ok {
            return Err(CoreError::invalid(
                "oauth",
                get("error").unwrap_or_else(|| "The sign-in did not complete".into()),
            ));
        }
        Ok(get("code").expect("checked"))
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Tokens {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_in: Option<i64>,
}

async fn post_form(http: &reqwest::Client, url: &str, form: &[(&str, &str)]) -> CoreResult<Tokens> {
    let body: String = form.iter().map(|(k, v)| format!("{k}={}", query_escape(v))).collect::<Vec<_>>().join("&");
    let r = http
        .post(url)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .map_err(|e| CoreError::invalid("oauth", format!("Could not reach the sign-in service: {e}")))?;
    if !r.status().is_success() {
        return Err(CoreError::invalid("oauth", format!("The sign-in service answered {}", r.status())));
    }
    r.json().await.map_err(|e| CoreError::invalid("oauth", e.to_string()))
}

pub async fn exchange_code(
    http: &reqwest::Client,
    token_url: &str,
    client_id: &str,
    code: &str,
    verifier: &str,
    redirect: &str,
) -> CoreResult<Tokens> {
    post_form(
        http,
        token_url,
        &[
            ("grant_type", "authorization_code"),
            ("client_id", client_id),
            ("code", code),
            ("code_verifier", verifier),
            ("redirect_uri", redirect),
        ],
    )
    .await
}

pub async fn refresh(
    http: &reqwest::Client,
    token_url: &str,
    client_id: &str,
    refresh_token: &str,
) -> CoreResult<Tokens> {
    post_form(
        http,
        token_url,
        &[("grant_type", "refresh_token"), ("client_id", client_id), ("refresh_token", refresh_token)],
    )
    .await
}

#[cfg(test)]
pub(crate) mod mock {
    //! A tiny HTTP responder for adapter tests: routes by "METHOD /path", records bodies.
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    pub type Handler = Arc<dyn Fn(&str, &str, &str) -> (u16, String) + Send + Sync>;

    #[derive(Default, Clone)]
    pub struct Seen(pub Arc<Mutex<Vec<(String, String, String)>>>);

    pub async fn serve(handler: Handler, seen: Seen) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { return };
                let (handler, seen) = (handler.clone(), seen.clone());
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = vec![0u8; 65536];
                    loop {
                        let n = sock.read(&mut chunk).await.unwrap_or(0);
                        buf.extend_from_slice(&chunk[..n]);
                        let text = String::from_utf8_lossy(&buf).to_string();
                        if let Some(i) = text.find("\r\n\r\n") {
                            let len: usize = text
                                .lines()
                                .find_map(|l| {
                                    l.to_ascii_lowercase()
                                        .strip_prefix("content-length:")
                                        .map(|v| v.trim().parse().unwrap_or(0))
                                })
                                .unwrap_or(0);
                            if buf.len() >= i + 4 + len || n == 0 {
                                break;
                            }
                        }
                        if n == 0 {
                            break;
                        }
                    }
                    let text = String::from_utf8_lossy(&buf).to_string();
                    let mut first = text.lines().next().unwrap_or("").split_whitespace();
                    let (method, path) =
                        (first.next().unwrap_or("").to_string(), first.next().unwrap_or("").to_string());
                    let body = text.split_once("\r\n\r\n").map(|x| x.1.to_string()).unwrap_or_default();
                    seen.0.lock().unwrap().push((method.clone(), path.clone(), body.clone()));
                    let (status, out) = handler(&method, &path, &body);
                    let head = format!(
                        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        out.len()
                    );
                    let _ = sock.write_all(head.as_bytes()).await;
                    let _ = sock.write_all(out.as_bytes()).await;
                });
            }
        });
        format!("http://{addr}")
    }

    pub fn json(v: serde_json::Value) -> (u16, String) {
        (200, v.to_string())
    }

    #[allow(dead_code)]
    pub fn routes(map: HashMap<String, (u16, String)>) -> Handler {
        Arc::new(move |m, p, _| map.get(&format!("{m} {p}")).cloned().unwrap_or((404, "{}".into())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_matches_rfc7636() {
        assert_eq!(
            challenge_for("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        let p = pkce();
        assert!((43..=128).contains(&p.verifier.len()));
        let url =
            authorize_url("https://auth.example/authorize", "abc", "http://127.0.0.1:5/callback", "a b", &p, "s1");
        assert!(url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A5%2Fcallback") && url.contains("scope=a%20b"));
        assert!(url.contains(&format!("code_challenge={}", p.challenge)) && url.contains("code_challenge_method=S256"));
    }

    #[tokio::test]
    async fn loopback_receives_the_code_and_checks_state() {
        let lb = Loopback::bind().await.unwrap();
        let url = format!("{}?code=xyz&state=s1", lb.redirect_uri);
        let waiting = tokio::spawn(lb.code("s1"));
        let page = reqwest::get(&url).await.unwrap().text().await.unwrap();
        assert!(page.contains("Connected"));
        assert_eq!(waiting.await.unwrap().unwrap(), "xyz");

        let lb = Loopback::bind().await.unwrap();
        let url = format!("{}?code=xyz&state=forged", lb.redirect_uri);
        let waiting = tokio::spawn(lb.code("s1"));
        let _ = reqwest::get(&url).await;
        assert!(waiting.await.unwrap().is_err());
    }
}
