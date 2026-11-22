//! Runtime ports (DOS-106): the clock, the randomness and the configuration snapshot a service is handed instead of reading
//! the process state. Time and randomness behind ports make the services deterministic in tests; a `ConfigView` is the
//! snapshot of a configuration that is replaced as a whole when it is reloaded.
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use std::sync::Arc;
use std::time::Instant;

/// What time it is: the wall clock (stamps on objects and records) and the monotonic clock (durations).
pub trait Clock: Send + Sync {
    fn now(&self) -> Timestamp;
    fn monotonic(&self) -> Instant;
}

/// The clock of the system.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        Timestamp::now()
    }
    fn monotonic(&self) -> Instant {
        Instant::now()
    }
}

/// Where random numbers come from (jitter, picks of a drive or a node, identifiers).
pub trait Rng: Send + Sync {
    fn next_u64(&self) -> u64;
    /// A number in `[0, 1)`.
    fn next_f64(&self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn fill_bytes(&self, dest: &mut [u8]) {
        for chunk in dest.chunks_mut(8) {
            let bytes = self.next_u64().to_le_bytes();
            chunk.copy_from_slice(&bytes[..chunk.len()]);
        }
    }
}

/// A read handle on a configuration: always the latest snapshot, replaced as a whole by the owner of the configuration.
#[derive(Debug)]
pub struct ConfigView<T> {
    receiver: tokio::sync::watch::Receiver<Arc<T>>,
}

impl<T> Clone for ConfigView<T> {
    fn clone(&self) -> Self {
        Self { receiver: self.receiver.clone() }
    }
}

impl<T> ConfigView<T> {
    /// The configuration as of now.
    pub fn snapshot(&self) -> Arc<T> {
        self.receiver.borrow().clone()
    }

    /// Waits until the configuration is replaced; false once its owner is gone.
    pub async fn changed(&mut self) -> bool {
        self.receiver.changed().await.is_ok()
    }

    /// A view that never changes (tests, and services that are given a fixed configuration).
    pub fn fixed(value: T) -> Self {
        ConfigPublisher::new(value).view()
    }
}

/// The owner side of a configuration: publishes a new snapshot, hands out views.
#[derive(Debug)]
pub struct ConfigPublisher<T> {
    sender: tokio::sync::watch::Sender<Arc<T>>,
}

impl<T> ConfigPublisher<T> {
    pub fn new(value: T) -> Self {
        let (sender, _receiver) = tokio::sync::watch::channel(Arc::new(value));
        Self { sender }
    }

    /// Replaces the configuration; every view sees the new one from now on.
    pub fn publish(&self, value: T) {
        self.sender.send_replace(Arc::new(value));
    }

    pub fn view(&self) -> ConfigView<T> {
        ConfigView { receiver: self.sender.subscribe() }
    }
}

impl<T: Default> Default for ConfigPublisher<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}
