//! hearth-mcp: Hearth as an MCP server (AI_INTEGRATION §3).
//!
//! - [`surface`] is the internal, SDK-free trait: what a connected AI app can reach.
//! - [`RegistrySurface`] implements it over the command registry (the annotated commands).
//! - [`uri`] parses resource URIs; [`prompts`] holds the static prompts (S306, ADR-105).
//! - [`RmcpServer`] adapts any surface to the `rmcp` SDK; it is the only SDK user (ADR-103).
//! - [`local`] is the desktop's local endpoint that the `hearth-mcp` stdio binary connects to
//!   (S309, ADR-108).
//! - [`http`] is `POST /mcp`, the Streamable HTTP endpoint behind an Origin and bearer guard
//!   (S310, ADR-109).
//! - [`oauth`] is hosted sign-in for AI apps: protected-resource metadata, token introspection
//!   (S311, ADR-110), RFC 9068 JWT access tokens and the step-up challenge (ADR-163).

pub mod http;
pub mod local;
pub mod oauth;
pub mod prompts;
pub mod surface;
pub mod uri;

mod registry_surface;
mod rmcp_adapter;

pub use registry_surface::RegistrySurface;
pub use rmcp_adapter::RmcpServer;

#[cfg(test)]
mod tests;
