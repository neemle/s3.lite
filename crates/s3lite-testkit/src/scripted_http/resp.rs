use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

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
