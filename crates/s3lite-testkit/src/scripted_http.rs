//! A tiny scripted HTTP/1.1 server used as the S3 endpoint of the client tests.
//!
//! The handler closure sees every parsed request and answers with a canned [`Resp`]; all requests are
//! recorded so tests can assert on the exact method, path, query, headers and body the client sent.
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
        self.headers.iter().find(|(k, _)| *k == name).map(|(_, value)| value.as_str())
    }

    pub fn has_query(&self, key: &str) -> bool {
        self.query.iter().any(|(k, _)| k == key)
    }

    pub fn query_value(&self, key: &str) -> Option<&str> {
        self.query.iter().find(|(k, _)| k == key).map(|(_, value)| value.as_str())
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

    pub fn body(mut self, bytes: &[u8]) -> Resp {
        self.body = bytes.to_vec();
        self
    }

    pub fn header(mut self, key: &str, value: &str) -> Resp {
        self.headers.push((key.to_string(), value.to_string()));
        self
    }

    pub fn hang_up() -> Resp {
        Resp { hang_up: true, ..Resp::new(0) }
    }

    pub fn error(status: u16, code: &str, message: &str) -> Resp {
        Resp::xml(
            status,
            &format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?><Error><Code>{code}</Code><Message>{message}</Message><RequestId>REQ1</RequestId><HostId>HOST1</HostId></Error>"
            ),
        )
    }
}

pub(crate) type Handler = dyn Fn(&Req) -> Resp + Send + Sync + 'static;

/// Running fake endpoint; dropping it stops the accept loop.
pub struct Fake {
    pub addr: std::net::SocketAddr,
    log: Arc<Mutex<Vec<Req>>>,
    task: tokio::task::JoinHandle<()>,
}

/// The log of the requests a [`Fake`] has received, shared with the tasks that serve them.
pub(crate) type RequestLog = Arc<Mutex<Vec<Req>>>;

impl Drop for Fake {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Fake {
    /// A fake whose accept loop is `task` (a variant that serves another transport, such as TLS) and which logs into `log`.
    pub(crate) fn from_parts(addr: std::net::SocketAddr, log: RequestLog, task: tokio::task::JoinHandle<()>) -> Fake {
        Fake { addr, log, task }
    }

    pub async fn start(handler: impl Fn(&Req) -> Resp + Send + Sync + 'static) -> Fake {
        Fake::start_on("127.0.0.1:0", handler).await
    }

    /// Like [`Fake::start`] on a chosen address (to bring an endpoint back at a known port).
    pub(crate) async fn start_on(address: &str, handler: impl Fn(&Req) -> Resp + Send + Sync + 'static) -> Fake {
        let listener = TcpListener::bind(address).await.expect("bind");
        let address = listener.local_addr().expect("addr");
        let log: Arc<Mutex<Vec<Req>>> = Arc::new(Mutex::new(Vec::new()));
        let handler: Arc<Handler> = Arc::new(handler);
        let task = tokio::spawn(accept_loop(listener, handler, log.clone()));
        Fake { addr: address, log, task }
    }

