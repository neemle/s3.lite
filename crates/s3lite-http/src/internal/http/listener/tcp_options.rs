use crate::internal::http::dial_dnscache::Conn;
use crate::internal::http::dial_linux::set_tcp_parameters_fn;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

// TCPOptions specify customizable TCP optimizations on raw socket
#[derive(Clone, Default)]
pub struct TCPOptions {
    pub user_timeout: i32, // this value is expected to be in milliseconds

    // When the net.Conn is a remote drive this value is honored, we close the connection to remote peer proactively.
    pub drive_op_timeout: Option<Arc<dyn Fn() -> Duration + Send + Sync>>,

    pub send_buf_size: i32,  // SO_SNDBUF size for the socket connection, NOTE: this sets server and client connection
    pub recv_buf_size: i32,  // SO_RECVBUF size for the socket connection, NOTE: this sets server and client connection
    pub no_delay: bool,     // Indicates callers to enable TCP_NODELAY on the net.Conn
    pub interface: String, // This is a VRF device passed via `--interface` flag
    pub trace: Option<Arc<dyn Fn(&str) + Send + Sync>>, // Trace when starting.
    pub idle_timeout: Duration, // Incoming TCP read/write timeout
}

impl TCPOptions {
// ForWebsocket returns TCPOptions valid for websocket net.Conn
    pub fn for_websocket(&self) -> TCPOptions {
        TCPOptions {
            user_timeout: self.user_timeout,
            interface: self.interface.clone(),
            send_buf_size: self.send_buf_size,
            recv_buf_size: self.recv_buf_size,
            no_delay: true,
            ..Default::default()
        }
    }
}
