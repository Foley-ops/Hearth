//! `hearth.toml` configuration (PROJECT §B11). Every key can be overridden by an environment
//! variable `HEARTH_<SECTION>_<KEY>` (nested sections joined with `_`, e.g.
//! `HEARTH_CALENDAR_GOOGLE_CLIENT_ID`).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{CoreError, CoreResult};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub storage: Storage,
    pub server: Server,
    pub feeds: Feeds,
    pub calendar: Calendar,
    pub ai: Ai,
    pub backup: Backup,
    pub community: Community,
    pub plugins: Plugins,
    pub mcp: Mcp,
    pub speech: Speech,
    pub library: Library,
    pub college: College,
}

/// `[college]`: the "Find a college's requirements" helper (COLLEGE_PREP §4.1, ADR-189). Hearth
/// itself fetches nothing: the helper only builds links the guardian opens in the web browser.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct College {
    /// The search address the URL-encoded search text is appended to. Empty hides both search
    /// links.
    pub search_url: String,
}

impl Default for College {
    fn default() -> Self {
        Self { search_url: "https://duckduckgo.com/?q=".into() }
    }
}

/// `[library]`: the Library's networked part. Off by default (IDEA "Networked features are opt-in").
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Library {
    /// The weekly link check (`HEARTH_LIBRARY_LINK_CHECK=true`): a HEAD (or GET) request to each
    /// link the Library shows, so a dead link is never shown as live.
    pub link_check: bool,
}

/// `[speech]`: speech engines on this machine (AI_INTEGRATION §4.3, ADR-146). Optional: without
/// them, speech features stay hidden and read-aloud uses the device's own voice.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Speech {
    /// whisper.cpp's `whisper-cli`. Empty: `whisper-cli[.exe]` next to Hearth's own binary.
    pub whisper_bin: String,
    /// sherpa-onnx's `sherpa-onnx-offline-tts` (Kokoro, S347). Empty: next to Hearth's own binary.
    pub tts_bin: String,
    /// Empty: `<data_dir>/speech/models`.
    pub models_dir: String,
    /// CPU threads per job; 0 = one fewer than the available cores, 1 to 4.
    pub threads: u32,
    /// Guardians may download catalog models (always off on a hosted server).
    pub allow_download: bool,
}

impl Default for Speech {
    fn default() -> Self {
        Self {
            whisper_bin: String::new(),
            tts_bin: String::new(),
            models_dir: String::new(),
            threads: 0,
            allow_download: true,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Plugins {
    /// Publisher keys this Hearth trusts besides the Hearth maintainers' key (`[[plugins.trusted_keys]]`
    /// with `name` and base64 `key`).
    pub trusted_keys: Vec<crate::plugins::signing::TrustedKey>,
}

/// Hearth's MCP endpoint `POST /mcp` (AI_INTEGRATION §3.2, ADR-109). Lists are comma-separated so
/// `HEARTH_MCP_ALLOWED_ORIGINS` and `HEARTH_MCP_ALLOWED_HOSTS` can override them.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Mcp {
    /// Comma-separated browser Origins allowed to call `/mcp`, each with a scheme
    /// (`https://app.example.com`, `http://localhost:*` for any port). Empty: a request that
    /// carries any `Origin` header gets 403; AI apps send none.
    pub allowed_origins: String,
    /// Comma-separated `Host` values (`hearth.example.com`, `192.168.1.20:8737`). Empty: any
    /// host (a connection token is required anyway).
    pub allowed_hosts: String,
    /// Public base URL of a hosted Hearth (`https://hearth.example.com`), for hosted sign-in (S311).
    pub public_url: String,
    /// Sign-in (OAuth 2.1) for AI apps, through an operator's authorization server (S311, ADR-110).
    pub oauth: McpOAuth,
}

/// `[mcp.oauth]`: AI apps sign in through an OAuth 2.1 authorization server the operator runs, and
/// Hearth checks each access token by RFC 7662 introspection (ADR-110), as an RFC 9068 JWT signed
/// with a key from the server's JWK Set (ADR-163), or both. Off while `issuer` is empty.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct McpOAuth {
    /// The authorization server's issuer URL. Empty: sign-in is off.
    pub issuer: String,
    /// How access tokens are checked: `introspection` (also when empty), `jwt` (RFC 9068 JWTs,
    /// verified with the keys at `jwks_url`), or `both` (a token whose header says `at+jwt` is
    /// checked as a JWT, any other token by introspection).
    pub mode: String,
    /// The authorization server's RFC 7662 token introspection endpoint (`introspection`, `both`).
    pub introspection_url: String,
    /// The authorization server's JWK Set, the `jwks_uri` of its RFC 8414 metadata (`jwt`, `both`).
    pub jwks_url: String,
    /// Hearth's client id at the authorization server (for introspection).
    pub client_id: String,
    /// Hearth's client secret there. Set it with `HEARTH_MCP_OAUTH_CLIENT_SECRET`; never commit it.
    pub client_secret: String,
    /// The audience a token must carry (RFC 8707). Empty: `<public_url>/mcp`.
    pub audience: String,
    /// The introspection field that holds the Hearth login. Empty: `username`, falling back to `sub`.
    pub login_claim: String,
}

impl std::fmt::Debug for McpOAuth {
    /// The secret is never printed.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpOAuth")
            .field("issuer", &self.issuer)
            .field("mode", &self.mode)
            .field("introspection_url", &self.introspection_url)
            .field("jwks_url", &self.jwks_url)
            .field("client_id", &self.client_id)
            .field("client_secret", &if self.client_secret.is_empty() { "<empty>" } else { "<set>" })
            .field("audience", &self.audience)
            .field("login_claim", &self.login_claim)
            .finish()
    }
}

