//! Program-feed watcher (PROJECT §B9): fetch official pages, snapshot them, extract candidate
//! dates and propose changes for a maintainer to confirm. It never publishes anything itself.

pub mod diff;
pub mod extract;
pub mod fetch;
pub mod keys;
pub mod project;
pub mod publish;
pub mod run;
pub mod sources;
