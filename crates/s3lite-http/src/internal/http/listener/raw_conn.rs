use crate::internal::http::dial_dnscache::Conn;
use crate::internal::http::dial_linux::set_tcp_parameters_fn;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

// ---- stand-ins for Go's syscall.RawConn / net.ListenConfig ----

// RawConn - stand-in for syscall.RawConn: the raw socket descriptor (the fd).
pub(crate) type RawConn = i64;
