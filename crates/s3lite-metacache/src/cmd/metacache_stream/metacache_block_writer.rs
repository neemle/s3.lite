use crate::prelude::{Error, Result};
use std::sync::Arc;

// metacacheBlockWriter collects blocks and provides a callback to store them.
pub struct MetacacheBlockWriter {
    pub wg: Option<tokio::task::JoinHandle<()>>,
    pub stream_err: Arc<std::sync::Mutex<Option<Error>>>,
    pub block_entries: usize,
}

impl MetacacheBlockWriter {
// Close the stream.
    // The incoming channel must be closed before calling this.
    // Returns the first error the occurred during the writing if any.
    pub async fn close(&mut self) -> Result<()> {
        if let Some(wg) = self.wg.take() {
            let _ = wg.await;
        }
        let error = self.stream_err.lock().unwrap().take();
        match error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}
