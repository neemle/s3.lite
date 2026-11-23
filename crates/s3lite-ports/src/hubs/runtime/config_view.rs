use s3lite_time::Timestamp;
use std::sync::Arc;
use std::time::Instant;
use crate::hubs::runtime::config_publisher::ConfigPublisher;

/// A read handle on a configuration: always the latest snapshot, replaced as a whole by the owner of the configuration.
#[derive(Debug)]
pub struct ConfigView<T> {
    pub(super) receiver: tokio::sync::watch::Receiver<Arc<T>>,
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
