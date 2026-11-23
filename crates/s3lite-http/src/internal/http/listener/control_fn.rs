use crate::internal::http::dial_dnscache::Conn;
use crate::internal::http::dial_linux::set_tcp_parameters_fn;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use crate::internal::http::listener::raw_conn::RawConn;

// ControlFn - stand-in for net.ListenConfig.Control / net.Dialer.Control
// func(network, address string, c syscall.RawConn) error
pub(crate) type ControlFn = Arc<dyn Fn(&str, &str, RawConn) -> Result<()> + Send + Sync>;
