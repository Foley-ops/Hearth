//! Hearth as an MCP server (AI_INTEGRATION §3): the shared, SDK-free types. The MCP protocol
//! itself lives in the `hearth-mcp` crate; the tools are annotated registry commands (hearth-api).

use serde::{Deserialize, Serialize};

pub mod connections;
pub mod log;

pub use self::log::{log_call, log_denial};

/// What a connected AI app may do (AI_INTEGRATION §3.3). Ordered: `Read < Draft < Admin`, and a
/// higher scope includes everything a lower one allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// Read tools and resources only.
    Read,
    /// `read` plus tools that create items in the AI drafts inbox.
    Draft,
    /// `draft` plus the tool that reports on drafts the guardian accepted.
    Admin,
}

impl Scope {
    pub fn as_str(self) -> &'static str {
        match self {
            Scope::Read => "read",
            Scope::Draft => "draft",
            Scope::Admin => "admin",
        }
    }

    pub fn parse(s: &str) -> Option<Scope> {
        match s {
            "read" => Some(Scope::Read),
            "draft" => Some(Scope::Draft),
            "admin" => Some(Scope::Admin),
            _ => None,
        }
    }
}

/// How a connected app reaches Hearth (AI_INTEGRATION §3.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    /// `hearth-mcp` launched by an AI app on this computer.
    Stdio,
    /// `POST /mcp` with a bearer token.
    Http,
    /// `POST /mcp` with an OAuth 2.1 access token (hosted).
    Oauth,
}

impl Transport {
    pub fn as_str(self) -> &'static str {
        match self {
            Transport::Stdio => "stdio",
            Transport::Http => "http",
            Transport::Oauth => "oauth",
        }
    }

    pub fn parse(s: &str) -> Option<Transport> {
        match s {
            "stdio" => Some(Transport::Stdio),
            "http" => Some(Transport::Http),
            "oauth" => Some(Transport::Oauth),
            _ => None,
        }
    }
}

/// An authenticated connected app. Travels in HTTP request extensions, so it is
/// `Clone + Send + Sync + 'static`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    pub connection_id: String,
    pub app_name: String,
    pub scope: Scope,
    pub transport: Transport,
    /// The guardian who created the connection (their role is re-checked on every request).
    pub actor: crate::auth::Actor,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scopes_are_ordered_and_round_trip() {
        assert!(Scope::Read < Scope::Draft && Scope::Draft < Scope::Admin);
        for s in [Scope::Read, Scope::Draft, Scope::Admin] {
            assert_eq!(Scope::parse(s.as_str()), Some(s));
            assert_eq!(serde_json::to_value(s).unwrap(), serde_json::json!(s.as_str()));
        }
        assert_eq!(Scope::parse("owner"), None);
        for t in [Transport::Stdio, Transport::Http, Transport::Oauth] {
            assert_eq!(Transport::parse(t.as_str()), Some(t));
        }
        assert_eq!(Transport::parse("ws"), None);
    }
}
