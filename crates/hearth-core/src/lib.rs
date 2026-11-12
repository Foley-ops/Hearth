//! Hearth core: domain, storage, services and engines. No HTTP, no Tauri.

pub mod blobs;
pub mod db;
pub mod error;
pub mod household;
pub mod ids;
pub mod students;
pub mod telemetry;
pub mod terms;
pub mod time;

pub use error::{CoreError, CoreResult};
