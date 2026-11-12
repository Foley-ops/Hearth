//! Program-feed watcher (PROJECT §B9): fetch official pages, snapshot them, extract candidate
//! dates and propose changes for a maintainer to confirm. It never publishes anything itself.

pub mod fetch;
pub mod sources;
