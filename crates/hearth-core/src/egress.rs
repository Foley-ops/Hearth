//! Outbound requests a hosted Hearth makes for a household reach public internet addresses only
//! (ADR-160), so a household cannot point the server at its own network.
//!
//! - [`PublicOnly`] is a reqwest DNS resolver: every lookup that opens a connection asks an inner
//!   [`Resolve`] and drops every answer that is not a public address ([`non_global`]). When none is
//!   left, the lookup fails and nothing is connected. A name whose answer changes after an earlier
//!   check (DNS rebinding) is caught here, at connect time.
//! - reqwest never asks a resolver about a literal IP address, so [`public_url`] checks the URL
//!   itself before a request is sent.
//! - [`redirects`] is a redirect policy for a client that follows redirects: it refuses a target
//!   that is not http(s) or is a literal non-public address (a name is checked by the resolver).
//!
//! When the server sends through an HTTP proxy (the system proxy settings), the proxy looks up the
//! target's name, so the operator's proxy must refuse private ranges itself; the proxy's own name
//! goes through the same resolver, so name it by an IP address if it lives on a private network.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;

/// An address on this computer or a private network: loopback, private (including 100.64.0.0/10,
/// used by VPNs such as Tailscale), link-local and unique-local, also inside an IPv6 address.
pub(crate) fn local_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_loopback() || v4.is_private() || v4.is_link_local() || (o[0] == 100 && (o[1] & 0xc0) == 64) // 100.64.0.0/10 (carrier-grade NAT, VPNs)
        }
        IpAddr::V6(v6) => {
            let seg0 = v6.segments()[0];
            v6.is_loopback()
                || (seg0 & 0xfe00) == 0xfc00 // unique local fc00::/7
                || (seg0 & 0xffc0) == 0xfe80 // link-local fe80::/10
                || embedded_v4(v6).is_some_and(|v4| local_ip(IpAddr::V4(v4)))
        }
    }
}

/// An IPv4 address carried inside an IPv6 one (mapped, compatible, NAT64, 6to4).
fn embedded_v4(v6: Ipv6Addr) -> Option<Ipv4Addr> {
    let s = v6.segments();
    let tail = Ipv4Addr::new((s[6] >> 8) as u8, s[6] as u8, (s[7] >> 8) as u8, s[7] as u8);
    if let Some(v4) = v6.to_ipv4_mapped() {
        return Some(v4);
    }
    if s[..6] == [0, 0, 0, 0, 0, 0] && !v6.is_loopback() && !v6.is_unspecified() {
        return Some(tail); // IPv4-compatible ::a.b.c.d
    }
    if s[0] == 0x64 && s[1] == 0xff9b && s[2..6] == [0, 0, 0, 0] {
        return Some(tail); // NAT64 64:ff9b::/96
    }
    if s[0] == 0x2002 {
        return Some(Ipv4Addr::new((s[1] >> 8) as u8, s[1] as u8, (s[2] >> 8) as u8, s[2] as u8)); // 6to4
    }
    None
}

/// Not a public internet address: a hosted Hearth never connects to one for a household.
pub fn non_global(ip: IpAddr) -> bool {
    if local_ip(ip) {
        return true;
    }
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.is_documentation()
                || o[0] == 0 // 0.0.0.0/8
                || (o[0] == 192 && o[1] == 0 && o[2] == 0) // 192.0.0.0/24
                || (o[0] == 198 && (o[1] & 0xfe) == 18) // 198.18.0.0/15
                || o[0] >= 240 // reserved
        }
        IpAddr::V6(v6) => {
            let seg0 = v6.segments()[0];
            v6.is_unspecified()
                || v6.is_multicast()
                || (seg0 == 0x2001 && v6.segments()[1] == 0x0db8) // documentation
                || (seg0 & 0xffc0) == 0xfec0 // site-local fec0::/10 (deprecated, never public)
                || (seg0 == 0x64 && v6.segments()[1] == 0xff9b && v6.segments()[2] == 1) // local-use NAT64 64:ff9b:1::/48
                || embedded_v4(v6).is_some_and(|v4| non_global(IpAddr::V4(v4)))
        }
    }
}

