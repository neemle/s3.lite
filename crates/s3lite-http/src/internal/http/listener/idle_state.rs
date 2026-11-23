use crate::internal::http::dial_dnscache::Conn;
use crate::internal::http::dial_linux::set_tcp_parameters_fn;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

// IdleState - the deadline settings of one accepted connection, shared between the connection itself (which is
// owned by the HTTP server once accepted) and the IdleHandle the ConnState callbacks keep.
pub(crate) struct IdleState {
    pub(super) read_deadline_strict: std::sync::atomic::AtomicBool,
    pub(super) reset_read: std::sync::atomic::AtomicBool,
    pub(super) strict_read_ns: std::sync::atomic::AtomicU64, // absolute read limit while waiting for a request (StateNew / StateIdle)
    pub(super) read_ns: std::sync::atomic::AtomicU64,       // rolling read limit while a request is being served (StateActive)
    pub(super) write_ns: std::sync::atomic::AtomicU64,      // rolling write limit
}