    /// Answers as soon as the request head is in, without reading the body (an early rejection of a big upload).
    pub async fn start_early(response: Resp) -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let address = listener.local_addr().expect("addr");
        let log: Arc<Mutex<Vec<Req>>> = Arc::new(Mutex::new(Vec::new()));
        let task = tokio::spawn(accept_early(listener, response));
        Fake { addr: address, log, task }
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


/// Serves every accepted connection of `listener` on its own task, until the listener fails.
async fn accept_loop(listener: TcpListener, handler: Arc<Handler>, log: RequestLog) {
    loop {
        let Ok((sock, _)) = listener.accept().await else { return };
        let (handler, log) = (handler.clone(), log.clone());
        tokio::spawn(async move {
            let _ = serve(sock, handler, log).await;
        });
    }
}

/// The accept loop of [`Fake::start_early`].
async fn accept_early(listener: TcpListener, response: Resp) {
    loop {
        let Ok((sock, _)) = listener.accept().await else { return };
        let response = response.clone();
        tokio::spawn(answer_early(sock, response));
    }
}

/// Reads up to the end of the request head, then answers `response` and closes (the body is never read).
async fn answer_early(mut sock: tokio::net::TcpStream, response: Resp) {
    let mut buffer: Vec<u8> = Vec::new();
    let mut temporary = [0u8; 4096];
    while find(&buffer, b"\r\n\r\n").is_none() {
        match sock.read(&mut temporary).await {
            Ok(0) | Err(_) => return,
            Ok(n) => buffer.extend_from_slice(&temporary[..n]),
        }
    }
    let mut out = format!("HTTP/1.1 {} Status\r\n", response.status);
    for (k, value) in &response.headers {
        out.push_str(&format!("{k}: {value}\r\n"));
    }
    out.push_str(&format!("Content-Length: {}\r\nConnection: close\r\n\r\n", response.body.len()));
    let _ = sock.write_all(out.as_bytes()).await;
    let _ = sock.write_all(&response.body).await;
    let _ = sock.shutdown().await;
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn pct_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(decoded) = u8::from_str_radix(&text[i + 1..i + 3], 16)
        {
            out.push(decoded);
            i += 3;
            continue;
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// Reads from `sock` into `buffer` until the blank line that ends the request head is in it; its offset, or `None` when the peer closed first.
async fn read_head<S: tokio::io::AsyncRead + Unpin>(sock: &mut S, buffer: &mut Vec<u8>, temporary: &mut [u8]) -> std::io::Result<Option<usize>> {
    loop {
        if let Some(position) = find(buffer, b"\r\n\r\n") {
            return Ok(Some(position));
        }
        let n = sock.read(temporary).await?;
        if n == 0 {
            return Ok(None);
        }
        buffer.extend_from_slice(&temporary[..n]);
    }
}

/// Method, raw target and lower-cased headers of a request head.
fn parse_head(head: &str) -> (String, String, Vec<(String, String)>) {
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let method = first.next().unwrap_or("").to_string();
    let target = first.next().unwrap_or("").to_string();
    let mut headers = Vec::new();
    for line in lines {
        if let Some((k, value)) = line.split_once(':') {
            headers.push((k.trim().to_ascii_lowercase(), value.trim().to_string()));
        }
    }
    (method, target, headers)
}

/// Path and decoded query pairs of a raw request target.
fn split_target(target: &str) -> (String, Vec<(String, String)>) {
    let (path, raw_query) = match target.split_once('?') {
        Some((path, query)) => (path.to_string(), query.to_string()),
        None => (target.to_string(), String::new()),
    };
    let query = raw_query
        .split('&')
        .filter(|segment| !segment.is_empty())
        .map(|kv| match kv.split_once('=') {
            Some((k, value)) => (pct_decode(k), pct_decode(value)),
            None => (pct_decode(kv), String::new()),
        })
        .collect();
    (path, query)
}

/// Reads one request (head and the body its `content-length` announces) from `sock`; `None` when the peer closed before the head was complete.
async fn read_request<S: tokio::io::AsyncRead + Unpin>(sock: &mut S) -> std::io::Result<Option<Req>> {
    let mut buffer: Vec<u8> = Vec::new();
    let mut temporary = [0u8; 16 * 1024];
    let Some(head_end) = read_head(sock, &mut buffer, &mut temporary).await? else { return Ok(None) };
    let head = String::from_utf8_lossy(&buffer[..head_end]).to_string();
    let (method, target, headers) = parse_head(&head);
    let length: usize = headers.iter().find(|(k, _)| k == "content-length").and_then(|(_, value)| value.parse().ok()).unwrap_or(0);
    let mut body = buffer[head_end + 4..].to_vec();
    while body.len() < length {
        let n = sock.read(&mut temporary).await?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&temporary[..n]);
    }
    let (path, query) = split_target(&target);
    Ok(Some(Req { method, target, path, query, headers, body }))
}

/// Status line and headers of `response`, ended by the blank line.
fn response_head(response: &Resp) -> String {
    let reason = match response.status {
        200 => "OK",
        204 => "No Content",
        206 => "Partial Content",
        _ => "Status",
    };
    let advertised = if response.truncate { response.body.len() + 100 } else { response.body.len() };
    let mut out = format!("HTTP/1.1 {} {}\r\n", response.status, reason);
    let mut has_cl = false;
    for (k, value) in &response.headers {
        if k.eq_ignore_ascii_case("content-length") {
            has_cl = true;
        }
        out.push_str(&format!("{k}: {value}\r\n"));
    }
    if !has_cl && !response.no_length {
        out.push_str(&format!("Content-Length: {advertised}\r\n"));
    }
    out.push_str("Connection: close\r\n\r\n");
    out
}

pub(crate) async fn serve<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(mut sock: S, handler: Arc<Handler>, log: RequestLog) -> std::io::Result<()> {
    let Some(request) = read_request(&mut sock).await? else { return Ok(()) };
    log.lock().unwrap().push(request.clone());
    let response = handler(&request);
    if response.hang_up {
        return Ok(());
    }
    if response.stall {
        tokio::time::sleep(std::time::Duration::from_hours(1)).await;
        return Ok(());
    }
    sock.write_all(response_head(&response).as_bytes()).await?;
    if request.method != "HEAD" {
        sock.write_all(&response.body).await?;
    }
    sock.flush().await?;
    let _ = sock.shutdown().await;
    Ok(())
}
