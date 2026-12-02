//! Hearth core: domain, storage, services and engines. No HTTP, no Tauri.

pub mod a11y;
pub mod ai;
pub mod analytics;
pub mod answers;
pub mod assessment;
pub mod assignments;
pub mod attachments;
pub mod attendance;
pub mod audit;
pub mod auth;
pub mod backup;
pub mod blobs;
pub mod books;
pub mod calendar;
pub mod categories;
pub mod college;
pub mod compliance;
pub mod config;
pub mod courses;
pub mod db;
pub mod drafts;
pub mod egress;
pub mod error;
pub mod export;
pub mod goals;
pub mod grading;
pub mod household;
pub mod ids;
pub mod lessons;
pub mod library;
pub mod mcp;
pub mod notes;
pub mod pdf;
pub mod plugins;
pub mod portfolio;
pub mod privacy;
pub mod programs;
pub mod scheduler;
pub mod settings;
pub mod students;
pub mod submissions;
pub mod telemetry;
pub mod templates;
pub mod terms;
pub mod time;
pub mod today;
pub mod tutor;

#[cfg(any(test, feature = "testkit"))]
#[allow(dead_code)]
pub(crate) mod testutil;

pub use error::{CoreError, CoreResult};
