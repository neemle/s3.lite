use s3lite_msgp as msgp;
use s3lite_s2 as s2;
use crate::cmd::metacache_entries::{MetaCacheEntries, MetaCacheEntriesSorted, MetaCacheEntry};
use s3lite_types::cmd::{meta_data_pool_get, meta_data_pool_put};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use std::io::Read;
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc::{Receiver, Sender};
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use futures::future::BoxFuture;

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
