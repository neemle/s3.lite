use parking_lot::Mutex;
use std::net::TcpStream;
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
