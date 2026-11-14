//! A tiny scripted HTTP/1.1 server used as the S3 endpoint of the client tests.
//!
//! The handler closure sees every parsed request and answers with a canned [`Resp`]; all requests are
//! recorded so tests can assert on the exact method, path, query, headers and body the client sent.
#![allow(dead_code)]
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// One request as received by the server.
#[derive(Debug, Clone, Default)]
pub struct Req {
    pub method: String,
    /// Raw request target (path and query, still percent encoded).
    pub target: String,
    /// Path part of the target, still percent encoded.
    pub path: String,
    /// Decoded query pairs in wire order (a valueless key has an empty value).
    pub query: Vec<(String, String)>,
    /// Header names are lower-cased.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Req {
    pub fn header(&self, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.headers.iter().find(|(k, _)| *k == name).map(|(_, v)| v.as_str())
    }

    pub fn has_query(&self, key: &str) -> bool {
        self.query.iter().any(|(k, _)| k == key)
    }

    pub fn q(&self, key: &str) -> Option<&str> {
        self.query.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    pub fn body_str(&self) -> String {
        String::from_utf8_lossy(&self.body).to_string()
    }
}

/// What the server answers.
#[derive(Debug, Clone)]
pub struct Resp {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// Close the connection without answering (network error on the client).
    pub hang_up: bool,
    /// Advertise a `Content-Length` bigger than the body, then close (truncated response).
    pub truncate: bool,
    /// Accept the request and never answer (client side timeouts).
    pub stall: bool,
    /// Leave out `Content-Length`: the body is delimited by the end of the connection.
    pub no_length: bool,
}

impl Resp {
    pub fn new(status: u16) -> Resp {
        Resp { status, headers: Vec::new(), body: Vec::new(), hang_up: false, truncate: false, stall: false, no_length: false }
    }

    pub fn ok() -> Resp {
        Resp::new(200)
    }

    pub fn xml(status: u16, body: &str) -> Resp {
        Resp::new(status).header("Content-Type", "application/xml").body(body.as_bytes())
    }

    pub fn body(mut self, b: &[u8]) -> Resp {
        self.body = b.to_vec();
        self
    }

    pub fn header(mut self, k: &str, v: &str) -> Resp {
        self.headers.push((k.to_string(), v.to_string()));
        self
    }

    pub fn hang_up() -> Resp {
        Resp { hang_up: true, ..Resp::new(0) }
    }

    pub fn error(status: u16, code: &str, message: &str) -> Resp {
        Resp::xml(
            status,
            &format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Error><Code>{}</Code><Message>{}</Message><RequestId>REQ1</RequestId><HostId>HOST1</HostId></Error>",
                code, message
            ),
        )
    }
}

type Handler = dyn Fn(&Req) -> Resp + Send + Sync + 'static;

