//! Shared set-up for the transport integration tests: the fixture household
//! (`hearth_api::testkit::Kit`), a real connection token, and the desktop's local endpoint in a
//! temp directory, or `POST /mcp` served on a loopback port. No network beyond loopback, no AI
//! model.

#![allow(dead_code)]

pub mod test_as;

use std::path::PathBuf;
use std::sync::Arc;

use hearth_api::testkit::Kit;
use hearth_core::mcp::connections::{self, Created, NewConnection};
use hearth_core::mcp::{Scope, Transport};
use hearth_core::time::now_utc;
use hearth_mcp::local::LocalEndpoint;

pub struct Local {
    pub kit: Kit,
    pub endpoint: LocalEndpoint,
    pub dir: PathBuf,
}

impl Drop for Local {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Local {
    /// The Kit household and a local endpoint (not yet started) writing into a fresh temp dir.
    pub async fn new() -> Self {
        Self::with_config(|_| {}).await
    }

    /// The same, with a tweaked configuration (the `[mcp]` lists, a hosted Hearth).
    pub async fn with_config(edit: impl FnOnce(&mut hearth_core::config::Config)) -> Self {
        let kit = Kit::with_config(edit).await;
        let dir = std::env::temp_dir().join(format!("hearth-mcp-{}", hearth_core::ids::new_id()));
        let endpoint = LocalEndpoint::new(kit.app.clone(), Arc::new(kit.registry.clone()), &dir);
        Self { kit, endpoint, dir }
    }

    /// The Kit household with a stdio connection of `scope`, and the endpoint running.
    pub async fn connected(scope: Scope) -> (Self, Created) {
        let l = Self::new().await;
        let c = l.connect(Transport::Stdio, scope).await;
        l.endpoint.sync().await.unwrap().expect("the endpoint listens while a stdio connection exists");
        (l, c)
    }

    /// Create a connection as the Kit's guardian.
    pub async fn connect(&self, transport: Transport, scope: Scope) -> Created {
        let n = NewConnection { app_name: "Desk app".into(), scope, transport, acknowledge_admin: false };
        connections::create_at(&self.kit.app.pool, &self.kit.guardian, n, false, now_utc()).await.unwrap()
    }

    /// Serve `hearth_mcp::http::router` for this household on `127.0.0.1:<free port>`; returns
    /// `http://127.0.0.1:<port>`.
    pub async fn serve_http(&self) -> String {
        self.serve_http_on(tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap())
    }

    /// The same on a listener bound beforehand (so the configuration can name its address).
    pub fn serve_http_on(&self, listener: tokio::net::TcpListener) -> String {
        let addr = listener.local_addr().unwrap();
        let router = hearth_mcp::http::router(self.kit.app.clone(), Arc::new(self.kit.registry.clone()));
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        format!("http://{addr}")
    }

    pub fn household(&self) -> &str {
        &self.kit.guardian.household_id
    }

    /// The `hearth-mcp` binary as an AI app would launch it: the token in the environment.
    pub fn command(&self, household: &str, token: &str) -> tokio::process::Command {
        let mut c = tokio::process::Command::new(env!("CARGO_BIN_EXE_hearth-mcp"));
        c.arg("--household")
            .arg(household)
            .env("HEARTH_MCP_ENDPOINT", self.endpoint.endpoint_file())
            .env("HEARTH_MCP_TOKEN", token)
            .kill_on_drop(true);
        c
    }

    /// The AI log rows for connection `id`: `(feature_key, outcome)`, oldest first.
    pub async fn log(&self, id: &str) -> Vec<(String, String)> {
        sqlx::query_as("SELECT feature_key, outcome FROM ai_call_log WHERE mcp_app_id=? AND actor=? ORDER BY at, rowid")
            .bind(id)
            .bind(format!("app:{id}"))
            .fetch_all(&self.kit.app.pool)
            .await
            .unwrap()
    }
}
