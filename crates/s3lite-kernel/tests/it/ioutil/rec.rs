use s3lite_kernel::internal::ioutil::*;
use anyhow::anyhow;
use std::io::{Cursor, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// A writer that records everything, can be closed and can be told to fail.
#[derive(Clone, Default)]
pub(super) struct Rec {
    pub(super) data: Arc<parking_lot::Mutex<Vec<u8>>>,
    pub(super) writes: Arc<AtomicUsize>,
    pub(super) closed: Arc<AtomicBool>,
    pub(super) fail_close: bool,
    pub(super) fail_write: bool,
}

impl Rec {
pub(super) fn bytes(&self) -> Vec<u8> {
        self.data.lock().clone()
    }
}

impl Write for Rec {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        if self.fail_write {
            return Err(std::io::Error::other("disk full"));
        }
        self.data.lock().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl IoWriter for Rec {}

impl IoCloser for Rec {
    fn close(&mut self) -> anyhow::Result<()> {
        self.closed.store(true, Ordering::SeqCst);
        if self.fail_close {
            Err(anyhow!("close failed"))
        } else {
            Ok(())
        }
    }
}
