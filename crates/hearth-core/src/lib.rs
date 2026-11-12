//! Hearth core: domain, storage, services and engines. No HTTP, no Tauri.

pub mod error;
pub mod ids;
pub mod telemetry;
pub mod time;

pub use error::{CoreError, CoreResult};
