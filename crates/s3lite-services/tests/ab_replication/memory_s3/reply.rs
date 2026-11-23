use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

// ---------------------------------------------------------------------------------------------------------------------
// responses

pub(super) struct Reply {
    pub(super) status: u16,
    pub(super) headers: Vec<(String, String)>,
    pub(super) body: Vec<u8>,
    /// The length a HEAD announces.
    pub(super) announce: Option<usize>,
}

impl Reply {
pub(super) fn new(status: u16) -> Reply {
        Reply { status, headers: Vec::new(), body: Vec::new(), announce: None }
    }

pub(super) fn header(mut self, name: &str, value: &str) -> Reply {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }

pub(super) fn body(mut self, body: Vec<u8>) -> Reply {
        self.body = body;
        self
    }

pub(super) fn xml(status: u16, document: &str) -> Reply {
        Reply::new(status).header("Content-Type", "application/xml").body(document.as_bytes().to_vec())
    }

pub(super) fn error(status: u16, code: &str, message: &str) -> Reply {
        Reply::xml(
            status,
            &format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><Error><Code>{code}</Code><Message>{message}</Message><RequestId>REQUEST</RequestId><HostId>HOST</HostId></Error>"),
        )
    }
}
