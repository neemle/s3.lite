//! A tiny scripted HTTP/1.1 endpoint for the admin client tests: the handler sees every parsed request and answers
//! with a canned [`Resp`]; all requests are recorded so tests can assert on what the client put on the wire.
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// One request as received by the server (header names are lower-cased).
#[derive(Debug, Clone, Default)]
pub struct Req {
    pub method: String,
    pub path: String,
    pub query: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Req {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

/// What the server answers.
#[derive(Debug, Clone)]
pub struct Resp {
    pub status: u16,
    pub body: Vec<u8>,
    pub hang_up: bool,
}

impl Resp {
    pub fn status(status: u16) -> Resp {
        Resp { status, body: Vec::new(), hang_up: false }
    }

    pub fn ok() -> Resp {
        Resp::status(200)
    }

    pub fn json(body: &str) -> Resp {
        Resp { body: body.as_bytes().to_vec(), ..Resp::ok() }
    }

    pub fn body(mut self, b: &str) -> Resp {
        self.body = b.as_bytes().to_vec();
        self
    }

    pub fn hang_up() -> Resp {
        Resp { hang_up: true, ..Resp::status(0) }
    }
}

type Handler = dyn Fn(&Req) -> Resp + Send + Sync + 'static;

/// Running endpoint; dropping it stops the accept loop.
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
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let log: Arc<Mutex<Vec<Req>>> = Arc::new(Mutex::new(Vec::new()));
        let handler: Arc<Handler> = Arc::new(handler);
        let log2 = log.clone();
        let task = tokio::spawn(async move {
            while let Ok((sock, _)) = listener.accept().await {
                let (h, l) = (handler.clone(), log2.clone());
                tokio::spawn(async move {
                    let _ = serve(sock, h, l).await;
                });
            }
        });
        Fake { addr, log, task }
    }

    pub fn host(&self) -> String {
        self.addr.to_string()
    }

    pub fn requests(&self) -> Vec<Req> {
        self.log.lock().unwrap().clone()
    }

    pub fn last(&self) -> Req {
        self.requests().pop().expect("no request recorded")
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

async fn read_request(sock: &mut TcpStream) -> std::io::Result<Req> {
    let mut buf: Vec<u8> = Vec::new();
    let mut tmp = [0u8; 4096];
    let head_end = loop {
        if let Some(p) = find(&buf, b"\r\n\r\n") {
            break p;
        }
        let n = sock.read(&mut tmp).await?;
        if n == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        buf.extend_from_slice(&tmp[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let method = first.next().unwrap_or("").to_string();
    let target = first.next().unwrap_or("").to_string();
    let (path, query) = target.split_once('?').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or((target.clone(), String::new()));
    let headers: Vec<(String, String)> =
        lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string())).collect();
    let want: usize = headers.iter().find(|(k, _)| k == "content-length").and_then(|(_, v)| v.parse().ok()).unwrap_or(0);
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < want {
        let n = sock.read(&mut tmp).await?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    Ok(Req { method, path, query, headers, body })
}

async fn serve(mut sock: TcpStream, handler: Arc<Handler>, log: Arc<Mutex<Vec<Req>>>) -> std::io::Result<()> {
    let req = read_request(&mut sock).await?;
    log.lock().unwrap().push(req.clone());
    let resp = handler(&req);
    if resp.hang_up {
        return Ok(());
    }
    let head = format!("HTTP/1.1 {} Status\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", resp.status, resp.body.len());
    sock.write_all(head.as_bytes()).await?;
    sock.write_all(&resp.body).await?;
    sock.shutdown().await
}
