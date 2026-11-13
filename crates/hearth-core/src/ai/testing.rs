//! A fake HTTP server for adapter tests. It replays recorded or hand-written fixtures from
//! `fixtures/ai/`, writes bodies in 7-byte pieces to exercise chunk boundaries, and records every
//! request. Tests never reach the network.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Clone)]
pub(in crate::ai) enum Mode {
    /// Send the response.
    Normal,
    /// Send headers, then nothing (the connection stays open).
    Hang,
    /// Send headers and half the body, then close.
    CloseMidStream,
}

#[derive(Clone)]
pub(in crate::ai) struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub mode: Mode,
}

impl Reply {
    pub fn fixture(status: u16, content_type: &str, path: &str) -> Reply {
        let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ai").join(path);
        let body = std::fs::read(&file).unwrap_or_else(|e| panic!("fixture {}: {e}", file.display()));
        Reply { status, headers: vec![("Content-Type".into(), content_type.into())], body, mode: Mode::Normal }
    }

    /// A reply written in the test itself.
    pub fn inline(status: u16, content_type: &str, body: &str) -> Reply {
        Reply {
            status,
            headers: vec![("Content-Type".into(), content_type.into())],
            body: body.as_bytes().to_vec(),
            mode: Mode::Normal,
        }
    }

    pub fn sse(path: &str) -> Reply {
        Reply::fixture(200, "text/event-stream", path)
    }

    pub fn json(status: u16, path: &str) -> Reply {
        Reply::fixture(status, "application/json", path)
    }

    pub fn header(mut self, k: &str, v: &str) -> Reply {
        self.headers.push((k.into(), v.into()));
        self
    }

    pub fn mode(mut self, m: Mode) -> Reply {
        self.mode = m;
        self
    }
}

/// One request the server received. Header names are lower-case.
#[derive(Debug, Clone)]
pub(in crate::ai) struct Received {
    pub method: String,
    pub path: String,
    pub headers: HashMap<String, String>,
    pub body: String,
}

impl Received {
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.body).unwrap_or(serde_json::Value::Null)
    }
}

pub(in crate::ai) struct FakeServer {
    pub base: String,
    pub received: Arc<Mutex<Vec<Received>>>,
}

impl FakeServer {
    /// Serve `routes` ("METHOD /path" → reply; the path includes any query) on 127.0.0.1.
    pub async fn start(routes: Vec<(&str, Reply)>) -> FakeServer {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let routes: HashMap<String, Reply> = routes.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        let routes = Arc::new(routes);
        let received = Arc::new(Mutex::new(vec![]));
        let rec = received.clone();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let routes = routes.clone();
                let rec = rec.clone();
                tokio::spawn(async move {
                    let Some(req) = read_request(&mut sock).await else { return };
                    let key = format!("{} {}", req.method, req.path);
                    rec.lock().unwrap().push(req);
                    let reply = routes.get(&key).cloned().unwrap_or(Reply {
                        status: 404,
                        headers: vec![("Content-Type".into(), "application/json".into())],
                        body: format!("{{\"error\":{{\"message\":\"no route {key}\"}}}}").into_bytes(),
                        mode: Mode::Normal,
                    });
                    write_reply(&mut sock, &reply).await;
                });
            }
        });
        FakeServer { base, received }
    }

    pub fn requests(&self) -> Vec<Received> {
        self.received.lock().unwrap().clone()
    }

    pub fn last(&self) -> Received {
        self.requests().pop().expect("a request")
    }
}

async fn read_request(sock: &mut tokio::net::TcpStream) -> Option<Received> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let head_end = loop {
        let n = sock.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, path) = (first.next()?.to_string(), first.next()?.to_string());
    let headers: HashMap<String, String> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    let len: usize = headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
    while buf.len() < head_end + len {
        let n = sock.read(&mut tmp).await.ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    let body = String::from_utf8_lossy(&buf[head_end..]).into_owned();
    Some(Received { method, path, headers, body })
}

async fn write_reply(sock: &mut tokio::net::TcpStream, r: &Reply) {
    let mut head = format!("HTTP/1.1 {} X\r\nConnection: close\r\n", r.status);
    for (k, v) in &r.headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    if sock.write_all(head.as_bytes()).await.is_err() {
        return;
    }
    let body: &[u8] = match r.mode {
        Mode::Hang => {
            tokio::time::sleep(Duration::from_secs(30)).await;
            return;
        }
        Mode::CloseMidStream => &r.body[..r.body.len() / 2],
        Mode::Normal => &r.body,
    };
    for piece in body.chunks(7) {
        if sock.write_all(piece).await.is_err() || sock.flush().await.is_err() {
            return;
        }
    }
    let _ = sock.shutdown().await;
}
