//! `hearth-discovery` server. Environment:
//! - `HEARTH_DISCOVERY_BIND` (default `127.0.0.1:8740`)
//! - `DATABASE_URL` (PostgreSQL; requires the `postgres` feature). Without it, profiles live in
//!   memory and vanish on restart, which is only for trying it out.
//! - `HEARTH_DISCOVERY_TRUST_PROXY=1` to rate-limit by `X-Forwarded-For` behind a reverse proxy.

use std::net::SocketAddr;

use hearth_discovery::{AppState, Store, router};

#[tokio::main]
async fn main() {
    let bind = std::env::var("HEARTH_DISCOVERY_BIND").unwrap_or_else(|_| "127.0.0.1:8740".into());
    let store = match std::env::var("DATABASE_URL") {
        #[cfg(feature = "postgres")]
        Ok(url) => Store::postgres(&url).await.expect("connect to PostgreSQL"),
        #[cfg(not(feature = "postgres"))]
        Ok(_) => panic!("DATABASE_URL is set but this build has no `postgres` feature"),
        Err(_) => {
            eprintln!("hearth-discovery: no DATABASE_URL; keeping profiles in memory");
            Store::memory()
        }
    };
    let mut st = AppState::new(store);
    st.trust_proxy = std::env::var("HEARTH_DISCOVERY_TRUST_PROXY").is_ok_and(|v| v == "1");
    let listener = tokio::net::TcpListener::bind(&bind).await.expect("bind");
    eprintln!("hearth-discovery listening on {bind}");
    axum::serve(listener, router(st).into_make_service_with_connect_info::<SocketAddr>()).await.expect("serve");
}
