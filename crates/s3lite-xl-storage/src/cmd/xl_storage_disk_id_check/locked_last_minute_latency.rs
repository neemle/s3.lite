use s3lite_types::domain::types::last_minute::{AccElem, LastMinuteLatency};
use std::time::Duration;
use crate::cmd::xl_storage_disk_id_check::disk_health::now_nano;

/// The latencies of one kind of call over the last minute.
#[derive(Default)]
pub struct LockedLastMinuteLatency(pub(super) parking_lot::Mutex<LastMinuteLatency>);

impl LockedLastMinuteLatency {
pub fn add(&self, value: Duration) {
        self.add_size(value, 0);
    }

/// Adds a call that took `value` and moved `size` bytes.
    pub fn add_size(&self, value: Duration, size: i64) {
        let seconds = now_nano() / 1_000_000_000;
        self.0.lock().add_all(seconds, AccElem { total: value.as_nanos() as i64, size, n: 1 });
    }

/// The total call count and latency of the last minute.
    pub fn total(&self) -> AccElem {
        self.0.lock().get_total()
    }
}
