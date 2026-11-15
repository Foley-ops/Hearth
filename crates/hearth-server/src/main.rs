//! `hearth-server --config <path>`: run migrations, then serve the API and web UI.

use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::Context;
use hearth_core::config::Config;

fn config_path() -> Option<PathBuf> {
    let args: Vec<String> = std::env::args().collect();
    args.iter()
        .position(|a| a == "--config")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from)
        .or_else(|| std::env::var("HEARTH_CONFIG").ok().map(PathBuf::from))
}

/// Debug builds only (ADR-157): with `HEARTH_E2E_AI_MOCK_DIR` set, every AI provider row answers
/// from the mock provider reading that folder (`fixtures/ai/e2e/`), so the end-to-end tests run the
/// whole AI path without a real model or the network. Release builds compile this out.
#[cfg(debug_assertions)]
fn e2e_ai_mock(app: &hearth_api::App) {
    use std::sync::Arc;

    use hearth_core::ai::Locality;
    use hearth_core::ai::mock::{AnyMock, MockProvider};

    if let Some(dir) = std::env::var_os("HEARTH_E2E_AI_MOCK_DIR") {
        tracing::warn!("e2e: every AI provider answers from the mock in {dir:?} (debug build only)");
        let m = MockProvider::new("e2e", Locality::Local).with_fixtures(std::path::Path::new(&dir));
        app.ai.set_factory(Arc::new(AnyMock(Arc::new(m))));
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    hearth_core::telemetry::init("info");
    let config = Config::load(config_path().as_deref()).context("loading config")?;
    let pool = hearth_core::db::open(&config.data_dir()).await.context("opening database")?;
    let addr: SocketAddr =
        format!("{}:{}", config.server.bind, config.server.port).parse().context("server.bind/port")?;
    let app = hearth_api::App::new(pool, config);
    #[cfg(debug_assertions)]
    e2e_ai_mock(&app);
    app.start_background();
    let mut state = hearth_server::ServerState::new(app);
    state.web_dir = hearth_server::default_web_dir();
    let listener = tokio::net::TcpListener::bind(addr).await.with_context(|| format!("binding {addr}"))?;
    let bound = listener.local_addr()?;
    tracing::info!("Hearth listening on http://{bound}");
    axum::serve(listener, hearth_server::router(state)).await?;
    Ok(())
}
