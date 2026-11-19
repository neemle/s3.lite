//! Shared helpers: an in-process server on an ephemeral port and a minimal raw HTTP/1.1 client.
use s3lite_ctx::Ctx;
use axum::body::Body;
use s3lite_http::internal::http as xhttp;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Starts `app` as the fallback of `xhttp::Server` on 127.0.0.1 with an ephemeral port and returns the server and its address.
pub async fn serve(app: axum::Router) -> (Arc<xhttp::Server>, SocketAddr) {
    let mut srv = xhttp::new_server(vec!["127.0.0.1:0".to_string()]);
    srv.use_fallback(app);
    let srv = Arc::new(srv);
    let run = srv.initialize(&Ctx::background(), |address: &str, err: &anyhow::Error| panic!("listen {address}: {err}")).await.unwrap();
    tokio::spawn(async move {
        let _ = run().await;
    });
    let address = srv.listener.lock().as_ref().unwrap().addrs()[0];
    (srv, address)
}

/// A parsed HTTP/1.1 answer.
#[derive(Debug)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, test_header)| test_header.as_str())
    }
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// Parses everything a server wrote for one request (status line, headers, identity or chunked body).
pub fn parse_reply(raw: &[u8]) -> Reply {
    let head_end = raw.windows(4).position(|w| w == b"\r\n\r\n").expect("no end of header") + 4;
    let head = String::from_utf8_lossy(&raw[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let status = lines.next().unwrap().split(' ').nth(1).unwrap().parse().unwrap();
    let headers: Vec<(String, String)> = lines
        .filter(|line| !line.is_empty())
        .map(|line| {
            let (k, value) = line.split_once(':').unwrap();
            (k.trim().to_string(), value.trim().to_string())
        })
        .collect();
    let chunked = headers.iter().any(|(k, value)| k.eq_ignore_ascii_case("transfer-encoding") && value.contains("chunked"));
    let rest = &raw[head_end..];
    let body = if chunked { dechunk(rest) } else { rest.to_vec() };
    Reply { status, headers, body }
}

fn dechunk(mut rest: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let eol = match rest.windows(2).position(|w| w == b"\r\n") {
            Some(i) => i,
            None => return out,
        };
        let size = usize::from_str_radix(String::from_utf8_lossy(&rest[..eol]).trim(), 16).unwrap_or(0);
        if size == 0 || rest.len() < eol + 2 + size {
            return out;
        }
        out.extend_from_slice(&rest[eol + 2..eol + 2 + size]);
        rest = &rest[(eol + 2 + size + 2).min(rest.len())..];
    }
}

/// One request on its own connection (`Connection: close`); the whole answer up to EOF.
pub async fn get_raw(address: SocketAddr, path: &str) -> Vec<u8> {
    let mut tcp_stream = tokio::net::TcpStream::connect(address).await.unwrap();
    tcp_stream.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
    let mut out = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), tcp_stream.read_to_end(&mut out)).await;
    out
}

pub async fn get(address: SocketAddr, path: &str) -> Reply {
    parse_reply(&get_raw(address, path).await)
}

/// Reads from `s` until the buffer holds a whole reply with a Content-Length body (keep-alive connections).
pub async fn read_reply(tcp_stream: &mut tokio::net::TcpStream) -> Reply {
    let mut buffer = Vec::new();
    let mut temporary = [0u8; 4096];
    loop {
        let n = tokio::time::timeout(Duration::from_secs(5), tcp_stream.read(&mut temporary)).await.expect("reply timed out").unwrap();
        assert!(n > 0, "connection closed before a whole reply: {:?}", String::from_utf8_lossy(&buffer));
        buffer.extend_from_slice(&temporary[..n]);
        if let Some(end) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
            let reply = parse_reply(&buffer[..end + 4]);
            let want: usize = reply.header("content-length").map(|header| header.parse().unwrap()).unwrap_or(0);
            if buffer.len() >= end + 4 + want {
                return parse_reply(&buffer[..end + 4 + want]);
            }
        }
    }
}

/// A reply with a status and a body.
pub fn reply(code: u16, body: &str) -> axum::response::Response {
    axum::response::Response::builder().status(code).body(Body::from(body.to_string())).unwrap()
}

/// The fallback of a test server: every request goes to `f`.
pub fn app<F, Fut>(f: F) -> axum::Router
where
    F: Fn(axum::extract::Request) -> Fut + Clone + Send + Sync + 'static,
    Fut: std::future::Future<Output = axum::response::Response> + Send + 'static,
{
    axum::Router::new().fallback(f)
}

/// The peer address the server recorded for a request.
pub fn peer_of(req: &axum::extract::Request) -> String {
    req.extensions().get::<xhttp::ConnMeta>().map(|extension| extension.remote.clone()).unwrap_or_default()
}

/// A header of a request ("" when absent).
pub fn header_of(req: &axum::extract::Request, name: &str) -> String {
    req.headers().get(name).and_then(|headers| headers.to_str().ok()).unwrap_or_default().to_string()
}
