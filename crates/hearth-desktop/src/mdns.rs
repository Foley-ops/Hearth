//! Optional mDNS advertisement of `hearth.local` while household mode is on (feature `mdns`).
//! Any failure is logged and ignored; household mode never depends on it.

use std::sync::Mutex;

use mdns_sd::{ServiceDaemon, ServiceInfo};

static DAEMON: Mutex<Option<ServiceDaemon>> = Mutex::new(None);

pub fn advertise(port: u16) {
    withdraw();
    let Some(ip) = crate::household::lan_ip() else {
        tracing::warn!("mDNS: no LAN address found; not advertising hearth.local");
        return;
    };
    let result = ServiceDaemon::new().and_then(|d| {
        let info = ServiceInfo::new("_http._tcp.local.", "Hearth", "hearth.local.", ip.to_string(), port, None)?;
        d.register(info)?;
        Ok(d)
    });
    match result {
        Ok(d) => *DAEMON.lock().expect("mdns mutex") = Some(d),
        Err(e) => tracing::warn!("mDNS advertisement failed: {e}"),
    }
}

pub fn withdraw() {
    if let Some(d) = DAEMON.lock().expect("mdns mutex").take() {
        let _ = d.shutdown();
    }
}
