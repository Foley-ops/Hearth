//! Household-server mode: the desktop starts the embedded HTTP server on the home network so
//! students can use the portal from a browser or tablet. Off by default; the guardian turns it on.

use std::net::{IpAddr, UdpSocket};
use std::sync::Arc;

use hearth_api::App;
use hearth_core::{CoreResult, settings};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

pub const SETTING_KEY: &str = "household_server";
pub const DEFAULT_PORT: u16 = 8737;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Persisted {
    pub enabled: bool,
    pub port: u16,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub enabled: bool,
    pub port: u16,
    pub urls: Vec<String>,
}

/// The machine's address on the local network, found by asking the OS which interface would
/// route to a documentation-only address (no packet is sent).
pub fn lan_ip() -> Option<IpAddr> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("192.0.2.1:9").ok()?;
    sock.local_addr().ok().map(|a| a.ip()).filter(|ip| !ip.is_unspecified())
}

pub struct HouseholdServer {
    app: Arc<App>,
    bind_host: String,
    handle: Mutex<Option<hearth_server::Handle>>,
}

impl HouseholdServer {
    /// `bind_host` is `0.0.0.0` for real use (LAN); tests use `127.0.0.1`.
    pub fn new(app: Arc<App>, bind_host: &str) -> Self {
        Self { app, bind_host: bind_host.into(), handle: Mutex::new(None) }
    }

    async fn persisted(&self) -> CoreResult<Persisted> {
        Ok(settings::get(&self.app.pool, SETTING_KEY)
            .await?
            .unwrap_or(Persisted { enabled: false, port: DEFAULT_PORT }))
    }

    pub async fn status(&self) -> CoreResult<Status> {
        let p = self.persisted().await?;
        let guard = self.handle.lock().await;
        let Some(h) = guard.as_ref() else { return Ok(Status { enabled: false, port: p.port, urls: vec![] }) };
        let port = h.addr.port();
        let mut urls = Vec::new();
        if self.bind_host == "0.0.0.0" {
            if let Some(ip) = lan_ip() {
                urls.push(format!("http://{ip}:{port}"));
            }
            if cfg!(feature = "mdns") {
                urls.push(format!("http://hearth.local:{port}"));
            }
        } else {
            urls.push(format!("http://{}:{port}", self.bind_host));
        }
        Ok(Status { enabled: true, port, urls })
    }

    /// Start (or restart on a new port) and remember the choice.
    pub async fn enable(&self, port: u16) -> CoreResult<Status> {
        self.disable_inner().await;
        let mut state = hearth_server::ServerState::new(self.app.clone());
        state.web_dir = hearth_server::default_web_dir();
        let handle = hearth_server::start_with(state, &format!("{}:{port}", self.bind_host)).await?;
        let actual = handle.addr.port();
        *self.handle.lock().await = Some(handle);
        settings::set(
            &self.app.pool,
            SETTING_KEY,
            &Persisted { enabled: true, port: if port == 0 { actual } else { port } },
        )
        .await?;
        #[cfg(feature = "mdns")]
        crate::mdns::advertise(actual);
        self.status().await
    }

    async fn disable_inner(&self) {
        if let Some(h) = self.handle.lock().await.take() {
            h.stop().await;
        }
        #[cfg(feature = "mdns")]
        crate::mdns::withdraw();
    }

    pub async fn disable(&self) -> CoreResult<Status> {
        self.disable_inner().await;
        let p = self.persisted().await?;
        settings::set(&self.app.pool, SETTING_KEY, &Persisted { enabled: false, port: p.port }).await?;
        self.status().await
    }

    /// On launch, restart the server if the guardian left it on.
    pub async fn restore(&self) -> CoreResult<()> {
        let p = self.persisted().await?;
        if p.enabled {
            self.enable(p.port).await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn enable_serves_healthz_and_disable_stops() {
        let app = App::in_memory().await;
        let hs = HouseholdServer::new(app.clone(), "127.0.0.1");
        assert!(!hs.status().await.unwrap().enabled);
        let st = hs.enable(0).await.unwrap();
        assert!(st.enabled);
        let url = st.urls[0].clone();
        assert_eq!(reqwest::get(format!("{url}/healthz")).await.unwrap().status(), 200);
        let persisted: Persisted = settings::get(&app.pool, SETTING_KEY).await.unwrap().unwrap();
        assert!(persisted.enabled);
        let off = hs.disable().await.unwrap();
        assert!(!off.enabled);
        assert!(reqwest::get(format!("{url}/healthz")).await.is_err());
        let persisted: Persisted = settings::get(&app.pool, SETTING_KEY).await.unwrap().unwrap();
        assert!(!persisted.enabled);
    }
}