/// Looks up the addresses of a host name. Tests use a fixed table; the app asks the system.
#[async_trait::async_trait]
pub trait Resolve: Send + Sync {
    async fn lookup(&self, host: &str, port: u16) -> Vec<IpAddr>;
}

impl std::fmt::Debug for dyn Resolve {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Resolve")
    }
}

/// The system's resolver, with a 5 second limit.
pub struct SystemResolver;

#[async_trait::async_trait]
impl Resolve for SystemResolver {
    async fn lookup(&self, host: &str, port: u16) -> Vec<IpAddr> {
        let found =
            tokio::time::timeout(std::time::Duration::from_secs(5), tokio::net::lookup_host((host, port))).await;
        match found {
            Ok(Ok(addrs)) => addrs.map(|a| a.ip()).collect(),
            _ => vec![],
        }
    }
}

/// Why a hosted server would not connect: the host has no public address. Callers find it in an
/// error's source chain ([`is_not_public`]) to say so in plain words.
#[derive(Debug)]
pub struct NotPublic;

impl std::fmt::Display for NotPublic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("that address is not on the public internet, so this server will not connect to it")
    }
}

impl std::error::Error for NotPublic {}

/// Does this error, or anything that caused it, say the host had no public address?
pub fn is_not_public(e: &(dyn std::error::Error + 'static)) -> bool {
    let mut cur = Some(e);
    while let Some(err) = cur {
        if err.is::<NotPublic>() {
            return true;
        }
        cur = err.source();
    }
    false
}

/// The public addresses among `found`, in their order.
pub fn public_addrs(found: Vec<IpAddr>) -> Vec<IpAddr> {
    found.into_iter().filter(|ip| !non_global(*ip)).collect()
}

/// A reqwest resolver that answers with public addresses only. Each lookup asks `inner` afresh.
pub struct PublicOnly {
    inner: Arc<dyn Resolve>,
}

impl PublicOnly {
    pub fn new(inner: Arc<dyn Resolve>) -> Self {
        PublicOnly { inner }
    }
}

impl reqwest::dns::Resolve for PublicOnly {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let inner = self.inner.clone();
        let host = name.as_str().to_string();
        Box::pin(async move {
            // Port 0: reqwest puts in the URL's port, or the scheme's.
            let found = inner.lookup(&host, 0).await;
            if found.is_empty() {
                // No answer at all (no such name, a DNS failure or a timeout) is not a refusal.
                let e = std::io::Error::new(std::io::ErrorKind::NotFound, "that host could not be found");
                return Err(Box::new(e) as Box<dyn std::error::Error + Send + Sync>);
            }
            let public = public_addrs(found);
            if public.is_empty() {
                return Err(Box::new(NotPublic) as Box<dyn std::error::Error + Send + Sync>);
            }
            let addrs: reqwest::dns::Addrs = Box::new(public.into_iter().map(|ip| SocketAddr::new(ip, 0)));
            Ok(addrs)
        })
    }
}

/// Make a client look up every name through `resolver` and connect to public addresses only.
pub fn public_only(b: reqwest::ClientBuilder, resolver: Arc<dyn Resolve>) -> reqwest::ClientBuilder {
    // Tests never go through a proxy from the environment, so the guard is asked for the target.
    #[cfg(test)]
    let b = b.no_proxy();
    b.dns_resolver(PublicOnly::new(resolver))
}

/// The proxy environment variable that is set, if any. Under a proxy the proxy looks up the
/// target's name and the proxy's own name goes through [`PublicOnly`], so a hosted server warns.
pub fn proxy_from_env() -> Option<&'static str> {
    ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"]
        .into_iter()
        .find(|k| std::env::var(k).is_ok_and(|v| !v.trim().is_empty()))
}

/// May a hosted server request this URL? It must be http(s), and a literal IP address must be
/// public. A name is allowed here; [`PublicOnly`] checks what it resolves to.
pub fn public_url(url: &reqwest::Url) -> bool {
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = url.host_str() else { return false };
    match host.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>() {
        Ok(ip) => !non_global(ip),
        Err(_) => true,
    }
}

