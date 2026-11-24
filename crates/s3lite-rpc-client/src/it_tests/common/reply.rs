/// The answer of the fake peer.
pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
    /// The bytes are the whole answer, head included (an answer that is cut, announces too much or is damaged).
    pub raw: bool,
}

impl Reply {
pub fn ok(body: &[u8]) -> Reply {
        Reply {
            status: 200,
            body: body.to_vec(),
            raw: false,
        }
    }

pub fn status(status: u16, body: &str) -> Reply {
        Reply {
            status,
            body: body.as_bytes().to_vec(),
            raw: false,
        }
    }

/// An answer written as it is, the head included; the connection is closed after it.
    pub fn raw(bytes: &[u8]) -> Reply {
        Reply {
            status: 200,
            body: bytes.to_vec(),
            raw: true,
        }
    }

/// A 200 answer that announces `declared` bytes of body and sends `body` (fewer: the reader finds the connection closed).
    pub fn cut(declared: usize, body: &[u8]) -> Reply {
        let head = format!("HTTP/1.1 200 X\r\nContent-Length: {declared}\r\nConnection: close\r\n\r\n");
        Reply::raw(&[head.as_bytes(), body].concat())
    }

/// A 200 answer in the chunked encoding whose first chunk size is no number.
    pub fn bad_chunks() -> Reply {
        Reply::raw(b"HTTP/1.1 200 X\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\nzz\r\nxx\r\n")
    }
}
