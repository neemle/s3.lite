use crate::internal::http::dial_dnscache::Conn;
use crate::internal::http::dial_linux::set_tcp_parameters_fn;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use crate::internal::http::listener::idle_handle::IdleHandle;

// AcceptedConn - an accepted connection with what net.Conn would answer: RemoteAddr / LocalAddr and the
// deadline handle that ConnState callbacks adjust.
pub struct AcceptedConn {
    pub conn: Conn,
    pub remote: Option<std::net::SocketAddr>,
    pub local: Option<std::net::SocketAddr>,
    pub idle: IdleHandle,
}
