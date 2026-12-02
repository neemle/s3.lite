use crate::prelude::*;

/// A bounded queue of the pool. The receiving end is shared: a supervised worker that restarts takes it up again.
pub struct SharedQueue<T> {
    pub sender: tokio::sync::mpsc::Sender<T>,
    pub receiver: Arc<tokio::sync::Mutex<tokio::sync::mpsc::Receiver<T>>>,
}

impl<T> SharedQueue<T> {
    pub(super) fn new(capacity: usize) -> Self {
        let (sender, receiver) = tokio::sync::mpsc::channel(capacity);
        Self { sender, receiver: Arc::new(tokio::sync::Mutex::new(receiver)) }
    }
}
#[cfg(test)]
mod tests;
