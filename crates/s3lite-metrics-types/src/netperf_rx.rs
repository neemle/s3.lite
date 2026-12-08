//! The receive counters of a network speed test: the bytes between the last peer to connect and the first one to disconnect.
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use std::sync::atomic::{AtomicU64, Ordering};

// To collect RX stats during "the net speed test"
// RXSample holds the RX bytes for the duration between
// the last peer to connect and the first peer to disconnect.
// This is to improve the RX throughput accuracy.
#[derive(Default)]
pub struct NetPerfRX {
    pub rx: AtomicU64,                                // RX bytes
    pub last_to_connect: parking_lot::Mutex<Timestamp>,     // time at which last peer to connect to us
    pub first_to_disconnect: parking_lot::Mutex<Timestamp>, // time at which the first peer disconnects from us
    pub rx_sample: AtomicU64,                          // RX bytes between lastToConnect and firstToDisconnect
    pub active_connections: AtomicU64,
    pub rw_mutex: parking_lot::RwLock<()>,
}

impl NetPerfRX {
    pub fn open_connection(&self) {
        let _g = self.rw_mutex.write();
        self.active_connections.fetch_add(1, Ordering::SeqCst);
        self.rx.store(0, Ordering::SeqCst);
        *self.last_to_connect.lock() = Timestamp::now();
    }

    pub fn disconnect(&self) {
        let _g = self.rw_mutex.write();
        self.active_connections.fetch_sub(1, Ordering::SeqCst);
        // time.Time.IsZero
        if msgp::time_is_wire_zero(&self.first_to_disconnect.lock()) {
            self.rx_sample.store(self.rx.load(Ordering::SeqCst), Ordering::SeqCst);
            *self.first_to_disconnect.lock() = Timestamp::now();
        }
    }

    pub fn active_connections(&self) -> u64 {
        let _g = self.rw_mutex.read();
        self.active_connections.load(Ordering::SeqCst)
    }

    /// The RX bytes and the time between the last peer to connect and the first one to disconnect.
    pub fn sample(&self) -> (f64, chrono::Duration) {
        (self.rx_sample.load(Ordering::SeqCst) as f64, *self.first_to_disconnect.lock() - *self.last_to_connect.lock())
    }

    pub fn reset(&self) {
        let _g = self.rw_mutex.write();
        self.rx.store(0, Ordering::SeqCst);
        self.rx_sample.store(0, Ordering::SeqCst);
        *self.last_to_connect.lock() = Timestamp::default();
        *self.first_to_disconnect.lock() = Timestamp::default();
    }
}
