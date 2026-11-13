//! hearth-mcp: Hearth as an MCP server (AI_INTEGRATION §3).
//!
//! - [`surface`] is the internal, SDK-free trait: what a connected AI app can reach.
//! - [`RegistrySurface`] implements it over the command registry (the annotated commands).
//! - [`RmcpServer`] adapts any surface to the `rmcp` SDK; it is the only SDK user (ADR-103).

pub mod surface;

mod registry_surface;
mod rmcp_adapter;

pub use registry_surface::RegistrySurface;
pub use rmcp_adapter::RmcpServer;

#[cfg(test)]
mod tests;
