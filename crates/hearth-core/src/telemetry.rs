//! Local logging. Logs go to stderr only; Hearth never sends telemetry anywhere.

use tracing_subscriber::{EnvFilter, fmt};

/// Initialise the global tracing subscriber at `level` (e.g. "info", "debug").
/// Safe to call more than once: later calls are no-ops.
pub fn init(level: &str) {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(level));
    let _ = fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init();
}

#[cfg(test)]
mod tests {
    #[test]
    fn init_twice_does_not_panic() {
        super::init("info");
        super::init("debug");
        tracing::info!("telemetry initialised");
    }
}
