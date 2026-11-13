//! hearth-mcp: Hearth as an MCP server (AI_INTEGRATION §3).
//!
//! - [`surface`] is the internal, SDK-free trait: what a connected AI app can reach.
//! - [`RegistrySurface`] implements it over the command registry (the annotated commands).
//! - [`uri`] parses resource URIs; [`prompts`] holds the static prompts (S306, ADR-105).
//! - [`RmcpServer`] adapts any surface to the `rmcp` SDK; it is the only SDK user (ADR-103).
//! - [`local`] is the desktop's local endpoint that the `hearth-mcp` stdio binary connects to
//!   (S309, ADR-108).

pub mod local;
pub mod prompts;
pub mod surface;
pub mod uri;

mod registry_surface;
mod rmcp_adapter;

pub use registry_surface::RegistrySurface;
pub use rmcp_adapter::RmcpServer;

#[cfg(test)]
mod tests;
