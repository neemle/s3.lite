use crate::internal::http::dial_dnscache::Conn;
use crate::internal::http::dial_linux::set_tcp_parameters_fn;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub(crate) struct AcceptResult {
    pub conn: Option<Conn>,
    pub remote: Option<std::net::SocketAddr>,
    pub local: Option<std::net::SocketAddr>,
    pub err: Option<Error>,
}

impl AcceptResult {
/// The outcome of one `accept` of a TCP listener.
    pub(super) fn of(accepted: std::io::Result<(tokio::net::TcpStream, std::net::SocketAddr)>) -> AcceptResult {
        match accepted {
            Ok((stream, remote)) => {
                // Go's listener accepts with TCP_NODELAY and 15s keep-alives (net.ListenConfig default).
                let _ = stream.set_nodelay(true);
                let period = Duration::from_secs(15);
                let _ = socket2::SockRef::from(&stream).set_tcp_keepalive(&socket2::TcpKeepalive::new().with_time(period).with_interval(period));
                let local = stream.local_addr().ok();
                AcceptResult { conn: Some(Box::new(stream) as Conn), remote: Some(remote), local, err: None }
            }
            Err(error) => AcceptResult { conn: None, remote: None, local: None, err: Some(error.into()) },
        }
    }
}
