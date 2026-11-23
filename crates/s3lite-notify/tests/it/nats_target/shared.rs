use s3lite_kernel::domain::kernel::net as xnet;
use crate::common::{TempDir, clean, dead_addr, ev, install_crypto_provider, is_not_connected, wait_for};
use parking_lot::Mutex;
use s3lite_notify::internal::event::target;
use s3lite_notify::internal::event::target::{NATSArgs, NATSTarget};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;

/// The state a connection thread of the fake server shares with the test.
#[derive(Clone)]
pub(super) struct Shared {
    pub(super) connects: Arc<Mutex<Vec<serde_json::Value>>>,
    pub(super) published: Arc<Mutex<Vec<(String, Vec<u8>)>>>,
    pub(super) ack: Arc<Mutex<String>>,
    pub(super) connections: Arc<Mutex<Vec<TcpStream>>>,
    pub(super) accepting: Arc<std::sync::atomic::AtomicBool>,
}
