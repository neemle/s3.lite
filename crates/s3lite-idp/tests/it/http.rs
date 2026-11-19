//! A tiny in-process HTTP/1.1 server on 127.0.0.1 for the discovery, JWKS, user-info and plugin tests. One request
//! per connection (`Connection: close`); every request is recorded so tests can assert on what the client sent.
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug)]
pub struct Req {
    pub method: String,
    pub target: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Req {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, test_header)| test_header.as_str())
    }

    pub fn path(&self) -> &str {
        self.target.split('?').next().unwrap_or("")
    }

    pub fn query(&self, key: &str) -> Option<String> {
        let query_string = self.target.split_once('?')?.1;
        query_string.split('&').filter_map(|pair| pair.split_once('=')).find(|(k, _)| *k == key).map(|(_, filter_map)| filter_map.to_string())
    }
}

pub struct Resp {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Resp {
    pub fn json(status: u16, body: &serde_json::Value) -> Resp {
        Resp { status, headers: vec![("Content-Type".into(), "application/json".into())], body: body.to_string().into_bytes() }
    }

    pub fn text(status: u16, body: &str) -> Resp {
        Resp { status, headers: vec![("Content-Type".into(), "text/plain".into())], body: body.as_bytes().to_vec() }
    }

    pub fn empty(status: u16) -> Resp {
        Resp { status, headers: vec![], body: vec![] }
    }
}

pub struct HttpServer {
    port: u16,
    log: Arc<Mutex<Vec<Req>>>,
    stop: Arc<AtomicBool>,
}

type Handler = dyn Fn(&str, &Req) -> Resp + Send + Sync;

impl HttpServer {
    /// `handler(base_url, request)` answers every request; `base_url` is `http://127.0.0.1:<port>`.
    pub fn start(handler: impl Fn(&str, &Req) -> Resp + Send + Sync + 'static) -> HttpServer {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().unwrap().port();
        let log = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let handler: Arc<Handler> = Arc::new(handler);
        let (l2, s2) = (log.clone(), stop.clone());
        std::thread::spawn(move || accept_loop(listener, port, handler, l2, s2));
        HttpServer { port, log, stop }
    }

    pub fn base(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn requests(&self) -> Vec<Req> {
        self.log.lock().unwrap().clone()
    }

    pub fn requests_to(&self, path: &str) -> Vec<Req> {
        self.requests().into_iter().filter(|request| request.path() == path).collect()
    }
}

impl Drop for HttpServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // wake the accept loop
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

fn accept_loop(tcp_listener: TcpListener, port: u16, handler: Arc<Handler>, log: Arc<Mutex<Vec<Req>>>, stop: Arc<AtomicBool>) {
    for connection in tcp_listener.incoming() {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let Ok(connection) = connection else { continue };
        let (handler, log) = (handler.clone(), log.clone());
        std::thread::spawn(move || serve(connection, port, &*handler, &log));
    }
}

fn read_request(connection: &TcpStream) -> Option<Req> {
    let mut buf_reader = BufReader::new(connection.try_clone().ok()?);
    let mut line = String::new();
    buf_reader.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let (method, target) = (parts.next()?.to_string(), parts.next()?.to_string());
    let mut headers = Vec::new();
    loop {
        let mut request_line = String::new();
        buf_reader.read_line(&mut request_line).ok()?;
        let request_line = request_line.trim_end();
        if request_line.is_empty() {
            break;
        }
        let (k, header_value) = request_line.split_once(':')?;
        headers.push((k.trim().to_string(), header_value.trim().to_string()));
    }
    let len: usize = headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-length")).and_then(|(_, header_value)| header_value.parse().ok()).unwrap_or(0);
    let mut body = vec![0u8; len];
    buf_reader.read_exact(&mut body).ok()?;
    Some(Req { method, target, headers, body })
}

fn serve(mut connection: TcpStream, port: u16, handler: &Handler, log: &Mutex<Vec<Req>>) {
    let Some(request) = read_request(&connection) else { return };
    log.lock().unwrap().push(request.clone());
    let response = handler(&format!("http://127.0.0.1:{}", port), &request);
    let mut out = format!("HTTP/1.1 {} X\r\nContent-Length: {}\r\nConnection: close\r\n", response.status, response.body.len());
    for (k, value) in &response.headers {
        out.push_str(&format!("{}: {}\r\n", k, value));
    }
    out.push_str("\r\n");
    let _ = connection.write_all(out.as_bytes());
    if request.method != "HEAD" {
        let _ = connection.write_all(&response.body);
    }
    let _ = connection.flush();
}

/// The base URL of a server whose every response is cut off in the middle of the body (it announces 100 bytes and
/// delivers 7 before closing the connection). The serving thread lives until the end of the test process.
pub fn truncated_body_base() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let base = format!("http://{}", listener.local_addr().expect("address"));
    std::thread::spawn(move || {
        for connection in listener.incoming().flatten() {
            let mut connection = connection;
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") {
                if connection.read(&mut byte).unwrap_or(0) == 0 {
                    break;
                }
                head.push(byte[0]);
            }
            let _ = connection.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\nshort..");
        }
    });
    base
}
