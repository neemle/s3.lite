use anyhow::{Result, anyhow};
use base64::Engine;
use std::collections::HashMap;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

// RFC 6455 section 1.3.
pub(crate) const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

// Length of a base64 encoded 16 byte nonce.
pub const WS_NONCE_SIZE: usize = 24;

// Upper bound for a handshake response head (gobwas reads through a bufio.Reader and has no explicit limit; this
// only protects against a peer that never terminates the head).
pub(super) const WS_MAX_HEAD_SIZE: usize = 64 << 10;
