//! Hearth core: domain, storage, services and engines. No HTTP, no Tauri.

pub mod error;
pub mod telemetry;

pub use error::{CoreError, CoreResult};
