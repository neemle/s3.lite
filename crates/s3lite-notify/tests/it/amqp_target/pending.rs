use crate::common::{TempDir, clean, dead_addr, ev, wait_for};
use parking_lot::Mutex;
use s3lite_notify::internal::event::target;
use s3lite_notify::internal::event::target::{AMQPArgs, AMQPTarget};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

/// A publish in flight: where it goes, how big its body is and what arrived of it.
pub(super) struct Pending {
    pub(super) exchange: String,
    pub(super) routing_key: String,
    pub(super) header: Vec<u8>,
    pub(super) size: usize,
    pub(super) body: Vec<u8>,
}
