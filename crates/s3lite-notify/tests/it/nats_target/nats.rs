use s3lite_kernel::domain::kernel::net as xnet;
use crate::common::{TempDir, clean, dead_addr, ev, install_crypto_provider, is_not_connected, wait_for};
use parking_lot::Mutex;
use s3lite_notify::internal::event::target;
use s3lite_notify::internal::event::target::{NATSArgs, NATSTarget};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;
use crate::nats_target::shared::Shared;
use crate::nats_target::an_error::accept_loop;

pub(super) struct Nats {
    pub(super) address: String,
    /// The JSON of every CONNECT.
    pub(super) connects: Arc<Mutex<Vec<serde_json::Value>>>,
    /// Subject and payload of every PUB / HPUB.
    pub(super) published: Arc<Mutex<Vec<(String, Vec<u8>)>>>,
    /// What a JetStream publish is answered with.
    pub(super) ack: Arc<Mutex<String>>,
    pub(super) connections: Arc<Mutex<Vec<TcpStream>>>,
    /// New connections are dropped at once when this is false.
    pub(super) accepting: Arc<std::sync::atomic::AtomicBool>,
}

impl Nats {
pub(super) fn start() -> Nats {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let shared = Shared {
            connects: Arc::default(),
            published: Arc::default(),
            ack: Arc::new(Mutex::new(r#"{"stream":"EVENTS","seq":1}"#.to_string())),
            connections: Arc::default(),
            accepting: Arc::new(std::sync::atomic::AtomicBool::new(true)),
        };
        let nats = Nats {
            address: listener.local_addr().unwrap().to_string(),
            connects: shared.connects.clone(),
            published: shared.published.clone(),
            ack: shared.ack.clone(),
            connections: shared.connections.clone(),
            accepting: shared.accepting.clone(),
        };
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || accept_loop(&listener, port, &shared));
        nats
    }

/// Drops every connection and every connection that follows.
    pub(super) fn hang_up(&self) {
        self.accepting.store(false, std::sync::atomic::Ordering::SeqCst);
        for connection in self.connections.lock().drain(..) {
            let _ = connection.shutdown(Shutdown::Both);
        }
    }
}
