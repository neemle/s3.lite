use crate::common::{TempDir, clean, dead_addr, ev, wait_for};
use parking_lot::Mutex;
use s3lite_notify::internal::event::target;
use s3lite_notify::internal::event::target::{AMQPArgs, AMQPTarget};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

/// One message the broker received.
#[derive(Clone, Debug)]
pub(super) struct Published {
    pub(super) exchange: String,
    pub(super) routing_key: String,
    pub(super) body: Vec<u8>,
    /// The raw content header (properties included).
    pub(super) header: Vec<u8>,
}
