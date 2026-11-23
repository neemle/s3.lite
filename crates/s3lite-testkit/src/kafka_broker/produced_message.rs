use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// One message the broker received.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProducedMessage {
    pub topic: String,
    pub partition: i32,
    pub key: Option<Vec<u8>>,
    /// The value; empty for a compressed batch (the broker does not decompress).
    pub value: Vec<u8>,
    /// The compression codec of the record batch (0 none, 1 gzip, 2 snappy, 3 lz4, 4 zstd).
    pub codec: u8,
}