impl Mcp {
    /// The non-empty, trimmed entries of a comma-separated list.
    pub fn list(text: &str) -> Vec<String> {
        text.split(',').map(str::trim).filter(|e| !e.is_empty()).map(String::from).collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Storage {
    pub data_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Server {
    pub bind: String,
    pub port: u16,
    pub max_upload_mb: u32,
    /// Hosted multi-household mode: guardians sign up, each household is isolated, and
    /// whole-database features (backups, imports, global packs, calendar accounts) are the
    /// operator's (`HEARTH_SERVER_HOSTED=true`).
    pub hosted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Feeds {
    /// Base URL of published program feeds; empty disables feed sync.
    pub url: String,
    pub poll_hours: u32,
    /// Base64 ed25519 key to verify feeds with instead of the bundled one (self-hosted feeds and
    /// end-to-end tests). Empty = the key compiled into Hearth.
    pub public_key: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Calendar {
    pub google: OAuthApp,
    pub microsoft: OAuthApp,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OAuthApp {
    pub client_id: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Community {
    /// Matrix homeserver for the guardian community (https://…). Empty hides the community.
    pub homeserver: String,
    /// The discovery service (`hearth-discovery`) base URL. Empty hides parent search.
    pub discovery_url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Ai {
    pub endpoint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Backup {
    /// Empty = `<data_dir>/backups`.
    pub dir: String,
    pub keep_daily: u32,
}

impl Default for Storage {
    fn default() -> Self {
        Self { data_dir: "./data".into() }
    }
}
impl Default for Server {
    fn default() -> Self {
        Self { bind: "127.0.0.1".into(), port: 8737, max_upload_mb: 25, hosted: false }
    }
}
impl Default for Feeds {
    fn default() -> Self {
        Self { url: String::new(), poll_hours: 24, public_key: String::new() }
    }
}
impl Default for Backup {
    fn default() -> Self {
        Self { dir: String::new(), keep_daily: 14 }
    }
}

fn apply_env(value: &mut toml::Value, path: &mut Vec<String>, env: &dyn Fn(&str) -> Option<String>) -> CoreResult<()> {
    if let toml::Value::Table(t) = value {
        for (k, v) in t.iter_mut() {
            path.push(k.to_ascii_uppercase());
            apply_env(v, path, env)?;
            path.pop();
        }
        return Ok(());
    }
    let name = format!("HEARTH_{}", path.join("_"));
    if let Some(raw) = env(&name) {
        *value = match value {
            toml::Value::Integer(_) => toml::Value::Integer(
                raw.trim().parse().map_err(|_| CoreError::invalid(name.clone(), "expected an integer"))?,
            ),
            toml::Value::Boolean(_) => toml::Value::Boolean(
                raw.trim().parse().map_err(|_| CoreError::invalid(name.clone(), "expected true or false"))?,
            ),
            _ => toml::Value::String(raw),
        };
    }
    Ok(())
}

impl Config {
    /// Parse TOML text, then apply overrides from `env`.
    pub fn from_toml_with_env(text: &str, env: &dyn Fn(&str) -> Option<String>) -> CoreResult<Self> {
        let parsed: Config = toml::from_str(text).map_err(|e| CoreError::invalid("config", e.to_string()))?;
        let mut value = toml::Value::try_from(&parsed).map_err(CoreError::internal)?;
        apply_env(&mut value, &mut Vec::new(), env)?;
        value.try_into().map_err(|e: toml::de::Error| CoreError::invalid("config", e.to_string()))
    }

    /// Load from `path` (missing file = defaults), with process environment overrides.
    pub fn load(path: Option<&Path>) -> CoreResult<Self> {
        let text = match path {
            Some(p) if p.exists() => std::fs::read_to_string(p).map_err(CoreError::internal)?,
            _ => String::new(),
        };
        Self::from_toml_with_env(&text, &|k| std::env::var(k).ok())
    }

    pub fn data_dir(&self) -> PathBuf {
        PathBuf::from(&self.storage.data_dir)
    }

    pub fn backup_dir(&self) -> PathBuf {
        if self.backup.dir.is_empty() { self.data_dir().join("backups") } else { PathBuf::from(&self.backup.dir) }
    }

    pub fn max_upload_bytes(&self) -> usize {
        self.server.max_upload_mb as usize * 1024 * 1024
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_overrides_file_value() {
        let text = "[server]\nport = 9000\n[feeds]\nurl = \"https://example.invalid/feeds\"\n";
        let env = |k: &str| match k {
            "HEARTH_SERVER_PORT" => Some("9100".to_string()),
            "HEARTH_CALENDAR_GOOGLE_CLIENT_ID" => Some("abc".to_string()),
            "HEARTH_COMMUNITY_HOMESERVER" => Some("https://matrix.example.org".to_string()),
            "HEARTH_MCP_ALLOWED_ORIGINS" => Some("https://a.example, http://localhost:*".to_string()),
            "HEARTH_MCP_OAUTH_CLIENT_SECRET" => Some("from-env".to_string()),
            "HEARTH_LIBRARY_LINK_CHECK" => Some("true".to_string()),
            _ => None,
        };
        let c = Config::from_toml_with_env(text, &env).unwrap();
        assert_eq!(c.server.port, 9100);
        assert_eq!(c.server.bind, "127.0.0.1");
        assert_eq!(c.feeds.url, "https://example.invalid/feeds");
        assert_eq!(c.calendar.google.client_id, "abc");
        assert_eq!(c.community.homeserver, "https://matrix.example.org");
        assert_eq!(c.backup.keep_daily, 14);
        assert_eq!(Mcp::list(&c.mcp.allowed_origins), ["https://a.example", "http://localhost:*"]);
        assert!(Mcp::list(&c.mcp.allowed_hosts).is_empty());
        assert_eq!(c.mcp.oauth.client_secret, "from-env");
        assert!(c.library.link_check);
        assert!(!Config::default().library.link_check, "the link check is opt-in");
        assert!(!format!("{c:?}").contains("from-env"), "the secret is never printed");
        let bad = Config::from_toml_with_env("", &|k| (k == "HEARTH_SERVER_PORT").then(|| "lots".to_string()));
        assert!(bad.is_err());
    }

    #[test]
    fn college_search_url_default_and_empty() {
        let none = Config::from_toml_with_env("", &|_| None).unwrap();
        assert_eq!(none.college.search_url, "https://duckduckgo.com/?q=");
        let empty = Config::from_toml_with_env("[college]\nsearch_url = \"\"\n", &|_| None).unwrap();
        assert_eq!(empty.college.search_url, "", "an empty search_url stays empty (it hides the links)");
        let other =
            Config::from_toml_with_env("[college]\nsearch_url = \"https://search.example/?q=\"\n", &|_| None).unwrap();
        assert_eq!(other.college.search_url, "https://search.example/?q=");
        let env = |k: &str| (k == "HEARTH_COLLEGE_SEARCH_URL").then(String::new);
        assert_eq!(Config::from_toml_with_env("", &env).unwrap().college.search_url, "");
    }

    #[test]
    fn example_file_parses_to_defaults() {
        let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../hearth.example.toml")).unwrap();
        let c = Config::from_toml_with_env(&text, &|_| None).unwrap();
        assert_eq!(c, Config::default());
        // The example documents the [college] section with its default spelled out.
        let doc: toml::Value = toml::from_str(&text).unwrap();
        assert_eq!(doc["college"]["search_url"].as_str(), Some("https://duckduckgo.com/?q="));
    }
}