/// Running fake endpoint; dropping it stops the accept loop.
pub struct Fake {
    pub addr: std::net::SocketAddr,
    log: Arc<Mutex<Vec<Req>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Fake {
    pub async fn start(handler: impl Fn(&Req) -> Resp + Send + Sync + 'static) -> Fake {
        Fake::start_on("127.0.0.1:0", handler).await
    }

    /// Like [`Fake::start`] on a chosen address (to bring an endpoint back at a known port).
    pub async fn start_on(addr: &str, handler: impl Fn(&Req) -> Resp + Send + Sync + 'static) -> Fake {
        let listener = TcpListener::bind(addr).await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let log: Arc<Mutex<Vec<Req>>> = Arc::new(Mutex::new(Vec::new()));
        let handler: Arc<Handler> = Arc::new(handler);
        let log2 = log.clone();
        let task = tokio::spawn(async move {
            loop {
                let (sock, _) = match listener.accept().await {
                    Ok(v) => v,
                    Err(_) => return,
                };
                let (h, l) = (handler.clone(), log2.clone());
                tokio::spawn(async move {
                    let _ = serve(sock, h, l).await;
                });
            }
        });
        Fake { addr, log, task }
    }

    /// Answers as soon as the request head is in, without reading the body (an early rejection of a big upload).
    pub async fn start_early(resp: Resp) -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let log: Arc<Mutex<Vec<Req>>> = Arc::new(Mutex::new(Vec::new()));
        let task = tokio::spawn(async move {
            loop {
                let (mut sock, _) = match listener.accept().await {
                    Ok(v) => v,
                    Err(_) => return,
                };
                let resp = resp.clone();
                tokio::spawn(async move {
                    let mut buf: Vec<u8> = Vec::new();
                    let mut tmp = [0u8; 4096];
                    while find(&buf, b"\r\n\r\n").is_none() {
                        match sock.read(&mut tmp).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => buf.extend_from_slice(&tmp[..n]),
                        }
                    }
                    let mut out = format!("HTTP/1.1 {} Status\r\n", resp.status);
                    for (k, v) in &resp.headers {
                        out.push_str(&format!("{}: {}\r\n", k, v));
                    }
                    out.push_str(&format!("Content-Length: {}\r\nConnection: close\r\n\r\n", resp.body.len()));
                    let _ = sock.write_all(out.as_bytes()).await;
                    let _ = sock.write_all(&resp.body).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        Fake { addr, log, task }
    }

    /// An https endpoint with the test certificate (`tests/fixtures/leaf.crt` and `leaf.p8` (a throw-away test key), signed by `ca.crt`).
    pub async fn start_tls(handler: impl Fn(&Req) -> Resp + Send + Sync + 'static) -> Fake {
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let certs: Vec<_> = rustls_pemfile::certs(&mut std::io::BufReader::new(std::fs::File::open(fixtures.join("leaf.crt")).unwrap())).collect::<Result<_, _>>().unwrap();
        let key = rustls_pemfile::private_key(&mut std::io::BufReader::new(std::fs::File::open(fixtures.join("leaf.p8")).unwrap())).unwrap().unwrap();
        // rustls cannot choose a process level provider when both backends are linked (the server installs aws-lc-rs at startup)
        let _ = tokio_rustls::rustls::crypto::aws_lc_rs::default_provider().install_default();
        let cfg = tokio_rustls::rustls::ServerConfig::builder().with_no_client_auth().with_single_cert(certs, key).unwrap();
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(cfg));
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let log: Arc<Mutex<Vec<Req>>> = Arc::new(Mutex::new(Vec::new()));
        let handler: Arc<Handler> = Arc::new(handler);
        let log2 = log.clone();
        let task = tokio::spawn(async move {
            loop {
                let (sock, _) = match listener.accept().await {
                    Ok(v) => v,
                    Err(_) => return,
                };
                let (h, l, a) = (handler.clone(), log2.clone(), acceptor.clone());
                tokio::spawn(async move {
                    if let Ok(tls) = a.accept(sock).await {
                        let _ = serve(tls, h, l).await;
                    }
                });
            }
        });
        Fake { addr, log, task }
    }

    /// `host:port` as the client endpoint.
    pub fn host(&self) -> String {
        self.addr.to_string()
    }

    pub fn requests(&self) -> Vec<Req> {
        self.log.lock().unwrap().clone()
    }

    pub fn count(&self) -> usize {
        self.log.lock().unwrap().len()
    }

    pub fn last(&self) -> Req {
        self.log.lock().unwrap().last().cloned().expect("no request received")
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

async fn serve<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(mut sock: S, h: Arc<Handler>, log: Arc<Mutex<Vec<Req>>>) -> std::io::Result<()> {
    let mut buf: Vec<u8> = Vec::new();
    let mut tmp = [0u8; 16 * 1024];
    let head_end = loop {
        if let Some(p) = find(&buf, b"\r\n\r\n") {
            break p;
        }
        let n = sock.read(&mut tmp).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let method = first.next().unwrap_or("").to_string();
    let target = first.next().unwrap_or("").to_string();
    let mut headers = Vec::new();
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
    }
    let len: usize = headers.iter().find(|(k, _)| k == "content-length").and_then(|(_, v)| v.parse().ok()).unwrap_or(0);
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < len {
        let n = sock.read(&mut tmp).await?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    let (path, rawq) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (target.clone(), String::new()),
    };
    let query = rawq
        .split('&')
        .filter(|s| !s.is_empty())
        .map(|kv| match kv.split_once('=') {
            Some((k, v)) => (pct_decode(k), pct_decode(v)),
            None => (pct_decode(kv), String::new()),
        })
        .collect();
    let req = Req { method: method.clone(), target, path, query, headers, body };
    log.lock().unwrap().push(req.clone());
    let resp = h(&req);
    if resp.hang_up {
        return Ok(());
    }
    if resp.stall {
        tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
        return Ok(());
    }
    let reason = match resp.status {
        200 => "OK",
        204 => "No Content",
        206 => "Partial Content",
        _ => "Status",
    };
    let advertised = if resp.truncate { resp.body.len() + 100 } else { resp.body.len() };
    let mut out = format!("HTTP/1.1 {} {}\r\n", resp.status, reason);
    let mut has_cl = false;
    for (k, v) in &resp.headers {
        if k.eq_ignore_ascii_case("content-length") {
            has_cl = true;
        }
        out.push_str(&format!("{}: {}\r\n", k, v));
    }
    if !has_cl && !resp.no_length {
        out.push_str(&format!("Content-Length: {}\r\n", advertised));
    }
    out.push_str("Connection: close\r\n\r\n");
    sock.write_all(out.as_bytes()).await?;
    if method != "HEAD" {
        sock.write_all(&resp.body).await?;
    }
    sock.flush().await?;
    let _ = sock.shutdown().await;
    Ok(())
}
