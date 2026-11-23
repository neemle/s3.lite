use s3lite_time::Timestamp;
use std::sync::Arc;
use std::time::Instant;
use crate::hubs::runtime::config_view::ConfigView;

/// The owner side of a configuration: publishes a new snapshot, hands out views.
#[derive(Debug)]
pub struct ConfigPublisher<T> {
    pub(super) sender: tokio::sync::watch::Sender<Arc<T>>,
    /// The view the publisher keeps for the holders of the owner (`&'static` handles are `Copy`).
    pub(super) own_view: ConfigView<T>,
}

impl<T> ConfigPublisher<T> {
pub fn new(value: T) -> Self {
        let (sender, receiver) = tokio::sync::watch::channel(Arc::new(value));
        Self { sender, own_view: ConfigView { receiver } }
    }

/// Replaces the configuration; every view sees the new one from now on.
    pub fn publish(&self, value: T) {
        self.sender.send_replace(Arc::new(value));
    }

pub fn view(&self) -> ConfigView<T> {
        self.own_view.clone()
    }

/// The read handle of the publisher itself, by reference (a `&'static` publisher hands out a `Copy` handle).
    pub fn view_ref(&self) -> &ConfigView<T> {
        &self.own_view
    }
}

impl<T: Default> Default for ConfigPublisher<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}