/// A redirect policy for a hosted server: at most `max` redirects, never to a target that is not
/// http(s) or is a literal non-public address.
pub fn redirects(max: usize) -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(move |a| {
        if a.previous().len() > max {
            a.error("too many redirects")
        } else if !public_url(a.url()) {
            a.error(NotPublic)
        } else {
            a.follow()
        }
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use reqwest::dns::Resolve as _;

    use super::*;

    /// A resolver whose answers change from one lookup to the next (the last one repeats), and
    /// which records every name it was asked about. It never asks real DNS.
    pub(crate) struct Rebinding {
        answers: Mutex<Vec<Vec<IpAddr>>>,
        pub asked: Mutex<Vec<String>>,
    }

    impl Rebinding {
        pub(crate) fn new(answers: &[&[&str]]) -> Arc<Self> {
            let answers = answers.iter().map(|a| a.iter().map(|ip| ip.parse().unwrap()).collect()).collect();
            Arc::new(Rebinding { answers: Mutex::new(answers), asked: Mutex::new(vec![]) })
        }

        pub(crate) fn asked(&self) -> Vec<String> {
            self.asked.lock().unwrap().clone()
        }
    }

    #[async_trait::async_trait]
    impl Resolve for Rebinding {
        async fn lookup(&self, host: &str, _port: u16) -> Vec<IpAddr> {
            self.asked.lock().unwrap().push(host.to_string());
            let mut a = self.answers.lock().unwrap();
            if a.len() > 1 { a.remove(0) } else { a.first().cloned().unwrap_or_default() }
        }
    }

    /// A TCP listener on 127.0.0.1 that counts the connections it accepts and answers each with
    /// `reply` (raw HTTP).
    pub(crate) struct Listener {
        pub port: u16,
        pub accepted: Arc<AtomicUsize>,
    }

    impl Listener {
        pub(crate) async fn start(reply: impl Into<String>) -> Listener {
            let reply: Arc<str> = reply.into().into();
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = l.local_addr().unwrap().port();
            let accepted = Arc::new(AtomicUsize::new(0));
            let count = accepted.clone();
            tokio::spawn(async move {
                while let Ok((mut sock, _)) = l.accept().await {
                    count.fetch_add(1, Ordering::SeqCst);
                    let reply = reply.clone();
                    tokio::spawn(async move {
                        let mut buf = [0u8; 4096];
                        let _ = sock.read(&mut buf).await;
                        let _ = sock.write_all(reply.as_bytes()).await;
                        let _ = sock.shutdown().await;
                    });
                }
            });
            Listener { port, accepted }
        }

        pub(crate) fn connections(&self) -> usize {
            self.accepted.load(Ordering::SeqCst)
        }
    }

    const OK: &str = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";

    /// Resolve `host` through the guard, as reqwest would.
    async fn guarded(r: Arc<dyn Resolve>, host: &str) -> Result<Vec<SocketAddr>, String> {
        let name: reqwest::dns::Name = host.parse().unwrap();
        PublicOnly::new(r).resolve(name).await.map(|a| a.collect()).map_err(|e| e.to_string())
    }

    #[tokio::test]
    async fn internal_answers_are_dropped_on_every_lookup() {
        let r = Rebinding::new(&[
            &["93.184.216.34"],
            &["10.0.0.5"],
            &["127.0.0.1"],
            &["::ffff:10.0.0.1"],
            &["fd00::1"],
            &["169.254.169.254"],
            &["64:ff9b:1::a9fe:a9fe"],
            &["fec0::1"],
        ]);
        let first = guarded(r.clone(), "rebind.example").await.unwrap();
        assert_eq!(first, vec!["93.184.216.34:0".parse().unwrap()], "a public answer is kept");
        for _ in 0..7 {
            let e = guarded(r.clone(), "rebind.example").await.unwrap_err();
            assert!(e.contains("not on the public internet"), "{e}");
        }
        assert_eq!(r.asked().len(), 8, "every lookup asks again");
    }

    #[tokio::test]
    async fn a_mixed_answer_keeps_only_public_addresses() {
        let r = Rebinding::new(&[&["10.0.0.5", "93.184.216.34", "127.0.0.1", "2606:4700::6810:84e5", "fd00::1"]]);
        let got = guarded(r, "mixed.example").await.unwrap();
        let want: Vec<SocketAddr> =
            vec!["93.184.216.34:0".parse().unwrap(), "[2606:4700::6810:84e5]:0".parse().unwrap()];
        assert_eq!(got, want);
    }

    #[tokio::test]
    async fn an_all_internal_or_empty_answer_fails() {
        for answer in [&["10.0.0.5", "192.168.1.1", "::1"][..], &["64:ff9b:1::a00:5", "fec0::1"][..]] {
            let e = guarded(Rebinding::new(&[answer]), "inside.example").await.unwrap_err();
            assert!(e.contains("not on the public internet"), "{answer:?}: {e}");
        }
        // No answer at all (no such name, DNS down) is a lookup failure, not a refusal.
        let name: reqwest::dns::Name = "missing.example".parse().unwrap();
        let e = PublicOnly::new(Rebinding::new(&[&[]])).resolve(name).await.err().unwrap();
        assert!(!is_not_public(e.as_ref()) && e.to_string().contains("could not be found"), "{e}");
    }

    #[test]
    fn literal_non_public_urls_are_refused() {
        for u in [
            "https://10.0.0.5/v1",
            "https://127.0.0.1:8443/",
            "http://[::1]/",
            "https://[::ffff:10.0.0.1]/",
            "https://[fd00::1]/",
            "https://169.254.169.254/latest",
            "https://0.0.0.0/",
            "https://[64:ff9b:1::a00:5]/v1",
            "https://[fec0::1]/",
            "ftp://93.184.216.34/",
            "file:///etc/passwd",
        ] {
            assert!(!public_url(&reqwest::Url::parse(u).unwrap()), "{u}");
        }
        for u in ["https://93.184.216.34/", "https://api.openai.com/v1", "http://[2606:4700::6810:84e5]/"] {
            assert!(public_url(&reqwest::Url::parse(u).unwrap()), "{u}");
        }
    }

    /// The same name, pointed at a listener on this computer: an ordinary client connects, a
    /// client with the guard never does.
    #[tokio::test]
    async fn the_guard_stops_the_connection_a_plain_client_makes() {
        let l = Listener::start(OK).await;
        let url = format!("http://public-looking.example:{}/", l.port);
        let plain = reqwest::Client::builder()
            .no_proxy()
            .resolve("public-looking.example", "127.0.0.1:0".parse().unwrap())
            .build()
            .unwrap();
        assert_eq!(plain.get(&url).send().await.unwrap().text().await.unwrap(), "ok");
        assert_eq!(l.connections(), 1);

        let r = Rebinding::new(&[&["127.0.0.1"]]);
        let guarded = public_only(reqwest::Client::builder().no_proxy(), r.clone()).build().unwrap();
        let e = guarded.get(&url).send().await.unwrap_err();
        assert!(e.is_connect() && is_not_public(&e), "{e:?}");
        assert_eq!(l.connections(), 1, "no new connection");
        assert_eq!(r.asked(), ["public-looking.example"], "the guard was asked, not the system");
    }

    #[tokio::test]
    async fn redirects_to_non_public_or_other_schemes_are_refused() {
        let inner = Listener::start(OK).await;
        let to = |target: &str| {
            format!("HTTP/1.1 302 Found\r\nLocation: {target}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        };
        // An ordinary client follows the redirect to this computer.
        let local = format!("http://127.0.0.1:{}/secret", inner.port);
        let outer = Listener::start(to(&local)).await;
        let start = format!("http://127.0.0.1:{}/", outer.port);
        let plain = reqwest::Client::builder().no_proxy().build().unwrap();
        assert!(plain.get(&start).send().await.unwrap().status().is_success());
        assert_eq!(inner.connections(), 1);
        // The guarded policy refuses it, and every other non-public or non-http target.
        let guarded = reqwest::Client::builder().no_proxy().redirect(redirects(10)).build().unwrap();
        for target in [
            local.as_str(),
            "http://10.0.0.5/admin",
            "http://[::1]/",
            "https://[::ffff:10.0.0.1]/",
            "ftp://93.184.216.34/",
        ] {
            let outer = Listener::start(to(target)).await;
            let e = guarded.get(format!("http://127.0.0.1:{}/", outer.port)).send().await.unwrap_err();
            assert!(e.is_redirect(), "{target}: {e:?}");
        }
        assert_eq!(inner.connections(), 1, "the guarded client never followed");
    }
}
