use s3lite_kernel::internal::ioutil::*;
use anyhow::anyhow;
use std::io::{Cursor, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// Accepts at most `cap` bytes per write call.
pub(super) struct Short {
    pub(super) cap: usize,
    pub(super) err_on: Option<usize>,
    pub(super) calls: usize,
}

impl Write for Short {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.calls += 1;
        if Some(self.calls) == self.err_on {
            return Err(std::io::Error::other("sink error"));
        }
        Ok(bytes.len().min(self.cap))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
